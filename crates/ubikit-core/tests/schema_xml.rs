// SPDX-License-Identifier: GPL-3.0-or-later
//! The shipped gschema.xml must match `settings::schema_defaults()` exactly.

use std::collections::BTreeMap;
use std::path::Path;
use ubikit_core::settings::{schema_defaults, str_choices, u32_range, SettingValue};

type Key = (String, String);
type Spec = (String, String, Option<(u32, u32)>, Option<Vec<String>>);

fn gvariant_text(v: &SettingValue) -> (String, String) {
    match v {
        SettingValue::Bool(b) => ("b".into(), b.to_string()),
        SettingValue::U32(n) => ("u".into(), n.to_string()),
        SettingValue::Str(s) => ("s".into(), format!("'{s}'")),
        SettingValue::StrList(l) => (
            "as".into(),
            format!(
                "[{}]",
                l.iter()
                    .map(|s| format!("'{s}'"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ),
    }
}

#[test]
fn schema_xml_matches_defaults() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/io.github.furkan.Ubikit.gschema.xml");
    let text = std::fs::read_to_string(path).expect("read gschema.xml");
    let doc = roxmltree::Document::parse(&text).expect("parse gschema.xml");

    let mut xml: BTreeMap<Key, Spec> = BTreeMap::new();
    for schema in doc.descendants().filter(|n| n.has_tag_name("schema")) {
        let id = schema.attribute("id").unwrap().to_string();
        let expected_path = if id == "io.github.furkan.Ubikit" {
            "/io/github/furkan/Ubikit/".to_string()
        } else if id == "io.github.furkan.Ubikit.monitor" {
            "/io/github/furkan/Ubikit/monitor/".to_string()
        } else {
            format!(
                "/io/github/furkan/Ubikit/features/{}/",
                id.trim_start_matches("io.github.furkan.Ubikit.")
            )
        };
        assert_eq!(
            schema.attribute("path"),
            Some(expected_path.as_str()),
            "path of {id}"
        );
        for key in schema.children().filter(|n| n.has_tag_name("key")) {
            let name = key.attribute("name").unwrap().to_string();
            let ty = key.attribute("type").unwrap().to_string();
            let default = key
                .children()
                .find(|n| n.has_tag_name("default"))
                .and_then(|n| n.text())
                .unwrap()
                .trim()
                .to_string();
            let range = key.children().find(|n| n.has_tag_name("range")).map(|r| {
                (
                    r.attribute("min").unwrap().parse().unwrap(),
                    r.attribute("max").unwrap().parse().unwrap(),
                )
            });
            let choices = key.children().find(|n| n.has_tag_name("choices")).map(|c| {
                c.children()
                    .filter(|n| n.has_tag_name("choice"))
                    .map(|n| n.attribute("value").unwrap().to_string())
                    .collect::<Vec<_>>()
            });
            xml.insert((id.clone(), name), (ty, default, range, choices));
        }
    }

    let mut expected: BTreeMap<Key, Spec> = BTreeMap::new();
    for (schema, keys) in schema_defaults() {
        for (key, value) in keys {
            let (ty, default) = gvariant_text(&value);
            expected.insert(
                (schema.clone(), key.to_string()),
                (
                    ty,
                    default,
                    u32_range(&schema, key),
                    str_choices(&schema, key).map(|c| c.iter().map(|s| s.to_string()).collect()),
                ),
            );
        }
    }
    assert_eq!(xml, expected);
}

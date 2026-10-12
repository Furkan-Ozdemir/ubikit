// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings backup files. Imports are validated completely before anything is
//! written, so a bad file changes nothing.

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::catalog::ROOT_SCHEMA;
use crate::settings::{SettingValue, SettingsBackend, KEY_INSTALLED};

pub const FORMAT: &str = "ubikit-settings";
pub const VERSION: u64 = 1;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImportReport {
    pub applied: usize,
    pub skipped: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct ImportPlan {
    /// Values to write directly, in file order.
    pub values: Vec<(String, String, SettingValue)>,
    /// The installed list to apply through the runtime, if the file has one.
    pub installed: Option<Vec<String>>,
    /// `schema/key` names (or `installed-features:<id>`) that were ignored.
    pub skipped: Vec<String>,
}

pub fn export(b: &dyn SettingsBackend) -> Value {
    let mut keys = Map::new();
    for schema in b.schemas() {
        for key in b.keys(&schema) {
            if let Some(value) = b.get(&schema, &key) {
                keys.insert(format!("{schema}/{key}"), value.to_json());
            }
        }
    }
    json!({ "format": FORMAT, "version": VERSION, "keys": keys })
}

/// Validates `text` against the backend's schemas. `installable` filters the
/// installed list down to features this build can run.
pub fn plan_import(
    b: &dyn SettingsBackend,
    text: &str,
    installable: &dyn Fn(&str) -> bool,
) -> Result<ImportPlan, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    if root.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("not a Ubikit settings file".into());
    }
    if root.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return Err("unsupported settings file version".into());
    }
    let keys = root
        .get("keys")
        .and_then(Value::as_object)
        .ok_or_else(|| "missing \"keys\" object".to_string())?;

    let mut plan = ImportPlan {
        values: Vec::new(),
        installed: None,
        skipped: Vec::new(),
    };
    for (name, raw) in keys {
        let Some((schema, key)) = name.split_once('/') else {
            plan.skipped.push(name.clone());
            continue;
        };
        let Some(kind) = b.key_type(schema, key) else {
            plan.skipped.push(name.clone());
            continue;
        };
        let value = SettingValue::from_json(kind, raw)
            .ok_or_else(|| format!("{name}: expected {}", kind.describe()))?;
        if !b.range_check(schema, key, &value) {
            return Err(format!("{name}: value out of range"));
        }
        match value {
            SettingValue::StrList(ids) if schema == ROOT_SCHEMA && key == KEY_INSTALLED => {
                let (keep, drop): (Vec<String>, Vec<String>) =
                    ids.into_iter().partition(|id| installable(id));
                plan.skipped
                    .extend(drop.into_iter().map(|id| format!("{name}:{id}")));
                plan.installed = Some(keep);
            }
            value => plan
                .values
                .push((schema.to_string(), key.to_string(), value)),
        }
    }
    plan.skipped.sort();
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::schema_id;
    use crate::settings::{MemoryBackend, KEEP_AWAKE_DURATION, KEY_HAS_ONBOARDED};
    use serde_json::json;

    fn yes(_: &str) -> bool {
        true
    }

    #[test]
    fn export_lists_every_key() {
        let mut b = MemoryBackend::with_defaults();
        b.set(
            &schema_id("keep_awake"),
            KEEP_AWAKE_DURATION,
            SettingValue::U32(30),
        )
        .unwrap();
        let out = export(&b);
        assert_eq!(out["format"], "ubikit-settings");
        assert_eq!(out["version"], 1);
        assert_eq!(out["keys"].as_object().unwrap().len(), 7);
        assert_eq!(
            out["keys"]["io.github.furkan.Ubikit.keep-awake/default-duration-minutes"],
            30
        );
        assert_eq!(
            out["keys"]["io.github.furkan.Ubikit/installed-features"],
            json!([])
        );
    }

    #[test]
    fn round_trip_restores_values() {
        let mut src = MemoryBackend::with_defaults();
        src.set(
            &schema_id("keep_awake"),
            KEEP_AWAKE_DURATION,
            SettingValue::U32(45),
        )
        .unwrap();
        src.set(
            ROOT_SCHEMA,
            KEY_INSTALLED,
            SettingValue::StrList(vec!["keep_awake".into()]),
        )
        .unwrap();
        let text = export(&src).to_string();

        let dst = MemoryBackend::with_defaults();
        let plan = plan_import(&dst, &text, &yes).unwrap();
        assert!(plan.skipped.is_empty());
        assert_eq!(plan.installed, Some(vec!["keep_awake".to_string()]));
        assert!(plan.values.contains(&(
            schema_id("keep_awake"),
            KEEP_AWAKE_DURATION.to_string(),
            SettingValue::U32(45)
        )));
        assert_eq!(plan.values.len(), 6);
    }

    #[test]
    fn rejects_foreign_or_broken_files() {
        let b = MemoryBackend::with_defaults();
        assert!(plan_import(&b, "not json", &yes)
            .unwrap_err()
            .contains("JSON"));
        assert_eq!(
            plan_import(&b, "{}", &yes).unwrap_err(),
            "not a Ubikit settings file"
        );
        assert_eq!(
            plan_import(
                &b,
                r#"{"format":"ubikit-settings","version":2,"keys":{}}"#,
                &yes
            )
            .unwrap_err(),
            "unsupported settings file version"
        );
        assert_eq!(
            plan_import(&b, r#"{"format":"ubikit-settings","version":1}"#, &yes).unwrap_err(),
            "missing \"keys\" object"
        );
    }

    #[test]
    fn wrong_type_or_range_rejects_everything() {
        let b = MemoryBackend::with_defaults();
        let wrong = json!({"format": FORMAT, "version": 1, "keys": {
            "io.github.furkan.Ubikit/has-onboarded": "yes"
        }});
        assert_eq!(
            plan_import(&b, &wrong.to_string(), &yes).unwrap_err(),
            "io.github.furkan.Ubikit/has-onboarded: expected a boolean"
        );
        let range = json!({"format": FORMAT, "version": 1, "keys": {
            "io.github.furkan.Ubikit.keep-awake/default-duration-minutes": 5000
        }});
        assert_eq!(
            plan_import(&b, &range.to_string(), &yes).unwrap_err(),
            "io.github.furkan.Ubikit.keep-awake/default-duration-minutes: value out of range"
        );
    }

    #[test]
    fn unknown_keys_and_features_are_skipped() {
        let b = MemoryBackend::with_defaults();
        let text = json!({"format": FORMAT, "version": 1, "keys": {
            "io.github.furkan.Ubikit/has-onboarded": true,
            "io.github.furkan.Ubikit/removed-key": 1,
            "no-slash": 1,
            "io.github.furkan.Ubikit/installed-features": ["keep_awake", "mixer"]
        }})
        .to_string();
        let plan = plan_import(&b, &text, &|id| id == "keep_awake").unwrap();
        assert_eq!(
            plan.values,
            vec![(
                ROOT_SCHEMA.to_string(),
                KEY_HAS_ONBOARDED.to_string(),
                SettingValue::Bool(true)
            )]
        );
        assert_eq!(plan.installed, Some(vec!["keep_awake".to_string()]));
        assert_eq!(
            plan.skipped,
            vec![
                "io.github.furkan.Ubikit/installed-features:mixer".to_string(),
                "io.github.furkan.Ubikit/removed-key".to_string(),
                "no-slash".to_string(),
            ]
        );
    }
}

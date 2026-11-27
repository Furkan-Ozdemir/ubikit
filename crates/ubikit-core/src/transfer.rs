// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings backup files. Imports are validated completely before anything is
//! written, so a bad file changes nothing.

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::catalog::ROOT_SCHEMA;
use crate::settings::{
    json_shape, JsonShape, KeyType, SettingValue, SettingsBackend, KEY_INSTALLED,
};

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

/// Why a settings file was rejected. The English `Display` text is for logs
/// and tests; the service translates these for users.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ImportError {
    #[error("not valid JSON: {0}")]
    NotJson(String),
    #[error("not a Ubikit settings file")]
    NotUbikitFile,
    #[error("unsupported settings file version")]
    UnsupportedVersion,
    #[error("missing \"keys\" object")]
    MissingKeys,
    #[error("{name}: expected {}", .expected.describe())]
    WrongType { name: String, expected: KeyType },
    #[error("{0}: value out of range")]
    OutOfRange(String),
    #[error("{0}: invalid value")]
    InvalidValue(String),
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
) -> Result<ImportPlan, ImportError> {
    let root: Value =
        serde_json::from_str(text).map_err(|e| ImportError::NotJson(e.to_string()))?;
    if root.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(ImportError::NotUbikitFile);
    }
    if root.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return Err(ImportError::UnsupportedVersion);
    }
    let keys = root
        .get("keys")
        .and_then(Value::as_object)
        .ok_or(ImportError::MissingKeys)?;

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
        let value = SettingValue::from_json(kind, raw).ok_or_else(|| ImportError::WrongType {
            name: name.clone(),
            expected: kind,
        })?;
        if !b.range_check(schema, key, &value) {
            return Err(ImportError::OutOfRange(name.clone()));
        }
        if let (Some(JsonShape::Object), SettingValue::Str(text)) =
            (json_shape(schema, key), &value)
        {
            if !matches!(serde_json::from_str::<Value>(text), Ok(Value::Object(_))) {
                return Err(ImportError::InvalidValue(name.clone()));
            }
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
    use crate::settings::{MemoryBackend, KEEP_AWAKE_DURATION, KEY_HAS_ONBOARDED, KEY_LANGUAGE};
    use serde_json::json;

    fn yes(_: &str) -> bool {
        true
    }

    #[test]
    fn json_keys_must_hold_a_json_object() {
        let b = MemoryBackend::with_defaults();
        let name = "io.github.furkan.Ubikit.mixer/app-volumes";
        for bad in ["not json", "[]", "1", "\"x\""] {
            let text = json!({"format": FORMAT, "version": 1, "keys": { name: bad }}).to_string();
            let err = plan_import(&b, &text, &yes).unwrap_err();
            assert_eq!(err, ImportError::InvalidValue(name.into()), "{bad}");
            assert_eq!(err.to_string(), format!("{name}: invalid value"));
        }
        let ok = json!({"format": FORMAT, "version": 1, "keys": { name: "{\"firefox\":0.5}" }})
            .to_string();
        let plan = plan_import(&b, &ok, &yes).unwrap();
        assert_eq!(
            plan.values,
            vec![(
                schema_id("mixer"),
                "app-volumes".to_string(),
                SettingValue::Str("{\"firefox\":0.5}".into())
            )]
        );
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
        assert_eq!(out["keys"].as_object().unwrap().len(), 148);
        assert_eq!(out["keys"]["io.github.furkan.Ubikit/language"], "system");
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
        assert_eq!(plan.values.len(), 147);
    }

    #[test]
    fn language_is_exported_and_imported_within_its_choices() {
        let mut src = MemoryBackend::with_defaults();
        src.set(ROOT_SCHEMA, KEY_LANGUAGE, SettingValue::Str("tr".into()))
            .unwrap();
        let out = export(&src);
        assert_eq!(out["keys"]["io.github.furkan.Ubikit/language"], "tr");
        let dst = MemoryBackend::with_defaults();
        let plan = plan_import(&dst, &out.to_string(), &yes).unwrap();
        assert!(plan.values.contains(&(
            ROOT_SCHEMA.to_string(),
            KEY_LANGUAGE.to_string(),
            SettingValue::Str("tr".into())
        )));
        let bad = json!({"format": FORMAT, "version": 1, "keys": {
            "io.github.furkan.Ubikit/language": "de"
        }});
        assert_eq!(
            plan_import(&dst, &bad.to_string(), &yes).unwrap_err(),
            ImportError::OutOfRange("io.github.furkan.Ubikit/language".into())
        );
    }

    #[test]
    fn rejects_foreign_or_broken_files() {
        let b = MemoryBackend::with_defaults();
        let not_json = plan_import(&b, "not json", &yes).unwrap_err();
        assert!(matches!(not_json, ImportError::NotJson(_)));
        assert!(not_json.to_string().starts_with("not valid JSON: "));
        assert_eq!(
            plan_import(&b, "{}", &yes).unwrap_err(),
            ImportError::NotUbikitFile
        );
        assert_eq!(
            ImportError::NotUbikitFile.to_string(),
            "not a Ubikit settings file"
        );
        assert_eq!(
            plan_import(
                &b,
                r#"{"format":"ubikit-settings","version":2,"keys":{}}"#,
                &yes
            )
            .unwrap_err(),
            ImportError::UnsupportedVersion
        );
        assert_eq!(
            ImportError::UnsupportedVersion.to_string(),
            "unsupported settings file version"
        );
        assert_eq!(
            plan_import(&b, r#"{"format":"ubikit-settings","version":1}"#, &yes).unwrap_err(),
            ImportError::MissingKeys
        );
        assert_eq!(
            ImportError::MissingKeys.to_string(),
            "missing \"keys\" object"
        );
    }

    #[test]
    fn wrong_type_or_range_rejects_everything() {
        let b = MemoryBackend::with_defaults();
        let wrong = json!({"format": FORMAT, "version": 1, "keys": {
            "io.github.furkan.Ubikit/has-onboarded": "yes"
        }});
        let err = plan_import(&b, &wrong.to_string(), &yes).unwrap_err();
        assert_eq!(
            err,
            ImportError::WrongType {
                name: "io.github.furkan.Ubikit/has-onboarded".into(),
                expected: KeyType::Bool,
            }
        );
        assert_eq!(
            err.to_string(),
            "io.github.furkan.Ubikit/has-onboarded: expected a boolean"
        );
        let range = json!({"format": FORMAT, "version": 1, "keys": {
            "io.github.furkan.Ubikit.keep-awake/default-duration-minutes": 5000
        }});
        let err = plan_import(&b, &range.to_string(), &yes).unwrap_err();
        assert_eq!(
            err,
            ImportError::OutOfRange(
                "io.github.furkan.Ubikit.keep-awake/default-duration-minutes".into()
            )
        );
        assert_eq!(
            err.to_string(),
            "io.github.furkan.Ubikit.keep-awake/default-duration-minutes: value out of range"
        );
    }

    #[test]
    fn a_choice_outside_the_list_rejects_the_import() {
        let b = MemoryBackend::with_defaults();
        let text = json!({
            "format": FORMAT, "version": VERSION,
            "keys": {"io.github.furkan.Ubikit.monitor/temperature-unit": "kelvin"}
        })
        .to_string();
        assert_eq!(
            plan_import(&b, &text, &yes),
            Err(ImportError::OutOfRange(
                "io.github.furkan.Ubikit.monitor/temperature-unit".into()
            ))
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

    #[test]
    fn clipboard_files_imports_check_shapes_and_choices() {
        let b = MemoryBackend::with_defaults();
        let rules = "io.github.furkan.Ubikit.paste-plain/app-rules";
        for bad in ["[]", "not json"] {
            let text =
                json!({"format": FORMAT, "version": VERSION, "keys": { rules: bad }}).to_string();
            assert_eq!(
                plan_import(&b, &text, &yes),
                Err(ImportError::InvalidValue(rules.into())),
                "{bad}"
            );
        }
        let placement = "io.github.furkan.Ubikit.shelf/drop-zone-placement";
        let text = json!({"format": FORMAT, "version": VERSION, "keys": { placement: "bottom" }})
            .to_string();
        assert_eq!(
            plan_import(&b, &text, &yes),
            Err(ImportError::OutOfRange(placement.into()))
        );
        let ok = json!({"format": FORMAT, "version": VERSION, "keys": {
            rules: "{\"firefox\":\"generic\"}",
            placement: "top-center"
        }})
        .to_string();
        assert_eq!(plan_import(&b, &ok, &yes).unwrap().values.len(), 2);
    }

    #[test]
    fn reserved_ids_are_skipped_on_import() {
        let b = MemoryBackend::with_defaults();
        let text = json!({"format": FORMAT, "version": VERSION, "keys": {
            "io.github.furkan.Ubikit/installed-features":
                ["keep_awake", "window_layout", "island", "wallpaper", "nautilus_rename"],
            // A retired feature's own key is unknown now, too.
            "io.github.furkan.Ubikit.island/enabled": true}})
        .to_string();
        let installable =
            |id: &str| crate::catalog::find(id).is_some_and(|e| e.visible() && e.implemented);
        let plan = plan_import(&b, &text, &installable).unwrap();
        assert_eq!(plan.installed, Some(vec!["keep_awake".to_string()]));
        for id in ["window_layout", "island", "wallpaper", "nautilus_rename"] {
            assert!(
                plan.skipped
                    .contains(&format!("io.github.furkan.Ubikit/installed-features:{id}")),
                "{id}"
            );
        }
        assert!(plan
            .skipped
            .contains(&"io.github.furkan.Ubikit.island/enabled".to_string()));
        assert!(plan.values.is_empty());
    }
}

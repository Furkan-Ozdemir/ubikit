// SPDX-License-Identifier: GPL-3.0-or-later
//! Typed settings model shared by the daemon (GSettings) and tests (memory).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::catalog::{self, ROOT_SCHEMA};

pub const KEY_INSTALLED: &str = "installed-features";
pub const KEY_HAS_ONBOARDED: &str = "has-onboarded";
pub const KEY_LAST_PRESET: &str = "last-preset";
pub const KEY_ENABLED: &str = "enabled";
pub const KEEP_AWAKE_DURATION: &str = "default-duration-minutes";
pub const KEEP_AWAKE_PREVENT_IDLE: &str = "prevent-idle";
pub const KEEP_AWAKE_PREVENT_SUSPEND: &str = "prevent-suspend";

#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    U32(u32),
    Str(String),
    StrList(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyType {
    Bool,
    U32,
    Str,
    StrList,
}

impl KeyType {
    /// Maps a GVariant type string to a key type Ubikit supports.
    pub fn from_gvariant(signature: &str) -> Option<KeyType> {
        match signature {
            "b" => Some(KeyType::Bool),
            "u" => Some(KeyType::U32),
            "s" => Some(KeyType::Str),
            "as" => Some(KeyType::StrList),
            _ => None,
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            KeyType::Bool => "a boolean",
            KeyType::U32 => "an unsigned integer",
            KeyType::Str => "a string",
            KeyType::StrList => "a list of strings",
        }
    }
}

impl SettingValue {
    pub fn key_type(&self) -> KeyType {
        match self {
            SettingValue::Bool(_) => KeyType::Bool,
            SettingValue::U32(_) => KeyType::U32,
            SettingValue::Str(_) => KeyType::Str,
            SettingValue::StrList(_) => KeyType::StrList,
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            SettingValue::Bool(b) => Value::from(*b),
            SettingValue::U32(n) => Value::from(*n),
            SettingValue::Str(s) => Value::from(s.clone()),
            SettingValue::StrList(l) => Value::from(l.clone()),
        }
    }

    /// Converts JSON to a value of `kind`; `None` when the JSON has another type.
    pub fn from_json(kind: KeyType, value: &Value) -> Option<SettingValue> {
        match (kind, value) {
            (KeyType::Bool, Value::Bool(b)) => Some(SettingValue::Bool(*b)),
            (KeyType::U32, Value::Number(n)) => n
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .map(SettingValue::U32),
            (KeyType::Str, Value::String(s)) => Some(SettingValue::Str(s.clone())),
            (KeyType::StrList, Value::Array(items)) => items
                .iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
                .map(SettingValue::StrList),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum SettingsError {
    #[error("unknown setting {schema}/{key}")]
    UnknownKey { schema: String, key: String },
    #[error("wrong type for setting {schema}/{key}")]
    TypeMismatch { schema: String, key: String },
    #[error("settings backend: {0}")]
    Backend(String),
}

/// Storage for Ubikit's settings: GSettings in the daemon, memory in tests.
pub trait SettingsBackend {
    /// Every schema id this backend knows, root first.
    fn schemas(&self) -> Vec<String>;
    /// Every key of `schema`, sorted.
    fn keys(&self, schema: &str) -> Vec<String>;
    fn key_type(&self, schema: &str, key: &str) -> Option<KeyType>;
    fn get(&self, schema: &str, key: &str) -> Option<SettingValue>;
    fn set(&mut self, schema: &str, key: &str, value: SettingValue) -> Result<(), SettingsError>;
    /// Whether `value` is inside the key's allowed range.
    fn range_check(&self, _schema: &str, _key: &str, _value: &SettingValue) -> bool {
        true
    }
}

/// Every schema and key Ubikit ships, with defaults. Must match
/// `data/io.github.furkan.Ubikit.gschema.xml` (checked by tests/schema_xml.rs).
pub fn schema_defaults() -> Vec<(String, Vec<(&'static str, SettingValue)>)> {
    vec![
        (
            ROOT_SCHEMA.to_string(),
            vec![
                (KEY_HAS_ONBOARDED, SettingValue::Bool(false)),
                (KEY_INSTALLED, SettingValue::StrList(Vec::new())),
                (KEY_LAST_PRESET, SettingValue::Str(String::new())),
            ],
        ),
        (
            catalog::schema_id("keep_awake"),
            vec![
                (KEEP_AWAKE_DURATION, SettingValue::U32(0)),
                (KEY_ENABLED, SettingValue::Bool(true)),
                (KEEP_AWAKE_PREVENT_IDLE, SettingValue::Bool(true)),
                (KEEP_AWAKE_PREVENT_SUSPEND, SettingValue::Bool(true)),
            ],
        ),
    ]
}

/// The `<range>` of an unsigned key, if the schema declares one.
pub fn u32_range(schema: &str, key: &str) -> Option<(u32, u32)> {
    (schema == catalog::schema_id("keep_awake") && key == KEEP_AWAKE_DURATION).then_some((0, 1440))
}

pub fn get_bool(b: &dyn SettingsBackend, schema: &str, key: &str) -> Option<bool> {
    match b.get(schema, key) {
        Some(SettingValue::Bool(v)) => Some(v),
        _ => None,
    }
}

pub fn get_u32(b: &dyn SettingsBackend, schema: &str, key: &str) -> Option<u32> {
    match b.get(schema, key) {
        Some(SettingValue::U32(v)) => Some(v),
        _ => None,
    }
}

pub fn installed(b: &dyn SettingsBackend) -> Vec<String> {
    match b.get(ROOT_SCHEMA, KEY_INSTALLED) {
        Some(SettingValue::StrList(v)) => v,
        _ => Vec::new(),
    }
}

/// A feature's own on/off switch. Features without a schema are always on.
pub fn feature_enabled(b: &dyn SettingsBackend, id: &str) -> bool {
    get_bool(b, &catalog::schema_id(id), KEY_ENABLED).unwrap_or(true)
}

/// In-memory backend with the shipped defaults, for tests.
#[derive(Clone, Debug)]
pub struct MemoryBackend {
    data: BTreeMap<String, BTreeMap<String, SettingValue>>,
    order: Vec<String>,
}

impl MemoryBackend {
    pub fn with_defaults() -> Self {
        let mut data = BTreeMap::new();
        let mut order = Vec::new();
        for (schema, keys) in schema_defaults() {
            order.push(schema.clone());
            data.insert(
                schema,
                keys.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            );
        }
        MemoryBackend { data, order }
    }
}

impl SettingsBackend for MemoryBackend {
    fn schemas(&self) -> Vec<String> {
        self.order.clone()
    }

    fn keys(&self, schema: &str) -> Vec<String> {
        self.data
            .get(schema)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn key_type(&self, schema: &str, key: &str) -> Option<KeyType> {
        self.data.get(schema)?.get(key).map(SettingValue::key_type)
    }

    fn get(&self, schema: &str, key: &str) -> Option<SettingValue> {
        self.data.get(schema)?.get(key).cloned()
    }

    fn set(&mut self, schema: &str, key: &str, value: SettingValue) -> Result<(), SettingsError> {
        let slot = self
            .data
            .get_mut(schema)
            .and_then(|m| m.get_mut(key))
            .ok_or_else(|| SettingsError::UnknownKey {
                schema: schema.into(),
                key: key.into(),
            })?;
        if slot.key_type() != value.key_type() {
            return Err(SettingsError::TypeMismatch {
                schema: schema.into(),
                key: key.into(),
            });
        }
        *slot = value;
        Ok(())
    }

    fn range_check(&self, schema: &str, key: &str, value: &SettingValue) -> bool {
        match (u32_range(schema, key), value) {
            (Some((min, max)), SettingValue::U32(n)) => (min..=max).contains(n),
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ka() -> String {
        catalog::schema_id("keep_awake")
    }

    #[test]
    fn defaults_are_loaded() {
        let b = MemoryBackend::with_defaults();
        assert_eq!(installed(&b), Vec::<String>::new());
        assert_eq!(get_bool(&b, ROOT_SCHEMA, KEY_HAS_ONBOARDED), Some(false));
        assert_eq!(get_u32(&b, &ka(), KEEP_AWAKE_DURATION), Some(0));
        assert_eq!(
            b.key_type(ROOT_SCHEMA, KEY_INSTALLED),
            Some(KeyType::StrList)
        );
        assert_eq!(b.schemas(), vec![ROOT_SCHEMA.to_string(), ka()]);
        assert_eq!(
            b.keys(ROOT_SCHEMA),
            vec!["has-onboarded", "installed-features", "last-preset"]
        );
    }

    #[test]
    fn set_validates_key_and_type() {
        let mut b = MemoryBackend::with_defaults();
        b.set(
            ROOT_SCHEMA,
            KEY_INSTALLED,
            SettingValue::StrList(vec!["keep_awake".into()]),
        )
        .unwrap();
        assert_eq!(installed(&b), vec!["keep_awake"]);
        assert!(matches!(
            b.set(ROOT_SCHEMA, "nope", SettingValue::Bool(true)),
            Err(SettingsError::UnknownKey { .. })
        ));
        assert!(matches!(
            b.set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::Bool(true)),
            Err(SettingsError::TypeMismatch { .. })
        ));
    }

    #[test]
    fn feature_enabled_defaults_to_true_without_schema() {
        let mut b = MemoryBackend::with_defaults();
        assert!(feature_enabled(&b, "mixer"));
        assert!(feature_enabled(&b, "keep_awake"));
        b.set(&ka(), KEY_ENABLED, SettingValue::Bool(false))
            .unwrap();
        assert!(!feature_enabled(&b, "keep_awake"));
    }

    #[test]
    fn range_check_uses_schema_ranges() {
        let b = MemoryBackend::with_defaults();
        assert!(b.range_check(&ka(), KEEP_AWAKE_DURATION, &SettingValue::U32(1440)));
        assert!(!b.range_check(&ka(), KEEP_AWAKE_DURATION, &SettingValue::U32(1441)));
        assert!(b.range_check(ROOT_SCHEMA, KEY_HAS_ONBOARDED, &SettingValue::Bool(true)));
    }

    #[test]
    fn json_round_trip_and_type_errors() {
        for v in [
            SettingValue::Bool(true),
            SettingValue::U32(30),
            SettingValue::Str("x".into()),
            SettingValue::StrList(vec!["a".into(), "b".into()]),
        ] {
            assert_eq!(
                SettingValue::from_json(v.key_type(), &v.to_json()),
                Some(v.clone())
            );
        }
        assert_eq!(SettingValue::from_json(KeyType::U32, &json!(-1)), None);
        assert_eq!(
            SettingValue::from_json(KeyType::U32, &json!(5_000_000_000u64)),
            None
        );
        assert_eq!(
            SettingValue::from_json(KeyType::StrList, &json!(["a", 1])),
            None
        );
        assert_eq!(SettingValue::from_json(KeyType::Bool, &json!("true")), None);
    }

    #[test]
    fn gvariant_type_strings() {
        assert_eq!(KeyType::from_gvariant("b"), Some(KeyType::Bool));
        assert_eq!(KeyType::from_gvariant("u"), Some(KeyType::U32));
        assert_eq!(KeyType::from_gvariant("s"), Some(KeyType::Str));
        assert_eq!(KeyType::from_gvariant("as"), Some(KeyType::StrList));
        assert_eq!(KeyType::from_gvariant("i"), None);
    }
}

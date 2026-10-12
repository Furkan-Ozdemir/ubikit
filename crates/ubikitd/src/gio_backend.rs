// SPDX-License-Identifier: GPL-3.0-or-later
//! SettingsBackend over GSettings. Change notifications need the GLib main
//! loop, which the daemon runs.

use std::collections::BTreeMap;
use std::rc::Rc;

use gio::prelude::*;
use ubikit_core::settings::{
    schema_defaults, KeyType, SettingValue, SettingsBackend, SettingsError,
};

pub struct GioBackend {
    order: Vec<String>,
    entries: BTreeMap<String, (gio::Settings, gio::SettingsSchema)>,
}

impl GioBackend {
    /// Opens every shipped schema; fails when one is not installed.
    pub fn new(on_change: impl Fn() + 'static) -> Result<Self, String> {
        let source =
            gio::SettingsSchemaSource::default().ok_or("no GSettings schemas are installed")?;
        let on_change = Rc::new(on_change);
        let mut order = Vec::new();
        let mut entries = BTreeMap::new();
        for (id, _) in schema_defaults() {
            let schema = source
                .lookup(&id, true)
                .ok_or_else(|| format!("GSettings schema {id} is not installed"))?;
            let settings = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
            let notify = on_change.clone();
            settings.connect_changed(None, move |_, _| notify());
            order.push(id.clone());
            entries.insert(id, (settings, schema));
        }
        Ok(GioBackend { order, entries })
    }
}

fn to_variant(value: &SettingValue) -> glib::Variant {
    match value {
        SettingValue::Bool(b) => b.to_variant(),
        SettingValue::U32(n) => n.to_variant(),
        SettingValue::Str(s) => s.to_variant(),
        SettingValue::StrList(l) => l.to_variant(),
    }
}

impl SettingsBackend for GioBackend {
    fn schemas(&self) -> Vec<String> {
        self.order.clone()
    }

    fn keys(&self, schema: &str) -> Vec<String> {
        let mut keys: Vec<String> = self
            .entries
            .get(schema)
            .map(|(_, s)| s.list_keys().iter().map(|k| k.to_string()).collect())
            .unwrap_or_default();
        keys.sort();
        keys
    }

    fn key_type(&self, schema: &str, key: &str) -> Option<KeyType> {
        let (_, s) = self.entries.get(schema)?;
        if !s.has_key(key) {
            return None;
        }
        KeyType::from_gvariant(s.key(key).value_type().as_str())
    }

    fn get(&self, schema: &str, key: &str) -> Option<SettingValue> {
        let kind = self.key_type(schema, key)?;
        let value = self.entries[schema].0.value(key);
        match kind {
            KeyType::Bool => value.get::<bool>().map(SettingValue::Bool),
            KeyType::U32 => value.get::<u32>().map(SettingValue::U32),
            KeyType::Str => value.get::<String>().map(SettingValue::Str),
            KeyType::StrList => value.get::<Vec<String>>().map(SettingValue::StrList),
        }
    }

    fn set(&mut self, schema: &str, key: &str, value: SettingValue) -> Result<(), SettingsError> {
        let kind = self
            .key_type(schema, key)
            .ok_or_else(|| SettingsError::UnknownKey {
                schema: schema.into(),
                key: key.into(),
            })?;
        if kind != value.key_type() {
            return Err(SettingsError::TypeMismatch {
                schema: schema.into(),
                key: key.into(),
            });
        }
        self.entries[schema]
            .0
            .set_value(key, &to_variant(&value))
            .map_err(|e| SettingsError::Backend(e.to_string()))
    }

    fn range_check(&self, schema: &str, key: &str, value: &SettingValue) -> bool {
        match self.entries.get(schema) {
            Some((_, s)) if s.has_key(key) => s.key(key).range_check(&to_variant(value)),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use ubikit_core::catalog::{schema_id, ROOT_SCHEMA};
    use ubikit_core::settings::{MemoryBackend, KEEP_AWAKE_DURATION, KEY_INSTALLED};

    #[test]
    fn matches_the_memory_backend_and_validates_writes() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/schemas");
        assert!(
            dir.join("gschemas.compiled").exists(),
            "run `make schemas` first"
        );
        // Only this test touches GIO in the unit-test binary.
        std::env::set_var("GSETTINGS_SCHEMA_DIR", &dir);
        std::env::set_var("GSETTINGS_BACKEND", "memory");

        let mut b = GioBackend::new(|| {}).unwrap();
        let mem = MemoryBackend::with_defaults();
        assert_eq!(b.schemas(), mem.schemas());
        for schema in mem.schemas() {
            assert_eq!(b.keys(&schema), mem.keys(&schema));
            for key in mem.keys(&schema) {
                assert_eq!(
                    b.get(&schema, &key),
                    mem.get(&schema, &key),
                    "{schema}/{key}"
                );
                assert_eq!(b.key_type(&schema, &key), mem.key_type(&schema, &key));
            }
        }

        b.set(
            ROOT_SCHEMA,
            KEY_INSTALLED,
            SettingValue::StrList(vec!["keep_awake".into()]),
        )
        .unwrap();
        assert_eq!(
            b.get(ROOT_SCHEMA, KEY_INSTALLED),
            Some(SettingValue::StrList(vec!["keep_awake".into()]))
        );
        assert!(matches!(
            b.set(ROOT_SCHEMA, "nope", SettingValue::Bool(true)),
            Err(SettingsError::UnknownKey { .. })
        ));
        assert!(matches!(
            b.set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::Bool(true)),
            Err(SettingsError::TypeMismatch { .. })
        ));
        let ka = schema_id("keep_awake");
        assert!(b.range_check(&ka, KEEP_AWAKE_DURATION, &SettingValue::U32(60)));
        assert!(!b.range_check(&ka, KEEP_AWAKE_DURATION, &SettingValue::U32(2000)));
        assert!(!b.range_check(&ka, "nope", &SettingValue::U32(1)));
    }
}

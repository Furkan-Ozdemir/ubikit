// SPDX-License-Identifier: GPL-3.0-or-later
//! A MemoryBackend copy of the monitor schema, so the settings app reads
//! preferences with the same cleaning rules as ubikitd (MonitorPrefs::read).

use gio::prelude::*;
use ubikit_core::monitor::prefs::MonitorPrefs;
use ubikit_core::settings::{
    schema_defaults, MemoryBackend, SettingValue, SettingsBackend, MONITOR_SCHEMA,
};

pub fn prefs(settings: &gio::Settings) -> MonitorPrefs {
    let schema = settings.settings_schema();
    let mut backend = MemoryBackend::with_defaults();
    for (name, keys) in schema_defaults() {
        if name != MONITOR_SCHEMA {
            continue;
        }
        for (key, default) in keys {
            // A key an older installed schema lacks keeps its default.
            if !schema.as_ref().is_some_and(|s| s.has_key(key)) {
                continue;
            }
            let value = match default {
                SettingValue::Bool(_) => SettingValue::Bool(settings.boolean(key)),
                SettingValue::U32(_) => SettingValue::U32(settings.uint(key)),
                SettingValue::Str(_) => SettingValue::Str(settings.string(key).into()),
                SettingValue::StrList(_) => SettingValue::StrList(
                    settings.strv(key).iter().map(|s| s.to_string()).collect(),
                ),
            };
            // Out-of-range values stay at the default, like MonitorPrefs::read.
            let _ = backend.set(MONITOR_SCHEMA, key, value);
        }
    }
    MonitorPrefs::read(&backend)
}

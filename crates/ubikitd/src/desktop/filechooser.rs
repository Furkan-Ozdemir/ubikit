// SPDX-License-Identifier: GPL-3.0-or-later
//! GTK file chooser `show-hidden` (§8.2, D6): read from the GTK 4 schema
//! (Nautilus 46 and GTK 4 file choosers), written to both the GTK 4 and the
//! GTK 3 one. A schema that is not installed is an error, never an abort.

use std::rc::Rc;

use gio::prelude::*;

use super::{FileChooserPrefs, WatchHandle};

pub const GTK4_SCHEMA: &str = "org.gtk.gtk4.Settings.FileChooser";
pub const GTK3_SCHEMA: &str = "org.gtk.Settings.FileChooser";
const KEY: &str = "show-hidden";

/// One schema: its id and settings, `None` when it is not installed.
struct Schema {
    id: String,
    settings: Option<gio::Settings>,
}

impl Schema {
    fn open(id: &str) -> Schema {
        let settings = gio::SettingsSchemaSource::default()
            .and_then(|source| source.lookup(id, true))
            .filter(|schema| schema.has_key(KEY))
            .map(|schema| gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None));
        Schema {
            id: id.to_string(),
            settings,
        }
    }

    fn get(&self) -> Result<&gio::Settings, String> {
        self.settings
            .as_ref()
            .ok_or_else(|| format!("{} is not installed", self.id))
    }
}

/// `[GTK 4, GTK 3]`, through the default GSettings backend.
pub struct GioFileChooser {
    schemas: [Schema; 2],
}

impl GioFileChooser {
    pub fn new() -> Self {
        Self::with_schemas([GTK4_SCHEMA, GTK3_SCHEMA])
    }

    /// The schema ids to use, GTK 4's first (tests point them at missing ones).
    pub fn with_schemas(ids: [&str; 2]) -> Self {
        GioFileChooser {
            schemas: ids.map(Schema::open),
        }
    }
}

impl Default for GioFileChooser {
    fn default() -> Self {
        Self::new()
    }
}

impl FileChooserPrefs for GioFileChooser {
    fn show_hidden(&self) -> Result<bool, String> {
        Ok(self.schemas[0].get()?.boolean(KEY))
    }

    fn set_show_hidden(&self, value: bool) -> Result<(), String> {
        // Both must be there, so a missing one never leaves half a write.
        let gtk4 = self.schemas[0].get()?;
        let gtk3 = self.schemas[1].get()?;
        for settings in [gtk4, gtk3] {
            settings
                .set_boolean(KEY, value)
                .map_err(|e| e.to_string())?;
        }
        gio::Settings::sync();
        Ok(())
    }

    fn watch(&self, sink: Rc<dyn Fn(bool)>) -> WatchHandle {
        let Ok(settings) = self.schemas[0].get() else {
            return WatchHandle::none();
        };
        let id = settings.connect_changed(Some(KEY), move |s, _| sink(s.boolean(KEY)));
        // GSettings emits `changed` only for keys read since connecting.
        let _ = settings.boolean(KEY);
        let settings = settings.clone();
        WatchHandle::new(move || settings.disconnect(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::FileChooserPrefs;

    #[test]
    fn missing_schemas_are_errors_not_aborts() {
        // GIO caches the default schema source on first use, so set the same
        // environment as gio_backend's test before touching GIO (see
        // keybindings' GIO test). Missing schemas never reach dconf.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/schemas");
        std::env::set_var("GSETTINGS_SCHEMA_DIR", &dir);
        std::env::set_var("GSETTINGS_BACKEND", "memory");
        let prefs = GioFileChooser::with_schemas([
            "io.github.furkan.Ubikit.nope",
            "io.github.furkan.Ubikit.nope2",
        ]);
        assert!(prefs.show_hidden().is_err());
    }
}

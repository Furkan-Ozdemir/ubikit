// SPDX-License-Identifier: GPL-3.0-or-later
//! GNOME keybindings that already use an accelerator (spec §7.8, "Çakışma
//! arayüzü"). The search is pure; reading GSettings is a thin wrapper.

use adw::prelude::*;
use ubikit_core::clipboard::keybinding::{
    normalize_accel, KEY as TAKEOVER_KEY, SCHEMA as TAKEOVER_SCHEMA,
};

/// GNOME schemas whose `as` keys are keybindings.
pub const KNOWN_SCHEMAS: [&str; 5] = [
    "org.gnome.shell.keybindings",
    "org.gnome.desktop.wm.keybindings",
    "org.gnome.mutter.keybindings",
    "org.gnome.mutter.wayland.keybindings",
    "org.gnome.settings-daemon.plugins.media-keys",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub schema: String,
    pub key: String,
    /// The key name; `summary_of` gives the translated summary.
    pub summary: String,
}

/// The first binding (`(schema, key, values)`) that uses `accel`.
pub fn find_conflict(accel: &str, bindings: &[(String, String, Vec<String>)]) -> Option<Conflict> {
    if accel.trim().is_empty() {
        return None;
    }
    let wanted = normalize_accel(accel);
    bindings
        .iter()
        .find(|(_, _, values)| {
            values
                .iter()
                .any(|v| !v.is_empty() && v != "disabled" && normalize_accel(v) == wanted)
        })
        .map(|(schema, key, _)| Conflict {
            schema: schema.clone(),
            key: key.clone(),
            summary: key.clone(),
        })
}

/// Every `as` key of the installed known schemas, except the Super+V
/// takeover key that Ubikit manages itself.
pub fn read_bindings() -> Vec<(String, String, Vec<String>)> {
    let Some(source) = gio::SettingsSchemaSource::default() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for schema_id in KNOWN_SCHEMAS {
        let Some(schema) = source.lookup(schema_id, true) else {
            continue;
        };
        let settings = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
        for key in schema.list_keys() {
            if schema_id == TAKEOVER_SCHEMA && key.as_str() == TAKEOVER_KEY {
                continue;
            }
            if schema.key(&key).value_type().as_str() != "as" {
                continue;
            }
            let values = settings.strv(&key).iter().map(|v| v.to_string()).collect();
            out.push((schema_id.to_string(), key.to_string(), values));
        }
    }
    out
}

/// The translated summary GNOME gives the key, or its name.
pub fn summary_of(conflict: &Conflict) -> String {
    gio::SettingsSchemaSource::default()
        .and_then(|s| s.lookup(&conflict.schema, true))
        .filter(|schema| schema.has_key(&conflict.key))
        .and_then(|schema| schema.key(&conflict.key).summary())
        .map(|s| s.to_string())
        .unwrap_or_else(|| conflict.summary.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(schema: &str, key: &str, values: &[&str]) -> (String, String, Vec<String>) {
        (
            schema.to_string(),
            key.to_string(),
            values.iter().map(|v| v.to_string()).collect(),
        )
    }

    #[test]
    fn finds_the_binding_that_uses_an_accelerator_in_any_spelling() {
        let bindings = vec![
            b("org.gnome.desktop.wm.keybindings", "close", &["<Alt>F4"]),
            b(
                "org.gnome.settings-daemon.plugins.media-keys",
                "screensaver",
                &["<Super>l"],
            ),
        ];
        assert_eq!(
            find_conflict("<Mod4>L", &bindings),
            Some(Conflict {
                schema: "org.gnome.settings-daemon.plugins.media-keys".into(),
                key: "screensaver".into(),
                summary: "screensaver".into(),
            })
        );
        assert_eq!(
            find_conflict("<Alt>F4", &bindings).map(|c| c.key),
            Some("close".to_string())
        );
        assert_eq!(find_conflict("<Control><Alt>F4", &bindings), None);
    }

    #[test]
    fn empty_and_disabled_values_never_conflict() {
        let bindings = vec![b("org.gnome.mutter.keybindings", "x", &["", "disabled"])];
        assert_eq!(find_conflict("<Super>v", &bindings), None);
        assert_eq!(find_conflict("", &bindings), None);
    }

    #[test]
    fn the_known_schemas_are_the_five_gnome_ones() {
        assert_eq!(
            KNOWN_SCHEMAS,
            [
                "org.gnome.shell.keybindings",
                "org.gnome.desktop.wm.keybindings",
                "org.gnome.mutter.keybindings",
                "org.gnome.mutter.wayland.keybindings",
                "org.gnome.settings-daemon.plugins.media-keys",
            ]
        );
    }
}

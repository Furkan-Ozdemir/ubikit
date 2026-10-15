// SPDX-License-Identifier: GPL-3.0-or-later
//! GNOME keybindings that already use an accelerator (spec §7.8, "Çakışma
//! arayüzü"). The search is pure; reading GSettings is a thin wrapper.

use adw::prelude::*;
use ubikit_core::clipboard::keybinding::{
    conflicts, normalize_accel, KEY as TAKEOVER_KEY, SCHEMA as TAKEOVER_SCHEMA,
};
use ubikit_core::settings::CH_SHORTCUT;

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

/// The bindings the recorder of the Ubikit key `recording` checks `accel`
/// against. Only the history shortcut takes accelerators over from
/// `toggle-message-tray` (§7.8), so only its recorder leaves out the ones the
/// takeover frees; every other recorder warns about them (Super+V, Super+M).
pub fn bindings_for(
    recording: &str,
    accel: &str,
    mut bindings: Vec<(String, String, Vec<String>)>,
) -> Vec<(String, String, Vec<String>)> {
    if recording == CH_SHORTCUT {
        for (schema, key, values) in &mut bindings {
            if schema == TAKEOVER_SCHEMA && key == TAKEOVER_KEY {
                let freed = conflicts(values, &[accel.to_string()]);
                values.retain(|v| !freed.contains(v));
            }
        }
    }
    bindings
}

/// The GNOME binding the recorder of `recording` should warn about for `accel`.
pub fn conflict_for(recording: &str, accel: &str) -> Option<Conflict> {
    find_conflict(accel, &bindings_for(recording, accel, read_bindings()))
}

/// Every `as` key of the installed known schemas.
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
    fn only_the_history_recorder_skips_what_the_takeover_frees() {
        use ubikit_core::settings::{CH_SHORTCUT, MIC_SHORTCUT, PP_SHORTCUT};
        let bindings = || {
            vec![
                b(
                    "org.gnome.shell.keybindings",
                    "toggle-message-tray",
                    &["<Super>v", "<Super>m"],
                ),
                b(
                    "org.gnome.shell.keybindings",
                    "toggle-overview",
                    &["<Super>s"],
                ),
            ]
        };
        let check = |recording: &str, accel: &str| {
            find_conflict(accel, &bindings_for(recording, accel, bindings())).map(|c| c.key)
        };
        // The history shortcut takes these over from the notification list.
        assert_eq!(check(CH_SHORTCUT, "<Super>v"), None);
        assert_eq!(check(CH_SHORTCUT, "<Mod4>M"), None);
        // ...but nothing else.
        assert_eq!(
            check(CH_SHORTCUT, "<Super>s").as_deref(),
            Some("toggle-overview")
        );
        // Every other recorder warns about the notification list.
        for other in [MIC_SHORTCUT, PP_SHORTCUT] {
            assert_eq!(
                check(other, "<Super>v").as_deref(),
                Some("toggle-message-tray"),
                "{other}"
            );
            assert_eq!(
                check(other, "<Super>m").as_deref(),
                Some("toggle-message-tray"),
                "{other}"
            );
        }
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

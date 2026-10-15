// SPDX-License-Identifier: GPL-3.0-or-later
//! org.gnome.shell.keybindings toggle-message-tray through gio::Settings (§7.8).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use gio::prelude::*;
use ubikit_core::clipboard::keybinding::{
    load_snapshot, plan_recover, plan_restore, remove_snapshot, snapshot_path, KEY, SCHEMA,
};

use super::ForeignKeybindings;

/// `org.gnome.shell.keybindings toggle-message-tray` through GSettings.
pub struct GioKeybindings {
    settings: Option<gio::Settings>,
}

impl GioKeybindings {
    /// The default backend (dconf in a session; `GSETTINGS_BACKEND` honoured).
    pub fn new() -> Self {
        GioKeybindings {
            settings: Self::open(None),
        }
    }

    /// For tests: a given backend; `None` when the GNOME schema is missing.
    pub fn with_backend(backend: Option<&gio::SettingsBackend>) -> Option<Self> {
        Self::open(backend).map(|s| GioKeybindings { settings: Some(s) })
    }

    fn open(backend: Option<&gio::SettingsBackend>) -> Option<gio::Settings> {
        let schema = gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
        schema
            .has_key(KEY)
            .then(|| gio::Settings::new_full(&schema, backend, None))
    }
}

impl Default for GioKeybindings {
    fn default() -> Self {
        Self::new()
    }
}

impl ForeignKeybindings for GioKeybindings {
    fn get(&self) -> Result<Vec<String>, String> {
        let s = self
            .settings
            .as_ref()
            .ok_or("org.gnome.shell.keybindings is not installed")?;
        Ok(s.strv(KEY).iter().map(|a| a.to_string()).collect())
    }

    fn set(&self, value: &[String]) -> Result<(), String> {
        let s = self
            .settings
            .as_ref()
            .ok_or("org.gnome.shell.keybindings is not installed")?;
        let refs: Vec<&str> = value.iter().map(String::as_str).collect();
        s.set_strv(KEY, refs).map_err(|e| e.to_string())?;
        gio::Settings::sync();
        Ok(())
    }
}

/// §7.8 "Give back" outside the service: `Ok(false)` (nothing written)
/// without a snapshot; the snapshot is removed after a successful write.
pub fn restore_keybindings(kb: &dyn ForeignKeybindings, path: &Path) -> Result<bool, String> {
    let next = match load_snapshot(path) {
        Ok(None) => return Ok(false),
        Ok(Some(snapshot)) => {
            let current = kb.get()?;
            let value = plan_restore(&current, &snapshot);
            (value != current).then_some(value)
        }
        Err(_) => {
            let current = kb.get()?;
            let value = plan_recover(&current);
            tracing::warn!("restoring Super+V without a readable snapshot");
            (value != current).then_some(value)
        }
    };
    if let Some(value) = next {
        kb.set(&value)?;
    }
    remove_snapshot(path);
    Ok(true)
}

/// `ubikitd --restore-keybindings` (§23): run by the uninstaller after the
/// service stopped. Exit 0 when restored or nothing to do, 1 on failure.
pub fn restore_cli() -> ExitCode {
    let path: PathBuf = snapshot_path();
    match restore_keybindings(&GioKeybindings::new(), &path) {
        Ok(true) => {
            println!("Restored GNOME's toggle-message-tray shortcut.");
            ExitCode::SUCCESS
        }
        Ok(false) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ubikitd: cannot restore the GNOME shortcut: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::fake::FakeDesktop;
    use serde_json::json;
    use ubikit_core::clipboard::keybinding::{save_snapshot, Snapshot, KEY, SCHEMA};

    fn path(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ubikit-restore-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("keybinding-takeover.json")
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            version: 1,
            schema: SCHEMA.into(),
            key: KEY.into(),
            original: vec!["<Super>v".into(), "<Super>m".into()],
            applied: vec!["<Super>m".into()],
            removed: vec!["<Super>v".into()],
        }
    }

    #[test]
    fn without_a_snapshot_nothing_is_written() {
        let fake = FakeDesktop::new();
        assert_eq!(restore_keybindings(&*fake, &path("none")), Ok(false));
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn the_original_comes_back_and_the_file_goes() {
        let fake = FakeDesktop::new();
        fake.apply(&json!({"op": "desk_keybindings", "value": ["<Super>m"]}))
            .unwrap();
        let p = path("restore");
        save_snapshot(&p, &snapshot()).unwrap();
        assert_eq!(restore_keybindings(&*fake, &p), Ok(true));
        assert_eq!(
            fake.calls(),
            vec![json!({"call": "keybindings_set", "value": ["<Super>v", "<Super>m"]})]
        );
        assert!(!p.exists());
    }

    #[test]
    fn a_broken_snapshot_gives_back_only_super_v() {
        let fake = FakeDesktop::new();
        fake.apply(&json!({"op": "desk_keybindings", "value": ["<Super>m"]}))
            .unwrap();
        let p = path("broken");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{").unwrap();
        assert_eq!(restore_keybindings(&*fake, &p), Ok(true));
        assert_eq!(
            fake.calls(),
            vec![json!({"call": "keybindings_set", "value": ["<Super>v", "<Super>m"]})]
        );
    }

    #[test]
    fn gio_keybindings_read_and_write_the_gnome_key() {
        // Uses the installed GNOME Shell schema on a memory backend; never dconf.
        // GIO caches the default schema source on first use, so set the same
        // environment as gio_backend's test before touching GIO: whichever
        // runs first, both see Ubikit's compiled schemas and the system ones.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/schemas");
        std::env::set_var("GSETTINGS_SCHEMA_DIR", &dir);
        std::env::set_var("GSETTINGS_BACKEND", "memory");
        let Some(kb) = GioKeybindings::with_backend(Some(&gio::memory_settings_backend_new()))
        else {
            eprintln!("skipped: org.gnome.shell.keybindings is not installed");
            return;
        };
        let start = kb.get().unwrap();
        assert!(start.iter().any(|a| a == "<Super>v"), "{start:?}");
        kb.set(&["<Super>m".to_string()]).unwrap();
        assert_eq!(kb.get().unwrap(), vec!["<Super>m"]);
    }
}

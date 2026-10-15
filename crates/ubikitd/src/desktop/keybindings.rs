// SPDX-License-Identifier: GPL-3.0-or-later
//! org.gnome.shell.keybindings toggle-message-tray through gio::Settings (§7.8).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use gio::prelude::*;
use ubikit_core::clipboard::keybinding::{
    load_snapshot, plan_recover, plan_restore, remove_snapshot, set_aside, snapshot_path,
    LoadError, KEY, SCHEMA,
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
    #[cfg(test)]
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

/// §20: gives Super+V back when the snapshot is corrupt, and only then sets
/// the file aside. On failure the file stays, so the next run retries.
/// Returns GNOME's value afterwards.
pub fn recover_corrupt(kb: &dyn ForeignKeybindings, path: &Path) -> Result<Vec<String>, String> {
    tracing::warn!("restoring Super+V without a readable takeover snapshot");
    let current = kb.get()?;
    let value = plan_recover(&current);
    if value != current {
        kb.set(&value)?;
    }
    set_aside(path).map_err(|e| format!("cannot set the corrupt snapshot aside: {e}"))?;
    Ok(value)
}

/// §7.8 "Give back" outside the service. `Ok(true)` when GNOME's value was
/// written, `Ok(false)` when there was nothing to give back. The snapshot
/// goes only after GNOME's binding is back; an unreadable one is an error
/// and is kept, so a rerun retries.
pub fn restore_keybindings(kb: &dyn ForeignKeybindings, path: &Path) -> Result<bool, String> {
    match load_snapshot(path) {
        Ok(None) => Ok(false),
        Ok(Some(snapshot)) => {
            let current = kb.get()?;
            let value = plan_restore(&current, &snapshot);
            let write = value != current;
            if write {
                kb.set(&value)?;
            }
            remove_snapshot(path);
            Ok(write)
        }
        Err(LoadError::Unreadable(e)) => Err(format!("cannot read {}: {e}", path.display())),
        Err(LoadError::Corrupt) => {
            let current = kb.get()?;
            Ok(recover_corrupt(kb, path)? != current)
        }
    }
}

/// `ubikitd --restore-keybindings` (§23): run by the uninstaller after the
/// service stopped. Exit 0 when restored or nothing to do, 1 on failure
/// (the snapshot is kept, so running it again retries).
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

/// For tests: GSettings that may refuse writes (locked key, dconf error).
#[cfg(test)]
pub struct Flaky {
    pub value: std::cell::RefCell<Vec<String>>,
    pub locked: std::cell::Cell<bool>,
}

#[cfg(test)]
impl Flaky {
    pub fn new(value: &[&str], locked: bool) -> Flaky {
        Flaky {
            value: std::cell::RefCell::new(value.iter().map(|a| a.to_string()).collect()),
            locked: std::cell::Cell::new(locked),
        }
    }
}

#[cfg(test)]
impl ForeignKeybindings for Flaky {
    fn get(&self) -> Result<Vec<String>, String> {
        Ok(self.value.borrow().clone())
    }

    fn set(&self, value: &[String]) -> Result<(), String> {
        if self.locked.get() {
            return Err("the key is not writable".into());
        }
        *self.value.borrow_mut() = value.to_vec();
        Ok(())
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
        done(&p);
    }

    fn bad_files(p: &Path) -> usize {
        std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".bad-"))
            .count()
    }

    fn done(p: &Path) {
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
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
        assert!(!p.exists());
        assert_eq!(bad_files(&p), 1, "set aside only after Super+V is back");
        assert_eq!(restore_keybindings(&*fake, &p), Ok(false));
        assert!(fake.calls().is_empty());
        done(&p);
    }

    #[test]
    fn a_broken_snapshot_stays_until_super_v_is_back() {
        let kb = Flaky::new(&["<Super>m"], true);
        let p = path("broken-locked");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{").unwrap();
        assert!(restore_keybindings(&kb, &p).is_err());
        assert!(p.exists() && bad_files(&p) == 0, "kept for a rerun");
        assert!(restore_keybindings(&kb, &p).is_err(), "a rerun retries");
        kb.locked.set(false);
        assert_eq!(restore_keybindings(&kb, &p), Ok(true));
        assert_eq!(*kb.value.borrow(), vec!["<Super>v", "<Super>m"]);
        assert!(!p.exists());
        assert_eq!(bad_files(&p), 1);
        assert_eq!(restore_keybindings(&kb, &p), Ok(false));
        done(&p);
    }

    #[test]
    fn a_snapshot_that_cannot_be_written_back_is_kept() {
        let kb = Flaky::new(&["<Super>m"], true);
        let p = path("valid-locked");
        save_snapshot(&p, &snapshot()).unwrap();
        assert!(restore_keybindings(&kb, &p).is_err());
        assert_eq!(load_snapshot(&p), Ok(Some(snapshot())));
        kb.locked.set(false);
        assert_eq!(restore_keybindings(&kb, &p), Ok(true));
        assert_eq!(*kb.value.borrow(), vec!["<Super>v", "<Super>m"]);
        assert!(!p.exists());
        done(&p);
    }

    #[test]
    fn an_unreadable_snapshot_is_an_error_and_is_kept() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("skipped: root reads mode 000 files");
            return;
        }
        let fake = FakeDesktop::new();
        fake.apply(&json!({"op": "desk_keybindings", "value": ["<Super>m"]}))
            .unwrap();
        let p = path("eacces");
        save_snapshot(&p, &snapshot()).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(restore_keybindings(&*fake, &p).is_err());
        assert!(fake.calls().is_empty(), "GNOME's value is left alone");
        assert!(p.exists() && bad_files(&p) == 0);
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(restore_keybindings(&*fake, &p), Ok(true));
        assert_eq!(
            fake.calls(),
            vec![json!({"call": "keybindings_set", "value": ["<Super>v", "<Super>m"]})]
        );
        done(&p);
    }

    #[test]
    fn a_snapshot_already_given_back_goes_without_a_write() {
        let fake = FakeDesktop::new();
        let p = path("already");
        save_snapshot(&p, &snapshot()).unwrap();
        assert_eq!(restore_keybindings(&*fake, &p), Ok(false));
        assert!(fake.calls().is_empty());
        assert!(!p.exists());
        done(&p);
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

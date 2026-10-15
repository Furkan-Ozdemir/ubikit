// SPDX-License-Identifier: GPL-3.0-or-later
//! Taking Super+V from GNOME's toggle-message-tray and giving it back (§7.8).

use std::ffi::OsString;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::clipboard::persist::write_private_atomic;
use crate::paths::state_dir;

pub const SCHEMA: &str = "org.gnome.shell.keybindings";
pub const KEY: &str = "toggle-message-tray";
pub const SNAPSHOT_FILE: &str = "keybinding-takeover.json";
const SUPER_V: &str = "<Super>v";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub version: u32,
    pub schema: String,
    pub key: String,
    pub original: Vec<String>,
    pub applied: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    Nothing,
    /// Write `value`; save `snapshot` first when present (§7.8 step 1).
    Write {
        value: Vec<String>,
        snapshot: Option<Snapshot>,
    },
}

/// The unreadable snapshot was renamed to `bad_path`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetAside {
    pub bad_path: PathBuf,
}

const MODIFIERS: [(&str, &[&str]); 6] = [
    ("Control", &["control", "ctrl", "primary"]),
    ("Shift", &["shift"]),
    ("Alt", &["alt", "mod1"]),
    ("Super", &["super", "mod4"]),
    ("Meta", &["meta"]),
    ("Hyper", &["hyper"]),
];

/// `gtk::accelerator_parse`-like normal form: known modifiers in a fixed
/// order, aliases merged (`<Mod4>` = `<Super>`), one-letter keys lowercased.
pub fn normalize_accel(a: &str) -> String {
    let mut rest = a.trim();
    let mut mods = [false; 6];
    let mut unknown = String::new();
    while let Some(after) = rest.strip_prefix('<') {
        let Some(end) = after.find('>') else { break };
        let name = after[..end].to_ascii_lowercase();
        match MODIFIERS
            .iter()
            .position(|(_, aliases)| aliases.contains(&name.as_str()))
        {
            Some(i) => mods[i] = true,
            None => unknown.push_str(&format!("<{}>", &after[..end])),
        }
        rest = &after[end + 1..];
    }
    let key = if rest.chars().count() == 1 {
        rest.to_lowercase()
    } else {
        rest.to_string()
    };
    let mut out = String::new();
    for (i, (name, _)) in MODIFIERS.iter().enumerate() {
        if mods[i] {
            out.push_str(&format!("<{name}>"));
        }
    }
    out.push_str(&unknown);
    out.push_str(&key);
    out
}

/// The entries of `list` that are one of the `wanted` accelerators.
pub fn conflicts(list: &[String], wanted: &[String]) -> Vec<String> {
    let wanted: Vec<String> = wanted.iter().map(|w| normalize_accel(w)).collect();
    list.iter()
        .filter(|a| wanted.contains(&normalize_accel(a)))
        .cloned()
        .collect()
}

fn same(a: &[String], b: &[String]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| normalize_accel(x) == normalize_accel(y))
}

/// §7.8 "Apply": take the history shortcut out of toggle-message-tray.
pub fn plan_apply(current: &[String], wanted: &[String], existing: Option<&Snapshot>) -> Plan {
    let hits = conflicts(current, wanted);
    match existing {
        None if hits.is_empty() => Plan::Nothing,
        None => {
            let applied: Vec<String> = current
                .iter()
                .filter(|a| !hits.contains(a))
                .cloned()
                .collect();
            Plan::Write {
                value: applied.clone(),
                snapshot: Some(Snapshot {
                    version: 1,
                    schema: SCHEMA.into(),
                    key: KEY.into(),
                    original: current.to_vec(),
                    applied,
                    removed: hits,
                }),
            }
        }
        Some(s) if same(current, &s.applied) || hits.is_empty() => Plan::Nothing,
        Some(s) => {
            let value: Vec<String> = current
                .iter()
                .filter(|a| !hits.contains(a))
                .cloned()
                .collect();
            let mut removed = s.removed.clone();
            for h in hits {
                if !removed
                    .iter()
                    .any(|r| normalize_accel(r) == normalize_accel(&h))
                {
                    removed.push(h);
                }
            }
            Plan::Write {
                value: value.clone(),
                snapshot: Some(Snapshot {
                    applied: value,
                    removed,
                    ..s.clone()
                }),
            }
        }
    }
}

/// §7.8 "Give back": the original when nothing changed meanwhile, else the
/// current list plus the removed accelerators at their original places.
pub fn plan_restore(current: &[String], snapshot: &Snapshot) -> Vec<String> {
    if same(current, &snapshot.applied) {
        return snapshot.original.clone();
    }
    let mut out = current.to_vec();
    for r in &snapshot.removed {
        if out.iter().any(|a| normalize_accel(a) == normalize_accel(r)) {
            continue;
        }
        let at = snapshot
            .original
            .iter()
            .position(|o| o == r)
            .unwrap_or(out.len())
            .min(out.len());
        out.insert(at, r.clone());
    }
    out
}

/// Giving back without a readable snapshot (§20): Super+V returns first.
pub fn plan_recover(current: &[String]) -> Vec<String> {
    if current.iter().any(|a| normalize_accel(a) == SUPER_V) {
        return current.to_vec();
    }
    let mut out = vec![SUPER_V.to_string()];
    out.extend(current.iter().cloned());
    out
}

pub fn snapshot_path_from(xdg_state_home: Option<OsString>, home: Option<&Path>) -> PathBuf {
    state_dir(xdg_state_home, home)
        .unwrap_or_else(|| std::env::temp_dir().join("ubikit-state"))
        .join(SNAPSHOT_FILE)
}

/// `${XDG_STATE_HOME:-~/.local/state}/ubikit/keybinding-takeover.json`.
pub fn snapshot_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    snapshot_path_from(std::env::var_os("XDG_STATE_HOME"), home.as_deref())
}

fn set_aside(path: &Path) -> SetAside {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let bad_path = path.with_file_name(format!("{SNAPSHOT_FILE}.bad-{now}"));
    if let Err(e) = std::fs::rename(path, &bad_path) {
        tracing::warn!("cannot set the takeover snapshot aside: {e}");
    }
    tracing::warn!("the keybinding takeover snapshot was unreadable and was set aside");
    SetAside { bad_path }
}

/// `Ok(None)` without a file; an unreadable or foreign file is set aside.
pub fn load_snapshot(path: &Path) -> Result<Option<Snapshot>, SetAside> {
    let mut file = match std::fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(set_aside(path)),
    };
    let mut text = String::new();
    if file.read_to_string(&mut text).is_err() {
        return Err(set_aside(path));
    }
    match serde_json::from_str::<Snapshot>(&text) {
        Ok(s) if s.version == 1 && s.schema == SCHEMA && s.key == KEY => Ok(Some(s)),
        _ => Err(set_aside(path)),
    }
}

pub fn save_snapshot(path: &Path, snapshot: &Snapshot) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(snapshot).map_err(std::io::Error::other)?;
    write_private_atomic(path, &bytes)
}

pub fn remove_snapshot(path: &Path) {
    if let Err(e) = std::fs::remove_file(path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!("cannot remove the takeover snapshot: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ubikit-kb-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("keybinding-takeover.json")
    }

    #[test]
    fn accelerators_normalize_like_gtk() {
        for a in ["<Super>v", "<Super>V", "<Mod4>v", "<super>v", " <Super>v "] {
            assert_eq!(normalize_accel(a), "<Super>v", "{a}");
        }
        assert_eq!(normalize_accel("<Shift><Control>v"), "<Control><Shift>v");
        assert_eq!(normalize_accel("<Primary><Alt>F2"), "<Control><Alt>F2");
        assert_eq!(
            normalize_accel("<Ctrl><Mod1>Return"),
            "<Control><Alt>Return"
        );
        assert_ne!(normalize_accel("<Super>m"), normalize_accel("<Super>v"));
    }

    #[test]
    fn first_apply_snapshots_then_removes_in_order() {
        let current = v(&["<Super>v", "<Super>m"]);
        let Plan::Write { value, snapshot } = plan_apply(&current, &v(&["<Super>V"]), None) else {
            panic!("expected a write")
        };
        assert_eq!(value, v(&["<Super>m"]));
        let s = snapshot.unwrap();
        assert_eq!(
            s,
            Snapshot {
                version: 1,
                schema: SCHEMA.into(),
                key: KEY.into(),
                original: current.clone(),
                applied: v(&["<Super>m"]),
                removed: v(&["<Super>v"]),
            }
        );
        // Applying again is a no-op.
        assert_eq!(
            plan_apply(&value, &v(&["<Super>v"]), Some(&s)),
            Plan::Nothing
        );
    }

    #[test]
    fn no_conflict_means_no_write() {
        assert_eq!(
            plan_apply(&v(&["<Super>m"]), &v(&["<Control><Alt><Super>v"]), None),
            Plan::Nothing
        );
        assert!(conflicts(&v(&["<Super>m"]), &v(&["<Super>v"])).is_empty());
        assert_eq!(
            conflicts(&v(&["<Mod4>V", "<Super>m"]), &v(&["<Super>v"])),
            v(&["<Mod4>V"])
        );
    }

    #[test]
    fn after_a_crash_the_original_is_kept() {
        let s = Snapshot {
            version: 1,
            schema: SCHEMA.into(),
            key: KEY.into(),
            original: v(&["<Super>v", "<Super>m"]),
            applied: v(&["<Super>m"]),
            removed: v(&["<Super>v"]),
        };
        // The user added Super+V back with Super+N in between.
        let Plan::Write { value, snapshot } =
            plan_apply(&v(&["<Super>n", "<Super>v"]), &v(&["<Super>v"]), Some(&s))
        else {
            panic!("expected a write")
        };
        assert_eq!(value, v(&["<Super>n"]));
        let s2 = snapshot.unwrap();
        assert_eq!(s2.original, s.original);
        assert_eq!(s2.applied, v(&["<Super>n"]));
        assert_eq!(s2.removed, v(&["<Super>v"]));
        // The user's own change without a conflict is left alone.
        assert_eq!(
            plan_apply(&v(&["<Super>n"]), &v(&["<Super>v"]), Some(&s)),
            Plan::Nothing
        );
    }

    #[test]
    fn restore_gives_back_the_original_or_merges() {
        let s = Snapshot {
            version: 1,
            schema: SCHEMA.into(),
            key: KEY.into(),
            original: v(&["<Super>v", "<Super>m"]),
            applied: v(&["<Super>m"]),
            removed: v(&["<Super>v"]),
        };
        assert_eq!(
            plan_restore(&v(&["<Super>m"]), &s),
            v(&["<Super>v", "<Super>m"])
        );
        assert_eq!(
            plan_restore(&v(&["<Super>m", "<Super>n"]), &s),
            v(&["<Super>v", "<Super>m", "<Super>n"])
        );
        assert_eq!(
            plan_restore(&v(&["<Mod4>v"]), &s),
            v(&["<Mod4>v"]),
            "already back"
        );
        assert_eq!(plan_restore(&v(&[]), &s), v(&["<Super>v"]));
        assert_eq!(
            plan_recover(&v(&["<Super>m"])),
            v(&["<Super>v", "<Super>m"])
        );
        assert_eq!(plan_recover(&v(&["<Super>V"])), v(&["<Super>V"]));
    }

    #[test]
    fn snapshots_are_private_files() {
        use std::os::unix::fs::MetadataExt;
        let path = tmp("file");
        assert!(matches!(load_snapshot(&path), Ok(None)));
        let s = Snapshot {
            version: 1,
            schema: SCHEMA.into(),
            key: KEY.into(),
            original: v(&["<Super>v", "<Super>m"]),
            applied: v(&["<Super>m"]),
            removed: v(&["<Super>v"]),
        };
        save_snapshot(&path, &s).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert_eq!(load_snapshot(&path).unwrap(), Some(s));
        remove_snapshot(&path);
        assert!(!path.exists());
        std::fs::write(&path, "{broken").unwrap();
        let Err(aside) = load_snapshot(&path) else {
            panic!("broken file accepted")
        };
        assert!(aside.bad_path.exists() && !path.exists());
        std::fs::write(
            &path,
            r#"{"version":1,"schema":"other","key":"k","original":[],"applied":[],"removed":[]}"#,
        )
        .unwrap();
        assert!(load_snapshot(&path).is_err(), "another key is not ours");
    }

    #[test]
    fn the_snapshot_path_follows_xdg_state_home() {
        let p = snapshot_path_from(Some("/x/state".into()), Some(Path::new("/home/u")));
        assert_eq!(p, PathBuf::from("/x/state/ubikit/keybinding-takeover.json"));
        let p = snapshot_path_from(None, Some(Path::new("/home/u")));
        assert_eq!(
            p,
            PathBuf::from("/home/u/.local/state/ubikit/keybinding-takeover.json")
        );
    }
}

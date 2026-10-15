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

/// A corrupt snapshot was renamed to `bad_path` (after Super+V came back).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetAside {
    pub bad_path: PathBuf,
}

/// Why a snapshot file that exists cannot be used. Loading never moves the
/// file: the takeover stays recoverable until GNOME's binding is back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// It cannot be read now (EACCES, EMFILE, EIO, …); a later try may work.
    Unreadable(String),
    /// Not a snapshot of ours (bad JSON, foreign key, too large, not a
    /// regular file). Give back with `plan_recover`, then `set_aside` (§20).
    Corrupt,
}

/// A snapshot is a few hundred bytes; anything larger is not ours.
pub const MAX_SNAPSHOT: usize = 64 << 10;
/// Set-aside snapshots kept next to the live one (oldest go first).
const KEEP_BAD: usize = 3;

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

fn has(list: &[String], accel: &str) -> bool {
    let accel = normalize_accel(accel);
    list.iter().any(|a| normalize_accel(a) == accel)
}

/// `out` plus the `items` it lacks, each at its place in `original`.
fn put_back(mut out: Vec<String>, items: &[String], original: &[String]) -> Vec<String> {
    for r in items {
        if has(&out, r) {
            continue;
        }
        let at = original
            .iter()
            .position(|o| o == r)
            .unwrap_or(out.len())
            .min(out.len());
        out.insert(at, r.clone());
    }
    out
}

/// §7.8 "Apply": take the history shortcut out of toggle-message-tray.
///
/// Only accelerators that conflict with the current history shortcut stay
/// removed: one removed earlier that no longer conflicts goes back to its
/// original place (recording Super+M gives `['<Super>v']`, never `[]`).
/// `original` is never replaced, so giving back restores it exactly;
/// `removed` holds what is taken out now and `applied` what was written.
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
        Some(s) => {
            // Removed earlier and still in the way, plus new conflicts.
            let mut removed: Vec<String> = s
                .removed
                .iter()
                .filter(|r| !conflicts(std::slice::from_ref(*r), wanted).is_empty())
                .cloned()
                .collect();
            for h in &hits {
                if !has(&removed, h) {
                    removed.push(h.clone());
                }
            }
            let free: Vec<String> = s
                .removed
                .iter()
                .filter(|r| !has(&removed, r))
                .cloned()
                .collect();
            let kept: Vec<String> = current
                .iter()
                .filter(|a| !hits.contains(a))
                .cloned()
                .collect();
            let value = put_back(kept, &free, &s.original);
            if value == current && removed == s.removed {
                return Plan::Nothing;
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
    put_back(current.to_vec(), &snapshot.removed, &snapshot.original)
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

fn bad_suffix(name: &str) -> Option<u64> {
    name.strip_prefix(SNAPSHOT_FILE)?
        .strip_prefix(".bad-")?
        .parse()
        .ok()
}

fn bad_files(dir: &Path) -> Vec<(u64, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut bad: Vec<(u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| bad_suffix(&e.file_name().to_string_lossy()).map(|n| (n, e.path())))
        .collect();
    bad.sort();
    bad
}

fn prune_bad(dir: &Path) {
    let bad = bad_files(dir);
    let extra = bad.len().saturating_sub(KEEP_BAD);
    for (_, path) in bad.into_iter().take(extra) {
        let _ = std::fs::remove_file(path);
    }
}

/// Renames a corrupt snapshot to a free `keybinding-takeover.json.bad-<n>`
/// (keeping the newest three). Call it only once GNOME's binding is back.
pub fn set_aside(path: &Path) -> std::io::Result<SetAside> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Newer than every kept one, so pruning never drops the newest.
    let first = bad_files(dir).last().map_or(now, |(n, _)| now.max(n + 1));
    let bad_path = (first..)
        .map(|n| path.with_file_name(format!("{SNAPSHOT_FILE}.bad-{n}")))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .unwrap_or_else(|| path.with_file_name(format!("{SNAPSHOT_FILE}.bad-{now}")));
    std::fs::rename(path, &bad_path)?;
    prune_bad(dir);
    tracing::warn!("the corrupt keybinding takeover snapshot was set aside");
    Ok(SetAside { bad_path })
}

/// `Ok(None)` without a file. Never follows links, never blocks on a FIFO
/// and never moves the file (see `LoadError`).
pub fn load_snapshot(path: &Path) -> Result<Option<Snapshot>, LoadError> {
    let file = match std::fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Err(LoadError::Corrupt),
        Err(e) => return Err(LoadError::Unreadable(e.to_string())),
    };
    let meta = file
        .metadata()
        .map_err(|e| LoadError::Unreadable(e.to_string()))?;
    if !meta.is_file() || meta.len() > MAX_SNAPSHOT as u64 {
        return Err(LoadError::Corrupt);
    }
    let mut bytes = Vec::new();
    file.take(MAX_SNAPSHOT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| LoadError::Unreadable(e.to_string()))?;
    if bytes.len() > MAX_SNAPSHOT {
        return Err(LoadError::Corrupt);
    }
    match serde_json::from_slice::<Snapshot>(&bytes) {
        Ok(s) if s.version == 1 && s.schema == SCHEMA && s.key == KEY => Ok(Some(s)),
        _ => {
            tracing::warn!("the keybinding takeover snapshot is corrupt");
            Err(LoadError::Corrupt)
        }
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

    fn snap() -> Snapshot {
        Snapshot {
            version: 1,
            schema: SCHEMA.into(),
            key: KEY.into(),
            original: v(&["<Super>v", "<Super>m"]),
            applied: v(&["<Super>m"]),
            removed: v(&["<Super>v"]),
        }
    }

    fn bad_files(path: &Path) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().contains(".bad-"))
            .collect();
        out.sort();
        out
    }

    fn done(path: &Path) {
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn write(plan: Plan) -> (Vec<String>, Snapshot) {
        let Plan::Write { value, snapshot } = plan else {
            panic!("expected a write")
        };
        (value, snapshot.expect("a takeover keeps its snapshot"))
    }

    #[test]
    fn only_current_conflicts_stay_removed_across_v_m_v() {
        let original = v(&["<Super>v", "<Super>m"]);
        // v: Super+V is taken.
        let (value, s1) = write(plan_apply(&original, &v(&["<Super>v"]), None));
        assert_eq!(value, v(&["<Super>m"]));
        // v -> m: Super+M is taken, Super+V no longer conflicts and comes back.
        let (value, s2) = write(plan_apply(&value, &v(&["<Super>m"]), Some(&s1)));
        assert_eq!(value, v(&["<Super>v"]), "never an empty list");
        assert_eq!(s2.original, original);
        assert_eq!(s2.applied, v(&["<Super>v"]));
        assert_eq!(s2.removed, v(&["<Super>m"]));
        assert_eq!(
            plan_apply(&value, &v(&["<Super>m"]), Some(&s2)),
            Plan::Nothing
        );
        // m -> v: Super+M comes back at its original place.
        let (value, s3) = write(plan_apply(&value, &v(&["<Super>v"]), Some(&s2)));
        assert_eq!(value, v(&["<Super>m"]));
        assert_eq!(s3.original, original);
        assert_eq!(s3.applied, v(&["<Super>m"]));
        assert_eq!(s3.removed, v(&["<Super>v"]));
        // Uninstall still gives back the exact original.
        assert_eq!(plan_restore(&value, &s3), original);
        assert_eq!(plan_restore(&v(&["<Super>v"]), &s2), original);
    }

    #[test]
    fn a_shortcut_with_both_accelerators_takes_both_and_gives_back_one() {
        let original = v(&["<Super>v", "<Super>m"]);
        let both = v(&["<Super>v", "<Super>m"]);
        let (value, s1) = write(plan_apply(&original, &both, None));
        assert!(value.is_empty(), "both conflict");
        assert_eq!(s1.removed, original);
        let (value, s2) = write(plan_apply(&value, &v(&["<Super>m"]), Some(&s1)));
        assert_eq!(value, v(&["<Super>v"]));
        assert_eq!(s2.removed, v(&["<Super>m"]));
        assert_eq!(plan_restore(&value, &s2), original);
    }

    #[test]
    fn given_back_accelerators_keep_the_users_other_changes() {
        let s = snap();
        // Meanwhile the user added Super+N; the shortcut moves to Super+M.
        let (value, s2) = write(plan_apply(
            &v(&["<Super>m", "<Super>n"]),
            &v(&["<Super>m"]),
            Some(&s),
        ));
        assert_eq!(value, v(&["<Super>v", "<Super>n"]));
        assert_eq!(s2.removed, v(&["<Super>m"]));
        assert_eq!(s2.original, s.original);
    }

    #[test]
    fn snapshots_are_private_files() {
        use std::os::unix::fs::MetadataExt;
        let path = tmp("file");
        assert_eq!(load_snapshot(&path), Ok(None));
        save_snapshot(&path, &snap()).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert_eq!(load_snapshot(&path), Ok(Some(snap())));
        remove_snapshot(&path);
        assert!(!path.exists());
        done(&path);
    }

    #[test]
    fn a_corrupt_snapshot_stays_until_it_is_set_aside() {
        let path = tmp("corrupt");
        save_snapshot(&path, &snap()).unwrap();
        for text in [
            "{broken",
            r#"{"version":1,"schema":"other","key":"k","original":[],"applied":[],"removed":[]}"#,
            r#"{"version":2,"schema":"org.gnome.shell.keybindings","key":"toggle-message-tray","original":[],"applied":[],"removed":[]}"#,
        ] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(load_snapshot(&path), Err(LoadError::Corrupt), "{text}");
            assert!(path.exists(), "reading never moves the file");
        }
        // Too large for a snapshot.
        std::fs::write(&path, vec![b' '; MAX_SNAPSHOT + 1]).unwrap();
        assert_eq!(load_snapshot(&path), Err(LoadError::Corrupt));
        let aside = set_aside(&path).unwrap();
        assert!(aside.bad_path.exists() && !path.exists());
        assert_eq!(load_snapshot(&path), Ok(None));
        done(&path);
    }

    #[test]
    fn set_aside_files_never_collide_and_only_three_are_kept() {
        let path = tmp("aside");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut names = Vec::new();
        for i in 0..5 {
            std::fs::write(&path, format!("{{{i}")).unwrap();
            names.push(set_aside(&path).unwrap().bad_path);
        }
        names.dedup();
        assert_eq!(
            names.len(),
            5,
            "same-second set-asides keep their own names"
        );
        let left = bad_files(&path);
        assert_eq!(left.len(), 3);
        assert_eq!(std::fs::read_to_string(&left[2]).unwrap(), "{4");
        done(&path);
    }

    #[test]
    fn transient_errors_keep_a_valid_snapshot() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("skipped: root reads mode 000 files");
            return;
        }
        let path = tmp("eacces");
        save_snapshot(&path, &snap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(matches!(
            load_snapshot(&path),
            Err(LoadError::Unreadable(_))
        ));
        assert!(path.exists() && bad_files(&path).is_empty());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(load_snapshot(&path), Ok(Some(snap())));
        done(&path);
    }

    #[test]
    fn links_and_fifos_are_not_followed_or_waited_on() {
        let path = tmp("odd");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let target = path.with_file_name("elsewhere.json");
        save_snapshot(&target, &snap()).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert_eq!(load_snapshot(&path), Err(LoadError::Corrupt));
        std::fs::remove_file(&path).unwrap();
        let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(load_snapshot(&path), Err(LoadError::Corrupt));
        done(&path);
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

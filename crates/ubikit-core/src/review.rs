// SPDX-License-Identifier: GPL-3.0-or-later
//! The "review → Trash" item model shared by the cleaner and the
//! uninstaller (§3.2, D14, D17, D23): items, the CRITICAL roots, the
//! re-check right before a move (`may_trash`), the versioned selection and
//! its totals. Shared vectors: tests/vectors/review-may-trash.json.

use std::collections::HashSet;
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Ubikit moves it to the Trash (`gio::File::trash`).
    Trash,
    /// Empties the Trash (permanent).
    TrashEmpty,
    /// snapd removes a disabled revision (permanent).
    SnapRevision,
    /// PackageKit/snapd/Flatpak removes a package (permanent).
    Package,
    /// Shown only; never selected, never acted on.
    Info,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Unique within one scan.
    pub id: String,
    pub group: String,
    pub kind: Kind,
    pub path: Option<PathBuf>,
    /// Canonical root this path is a direct child of, or the exact path itself for exact-path entries.
    ///
    /// Contract for scanners: a root comes from `resolve_root` on a literal
    /// `$HOME`-relative fixed root, `path` is `root.join(<read_dir name>)`,
    /// and `root == path` only for the exact paths a table names (§12.2,
    /// §11.4, D37): `may_trash` skips the direct-child check for those.
    pub root: Option<PathBuf>,
    pub dev: u64,
    pub ino: u64,
    pub bytes: u64,
    pub files: u64,
    pub checked: bool,
    pub selectable: bool,
    pub permanent: bool,
    /// Leftover match level: exact name (checked) vs related (unchecked) (§15.6, D38).
    pub exact: bool,
    pub note: Option<String>,
    pub detail: Option<String>,
    /// The command an info row shows (§12.2, §15.7).
    pub command: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meta {
    pub dev: u64,
    pub ino: u64,
    pub symlink: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    AlreadyGone,
    Changed,
}

/// `now`: Ok(Some(meta)) | Ok(None) for ENOENT | Err(()) for any other error; `parent_canonical`: canonicalize(path.parent()).
/// `rule_holds`: the category rule re-checked by the caller.
///
/// The caller takes `now` (`symlink_metadata`) and `parent_canonical` from
/// the recorded byte path right before `gio::File::trash`; gio moves by
/// path, so a small window remains (accepted for the single-user model).
///
/// Only `Kind::Trash` items are ever moved. "Already gone" is a success
/// only for ENOENT (R§3.2); every other mismatch is `Changed` and the item
/// is skipped.
pub fn may_trash(
    item: &Item,
    now: Result<Option<Meta>, ()>,
    parent_canonical: Option<&Path>,
    critical: &Critical,
    rule_holds: bool,
) -> Verdict {
    if item.kind != Kind::Trash {
        return Verdict::Changed;
    }
    let (Some(path), Some(root)) = (item.path.as_deref(), item.root.as_deref()) else {
        return Verdict::Changed;
    };
    if !is_plain(path) || !is_plain(root) {
        return Verdict::Changed;
    }
    let meta = match now {
        Ok(Some(meta)) => meta,
        Ok(None) => return Verdict::AlreadyGone,
        Err(()) => return Verdict::Changed,
    };
    if meta.symlink || meta.dev != item.dev || meta.ino != item.ino {
        return Verdict::Changed;
    }
    // The recorded path is canonical: its parent must still resolve to
    // itself (no ancestor became a link or a bind mount).
    let Some(parent) = path.parent() else {
        return Verdict::Changed;
    };
    if !path.is_absolute() || parent_canonical != Some(parent) {
        return Verdict::Changed;
    }
    // A direct child of its root, or the exact path itself.
    if root != parent && root != path {
        return Verdict::Changed;
    }
    if critical.contains(path) || !rule_holds {
        return Verdict::Changed;
    }
    Verdict::Ok
}

/// Absolute and made of plain names only: no `.` or `..` segment, which
/// `Path::components`/`parent` would hide (`/a/b/..` has parent `/a/b` and
/// names `/a`). Repeated slashes are harmless and allowed.
fn is_plain(p: &Path) -> bool {
    let bytes = p.as_os_str().as_bytes();
    bytes.first() == Some(&b'/')
        && bytes
            .split(|b| *b == b'/')
            .all(|segment| segment != b"." && segment != b"..")
}

/// The effective XDG base dirs: `$XDG_{CONFIG,DATA,STATE,CACHE}_HOME`, or
/// their `$HOME` defaults. Ubikit (`paths::state_dir`, `glib::user_data_dir`)
/// and the system (Trash, keyrings) follow these, so CRITICAL does too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseDirs {
    pub config: PathBuf,
    pub data: PathBuf,
    pub state: PathBuf,
    pub cache: PathBuf,
}

impl BaseDirs {
    /// `~/.config`, `~/.local/share`, `~/.local/state`, `~/.cache`.
    pub fn defaults(home: &Path) -> BaseDirs {
        BaseDirs {
            config: home.join(".config"),
            data: home.join(".local/share"),
            state: home.join(".local/state"),
            cache: home.join(".cache"),
        }
    }

    /// `var(name)` reads one environment variable. Relative or empty values
    /// are ignored, as the XDG spec requires (same rule as `paths::state_dir`).
    pub fn from_env(home: &Path, var: &dyn Fn(&str) -> Option<OsString>) -> BaseDirs {
        let pick = |name: &str, default: PathBuf| {
            var(name)
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .unwrap_or(default)
        };
        let d = BaseDirs::defaults(home);
        BaseDirs {
            config: pick("XDG_CONFIG_HOME", d.config),
            data: pick("XDG_DATA_HOME", d.data),
            state: pick("XDG_STATE_HOME", d.state),
            cache: pick("XDG_CACHE_HOME", d.cache),
        }
    }
}

/// `~/.cache/ubikit*`: anything under a cache dir whose first name starts so.
const UBIKIT_CACHE_PREFIX: &[u8] = b"ubikit";

/// One CRITICAL path (literal or resolved). `group` ties the literal, its
/// resolved path and its XDG variant together (one §3.2 root). A `sealed`
/// root protects its whole subtree (secrets, profiles, Trash, Ubikit's own
/// data); the others protect only themselves and their ancestors, since
/// fixed roots live inside them.
struct Entry {
    path: PathBuf,
    group: usize,
    sealed: bool,
}

/// The §3.2 CRITICAL roots, each by its literal and its resolved path, for
/// both the `$HOME` defaults and the effective XDG base dirs.
pub struct Critical {
    entries: Vec<Entry>,
    caches: Vec<PathBuf>,
}

impl Critical {
    /// §3.2 CRITICAL for `home` and the XDG user dirs; `canonical(p)` adds each one's resolved path.
    /// Uses the `$HOME` default base dirs; a session uses `with_base_dirs`.
    pub fn new(
        home: &Path,
        user_dirs: &[PathBuf],
        canonical: &dyn Fn(&Path) -> Option<PathBuf>,
    ) -> Critical {
        Critical::with_base_dirs(home, &BaseDirs::defaults(home), user_dirs, canonical)
    }

    /// As `new`, plus each base-dir root under `base` (`$XDG_*_HOME`): the
    /// base dir itself, `google-chrome`, `Trash`, `keyrings`, `ubikit` and
    /// the `ubikit*` cache entries.
    pub fn with_base_dirs(
        home: &Path,
        base: &BaseDirs,
        user_dirs: &[PathBuf],
        canonical: &dyn Fn(&Path) -> Option<PathBuf>,
    ) -> Critical {
        let d = BaseDirs::defaults(home);
        let both = |default: &Path, xdg: &Path, rel: &str| {
            let mut v = vec![default.join(rel)];
            if xdg != default {
                v.push(xdg.join(rel));
            }
            v
        };
        let open = |paths: Vec<PathBuf>| (paths, false);
        let sealed = |paths: Vec<PathBuf>| (paths, true);
        let mut groups = vec![
            open(vec![PathBuf::from("/")]),
            open(vec![home.to_path_buf()]),
        ];
        groups.extend(user_dirs.iter().map(|dir| open(vec![dir.clone()])));
        groups.extend([
            open(both(&d.config, &base.config, "")),
            open(vec![home.join(".local")]),
            open(both(&d.data, &base.data, "")),
            open(both(&d.state, &base.state, "")),
            open(both(&d.cache, &base.cache, "")),
            open(vec![home.join("snap")]),
            open(vec![home.join(".var")]),
            open(vec![home.join(".var/app")]),
            open(vec![home.join("Applications")]),
            sealed(vec![home.join(".ssh")]),
            sealed(vec![home.join(".gnupg")]),
            sealed(vec![home.join(".pki")]),
            sealed(both(&d.data, &base.data, "keyrings")),
            sealed(vec![home.join(".mozilla")]),
            sealed(both(&d.config, &base.config, "google-chrome")),
            sealed(both(&d.data, &base.data, "Trash")),
            sealed(both(&d.data, &base.data, "ubikit")),
            sealed(both(&d.state, &base.state, "ubikit")),
        ]);
        let mut entries = Vec::new();
        for (group, (paths, sealed)) in groups.into_iter().enumerate() {
            for literal in paths {
                // `join("")` adds a trailing slash; components ignore it.
                let literal: PathBuf = literal.components().collect();
                let resolved = canonical(&literal);
                for path in std::iter::once(literal).chain(resolved) {
                    entries.push(Entry {
                        path,
                        group,
                        sealed,
                    });
                }
            }
        }
        let mut caches = Vec::new();
        for literal in both(&d.cache, &base.cache, "") {
            let literal: PathBuf = literal.components().collect();
            let resolved = canonical(&literal);
            for path in std::iter::once(literal).chain(resolved) {
                if !caches.contains(&path) {
                    caches.push(path);
                }
            }
        }
        Critical { entries, caches }
    }

    /// `p` is a CRITICAL root, an ancestor of one (moving it would move
    /// the root too), inside a sealed root, or a `ubikit*` cache entry.
    /// A path that is not absolute and made of plain names only (`.`/`..`)
    /// counts as critical: its text does not say what it names.
    pub fn contains(&self, p: &Path) -> bool {
        if !is_plain(p) {
            return true;
        }
        if self.entries.iter().any(|e| e.path.starts_with(p)) || self.inside_sealed(p) {
            return true;
        }
        self.caches.iter().any(|cache| {
            p.strip_prefix(cache)
                .ok()
                .and_then(|rest| rest.iter().next())
                .is_some_and(|first| first.as_bytes().starts_with(UBIKIT_CACHE_PREFIX))
        })
    }

    fn inside_sealed(&self, p: &Path) -> bool {
        self.entries
            .iter()
            .any(|e| e.sealed && p.starts_with(&e.path))
    }
}

/// A fixed root resolved once per scan (Review Focus 2): `None` when it does not exist or is critical-only.
///
/// "Critical-only": the root is not a plain absolute path, resolves to `/`
/// or to one of its own ancestors, lies inside a sealed CRITICAL root, or —
/// being itself a link — resolves to, or to an ancestor of, a CRITICAL root
/// other than its own (`~/.cache` → `~/Documents` or `~/.ssh`). A link to
/// its own root's other form (`~/.cache` → `$XDG_CACHE_HOME`, or to another
/// disk) is accepted; items are then direct children of the resolved path.
pub fn resolve_root(
    root: &Path,
    critical: &Critical,
    canonical: &dyn Fn(&Path) -> Option<PathBuf>,
) -> Option<PathBuf> {
    if !is_plain(root) {
        return None;
    }
    let resolved = canonical(root)?;
    if !is_plain(&resolved) || resolved.parent().is_none() {
        return None;
    }
    let parent = root.parent()?;
    let parent_resolved = canonical(parent).unwrap_or_else(|| parent.to_path_buf());
    if parent.starts_with(&resolved) || parent_resolved.starts_with(&resolved) {
        return None;
    }
    if critical.inside_sealed(root) || critical.inside_sealed(&resolved) {
        return None;
    }
    let linked =
        Some(resolved.as_path()) != root.file_name().map(|n| parent_resolved.join(n)).as_deref();
    if linked {
        let own: Vec<usize> = critical
            .entries
            .iter()
            .filter(|e| e.path == root)
            .map(|e| e.group)
            .collect();
        if critical
            .entries
            .iter()
            .any(|e| !own.contains(&e.group) && e.path.starts_with(&resolved))
        {
            return None;
        }
    }
    Some(resolved)
}

/// `(dev, ino)` pairs already counted in this scan (hard links count once).
#[derive(Default)]
pub struct Seen(HashSet<(u64, u64)>);

impl Seen {
    pub fn first(&mut self, dev: u64, ino: u64) -> bool {
        self.0.insert((dev, ino))
    }
}

/// Info rows are never selected, whatever their `selectable` says.
fn can_select(item: &Item) -> bool {
    item.selectable && item.kind != Kind::Info
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The daemon-side, versioned selection (D17): `rev` moves on every result
/// and on every real selection change, never on a no-op.
#[derive(Default)]
pub struct Selection {
    items: Vec<Item>,
    rev: u64,
}

impl Selection {
    pub fn replace(&mut self, items: Vec<Item>) {
        self.items = items;
        self.rev += 1;
    }

    /// One more group of a running scan.
    pub fn push_group(&mut self, items: Vec<Item>) {
        self.items.extend(items);
        self.rev += 1;
    }

    pub fn set_checked(&mut self, ids: &[String], value: bool) -> bool {
        self.set_where(|item| ids.contains(&item.id), value)
    }

    pub fn set_group(&mut self, group: &str, value: bool) -> bool {
        self.set_where(|item| item.group == group, value)
    }

    fn set_where(&mut self, matches: impl Fn(&Item) -> bool, value: bool) -> bool {
        let mut changed = false;
        for item in self.items.iter_mut() {
            if can_select(item) && item.checked != value && matches(item) {
                item.checked = value;
                changed = true;
            }
        }
        if changed {
            self.rev += 1;
        }
        changed
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn check_rev(&self, rev: u64) -> bool {
        rev == self.rev
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn checked(&self) -> impl Iterator<Item = &Item> {
        self.items
            .iter()
            .filter(|item| item.checked && can_select(item))
    }

    /// Selected and found counts/bytes; info rows only in `info_bytes`.
    pub fn totals(&self) -> Totals {
        let (info, found): (Vec<&Item>, Vec<&Item>) =
            self.items.iter().partition(|item| item.kind == Kind::Info);
        let selected: Vec<&Item> = self.checked().collect();
        Totals {
            selected_count: count(selected.len()),
            selected_bytes: selected.iter().map(|item| item.bytes).sum(),
            total_count: count(found.len()),
            found_bytes: found.iter().map(|item| item.bytes).sum(),
            info_bytes: info.iter().map(|item| item.bytes).sum(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub selected_count: u32,
    pub selected_bytes: u64,
    pub total_count: u32,
    pub found_bytes: u64,
    pub info_bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const HOME: &str = "/home/u";
    const XDG: &[&str] = &[
        "Desktop",
        "Documents",
        "Downloads",
        "Music",
        "Pictures",
        "Videos",
        "Templates",
        "Public",
    ];

    /// `~/.cache` lives on another disk; everything else resolves to itself.
    fn canonical(p: &Path) -> Option<PathBuf> {
        if p == Path::new("/home/u/.cache") {
            Some(PathBuf::from("/mnt/disk/cache"))
        } else if p.starts_with("/home/u/.cache/") {
            Some(Path::new("/mnt/disk/cache").join(p.strip_prefix("/home/u/.cache").unwrap()))
        } else {
            Some(p.to_path_buf())
        }
    }

    fn critical() -> Critical {
        let dirs: Vec<PathBuf> = XDG.iter().map(|d| Path::new(HOME).join(d)).collect();
        Critical::new(Path::new(HOME), &dirs, &canonical)
    }

    fn item(id: &str, group: &str, kind: Kind, bytes: u64) -> Item {
        Item {
            id: id.to_string(),
            group: group.to_string(),
            kind,
            path: None,
            root: None,
            dev: 0,
            ino: 0,
            bytes,
            files: 1,
            checked: false,
            selectable: kind != Kind::Info,
            permanent: false,
            exact: false,
            note: None,
            detail: None,
            command: None,
        }
    }

    fn opt_path(v: &Value) -> Option<PathBuf> {
        v.as_str().map(PathBuf::from)
    }

    #[test]
    fn may_trash_vectors() {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/review-may-trash.json"
        ));
        let cases: Value = serde_json::from_str(text).unwrap();
        let critical = critical();
        let mut names = HashSet::new();
        for case in cases.as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            assert!(names.insert(name.to_string()), "duplicate {name}");
            let v = &case["item"];
            let mut it = item(
                name,
                "g",
                serde_json::from_value(v["kind"].clone()).unwrap(),
                1,
            );
            it.path = opt_path(&v["path"]);
            it.root = opt_path(&v["root"]);
            it.dev = v["dev"].as_u64().unwrap();
            it.ino = v["ino"].as_u64().unwrap();
            let n = &case["now"];
            let now = if n["enoent"] == true {
                Ok(None)
            } else if n["error"] == true {
                Err(())
            } else {
                let m = &n["meta"];
                Ok(Some(Meta {
                    dev: m["dev"].as_u64().unwrap(),
                    ino: m["ino"].as_u64().unwrap(),
                    symlink: m["symlink"].as_bool().unwrap(),
                }))
            };
            let parent = opt_path(&case["parent_canonical"]);
            let expected = match case["verdict"].as_str().unwrap() {
                "ok" => Verdict::Ok,
                "already_gone" => Verdict::AlreadyGone,
                "changed" => Verdict::Changed,
                other => panic!("unknown verdict {other}"),
            };
            let got = may_trash(
                &it,
                now,
                parent.as_deref(),
                &critical,
                case["rule_holds"].as_bool().unwrap(),
            );
            assert_eq!(got, expected, "{name}");
            if name.starts_with("critical_") {
                assert!(critical.contains(it.path.as_deref().unwrap()), "{name}");
            }
        }
        // Every CRITICAL root of §3.2 has its vector.
        assert_eq!(
            names.iter().filter(|n| n.starts_with("critical_")).count(),
            29
        );
        // Review Focus 2: `~/.cache` → /mnt/disk/cache resolves once to the
        // vector's root; the literal and the resolved path both stay critical.
        assert_eq!(
            resolve_root(Path::new("/home/u/.cache"), &critical, &canonical),
            Some(PathBuf::from("/mnt/disk/cache"))
        );
        assert!(critical.contains(Path::new("/home/u/.cache")));
        assert!(critical.contains(Path::new("/mnt/disk/cache")));
        assert!(critical.contains(Path::new("/mnt/disk/cache/ubikit-x")));
        assert!(!critical.contains(Path::new("/mnt/disk/cache/thumbnails")));
    }

    /// `canonical` with `link` resolving to `target` (children follow).
    fn linked(link: &'static str, target: &'static str) -> impl Fn(&Path) -> Option<PathBuf> {
        move |p: &Path| match p.strip_prefix(link) {
            Ok(rest) if rest.as_os_str().is_empty() => Some(PathBuf::from(target)),
            Ok(rest) => Some(Path::new(target).join(rest)),
            Err(_) => Some(p.to_path_buf()),
        }
    }

    fn resolve_cache_via(target: &'static str) -> Option<PathBuf> {
        let canon = linked("/home/u/.cache", target);
        let dirs: Vec<PathBuf> = XDG.iter().map(|d| Path::new(HOME).join(d)).collect();
        let critical = Critical::new(Path::new(HOME), &dirs, &canon);
        resolve_root(Path::new("/home/u/.cache"), &critical, &canon)
    }

    #[test]
    fn resolve_root_refuses_missing_and_ancestor_links() {
        let critical = critical();
        let missing = |_: &Path| None;
        assert_eq!(
            resolve_root(Path::new("/home/u/.cache"), &critical, &missing),
            None
        );
        // A root that resolves to the filesystem root or to one of its own
        // ancestors would list its siblings as its children.
        assert_eq!(resolve_cache_via("/"), None);
        assert_eq!(resolve_cache_via(HOME), None);
        assert_eq!(resolve_cache_via("/home"), None);
        assert_eq!(
            resolve_root(Path::new("/home/u/.local/share"), &critical, &canonical),
            Some(PathBuf::from("/home/u/.local/share"))
        );
        assert_eq!(
            resolve_root(Path::new("/home/u/.cache/.."), &critical, &canonical),
            None
        );
        assert_eq!(
            resolve_root(Path::new("relative"), &critical, &canonical),
            None
        );
    }

    #[test]
    fn root_resolving_to_documents_is_refused() {
        assert_eq!(resolve_cache_via("/home/u/Documents"), None);
        // Inside an open critical root is fine: the user put the cache there.
        assert_eq!(
            resolve_cache_via("/home/u/Documents/cache"),
            Some(PathBuf::from("/home/u/Documents/cache"))
        );
    }

    #[test]
    fn root_resolving_to_ssh_is_refused() {
        assert_eq!(resolve_cache_via("/home/u/.ssh"), None);
        assert_eq!(resolve_cache_via("/home/u/.ssh/sub"), None);
        assert_eq!(resolve_cache_via("/home/u/.local/share/keyrings"), None);
        assert_eq!(resolve_cache_via("/home/u/.local/share"), None);
        assert_eq!(resolve_cache_via("/home/u/.config"), None);
        // An unlinked root inside a sealed root is refused as well.
        let critical = critical();
        assert_eq!(
            resolve_root(Path::new("/home/u/.ssh/x"), &critical, &canonical),
            None
        );
    }

    fn xdg_env(name: &str) -> Option<OsString> {
        match name {
            "XDG_CONFIG_HOME" => Some("/xdg/config".into()),
            "XDG_DATA_HOME" => Some("/xdg/data".into()),
            "XDG_STATE_HOME" => Some("/xdg/state".into()),
            "XDG_CACHE_HOME" => Some("/xdg/cache".into()),
            _ => None,
        }
    }

    #[test]
    fn base_dirs_follow_absolute_xdg_vars_only() {
        let home = Path::new(HOME);
        assert_eq!(
            BaseDirs::from_env(home, &xdg_env),
            BaseDirs {
                config: "/xdg/config".into(),
                data: "/xdg/data".into(),
                state: "/xdg/state".into(),
                cache: "/xdg/cache".into(),
            }
        );
        let odd = |name: &str| match name {
            "XDG_DATA_HOME" => Some(OsString::from("")),
            "XDG_CACHE_HOME" => Some(OsString::from("relative/cache")),
            _ => None,
        };
        assert_eq!(BaseDirs::from_env(home, &odd), BaseDirs::defaults(home));
    }

    #[test]
    fn critical_follows_xdg_base_dirs() {
        let home = Path::new(HOME);
        let dirs: Vec<PathBuf> = XDG.iter().map(|d| home.join(d)).collect();
        let identity = |p: &Path| Some(p.to_path_buf());
        let c =
            Critical::with_base_dirs(home, &BaseDirs::from_env(home, &xdg_env), &dirs, &identity);
        for p in [
            "/xdg/config",
            "/xdg/config/google-chrome",
            "/xdg/data",
            "/xdg/data/Trash",
            "/xdg/data/Trash/files/a",
            "/xdg/data/keyrings",
            "/xdg/data/ubikit",
            "/xdg/data/ubikit/notes.json",
            "/xdg/state",
            "/xdg/state/ubikit",
            "/xdg/cache",
            "/xdg/cache/ubikit-thumbs",
            "/xdg/cache/ubikit-thumbs/a",
            "/xdg",
            // The `$HOME` defaults stay critical too.
            "/home/u/.local/share/Trash",
            "/home/u/.cache/ubikit-x",
            "/home/u/.ssh/id_ed25519",
        ] {
            assert!(c.contains(Path::new(p)), "{p}");
        }
        for p in [
            "/xdg/cache/thumbnails",
            "/xdg/data/recently-used.xbel",
            "/xdg/config/autostart",
        ] {
            assert!(!c.contains(Path::new(p)), "{p}");
        }
        // `~/.cache` linked to `$XDG_CACHE_HOME` is its own root, not another.
        let canon = linked("/home/u/.cache", "/xdg/cache");
        let c = Critical::with_base_dirs(home, &BaseDirs::from_env(home, &xdg_env), &dirs, &canon);
        assert_eq!(
            resolve_root(Path::new("/home/u/.cache"), &c, &canon),
            Some(PathBuf::from("/xdg/cache"))
        );
        // …but linked to `$XDG_DATA_HOME` it is refused.
        let canon = linked("/home/u/.cache", "/xdg/data");
        let c = Critical::with_base_dirs(home, &BaseDirs::from_env(home, &xdg_env), &dirs, &canon);
        assert_eq!(resolve_root(Path::new("/home/u/.cache"), &c, &canon), None);
    }

    #[test]
    fn critical_refuses_dot_segments() {
        let c = critical();
        assert!(c.contains(Path::new("/home/u/.cache/..")));
        assert!(c.contains(Path::new("/home/u/Documents/x/..")));
        assert!(c.contains(Path::new("/home/u/x/./y")));
        assert!(c.contains(Path::new("relative/x")));
        assert!(!c.contains(Path::new("/home/u/.cache//thumbnails")));
    }

    #[test]
    fn critical_covers_ancestors_of_critical_paths() {
        let c = critical();
        assert!(c.contains(Path::new("/home")));
        assert!(c.contains(Path::new("/mnt/disk")));
        assert!(!c.contains(Path::new("/home/u/.config/foo")));
        assert!(!c.contains(Path::new("/home/u/.cache/ubik")));
    }

    #[test]
    fn selection_rev_moves_only_on_change() {
        let mut s = Selection::default();
        assert_eq!(s.rev(), 0);
        s.replace(vec![
            item("a", "caches", Kind::Trash, 10),
            item("i", "info_apt", Kind::Info, 5),
        ]);
        assert_eq!(s.rev(), 1);
        assert!(s.check_rev(1) && !s.check_rev(0));
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Same value → no change, rev stays.
        assert!(!s.set_checked(&ids(&["a"]), false));
        assert_eq!(s.rev(), 1);
        assert!(s.set_checked(&ids(&["a"]), true));
        assert_eq!(s.rev(), 2);
        assert!(!s.set_checked(&ids(&["a"]), true));
        assert_eq!(s.rev(), 2);
        // Info items cannot be selected, not even with `selectable: true`.
        let mut sneaky = item("j", "info_apt", Kind::Info, 1);
        sneaky.selectable = true;
        s.push_group(vec![sneaky]);
        assert_eq!(s.rev(), 3);
        assert!(!s.set_checked(&ids(&["i", "j", "missing"]), true));
        assert!(!s.set_group("info_apt", true));
        assert_eq!(s.rev(), 3);
        assert!(s.set_group("caches", false));
        assert_eq!(s.rev(), 4);
        assert!(!s.set_group("caches", false));
        assert_eq!(s.rev(), 4);
        assert_eq!(s.checked().count(), 0);
        assert!(s.set_group("caches", true));
        assert_eq!(
            s.checked().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
    }

    #[test]
    fn seen_counts_hard_links_once() {
        let mut seen = Seen::default();
        assert!(seen.first(2049, 7));
        assert!(!seen.first(2049, 7));
        assert!(seen.first(2050, 7));
        assert!(seen.first(2049, 8));
    }

    #[test]
    fn totals_exclude_info() {
        let mut s = Selection::default();
        let mut a = item("a", "caches", Kind::Trash, 100);
        a.checked = true;
        let b = item("b", "caches", Kind::Trash, 50);
        let mut i = item("i", "info_crash", Kind::Info, 1000);
        i.checked = true;
        s.replace(vec![a, b, i]);
        let mut snap = item("s", "old_snaps", Kind::SnapRevision, 7);
        snap.checked = true;
        s.push_group(vec![snap]);
        assert_eq!(
            s.totals(),
            Totals {
                selected_count: 2,
                selected_bytes: 107,
                total_count: 3,
                found_bytes: 157,
                info_bytes: 1000,
            }
        );
        assert_eq!(s.checked().count(), 2);
    }
}

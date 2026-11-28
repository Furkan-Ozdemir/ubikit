// SPDX-License-Identifier: GPL-3.0-or-later
//! The "review → Trash" item model shared by the cleaner and the
//! uninstaller (§3.2, D14, D17, D23): items, the CRITICAL roots, the
//! re-check right before a move (`may_trash`), the versioned selection and
//! its totals. Shared vectors: tests/vectors/review-may-trash.json.

use std::collections::HashSet;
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
/// Only `Kind::Trash` items are ever moved. "Already gone" is a success
/// only for ENOENT (R§3.2); every other mismatch is `Changed` and the item
/// is skipped.
#[allow(clippy::result_unit_err)]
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

/// Paths of `$HOME` that are never an item (§3.2), besides `$HOME` itself
/// and the XDG user dirs.
const HOME_CRITICAL: &[&str] = &[
    ".config",
    ".local",
    ".local/share",
    ".local/state",
    ".cache",
    "snap",
    ".var",
    ".var/app",
    "Applications",
    ".ssh",
    ".gnupg",
    ".pki",
    ".local/share/keyrings",
    ".mozilla",
    ".config/google-chrome",
    ".local/share/Trash",
    ".local/share/ubikit",
    ".local/state/ubikit",
];

/// `~/.cache/ubikit*`: any child of the cache dir whose name starts so.
const UBIKIT_CACHE_PREFIX: &[u8] = b"ubikit";

/// The §3.2 CRITICAL roots, each by its literal and its resolved path.
pub struct Critical {
    paths: Vec<PathBuf>,
    caches: Vec<PathBuf>,
}

impl Critical {
    /// §3.2 CRITICAL for `home` and the XDG user dirs; `canonical(p)` adds each one's resolved path.
    pub fn new(
        home: &Path,
        user_dirs: &[PathBuf],
        canonical: &dyn Fn(&Path) -> Option<PathBuf>,
    ) -> Critical {
        let mut literal = vec![PathBuf::from("/"), home.to_path_buf()];
        literal.extend(user_dirs.iter().cloned());
        literal.extend(HOME_CRITICAL.iter().map(|rel| home.join(rel)));
        let with_canonical = |list: Vec<PathBuf>| {
            let mut out: Vec<PathBuf> = Vec::new();
            for p in list {
                let resolved = canonical(&p);
                for q in std::iter::once(p).chain(resolved) {
                    if !out.contains(&q) {
                        out.push(q);
                    }
                }
            }
            out
        };
        Critical {
            paths: with_canonical(literal),
            caches: with_canonical(vec![home.join(".cache")]),
        }
    }

    /// `p` is a CRITICAL root, an ancestor of one (moving it would move
    /// the root too), or a `ubikit*` entry of the cache dir.
    /// A path that is not absolute and made of plain names only (`.`/`..`)
    /// counts as critical: its text does not say what it names.
    pub fn contains(&self, p: &Path) -> bool {
        if !is_plain(p) {
            return true;
        }
        if self.paths.iter().any(|c| c.starts_with(p)) {
            return true;
        }
        match (p.parent(), p.file_name()) {
            (Some(parent), Some(name)) => {
                name.as_bytes().starts_with(UBIKIT_CACHE_PREFIX)
                    && self.caches.iter().any(|c| c == parent)
            }
            _ => false,
        }
    }
}

/// A fixed root resolved once per scan (Review Focus 2): `None` when it does not exist or is critical-only.
///
/// "Critical-only": the root resolves to the filesystem root or to one of
/// its own ancestors, so its children would be its siblings (`~/.cache` →
/// `$HOME` would list all of `$HOME` as cache).
pub fn resolve_root(root: &Path, canonical: &dyn Fn(&Path) -> Option<PathBuf>) -> Option<PathBuf> {
    if !root.is_absolute() {
        return None;
    }
    let resolved = canonical(root)?;
    if !resolved.is_absolute() || resolved.parent().is_none() {
        return None;
    }
    let parent = root.parent()?;
    let parent_resolved = canonical(parent).unwrap_or_else(|| parent.to_path_buf());
    if parent.starts_with(&resolved) || parent_resolved.starts_with(&resolved) {
        return None;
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
            resolve_root(Path::new("/home/u/.cache"), &canonical),
            Some(PathBuf::from("/mnt/disk/cache"))
        );
        assert!(critical.contains(Path::new("/home/u/.cache")));
        assert!(critical.contains(Path::new("/mnt/disk/cache")));
        assert!(critical.contains(Path::new("/mnt/disk/cache/ubikit-x")));
        assert!(!critical.contains(Path::new("/mnt/disk/cache/thumbnails")));
    }

    #[test]
    fn resolve_root_refuses_missing_and_ancestor_links() {
        let missing = |_: &Path| None;
        assert_eq!(resolve_root(Path::new("/home/u/.cache"), &missing), None);
        // A root that resolves to the filesystem root or to one of its own
        // ancestors would list its siblings as its children.
        let to_slash = |p: &Path| {
            Some(if p == Path::new("/home/u/.cache") {
                PathBuf::from("/")
            } else {
                p.to_path_buf()
            })
        };
        assert_eq!(resolve_root(Path::new("/home/u/.cache"), &to_slash), None);
        let to_home = |p: &Path| {
            Some(if p == Path::new("/home/u/.cache") {
                PathBuf::from(HOME)
            } else {
                p.to_path_buf()
            })
        };
        assert_eq!(resolve_root(Path::new("/home/u/.cache"), &to_home), None);
        assert_eq!(
            resolve_root(Path::new("/home/u/.local/share"), &canonical),
            Some(PathBuf::from("/home/u/.local/share"))
        );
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

// SPDX-License-Identifier: GPL-3.0-or-later
//! history.json and private atomic files (§14.1).

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::clipboard::store::{Content, ImageMeta, Item};
use crate::clipboard::STORE_CAP;

pub const FORMAT: &str = "ubikit-clipboard-history";
pub const VERSION: u64 = 1;
pub const FILE: &str = "history.json";
pub const IMAGES: &str = "images";
const KEEP_BAD: usize = 3;

#[derive(Debug, PartialEq)]
pub enum Loaded {
    Ok(Vec<Item>),
    Empty,
    SetAside { bad_path: PathBuf },
}

pub fn item_json(item: &Item) -> Value {
    let mut v = json!({
        "id": item.id,
        "kind": item.content.kind().as_str(),
        "copied_at": item.copied_at,
        "pinned": item.pinned,
        "app_id": item.app_id,
    });
    match &item.content {
        Content::Text(t) => v["text"] = json!(t),
        Content::Image(m) => v["image"] = json!(m),
        Content::Files(p) => v["paths"] = json!(p),
    }
    v
}

fn safe_name(s: &str) -> bool {
    !s.is_empty() && !s.contains('/') && s != "." && s != ".."
}

/// One stored item; `None` (and the caller warns) when it is invalid.
pub fn parse_item(v: &Value) -> Option<Item> {
    let id = v["id"].as_str().filter(|s| !s.is_empty())?.to_string();
    let copied_at = v["copied_at"]
        .as_f64()
        .filter(|t| t.is_finite() && *t >= 0.0)?;
    let content = match v["kind"].as_str()? {
        "text" => Content::Text(v["text"].as_str()?.to_string()),
        "image" => {
            let m: ImageMeta = serde_json::from_value(v["image"].clone()).ok()?;
            if !safe_name(&m.file) || !safe_name(&m.thumb) || m.sha256.is_empty() {
                return None;
            }
            Content::Image(m)
        }
        "files" => {
            let paths: Vec<String> = v["paths"]
                .as_array()?
                .iter()
                .map(|p| p.as_str().map(str::to_string))
                .collect::<Option<_>>()?;
            if paths.is_empty() {
                return None;
            }
            Content::Files(paths)
        }
        _ => return None,
    };
    Some(Item {
        id,
        content,
        copied_at,
        pinned: v["pinned"].as_bool().unwrap_or(false),
        app_id: v["app_id"].as_str().map(str::to_string),
    })
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn bad_suffix(name: &str) -> Option<u64> {
    name.strip_prefix(&format!("{FILE}.bad-"))?.parse().ok()
}

fn prune_bad(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut bad: Vec<(u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| bad_suffix(&e.file_name().to_string_lossy()).map(|n| (n, e.path())))
        .collect();
    bad.sort();
    let extra = bad.len().saturating_sub(KEEP_BAD);
    for (_, path) in bad.into_iter().take(extra) {
        let _ = fs::remove_file(path);
    }
}

fn set_aside(dir: &Path, path: &Path) -> Loaded {
    // A free name, so a second set-aside in the same second keeps the first.
    let bad_path = (unix_now()..)
        .map(|n| dir.join(format!("{FILE}.bad-{n}")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap_or_else(|| dir.join(format!("{FILE}.bad-{}", unix_now())));
    if let Err(e) = fs::rename(path, &bad_path) {
        tracing::warn!("cannot set the unreadable clipboard history aside: {e}");
    }
    prune_bad(dir);
    tracing::warn!("the clipboard history could not be read and was set aside");
    Loaded::SetAside { bad_path }
}

/// What [`read_private`] found at a path.
#[derive(Debug)]
pub enum PrivateRead {
    /// Missing, or a symbolic link (never followed).
    Missing,
    /// A FIFO, a directory or another non-regular file.
    NotRegular,
    /// Larger than the cap.
    TooLarge,
    /// Exists but cannot be opened or read.
    Failed(io::Error),
    Bytes(Vec<u8>),
}

/// Reads a private file with `O_NOFOLLOW | O_NONBLOCK` (a link is never
/// followed, a FIFO never blocks) and at most `max` bytes (§14).
pub fn read_private(path: &Path, max: u64) -> PrivateRead {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return PrivateRead::Missing,
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return PrivateRead::Missing,
        Err(e) => return PrivateRead::Failed(e),
    };
    let meta = match file.metadata() {
        Ok(m) => m,
        Err(e) => return PrivateRead::Failed(e),
    };
    if !meta.is_file() {
        return PrivateRead::NotRegular;
    }
    if meta.len() > max {
        return PrivateRead::TooLarge;
    }
    let mut bytes = Vec::new();
    if let Err(e) = file.take(max + 1).read_to_end(&mut bytes) {
        return PrivateRead::Failed(e);
    }
    if bytes.len() as u64 > max {
        return PrivateRead::TooLarge;
    }
    PrivateRead::Bytes(bytes)
}

/// Reads `<dir>/history.json` without following links (§14.1). Only a
/// missing file or a link reads as empty; a file that exists but cannot be
/// opened is set aside, so the next save cannot replace unread history.
pub fn load(dir: &Path) -> Loaded {
    let path = dir.join(FILE);
    let bytes = match read_private(&path, STORE_CAP as u64) {
        PrivateRead::Bytes(b) => b,
        PrivateRead::Missing | PrivateRead::NotRegular => return Loaded::Empty,
        PrivateRead::TooLarge => return set_aside(dir, &path),
        PrivateRead::Failed(e) => {
            tracing::warn!("cannot read the clipboard history: {e}");
            return set_aside(dir, &path);
        }
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return set_aside(dir, &path);
    };
    let Ok(doc) = serde_json::from_str::<Value>(&text) else {
        return set_aside(dir, &path);
    };
    if doc["format"] != FORMAT || doc["version"].as_u64() != Some(VERSION) {
        return set_aside(dir, &path);
    }
    let Some(raw) = doc["items"].as_array() else {
        return set_aside(dir, &path);
    };
    let mut seen = HashSet::new();
    let items: Vec<Item> = raw
        .iter()
        .filter_map(parse_item)
        .filter(|i| seen.insert(i.id.clone()))
        .collect();
    if items.len() != raw.len() {
        tracing::warn!(
            "{} clipboard history items were invalid and dropped",
            raw.len() - items.len()
        );
    }
    Loaded::Ok(items)
}

/// Creates `dir` (and parents) and applies 0700 to it.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, Permissions::from_mode(0o700))
}

/// `<name>.tmp-<pid>` → fsync → rename → directory fsync; 0600 file, 0700
/// directory. A link at `path` is replaced, never followed.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no parent directory"))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?
        .to_string_lossy()
        .into_owned();
    ensure_private_dir(dir)?;
    let tmp = dir.join(format!("{name}.tmp-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let write = || -> io::Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.set_permissions(Permissions::from_mode(0o600))?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        File::open(dir)?.sync_all()
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn save(dir: &Path, items: &[Item]) -> io::Result<()> {
    let doc = json!({
        "format": FORMAT,
        "version": VERSION,
        "items": items.iter().map(item_json).collect::<Vec<_>>(),
    });
    let bytes = serde_json::to_vec(&doc).map_err(io::Error::other)?;
    write_private_atomic(&dir.join(FILE), &bytes)
}

/// Serialized size of a history.json holding `items` (close enough for the
/// 96 MiB cap).
pub fn estimate_size(items: &[Item]) -> usize {
    let header = 64;
    header
        + items
            .iter()
            .map(|i| serde_json::to_vec(&item_json(i)).map_or(0, |v| v.len() + 1))
            .sum::<usize>()
}

/// Removes files in `<dir>/images` no item refers to.
pub fn sweep_images(dir: &Path, items: &[Item]) {
    let keep: HashSet<&str> = items
        .iter()
        .filter_map(|i| match &i.content {
            Content::Image(m) => Some([m.file.as_str(), m.thumb.as_str()]),
            _ => None,
        })
        .flatten()
        .collect();
    let Ok(entries) = fs::read_dir(dir.join(IMAGES)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if !is_dir && !keep.contains(name.as_str()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, MetadataExt};

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ubikit-persist-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn items() -> Vec<Item> {
        vec![
            Item {
                id: "t1".into(),
                content: Content::Text("Merhaba".into()),
                copied_at: 1760440000.125,
                pinned: true,
                app_id: Some("org.gnome.texteditor".into()),
            },
            Item {
                id: "i1".into(),
                content: Content::Image(ImageMeta {
                    file: "i1.png".into(),
                    thumb: "i1.thumb.png".into(),
                    sha256: "9f86".into(),
                    width: 1920,
                    height: 1080,
                }),
                copied_at: 1760440100.5,
                pinned: false,
                app_id: None,
            },
            Item {
                id: "f1".into(),
                content: Content::Files(vec!["/home/u/rapor.pdf".into()]),
                copied_at: 1760440200.0,
                pinned: false,
                app_id: Some("org.gnome.nautilus".into()),
            },
        ]
    }

    fn mode(p: &Path) -> u32 {
        fs::symlink_metadata(p).unwrap().mode() & 0o777
    }

    #[test]
    fn round_trip_with_private_permissions() {
        let d = dir("round");
        assert_eq!(load(&d), Loaded::Empty);
        save(&d, &items()).unwrap();
        assert_eq!(load(&d), Loaded::Ok(items()));
        assert_eq!(mode(&d), 0o700);
        assert_eq!(mode(&d.join(FILE)), 0o600);
        let names: Vec<String> = fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![FILE.to_string()], "no temporary file is left");
        let v: Value = serde_json::from_str(&fs::read_to_string(d.join(FILE)).unwrap()).unwrap();
        assert_eq!(v["format"], FORMAT);
        assert_eq!(v["version"], 1);
        assert_eq!(v["items"][1]["image"]["width"], 1920);
        assert_eq!(v["items"][2]["paths"][0], "/home/u/rapor.pdf");
    }

    #[test]
    fn unknown_fields_are_ignored_and_bad_items_dropped() {
        let d = dir("tolerant");
        fs::create_dir_all(&d).unwrap();
        let doc = json!({"format": FORMAT, "version": 1, "extra": true, "items": [
            {"id": "a", "kind": "text", "text": "x", "copied_at": 1.0, "future": 5},
            {"id": "b", "kind": "text", "copied_at": 1.0},
            {"kind": "text", "text": "no id", "copied_at": 1.0},
            {"id": "c", "kind": "video", "copied_at": 1.0},
            {"id": "d", "kind": "image", "copied_at": 1.0, "image": {"file": "../x.png", "thumb": "t.png", "sha256": "s", "width": 1, "height": 1}},
            {"id": "e", "kind": "files", "copied_at": 1.0, "paths": []},
            {"id": "f", "kind": "files", "copied_at": 2.0, "paths": ["/a"], "pinned": true, "app_id": "x"}
        ]});
        fs::write(d.join(FILE), doc.to_string()).unwrap();
        let Loaded::Ok(got) = load(&d) else {
            panic!("not loaded")
        };
        assert_eq!(
            got.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["a", "f"]
        );
        assert!(!got[0].pinned && got[0].app_id.is_none());
        assert!(got[1].pinned);
    }

    #[test]
    fn unreadable_files_are_set_aside_keeping_three() {
        let d = dir("aside");
        fs::create_dir_all(&d).unwrap();
        for i in 0..3 {
            fs::write(d.join(format!("{FILE}.bad-10{i}")), "old").unwrap();
        }
        fs::write(d.join(FILE), "{ not json").unwrap();
        let Loaded::SetAside { bad_path } = load(&d) else {
            panic!("not set aside")
        };
        assert!(bad_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("history.json.bad-"));
        assert!(!d.join(FILE).exists());
        let bad: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("history.json.bad-")
            })
            .collect();
        assert_eq!(bad.len(), 3);
        assert!(
            !d.join(format!("{FILE}.bad-100")).exists(),
            "the oldest went"
        );

        fs::write(
            d.join(FILE),
            json!({"format": FORMAT, "version": 2, "items": []}).to_string(),
        )
        .unwrap();
        assert!(matches!(load(&d), Loaded::SetAside { .. }));
        fs::write(
            d.join(FILE),
            json!({"format": "other", "version": 1, "items": []}).to_string(),
        )
        .unwrap();
        assert!(matches!(load(&d), Loaded::SetAside { .. }));
        let big = File::create(d.join(FILE)).unwrap();
        big.set_len(STORE_CAP as u64 + 1).unwrap();
        assert!(matches!(load(&d), Loaded::SetAside { .. }));
    }

    #[test]
    fn a_history_that_cannot_be_opened_is_set_aside_not_overwritten() {
        let d = dir("denied");
        save(&d, &items()).unwrap();
        let path = d.join(FILE);
        fs::set_permissions(&path, Permissions::from_mode(0o000)).unwrap();
        if File::open(&path).is_ok() {
            return; // root ignores file modes
        }
        let Loaded::SetAside { bad_path } = load(&d) else {
            panic!("not set aside")
        };
        assert!(!path.exists());
        save(&d, &[]).unwrap();
        fs::set_permissions(&bad_path, Permissions::from_mode(0o600)).unwrap();
        fs::rename(&bad_path, &path).unwrap();
        assert_eq!(load(&d), Loaded::Ok(items()), "the unread history survived");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_fifo_in_place_of_the_history_does_not_block() {
        let d = dir("fifo");
        fs::create_dir_all(&d).unwrap();
        let c = std::ffi::CString::new(d.join(FILE).into_os_string().into_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(load(&d), Loaded::Empty);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn set_aside_files_never_replace_each_other() {
        let d = dir("collide");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join(FILE), "first").unwrap();
        let Loaded::SetAside { bad_path: one } = load(&d) else {
            panic!("not set aside")
        };
        fs::write(d.join(FILE), "second").unwrap();
        let Loaded::SetAside { bad_path: two } = load(&d) else {
            panic!("not set aside")
        };
        assert_ne!(one, two);
        assert_eq!(fs::read_to_string(&one).unwrap(), "first");
        assert_eq!(fs::read_to_string(&two).unwrap(), "second");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn symbolic_links_are_not_followed() {
        let d = dir("link");
        fs::create_dir_all(&d).unwrap();
        let target = d.join("elsewhere.json");
        let doc = json!({"format": FORMAT, "version": 1, "items": []});
        fs::write(&target, doc.to_string()).unwrap();
        symlink(&target, d.join(FILE)).unwrap();
        assert_eq!(load(&d), Loaded::Empty);
        save(&d, &items()).unwrap();
        assert!(!fs::symlink_metadata(d.join(FILE))
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            doc.to_string(),
            "target untouched"
        );
    }

    #[test]
    fn sweep_removes_orphan_images() {
        let d = dir("sweep");
        let images = d.join(IMAGES);
        write_private_atomic(&images.join("i1.png"), b"png").unwrap();
        write_private_atomic(&images.join("i1.thumb.png"), b"thumb").unwrap();
        write_private_atomic(&images.join("old.png"), b"old").unwrap();
        sweep_images(&d, &items());
        assert!(images.join("i1.png").exists() && images.join("i1.thumb.png").exists());
        assert!(!images.join("old.png").exists());
        assert_eq!(mode(&images), 0o700);
        assert_eq!(mode(&images.join("i1.png")), 0o600);
    }

    #[test]
    fn size_estimate_grows_with_content() {
        let small = estimate_size(&items());
        let mut more = items();
        more.push(Item {
            id: "big".into(),
            content: Content::Text("x".repeat(10_000)),
            copied_at: 1.0,
            pinned: false,
            app_id: None,
        });
        assert!(estimate_size(&more) >= small + 10_000);
        assert!(estimate_size(&[]) > 0);
    }
}

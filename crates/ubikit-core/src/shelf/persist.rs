// SPDX-License-Identifier: GPL-3.0-or-later
//! items.json of the shelf (spec §14.2): tolerant reading, atomic private
//! writes, an unreadable record set aside and never overwritten.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use super::{Node, NodeKind, MAX_DEPTH, MAX_LEAVES};
use crate::clipboard::persist::{read_private, write_private_atomic, PrivateRead};

pub const FORMAT: &str = "ubikit-shelf";
pub const VERSION: u64 = 1;
pub const FILE: &str = "items.json";
pub const MAX_SET_ASIDE: usize = 3;
/// Larger records are set aside on load; the store keeps below this.
pub const MAX_BYTES: u64 = 96 << 20;
/// Upper bound of one node's JSON besides its strings: keys, punctuation,
/// `kind`, two u64s, an f64 and the comma before it.
const NODE_OVERHEAD: usize = 160;
/// `{"format":"ubikit-shelf","version":1,"items":[]}`, rounded up.
const DOC_OVERHEAD: usize = 64;

#[derive(Debug, PartialEq)]
pub enum Loaded {
    Ok(Vec<Node>),
    Empty,
    SetAside {
        bad_path: PathBuf,
    },
    /// The record exists but could neither be read nor set aside: nothing
    /// may be saved over it (spec §10.6).
    Unreadable,
}

/// Bytes serde_json writes for `s` as a JSON string, quotes included.
fn json_str_len(s: &str) -> usize {
    2 + s
        .bytes()
        .map(|b| match b {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
            0..=0x1f => 6,
            _ => 1,
        })
        .sum::<usize>()
}

fn node_len(node: &Node) -> usize {
    NODE_OVERHEAD
        + json_str_len(&node.id)
        + match &node.kind {
            NodeKind::File { path, .. } => json_str_len(path),
            NodeKind::Text(t) | NodeKind::Link(t) => json_str_len(t),
            NodeKind::Image { file } | NodeKind::Gif { file } => json_str_len(file),
            NodeKind::Batch(children) => children.iter().map(node_len).sum(),
        }
}

/// An upper bound of the size of items.json holding `nodes`.
pub fn record_len(nodes: &[Node]) -> usize {
    DOC_OVERHEAD + nodes.iter().map(node_len).sum::<usize>()
}

fn encode(node: &Node) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(node.id));
    match &node.kind {
        NodeKind::File { path, dev, ino } => {
            m.insert("kind".into(), json!("file"));
            m.insert("path".into(), json!(path));
            m.insert("dev".into(), json!(dev));
            m.insert("ino".into(), json!(ino));
        }
        NodeKind::Text(t) => {
            m.insert("kind".into(), json!("text"));
            m.insert("text".into(), json!(t));
        }
        NodeKind::Link(u) => {
            m.insert("kind".into(), json!("link"));
            m.insert("url".into(), json!(u));
        }
        NodeKind::Image { file } => {
            m.insert("kind".into(), json!("image"));
            m.insert("file".into(), json!(file));
        }
        NodeKind::Gif { file } => {
            m.insert("kind".into(), json!("gif"));
            m.insert("file".into(), json!(file));
        }
        NodeKind::Batch(children) => {
            m.insert("kind".into(), json!("batch"));
            m.insert(
                "children".into(),
                Value::Array(children.iter().map(encode).collect()),
            );
        }
    }
    m.insert("pinned".into(), json!(node.pinned));
    m.insert("added_at".into(), json!(node.added_at));
    Value::Object(m)
}

/// A plain file name under files/: no separators, no dot names.
fn safe_file(v: &Value) -> Option<String> {
    let f = v.as_str()?;
    (!f.is_empty() && f != "." && f != ".." && !f.contains(['/', '\\'])).then(|| f.to_string())
}

/// One item, tolerantly; `None` drops it (and logs).
fn decode(v: &Value, depth: usize, leaves: &mut usize, seen: &mut HashSet<String>) -> Option<Node> {
    let id = v.get("id")?.as_str().filter(|s| !s.is_empty())?.to_string();
    // The first item with an id wins; later ones would alias it.
    if !seen.insert(id.clone()) {
        return None;
    }
    let kind = match v.get("kind")?.as_str()? {
        "file" => NodeKind::File {
            path: v.get("path")?.as_str()?.to_string(),
            dev: v.get("dev").and_then(Value::as_u64).unwrap_or(0),
            ino: v.get("ino").and_then(Value::as_u64).unwrap_or(0),
        },
        "text" => NodeKind::Text(v.get("text")?.as_str()?.to_string()),
        "link" => NodeKind::Link(v.get("url")?.as_str()?.to_string()),
        "image" => NodeKind::Image {
            file: safe_file(v.get("file")?)?,
        },
        "gif" => NodeKind::Gif {
            file: safe_file(v.get("file")?)?,
        },
        "batch" if depth < MAX_DEPTH => {
            let children: Vec<Node> = v
                .get("children")?
                .as_array()?
                .iter()
                .filter_map(|c| decode(c, depth + 1, leaves, seen))
                .collect();
            if children.is_empty() {
                return None;
            }
            NodeKind::Batch(children)
        }
        _ => return None,
    };
    if !matches!(kind, NodeKind::Batch(_)) {
        if *leaves >= MAX_LEAVES {
            return None;
        }
        *leaves += 1;
    }
    Some(Node {
        id,
        kind,
        pinned: v.get("pinned").and_then(Value::as_bool).unwrap_or(false),
        added_at: v.get("added_at").and_then(Value::as_f64).unwrap_or(0.0),
    })
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Moves items.json to items.json.bad-<unix>, keeping at most three. If
/// it cannot be moved, the record is `Unreadable` and never saved over.
fn set_aside(dir: &Path) -> Loaded {
    let bad_path = (unix_now()..)
        .map(|n| dir.join(format!("{FILE}.bad-{n}")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap_or_else(|| dir.join(format!("{FILE}.bad-{}", unix_now())));
    if let Err(e) = fs::rename(dir.join(FILE), &bad_path) {
        tracing::warn!("cannot set the unreadable shelf record aside: {e}");
        return Loaded::Unreadable;
    }
    let prefix = format!("{FILE}.bad-");
    let mut bad: Vec<(u64, PathBuf)> = fs::read_dir(dir)
        .map(|it| {
            it.flatten()
                .filter_map(|e| {
                    let n = e
                        .file_name()
                        .to_string_lossy()
                        .strip_prefix(&prefix)?
                        .parse()
                        .ok()?;
                    Some((n, e.path()))
                })
                .collect()
        })
        .unwrap_or_default();
    bad.sort();
    while bad.len() > MAX_SET_ASIDE {
        let _ = fs::remove_file(bad.remove(0).1);
    }
    tracing::warn!("the shelf record could not be read and was set aside");
    Loaded::SetAside { bad_path }
}

/// Reads items.json without following links (§14). Only a missing record
/// or a link reads as empty; anything else unreadable is set aside.
pub fn load(dir: &Path) -> Loaded {
    let bytes = match read_private(&dir.join(FILE), MAX_BYTES) {
        PrivateRead::Bytes(b) => b,
        // A link is never followed; the next save replaces it.
        PrivateRead::Missing => return Loaded::Empty,
        PrivateRead::NotRegular | PrivateRead::TooLarge => return set_aside(dir),
        PrivateRead::Failed(e) => {
            tracing::warn!("cannot read the shelf record: {e}");
            return set_aside(dir);
        }
    };
    let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(&bytes) else {
        return set_aside(dir);
    };
    if root.get("format").and_then(Value::as_str) != Some(FORMAT)
        || root.get("version").and_then(Value::as_u64) != Some(VERSION)
    {
        return set_aside(dir);
    }
    let Some(items) = root.get("items").and_then(Value::as_array) else {
        return set_aside(dir);
    };
    let (mut leaves, mut seen) = (0, HashSet::new());
    let nodes: Vec<Node> = items
        .iter()
        .filter_map(|v| decode(v, 0, &mut leaves, &mut seen))
        .collect();
    if nodes.len() != items.len() {
        tracing::warn!(
            "{} shelf items could not be read and were dropped",
            items.len() - nodes.len()
        );
    }
    Loaded::Ok(nodes)
}

/// Writes items.json atomically; the directory is 0700, the file 0600.
pub fn save(dir: &Path, nodes: &[Node]) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let doc = json!({
        "format": FORMAT,
        "version": VERSION,
        "items": nodes.iter().map(encode).collect::<Vec<_>>(),
    });
    let bytes = serde_json::to_vec(&doc).map_err(std::io::Error::other)?;
    write_private_atomic(&dir.join(FILE), &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shelf::{Node, NodeKind};
    use std::os::unix::fs::PermissionsExt;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "ubikit-shelf-persist-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn sample() -> Vec<Node> {
        let leaf = |id: &str, kind: NodeKind| Node {
            id: id.into(),
            kind,
            pinned: false,
            added_at: 1760440000.5,
        };
        vec![
            leaf(
                "f",
                NodeKind::File {
                    path: "/home/u/a.zip".into(),
                    dev: 2049,
                    ino: 1234567,
                },
            ),
            leaf("t", NodeKind::Text("not".into())),
            Node {
                pinned: true,
                ..leaf(
                    "b",
                    NodeKind::Batch(vec![
                        leaf("l", NodeKind::Link("https://example.com/x".into())),
                        leaf(
                            "i",
                            NodeKind::Image {
                                file: "i.png".into(),
                            },
                        ),
                        leaf(
                            "g",
                            NodeKind::Gif {
                                file: "g.gif".into(),
                            },
                        ),
                    ]),
                )
            },
        ]
    }

    #[test]
    fn round_trip_with_private_permissions() {
        let dir = temp("round");
        save(&dir, &sample()).unwrap();
        assert_eq!(load(&dir), Loaded::Ok(sample()));
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join(FILE)), 0o600);
        let text = fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains(r#""format":"ubikit-shelf""#) && text.contains(r#""version":1"#));
    }

    #[test]
    fn missing_or_linked_files_start_empty() {
        let dir = temp("missing");
        assert_eq!(load(&dir), Loaded::Empty);
        fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", dir.join(FILE)).unwrap();
        assert_eq!(load(&dir), Loaded::Empty);
    }

    #[test]
    fn bad_items_are_dropped_and_bad_records_set_aside() {
        let dir = temp("bad");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(FILE),
            r#"{"format":"ubikit-shelf","version":1,"extra":true,"items":[
                {"id":"a","kind":"text","text":"ok","pinned":false,"added_at":1.0,"future":1},
                {"id":"b","kind":"image","file":"../evil.png","pinned":false,"added_at":1.0},
                {"id":"c","kind":"warp","pinned":false,"added_at":1.0},
                {"kind":"text","text":"no id"}]}"#,
        )
        .unwrap();
        match load(&dir) {
            Loaded::Ok(nodes) => assert_eq!(
                nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
                ["a"]
            ),
            other => panic!("{other:?}"),
        }
        for bad in [
            "not json",
            r#"{"format":"ubikit-shelf","version":2,"items":[]}"#,
            r#"{"format":"other","version":1,"items":[]}"#,
        ] {
            fs::write(dir.join(FILE), bad).unwrap();
            assert!(matches!(load(&dir), Loaded::SetAside { .. }), "{bad}");
            assert!(!dir.join(FILE).exists(), "the bad record was moved away");
        }
        let kept = fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("items.json.bad-")
            })
            .count();
        assert!(kept <= MAX_SET_ASIDE);
    }

    fn set_aside_files(dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("items.json.bad-")
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn an_unopenable_record_is_set_aside_not_read_as_empty() {
        let dir = temp("mode000");
        save(&dir, &sample()).unwrap();
        let original = fs::read(dir.join(FILE)).unwrap();
        fs::set_permissions(dir.join(FILE), fs::Permissions::from_mode(0o000)).unwrap();
        assert!(matches!(load(&dir), Loaded::SetAside { .. }));
        let bad = set_aside_files(&dir);
        assert_eq!(bad.len(), 1);
        fs::set_permissions(&bad[0], fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            fs::read(&bad[0]).unwrap(),
            original,
            "the record is kept as it was"
        );
    }

    #[test]
    fn a_record_that_cannot_be_set_aside_is_unreadable() {
        let dir = temp("nosearch");
        save(&dir, &sample()).unwrap();
        let original = fs::read(dir.join(FILE)).unwrap();
        // No search bit: neither the record nor the directory entry can be reached.
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o600)).unwrap();
        let loaded = load(&dir);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(loaded, Loaded::Unreadable);
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), original);
        assert!(set_aside_files(&dir).is_empty());
    }

    #[test]
    fn a_fifo_never_blocks_the_load() {
        let dir = temp("fifo");
        fs::create_dir_all(&dir).unwrap();
        let c = std::ffi::CString::new(dir.join(FILE).to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(matches!(load(&dir), Loaded::SetAside { .. }));
        assert!(fs::symlink_metadata(dir.join(FILE)).is_err());
    }

    #[test]
    fn duplicate_ids_and_unknown_versions_are_not_kept() {
        let dir = temp("dupes");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(FILE),
            r#"{"format":"ubikit-shelf","version":1,"items":[
                {"id":"a","kind":"text","text":"1"},
                {"id":"a","kind":"text","text":"2"},
                {"id":"p","kind":"batch","children":[
                    {"id":"a","kind":"text","text":"3"},
                    {"id":"c","kind":"text","text":"4"}]}]}"#,
        )
        .unwrap();
        let Loaded::Ok(nodes) = load(&dir) else {
            panic!("readable")
        };
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].kind, NodeKind::Text("1".into()));
        assert_eq!(nodes[1].leaves(), 1);
        fs::write(
            dir.join(FILE),
            r#"{"format":"ubikit-shelf","version":0,"items":[]}"#,
        )
        .unwrap();
        assert!(matches!(load(&dir), Loaded::SetAside { .. }));
    }

    #[test]
    fn the_size_estimate_never_undercounts() {
        let nasty = "\"\\\u{1}\u{1f}\n\t/ç😀".repeat(50);
        let mut nodes = sample();
        nodes.push(Node {
            id: nasty.clone(),
            kind: NodeKind::Text(nasty.clone()),
            pinned: false,
            added_at: -1.797_693_134_862_315_7e308,
        });
        nodes.push(Node {
            id: "f2".into(),
            kind: NodeKind::File {
                path: nasty.clone(),
                dev: u64::MAX,
                ino: u64::MAX,
            },
            pinned: true,
            added_at: f64::MIN_POSITIVE,
        });
        nodes.push(Node {
            id: "l2".into(),
            kind: NodeKind::Link(nasty),
            pinned: false,
            added_at: 0.0,
        });
        let dir = temp("estimate");
        save(&dir, &nodes).unwrap();
        let actual = fs::metadata(dir.join(FILE)).unwrap().len() as usize;
        let estimate = record_len(&nodes);
        assert!(estimate >= actual, "{estimate} < {actual}");
        assert!(estimate < actual + 2048, "{estimate} is far above {actual}");
    }
}

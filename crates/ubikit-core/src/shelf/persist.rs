// SPDX-License-Identifier: GPL-3.0-or-later
//! items.json of the shelf (spec §14.2): tolerant reading, atomic private
//! writes, an unreadable record set aside and never overwritten.

use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use super::{Node, NodeKind, MAX_DEPTH, MAX_LEAVES};
use crate::clipboard::persist::write_private_atomic;

pub const FORMAT: &str = "ubikit-shelf";
pub const VERSION: u64 = 1;
pub const FILE: &str = "items.json";
pub const MAX_SET_ASIDE: usize = 3;
const MAX_BYTES: u64 = 96 << 20;

#[derive(Debug, PartialEq)]
pub enum Loaded {
    Ok(Vec<Node>),
    Empty,
    SetAside { bad_path: PathBuf },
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
fn decode(v: &Value, depth: usize, leaves: &mut usize) -> Option<Node> {
    let id = v.get("id")?.as_str().filter(|s| !s.is_empty())?.to_string();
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
                .filter_map(|c| decode(c, depth + 1, leaves))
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

/// Moves items.json to items.json.bad-<unix>, keeping at most three.
fn set_aside(dir: &Path) -> Loaded {
    let mut stamp = unix_now();
    let bad_path = loop {
        let p = dir.join(format!("{FILE}.bad-{stamp}"));
        if !p.exists() {
            break p;
        }
        stamp += 1;
    };
    if let Err(e) = fs::rename(dir.join(FILE), &bad_path) {
        tracing::warn!("cannot set the shelf record aside: {e}");
    }
    let mut bad: Vec<PathBuf> = fs::read_dir(dir)
        .map(|it| {
            it.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with(&format!("{FILE}.bad-")))
                })
                .collect()
        })
        .unwrap_or_default();
    bad.sort();
    while bad.len() > MAX_SET_ASIDE {
        let _ = fs::remove_file(bad.remove(0));
    }
    tracing::warn!("the shelf record could not be read and was set aside");
    Loaded::SetAside { bad_path }
}

pub fn load(dir: &Path) -> Loaded {
    let path = dir.join(FILE);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return Loaded::Empty;
    };
    if !meta.file_type().is_file() {
        // A link (or anything else) is never followed; the next save replaces it.
        return Loaded::Empty;
    }
    if meta.len() > MAX_BYTES {
        return set_aside(dir);
    }
    let Ok(text) = fs::read_to_string(&path) else {
        return set_aside(dir);
    };
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&text) else {
        return set_aside(dir);
    };
    let version = root.get("version").and_then(Value::as_u64);
    if root.get("format").and_then(Value::as_str) != Some(FORMAT)
        || version.is_none_or(|v| v > VERSION)
    {
        return set_aside(dir);
    }
    let Some(items) = root.get("items").and_then(Value::as_array) else {
        return set_aside(dir);
    };
    let mut leaves = 0;
    let nodes: Vec<Node> = items
        .iter()
        .filter_map(|v| decode(v, 0, &mut leaves))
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
}

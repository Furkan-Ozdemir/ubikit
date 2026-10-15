// SPDX-License-Identifier: GPL-3.0-or-later
//! The shelf store (Phase 5 spec §10.6): a tree of up to 200 leaves.

pub mod persist;
pub mod prefs;

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// G2 (spec §4.2, §26): can a GTK4 window mapped during a drag receive the
/// drop on GNOME 46? Measured once; the state publishes it as `dnd`.
pub const DND_SUPPORTED: bool = true;

#[cfg(test)]
mod g2_gate {
    /// spec §26 holds exactly one "G2 sonucu" line, and the constant says the same.
    #[test]
    fn dnd_supported_matches_the_recorded_g2_result() {
        let spec = include_str!(
            "../../../../docs/superpowers/specs/2026-10-14-ubikit-asama5-pano-dosyalar-design.md"
        );
        let ok = spec.contains("- G2 sonucu: başarılı");
        let failed = spec.contains("- G2 sonucu: başarısız");
        assert!(ok != failed, "spec §26 must record exactly one G2 result");
        assert_eq!(super::DND_SUPPORTED, ok);
    }
}

pub const MAX_LEAVES: usize = 200;
pub const MAX_TEXT_CHARS: usize = 200_000;
/// Nested pile levels: a pile of tiles is level 1.
pub const MAX_DEPTH: usize = 4;
/// Raw image or GIF bytes (spec §10.6).
pub const MAX_RAW_BYTES: usize = 64 << 20;
/// Links: the URL cleaner's cap (spec §8), in bytes.
pub const MAX_LINK_BYTES: usize = crate::url_clean::MAX_URL;
/// Room below `persist::MAX_BYTES` for paths that grow when moved files
/// are followed (a new name is at most 255 bytes, 200 leaves).
const RECORD_RESERVE: usize = 1 << 20;
const TITLE_CHARS: usize = 48;

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    File { path: String, dev: u64, ino: u64 },
    Text(String),
    Link(String),
    Image { file: String },
    Gif { file: String },
    Batch(Vec<Node>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub pinned: bool,
    pub added_at: f64,
}

impl Node {
    pub fn leaves(&self) -> usize {
        match &self.kind {
            NodeKind::Batch(children) => children.iter().map(Node::leaves).sum(),
            _ => 1,
        }
    }

    /// 0 for a tile, 1 for a pile of tiles, and so on.
    pub fn depth(&self) -> usize {
        match &self.kind {
            NodeKind::Batch(children) => 1 + children.iter().map(Node::depth).max().unwrap_or(0),
            _ => 0,
        }
    }

    /// Names under `files/` of the images and GIFs in this subtree.
    pub fn files(&self) -> Vec<String> {
        match &self.kind {
            NodeKind::Image { file } | NodeKind::Gif { file } => vec![file.clone()],
            NodeKind::Batch(children) => children.iter().flat_map(Node::files).collect(),
            _ => Vec::new(),
        }
    }

    fn fully_unpinned(&self) -> bool {
        !self.pinned
            && match &self.kind {
                NodeKind::Batch(children) => children.iter().all(Node::fully_unpinned),
                _ => true,
            }
    }
}

/// What a client asks to add, before the service stores it.
pub enum NewItem {
    File(PathBuf),
    Text(String),
    Link(String),
    Image(Vec<u8>),
    Gif(Vec<u8>),
}

impl NewItem {
    pub fn check(&self) -> Result<(), ShelfError> {
        match self {
            NewItem::Text(t) if t.chars().count() > MAX_TEXT_CHARS => Err(ShelfError::TextTooLong),
            NewItem::Image(b) | NewItem::Gif(b) if b.len() > MAX_RAW_BYTES => {
                Err(ShelfError::TooLarge)
            }
            NewItem::Link(u) if u.len() > MAX_LINK_BYTES => Err(ShelfError::TooLarge),
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfError {
    Limit,
    TextTooLong,
    TooLarge,
    Depth,
    NotFound,
}

impl ShelfError {
    pub fn reason(&self) -> &'static str {
        match self {
            ShelfError::Limit => "limit",
            ShelfError::TextTooLong => "text_too_long",
            ShelfError::TooLarge => "too_large",
            ShelfError::Depth => "depth",
            ShelfError::NotFound => "not_found",
        }
    }
}

fn find_mut<'a>(nodes: &'a mut [Node], id: &str) -> Option<&'a mut Node> {
    for node in nodes.iter_mut() {
        if node.id == id {
            return Some(node);
        }
        if let NodeKind::Batch(children) = &mut node.kind {
            if let Some(found) = find_mut(children, id) {
                return Some(found);
            }
        }
    }
    None
}

fn contains(nodes: &[Node], id: &str) -> bool {
    nodes.iter().any(|n| {
        n.id == id
            || match &n.kind {
                NodeKind::Batch(children) => contains(children, id),
                _ => false,
            }
    })
}

/// Removes `id` anywhere in the tree.
fn take(nodes: &mut Vec<Node>, id: &str) -> Option<Node> {
    if let Some(i) = nodes.iter().position(|n| n.id == id) {
        return Some(nodes.remove(i));
    }
    for node in nodes.iter_mut() {
        if let NodeKind::Batch(children) = &mut node.kind {
            if let Some(found) = take(children, id) {
                return Some(found);
            }
        }
    }
    None
}

/// Piles left without tiles disappear.
fn prune_empty(nodes: &mut Vec<Node>) {
    for node in nodes.iter_mut() {
        if let NodeKind::Batch(children) = &mut node.kind {
            prune_empty(children);
        }
    }
    nodes.retain(|n| !matches!(&n.kind, NodeKind::Batch(c) if c.is_empty()));
}

/// Whether `id` sits inside a pinned pile.
fn under_pinned(nodes: &[Node], id: &str, pinned_above: bool) -> Option<bool> {
    for n in nodes {
        if n.id == id {
            return Some(pinned_above);
        }
        if let NodeKind::Batch(children) = &n.kind {
            if let Some(found) = under_pinned(children, id, pinned_above || n.pinned) {
                return Some(found);
            }
        }
    }
    None
}

/// Keeps pinned nodes (and the piles that hold them); returns what went.
fn keep_pinned(nodes: Vec<Node>, removed: &mut Vec<Node>) -> Vec<Node> {
    let mut kept = Vec::new();
    for mut node in nodes {
        if node.pinned {
            kept.push(node);
            continue;
        }
        match node.kind {
            NodeKind::Batch(children) => {
                let inner = keep_pinned(children, removed);
                if inner.is_empty() {
                    removed.push(Node {
                        kind: NodeKind::Batch(Vec::new()),
                        ..node
                    });
                } else {
                    node.kind = NodeKind::Batch(inner);
                    kept.push(node);
                }
            }
            _ => removed.push(node),
        }
    }
    kept
}

pub struct ShelfStore {
    nodes: Vec<Node>,
    new_id: Box<dyn FnMut() -> String>,
    /// Encoded bytes items.json may reach, so `load` never sets it aside.
    budget: usize,
}

impl ShelfStore {
    pub fn new(nodes: Vec<Node>, new_id: Box<dyn FnMut() -> String>) -> Self {
        ShelfStore {
            nodes,
            new_id,
            budget: persist::MAX_BYTES as usize - RECORD_RESERVE,
        }
    }

    #[cfg(test)]
    fn with_budget(mut self, budget: usize) -> Self {
        self.budget = budget;
        self
    }

    /// The limits every change must keep: pile depth and record size.
    fn fits(&self, next: &[Node]) -> Result<(), ShelfError> {
        if next.iter().any(|n| n.depth() > MAX_DEPTH) {
            return Err(ShelfError::Depth);
        }
        if persist::record_len(next) > self.budget {
            return Err(ShelfError::TooLarge);
        }
        Ok(())
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn leaf_count(&self) -> usize {
        self.nodes.iter().map(Node::leaves).sum()
    }

    pub fn pinned_count(&self) -> usize {
        self.nodes.iter().filter(|n| n.pinned).count()
    }

    fn attach(
        &mut self,
        nodes: &mut [Node],
        target: &str,
        items: Vec<Node>,
    ) -> Result<(), ShelfError> {
        let id = (self.new_id)();
        let node = find_mut(nodes, target).ok_or(ShelfError::NotFound)?;
        match &mut node.kind {
            NodeKind::Batch(children) => children.extend(items),
            _ => {
                let tile = node.clone();
                let mut children = vec![tile.clone()];
                children.extend(items);
                *node = Node {
                    id,
                    kind: NodeKind::Batch(children),
                    pinned: tile.pinned,
                    added_at: tile.added_at,
                };
            }
        }
        Ok(())
    }

    /// Adds whole or not at all (spec §10.6). Several items without a target
    /// become one pile; with a target they join (or start) its pile.
    pub fn add(&mut self, items: Vec<Node>, target: Option<&str>) -> Result<usize, ShelfError> {
        let added: usize = items.iter().map(Node::leaves).sum();
        if added == 0 {
            return Ok(0);
        }
        if self.leaf_count() + added > MAX_LEAVES {
            return Err(ShelfError::Limit);
        }
        let mut next = self.nodes.clone();
        match target {
            None if items.len() == 1 => next.extend(items),
            None => {
                let added_at = items[0].added_at;
                next.push(Node {
                    id: (self.new_id)(),
                    kind: NodeKind::Batch(items),
                    pinned: false,
                    added_at,
                });
            }
            Some(t) => self.attach(&mut next, t, items)?,
        }
        self.fits(&next)?;
        self.nodes = next;
        Ok(added)
    }

    pub fn remove(&mut self, ids: &[String]) -> Vec<Node> {
        let removed: Vec<Node> = ids
            .iter()
            .filter_map(|id| take(&mut self.nodes, id))
            .collect();
        prune_empty(&mut self.nodes);
        removed
    }

    pub fn pin(&mut self, id: &str, pinned: bool) -> Result<(), ShelfError> {
        let node = find_mut(&mut self.nodes, id).ok_or(ShelfError::NotFound)?;
        node.pinned = pinned;
        Ok(())
    }

    /// Dropping tiles on `target` (spec §15.4 `group`).
    pub fn group(&mut self, ids: &[String], target: &str) -> Result<(), ShelfError> {
        if ids.iter().any(|id| id == target) {
            return Err(ShelfError::NotFound);
        }
        let mut next = self.nodes.clone();
        let mut moved = Vec::new();
        for id in ids {
            let node = take(&mut next, id).ok_or(ShelfError::NotFound)?;
            if contains(std::slice::from_ref(&node), target) {
                return Err(ShelfError::NotFound);
            }
            moved.push(node);
        }
        self.attach(&mut next, target, moved)?;
        prune_empty(&mut next);
        self.fits(&next)?;
        self.nodes = next;
        Ok(())
    }

    /// "Clear all": pinned items (and piles holding them) stay.
    pub fn clear(&mut self) -> Vec<Node> {
        let mut removed = Vec::new();
        self.nodes = keep_pinned(std::mem::take(&mut self.nodes), &mut removed);
        removed
    }

    /// After a successful drag out (spec §10.4): unpinned items whose tiles
    /// are all unpinned and that sit in no pinned pile leave the shelf.
    pub fn dropped_out(&mut self, ids: &[String], remove_after_drop: bool) -> Vec<Node> {
        if !remove_after_drop {
            return Vec::new();
        }
        let mut removed = Vec::new();
        for id in ids {
            let movable = under_pinned(&self.nodes, id, false) == Some(false)
                && find_mut(&mut self.nodes, id).is_some_and(|n| n.fully_unpinned());
            if movable {
                if let Some(node) = take(&mut self.nodes, id) {
                    removed.push(node);
                }
            }
        }
        prune_empty(&mut self.nodes);
        removed
    }
}

/// Mount points of /proc/self/mountinfo and the user, for "Not mounted".
#[derive(Clone, Debug, Default)]
pub struct Mounts {
    points: Vec<String>,
    user: String,
}

fn unescape_mount(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let octal = i + 3 < bytes.len()
            && bytes[i + 1..i + 4]
                .iter()
                .all(|b| (b'0'..=b'7').contains(b));
        if bytes[i] == b'\\' && octal {
            let v = (bytes[i + 1] - b'0') * 64 + (bytes[i + 2] - b'0') * 8 + (bytes[i + 3] - b'0');
            out.push(v);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Mounts {
    pub fn parse(mountinfo: &str, user: &str) -> Mounts {
        Mounts {
            points: mountinfo
                .lines()
                .filter_map(|l| l.split_whitespace().nth(4))
                .map(unescape_mount)
                .collect(),
            user: user.to_string(),
        }
    }

    pub fn read() -> Mounts {
        let info = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        Mounts::parse(&info, &std::env::var("USER").unwrap_or_default())
    }

    pub fn is_mounted(&self, point: &str) -> bool {
        self.points.iter().any(|p| p == point)
    }

    /// `/media/<user>/<label>`, `/run/media/<user>/<label>` or `/mnt/<name>` of `path`.
    pub fn removable_root(&self, path: &str) -> Option<String> {
        let parts: Vec<&str> = path.split('/').collect();
        let take = |n: usize| (parts.len() > n).then(|| parts[..=n].join("/"));
        match parts.as_slice() {
            ["", "media", user, _, ..] if *user == self.user => take(3),
            ["", "run", "media", user, _, ..] if *user == self.user => take(4),
            ["", "mnt", _, ..] => take(2),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileStatus {
    Exists,
    Moved(PathBuf),
    Unmounted,
    /// The path cannot be checked now (no permission, a dead network
    /// mount); the item stays.
    Unreachable,
    Gone,
}

/// Where a file tile's file is now (spec §10.6).
pub fn resolve_file(node: &Node, mounts: &Mounts) -> FileStatus {
    let NodeKind::File { path, dev, ino } = &node.kind else {
        return FileStatus::Exists;
    };
    let p = Path::new(path);
    match std::fs::symlink_metadata(p) {
        Ok(_) => return FileStatus::Exists,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) => {}
        Err(_) => return FileStatus::Unreachable,
    }
    if let Some(entries) = p.parent().and_then(|d| std::fs::read_dir(d).ok()) {
        for entry in entries.flatten() {
            if let Ok(m) = entry.metadata() {
                if m.dev() == *dev && m.ino() == *ino {
                    return FileStatus::Moved(entry.path());
                }
            }
        }
    }
    match mounts.removable_root(path) {
        Some(root) if !mounts.is_mounted(&root) => FileStatus::Unmounted,
        _ => FileStatus::Gone,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub images: usize,
    pub files: usize,
    pub notes: usize,
    pub links: usize,
}

pub fn counts(node: &Node) -> Counts {
    let mut c = Counts::default();
    fn walk(n: &Node, c: &mut Counts) {
        match &n.kind {
            NodeKind::File { .. } => c.files += 1,
            NodeKind::Text(_) => c.notes += 1,
            NodeKind::Link(_) => c.links += 1,
            NodeKind::Image { .. } | NodeKind::Gif { .. } => c.images += 1,
            NodeKind::Batch(children) => children.iter().for_each(|ch| walk(ch, c)),
        }
    }
    walk(node, &mut c);
    c
}

/// What a tile is called; the user interface translates the fixed kinds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TitleSpec {
    FileName(String),
    Image,
    Gif,
    Host(String),
    Text(String),
    Batch(Counts),
}

/// Lowercased host of an http(s) URL, without user info and port.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next()?;
    (!host.is_empty()).then(|| host.to_lowercase())
}

fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    line.chars().take(TITLE_CHARS).collect()
}

pub fn title(node: &Node) -> TitleSpec {
    match &node.kind {
        NodeKind::File { path, .. } => TitleSpec::FileName(
            Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone()),
        ),
        NodeKind::Text(t) => TitleSpec::Text(first_line(t)),
        NodeKind::Link(url) => host_of(url)
            .map(TitleSpec::Host)
            .unwrap_or_else(|| TitleSpec::Text(first_line(url))),
        NodeKind::Image { .. } => TitleSpec::Image,
        NodeKind::Gif { .. } => TitleSpec::Gif,
        NodeKind::Batch(_) => TitleSpec::Batch(counts(node)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn ids() -> Box<dyn FnMut() -> String> {
        let mut n = 0;
        Box::new(move || {
            n += 1;
            format!("pile{n}")
        })
    }

    fn text(id: &str, t: &str) -> Node {
        Node {
            id: id.into(),
            kind: NodeKind::Text(t.into()),
            pinned: false,
            added_at: 1.0,
        }
    }

    fn pinned(mut n: Node) -> Node {
        n.pinned = true;
        n
    }

    fn top_ids(s: &ShelfStore) -> Vec<&str> {
        s.nodes().iter().map(|n| n.id.as_str()).collect()
    }

    #[test]
    fn one_item_is_a_tile_several_are_a_pile() {
        let mut s = ShelfStore::new(Vec::new(), ids());
        assert_eq!(s.add(vec![text("a", "x")], None), Ok(1));
        assert_eq!(s.add(vec![text("b", "y"), text("c", "z")], None), Ok(2));
        assert_eq!(top_ids(&s), ["a", "pile1"]);
        assert_eq!(s.leaf_count(), 3);
        assert_eq!(s.nodes()[1].depth(), 1);
    }

    #[test]
    fn dropping_on_a_tile_makes_a_pile_and_on_a_pile_joins_it() {
        let mut s = ShelfStore::new(vec![pinned(text("a", "x"))], ids());
        s.add(vec![text("b", "y")], Some("a")).unwrap();
        assert_eq!(top_ids(&s), ["pile1"]);
        assert!(s.nodes()[0].pinned, "the pile keeps the tile's pin");
        s.add(vec![text("c", "z")], Some("pile1")).unwrap();
        assert_eq!(s.nodes()[0].leaves(), 3);
        assert_eq!(
            s.add(vec![text("d", "w")], Some("nope")),
            Err(ShelfError::NotFound)
        );
    }

    #[test]
    fn two_hundred_leaves_and_four_pile_levels_at_most() {
        let many: Vec<Node> = (0..200).map(|i| text(&format!("t{i}"), "x")).collect();
        let mut s = ShelfStore::new(many, ids());
        assert_eq!(s.add(vec![text("x", "x")], None), Err(ShelfError::Limit));
        assert_eq!(s.leaf_count(), 200, "a rejected add changes nothing");

        let pile = |id: &str, children: Vec<Node>| Node {
            id: id.into(),
            kind: NodeKind::Batch(children),
            pinned: false,
            added_at: 1.0,
        };
        let four = pile(
            "p4",
            vec![pile(
                "p3",
                vec![pile("p2", vec![pile("p1", vec![text("leaf", "x")])])],
            )],
        );
        assert_eq!(four.depth(), 4);
        let mut s = ShelfStore::new(Vec::new(), ids());
        assert_eq!(s.add(vec![four], None), Ok(1));
        // Dropping on the innermost tile would make a fifth level.
        assert_eq!(
            s.add(vec![text("x", "y")], Some("leaf")),
            Err(ShelfError::Depth)
        );
        assert_eq!(s.leaf_count(), 1, "a rejected add changes nothing");
        // Joining an existing pile does not deepen it.
        assert_eq!(s.add(vec![text("x", "y")], Some("p1")), Ok(1));
    }

    #[test]
    fn new_items_are_checked_against_the_limits() {
        assert_eq!(NewItem::Text("x".repeat(200_000)).check(), Ok(()));
        assert_eq!(
            NewItem::Text("x".repeat(200_001)).check(),
            Err(ShelfError::TextTooLong)
        );
        assert_eq!(
            NewItem::Gif(vec![0; MAX_RAW_BYTES + 1]).check(),
            Err(ShelfError::TooLarge)
        );
        assert_eq!(ShelfError::Limit.reason(), "limit");
        assert_eq!(ShelfError::TextTooLong.reason(), "text_too_long");
        assert_eq!(ShelfError::TooLarge.reason(), "too_large");
        assert_eq!(ShelfError::Depth.reason(), "depth");
    }

    #[test]
    fn clear_and_dropped_out_keep_pinned_items() {
        let pile = Node {
            id: "p".into(),
            kind: NodeKind::Batch(vec![pinned(text("p1", "x")), text("p2", "y")]),
            pinned: false,
            added_at: 1.0,
        };
        let mut s = ShelfStore::new(
            vec![text("a", "x"), pinned(text("b", "y")), pile.clone()],
            ids(),
        );
        let removed = s.clear();
        assert_eq!(
            removed.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            ["a", "p2"]
        );
        assert_eq!(top_ids(&s), ["b", "p"]);
        assert_eq!(s.nodes()[1].leaves(), 1);

        let mut s = ShelfStore::new(vec![text("a", "x"), pinned(text("b", "y")), pile], ids());
        assert!(
            s.dropped_out(&["a".into()], false).is_empty(),
            "remove-after-drop off"
        );
        let gone = s.dropped_out(&["a".into(), "b".into(), "p".into(), "p1".into()], true);
        assert_eq!(
            gone.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
        assert_eq!(top_ids(&s), ["b", "p"]);
        let gone = s.dropped_out(&["p2".into()], true);
        assert_eq!(gone.len(), 1);
    }

    #[test]
    fn remove_pin_and_group() {
        let mut s = ShelfStore::new(vec![text("a", "x"), text("b", "y"), text("c", "z")], ids());
        assert_eq!(s.pin("b", true), Ok(()));
        assert_eq!(s.pin("zz", true), Err(ShelfError::NotFound));
        s.group(&["a".into(), "c".into()], "b").unwrap();
        assert_eq!(top_ids(&s), ["pile1"]);
        assert_eq!(s.nodes()[0].leaves(), 3);
        assert_eq!(s.group(&["zz".into()], "pile1"), Err(ShelfError::NotFound));
        let removed = s.remove(&["a".into()]);
        assert_eq!(removed.len(), 1);
        assert_eq!(s.leaf_count(), 2);
        s.remove(&["b".into(), "c".into()]);
        assert!(s.nodes().is_empty(), "an emptied pile goes too");
    }

    #[test]
    fn titles_and_counts() {
        let file = Node {
            id: "f".into(),
            kind: NodeKind::File {
                path: "/home/u/İndirilenler/a.zip".into(),
                dev: 1,
                ino: 2,
            },
            pinned: false,
            added_at: 1.0,
        };
        assert_eq!(title(&file), TitleSpec::FileName("a.zip".into()));
        let link = Node {
            kind: NodeKind::Link("https://user@Example.com:8080/x?y#z".into()),
            ..file.clone()
        };
        assert_eq!(title(&link), TitleSpec::Host("example.com".into()));
        assert_eq!(host_of("mailto:a@b"), None);
        let long = Node {
            kind: NodeKind::Text(format!("\n  {}\nsecond", "ç".repeat(60))),
            ..file.clone()
        };
        assert_eq!(title(&long), TitleSpec::Text("ç".repeat(48)));
        let image = Node {
            kind: NodeKind::Image {
                file: "i.png".into(),
            },
            ..file.clone()
        };
        assert_eq!(title(&image), TitleSpec::Image);
        let pile = Node {
            kind: NodeKind::Batch(vec![
                file.clone(),
                link.clone(),
                long.clone(),
                image.clone(),
                image,
            ]),
            ..file
        };
        let c = Counts {
            images: 2,
            files: 1,
            notes: 1,
            links: 1,
        };
        assert_eq!(counts(&pile), c);
        assert_eq!(title(&pile), TitleSpec::Batch(c));
        assert_eq!(pile.files(), ["i.png", "i.png"]);
    }

    fn temp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("ubikit-shelf-core-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn file_node(path: &Path) -> Node {
        let m = std::fs::metadata(path).unwrap();
        Node {
            id: "f".into(),
            kind: NodeKind::File {
                path: path.to_string_lossy().into_owned(),
                dev: m.dev(),
                ino: m.ino(),
            },
            pinned: false,
            added_at: 1.0,
        }
    }

    #[test]
    fn moved_files_are_followed_by_device_and_inode() {
        let dir = temp("moved");
        let a = dir.join("a.txt");
        std::fs::write(&a, b"x").unwrap();
        let node = file_node(&a);
        let mounts = Mounts::parse("", "me");
        assert_eq!(resolve_file(&node, &mounts), FileStatus::Exists);
        let b = dir.join("b.txt");
        std::fs::rename(&a, &b).unwrap();
        assert_eq!(resolve_file(&node, &mounts), FileStatus::Moved(b.clone()));
        std::fs::remove_file(&b).unwrap();
        assert_eq!(resolve_file(&node, &mounts), FileStatus::Gone);
    }

    #[test]
    fn files_on_unplugged_media_are_unmounted_not_gone() {
        let info = "36 35 98:0 / /media/me/USB\\040Disk rw,noatime master:1 - ext4 /dev/sdb1 rw\n\
                    37 35 98:1 / /mnt/data rw - ext4 /dev/sdc1 rw\n";
        let mounts = Mounts::parse(info, "me");
        assert!(mounts.is_mounted("/media/me/USB Disk"));
        assert_eq!(
            mounts
                .removable_root("/media/me/USB Disk/a/b.txt")
                .as_deref(),
            Some("/media/me/USB Disk")
        );
        assert_eq!(
            mounts.removable_root("/run/media/me/Card/x").as_deref(),
            Some("/run/media/me/Card")
        );
        assert_eq!(
            mounts.removable_root("/mnt/data/x").as_deref(),
            Some("/mnt/data")
        );
        assert_eq!(mounts.removable_root("/home/me/x"), None);
        let gone_media = |path: &str| Node {
            id: "f".into(),
            kind: NodeKind::File {
                path: path.into(),
                dev: 0,
                ino: 0,
            },
            pinned: false,
            added_at: 1.0,
        };
        assert_eq!(
            resolve_file(&gone_media("/run/media/me/Card/missing.txt"), &mounts),
            FileStatus::Unmounted
        );
        assert_eq!(
            resolve_file(&gone_media("/media/me/USB Disk/missing.txt"), &mounts),
            FileStatus::Gone,
            "mounted but missing"
        );
    }

    #[test]
    fn links_are_capped_and_the_record_size_is_budgeted() {
        let at_cap = format!(
            "https://x.y/?{}",
            "a".repeat(crate::url_clean::MAX_URL - 13)
        );
        assert_eq!(NewItem::Link(at_cap.clone()).check(), Ok(()));
        assert_eq!(
            NewItem::Link(format!("{at_cap}a")).check(),
            Err(ShelfError::TooLarge)
        );

        // Budgets count encoded bytes, not characters: "ç" is two bytes.
        let mut s = ShelfStore::new(Vec::new(), ids()).with_budget(1_000);
        assert_eq!(s.add(vec![text("a", &"ç".repeat(200))], None), Ok(1));
        assert_eq!(
            s.add(vec![text("b", &"ç".repeat(200))], None),
            Err(ShelfError::TooLarge)
        );
        assert_eq!(s.leaf_count(), 1, "a rejected add changes nothing");
        assert!(persist::record_len(s.nodes()) <= 1_000);
        // The default budget leaves room below what load accepts.
        let s = ShelfStore::new(Vec::new(), ids());
        assert!(s.budget < persist::MAX_BYTES as usize);
    }

    #[test]
    fn an_unreachable_file_is_not_gone() {
        let dir = temp("unreachable");
        let a = dir.join("a.txt");
        std::fs::write(&a, b"x").unwrap();
        let node = file_node(&a);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let status = resolve_file(&node, &Mounts::parse("", "me"));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(status, FileStatus::Unreachable);
    }
}

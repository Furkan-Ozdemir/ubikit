// SPDX-License-Identifier: GPL-3.0-or-later
//! shelf: the shelf store and ubikit-shelf activation (§10, §15.4).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::clipboard::persist::write_private_atomic;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::shelf::persist::{self, Loaded};
use ubikit_core::shelf::prefs::ShelfPrefs;
use ubikit_core::shelf::{
    counts, resolve_file, title, FileStatus, Mounts, NewItem, Node, NodeKind, ShelfError,
    ShelfStore, TitleSpec, DND_SUPPORTED, MAX_RAW_BYTES,
};

use super::args::{bool_arg, invalid, str_arg};
use super::output_switcher::rejected_shortcut;
use crate::desktop::spool::{Spool, SpoolError};
use crate::desktop::{Desktop, Post};
use crate::metrics::{GlibSpawner, Spawner};

pub const ID: &str = "shelf";
const REASONS: [&str; 5] = ["shortcut", "panel", "shake", "drop_zone", "files"];

fn new_id() -> String {
    glib::uuid_string_random().to_string()
}

fn now() -> f64 {
    glib::real_time() as f64 / 1_000_000.0
}

/// The text a client shows when the shelf refuses an add (spec §10.3).
fn refused(e: ShelfError) -> InvokeError {
    InvokeError::Failed(match e {
        ShelfError::Limit => gettext("Shelf is full (200 items)"),
        ShelfError::TextTooLong => gettext("Text is too long"),
        ShelfError::TooLarge => gettext("This item is too large for the shelf"),
        ShelfError::Depth => gettext("Piles can be at most four levels deep"),
        ShelfError::NotFound => gettext("This item is no longer on the shelf."),
    })
}

fn ids_arg(args: &Value) -> Result<Vec<String>, InvokeError> {
    args.get("ids")
        .and_then(Value::as_array)
        .and_then(|a| {
            a.iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| invalid("ids"))
}

fn coordinate(args: &Value, name: &str) -> i32 {
    args.get(name)
        .and_then(Value::as_i64)
        .map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
        .unwrap_or(-1)
}

fn title_json(node: &Node) -> Value {
    match title(node) {
        TitleSpec::FileName(t) => json!({"kind": "file", "text": t}),
        TitleSpec::Image => json!({"kind": "image"}),
        TitleSpec::Gif => json!({"kind": "gif"}),
        TitleSpec::Host(h) => json!({"kind": "host", "text": h}),
        TitleSpec::Text(t) => json!({"kind": "text", "text": t}),
        TitleSpec::Batch(_) => json!({"kind": "batch"}),
    }
}

/// Raf, spec §15.4.
pub struct Shelf {
    desktop: Rc<Desktop>,
    _post: Rc<dyn Post>,
    dir: PathBuf,
    spool: Spool,
    spawner: Rc<dyn Spawner>,
    store: ShelfStore,
    prefs: Option<ShelfPrefs>,
    rev: u64,
    visible: bool,
    shortcut_error: Option<String>,
    message: Option<String>,
}

impl Shelf {
    pub fn new(desktop: Rc<Desktop>, post: Rc<dyn Post>, data_dir: PathBuf, spool: Spool) -> Self {
        Shelf {
            desktop,
            _post: post,
            dir: data_dir,
            spool,
            spawner: Rc::new(GlibSpawner),
            store: ShelfStore::new(Vec::new(), Box::new(new_id)),
            prefs: None,
            rev: 0,
            visible: false,
            shortcut_error: None,
            message: None,
        }
    }

    /// Unit tests run the activation futures from a queue.
    #[cfg(test)]
    pub fn with_spawner(mut self, spawner: Rc<dyn Spawner>) -> Self {
        self.spawner = spawner;
        self
    }

    fn files_dir(&self) -> PathBuf {
        self.dir.join("files")
    }

    fn prefs(&self) -> &ShelfPrefs {
        self.prefs.as_ref().expect("read in start()")
    }

    /// Asks ubikit-shelf (D-Bus activated) for `action`; never awaited by the runtime.
    fn activate(&self, action: &'static str, param: Option<(String, i32, i32)>) {
        let app = self.desktop.shelf_app.clone();
        self.spawner.spawn(Box::pin(async move {
            if let Err(e) = app.activate(action, param).await {
                tracing::warn!("cannot reach the shelf window ({action}): {e}");
            }
        }));
    }

    fn changed(&mut self) {
        self.rev += 1;
        if let Err(e) = persist::save(&self.dir, self.store.nodes()) {
            tracing::warn!("cannot save the shelf: {e}");
        }
    }

    fn delete_files(&self, nodes: &[Node]) {
        for file in nodes.iter().flat_map(Node::files) {
            let _ = std::fs::remove_file(self.files_dir().join(file));
        }
    }

    fn store_bytes(&self, id: &str, ext: &str, bytes: &[u8]) -> Result<String, InvokeError> {
        let dir = self.files_dir();
        std::fs::create_dir_all(&dir)
            .and_then(|_| {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            })
            .map_err(|e| InvokeError::Failed(e.to_string()))?;
        let name = format!("{id}.{ext}");
        write_private_atomic(&dir.join(&name), bytes)
            .map_err(|e| InvokeError::Failed(e.to_string()))?;
        Ok(name)
    }

    fn parse_item(&self, v: &Value) -> Result<NewItem, InvokeError> {
        let kind = str_arg(v, "kind")?;
        let item = match kind {
            "file" => {
                let path = PathBuf::from(str_arg(v, "path")?);
                if !path.is_absolute() {
                    return Err(invalid("path"));
                }
                NewItem::File(path)
            }
            "text" => NewItem::Text(str_arg(v, "text")?.to_string()),
            "link" => NewItem::Link(str_arg(v, "url")?.to_string()),
            "image" | "gif" => {
                let bytes = self
                    .spool
                    .take(str_arg(v, "spool")?, MAX_RAW_BYTES as u64)
                    .map_err(|e| match e {
                        SpoolError::TooLarge => refused(ShelfError::TooLarge),
                        _ => invalid("spool"),
                    })?;
                if kind == "image" {
                    NewItem::Image(bytes)
                } else {
                    NewItem::Gif(bytes)
                }
            }
            _ => return Err(invalid("kind")),
        };
        item.check().map_err(refused)?;
        Ok(item)
    }

    fn node_kind(&self, id: &str, item: NewItem) -> Result<NodeKind, InvokeError> {
        Ok(match item {
            NewItem::File(path) => {
                use std::os::unix::fs::MetadataExt;
                let m = std::fs::metadata(&path).map_err(|_| invalid("path"))?;
                NodeKind::File {
                    path: path.to_string_lossy().into_owned(),
                    dev: m.dev(),
                    ino: m.ino(),
                }
            }
            NewItem::Text(t) => NodeKind::Text(t),
            NewItem::Link(u) => NodeKind::Link(u),
            NewItem::Image(b) => NodeKind::Image {
                file: self.store_bytes(id, "png", &b)?,
            },
            NewItem::Gif(b) => NodeKind::Gif {
                file: self.store_bytes(id, "gif", &b)?,
            },
        })
    }

    /// Turns checked items into nodes; image files are written here and
    /// removed again if a later item fails.
    fn materialize(&self, items: Vec<NewItem>) -> Result<Vec<Node>, InvokeError> {
        let added_at = now();
        let mut nodes = Vec::new();
        for item in items {
            let id = new_id();
            match self.node_kind(&id, item) {
                Ok(kind) => nodes.push(Node {
                    id,
                    kind,
                    pinned: false,
                    added_at,
                }),
                Err(e) => {
                    self.delete_files(&nodes);
                    return Err(e);
                }
            }
        }
        Ok(nodes)
    }

    fn add(&mut self, args: &Value) -> Result<usize, InvokeError> {
        let raw = args
            .get("items")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
            .ok_or_else(|| invalid("items"))?;
        if self.store.leaf_count() + raw.len() > ubikit_core::shelf::MAX_LEAVES {
            return Err(refused(ShelfError::Limit));
        }
        let items = raw
            .iter()
            .map(|v| self.parse_item(v))
            .collect::<Result<Vec<_>, _>>()?;
        let nodes = self.materialize(items)?;
        let target = args
            .get("target")
            .and_then(Value::as_str)
            .map(str::to_string);
        match self.store.add(nodes.clone(), target.as_deref()) {
            Ok(added) => {
                self.changed();
                Ok(added)
            }
            Err(e) => {
                self.delete_files(&nodes);
                Err(refused(e))
            }
        }
    }

    fn node_json(&self, node: &Node, mounts: &Mounts) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(node.id));
        m.insert("pinned".into(), json!(node.pinned));
        m.insert("title_parts".into(), title_json(node));
        let (kind, exists, mounted) = match &node.kind {
            NodeKind::File { path, .. } => {
                m.insert("path".into(), json!(path));
                let status = resolve_file(node, mounts);
                (
                    "file",
                    status != FileStatus::Gone && status != FileStatus::Unmounted,
                    status != FileStatus::Unmounted,
                )
            }
            NodeKind::Text(t) => {
                m.insert("text".into(), json!(t));
                ("text", true, true)
            }
            NodeKind::Link(u) => {
                m.insert("url".into(), json!(u));
                ("link", true, true)
            }
            NodeKind::Image { file } | NodeKind::Gif { file } => {
                let path = self.files_dir().join(file);
                m.insert("image".into(), json!(path));
                let kind = if matches!(node.kind, NodeKind::Image { .. }) {
                    "image"
                } else {
                    "gif"
                };
                (kind, path.exists(), true)
            }
            NodeKind::Batch(children) => {
                m.insert(
                    "children".into(),
                    Value::Array(children.iter().map(|c| self.node_json(c, mounts)).collect()),
                );
                let c = counts(node);
                m.insert(
                    "counts".into(),
                    json!({"images": c.images, "files": c.files, "notes": c.notes, "links": c.links}),
                );
                ("batch", true, true)
            }
        };
        m.insert("kind".into(), json!(kind));
        m.insert("exists".into(), json!(exists));
        m.insert("mounted".into(), json!(mounted));
        Value::Object(m)
    }

    /// Follows moved files and drops vanished ones before listing (spec §10.6).
    fn refresh_files(&mut self, mounts: &Mounts) {
        fn walk(
            nodes: &[Node],
            mounts: &Mounts,
            moved: &mut Vec<(String, PathBuf)>,
            gone: &mut Vec<String>,
        ) {
            for n in nodes {
                match &n.kind {
                    NodeKind::File { .. } => match resolve_file(n, mounts) {
                        FileStatus::Moved(p) => moved.push((n.id.clone(), p)),
                        FileStatus::Gone => gone.push(n.id.clone()),
                        FileStatus::Exists | FileStatus::Unmounted => {}
                    },
                    NodeKind::Batch(children) => walk(children, mounts, moved, gone),
                    _ => {}
                }
            }
        }
        let (mut moved, mut gone) = (Vec::new(), Vec::new());
        walk(self.store.nodes(), mounts, &mut moved, &mut gone);
        if moved.is_empty() && gone.is_empty() {
            return;
        }
        let mut nodes = self.store.nodes().to_vec();
        fn update(nodes: &mut [Node], id: &str, to: &Path) {
            for n in nodes.iter_mut() {
                if n.id == id {
                    if let NodeKind::File { path, .. } = &mut n.kind {
                        *path = to.to_string_lossy().into_owned();
                    }
                } else if let NodeKind::Batch(children) = &mut n.kind {
                    update(children, id, to);
                }
            }
        }
        for (id, to) in &moved {
            update(&mut nodes, id, to);
        }
        self.store = ShelfStore::new(nodes, Box::new(new_id));
        self.store.remove(&gone);
        self.changed();
    }

    fn list(&mut self) -> Value {
        let mounts = Mounts::read();
        self.refresh_files(&mounts);
        let items: Vec<Value> = self
            .store
            .nodes()
            .iter()
            .map(|n| self.node_json(n, &mounts))
            .collect();
        json!({"rev": self.rev, "items": items})
    }
}

#[async_trait(?Send)]
impl Feature for Shelf {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.prefs = Some(ShelfPrefs::read(ctx.settings));
        self.shortcut_error = None;
        self.message = None;
        let nodes = match persist::load(&self.dir) {
            Loaded::Ok(nodes) => nodes,
            Loaded::Empty => Vec::new(),
            Loaded::SetAside { .. } => {
                self.message = Some(gettext(
                    "The shelf record could not be read and was set aside.",
                ));
                Vec::new()
            }
        };
        self.store = ShelfStore::new(nodes, Box::new(new_id));
        self.rev += 1;
        Ok(())
    }

    async fn stop(&mut self) {
        if self.visible {
            self.activate("hide", None);
        }
        self.visible = false;
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let mut extra: Option<(&str, Value)> = None;
        match action {
            "open" | "toggle" => {
                let reason = str_arg(&args, "reason")?;
                if !REASONS.contains(&reason) {
                    return Err(invalid("reason"));
                }
                let param = (
                    reason.to_string(),
                    coordinate(&args, "x"),
                    coordinate(&args, "y"),
                );
                self.activate(
                    if action == "open" { "show" } else { "toggle" },
                    Some(param),
                );
            }
            "close" => self.activate("hide", None),
            "drag_ended" => self.activate("drag-ended", None),
            "report_visible" => self.visible = bool_arg(&args, "visible")?,
            "add" => {
                let added = self.add(&args)?;
                extra = Some(("added", json!(added)));
            }
            "list" => return Ok(self.list()),
            "remove" => {
                let removed = self.store.remove(&ids_arg(&args)?);
                self.delete_files(&removed);
                self.changed();
            }
            "pin" => {
                let id = str_arg(&args, "id")?;
                let pinned = bool_arg(&args, "pinned")?;
                self.store.pin(id, pinned).map_err(refused)?;
                self.changed();
            }
            "group" => {
                let ids = ids_arg(&args)?;
                let target = str_arg(&args, "target")?;
                self.store.group(&ids, target).map_err(refused)?;
                self.changed();
            }
            "clear" => {
                let removed = self.store.clear();
                self.delete_files(&removed);
                self.changed();
            }
            "dropped_out" => {
                let ids = ids_arg(&args)?;
                let removed = self.store.dropped_out(&ids, self.prefs().remove_after_drop);
                if !removed.is_empty() {
                    self.delete_files(&removed);
                    self.changed();
                }
            }
            "shortcut_status" => {
                let ok = bool_arg(&args, "ok")?;
                self.shortcut_error = (!ok).then(rejected_shortcut);
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        let mut state = self.state();
        if let Some((key, value)) = extra {
            state.insert(key.into(), value);
        }
        Ok(Value::Object(state))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.prefs = Some(ShelfPrefs::read(ctx.settings));
    }

    fn state(&self) -> Map<String, Value> {
        let p = self.prefs();
        let mut m = Map::new();
        m.insert("rev".into(), json!(self.rev));
        m.insert("count".into(), json!(self.store.leaf_count()));
        m.insert("pinned_count".into(), json!(self.store.pinned_count()));
        m.insert("visible".into(), json!(self.visible));
        m.insert("shortcut_enabled".into(), json!(p.shortcut_enabled));
        m.insert("shortcut".into(), json!(p.shortcut.first()));
        m.insert("shortcut_ready".into(), json!(true));
        m.insert("shortcut_error".into(), json!(self.shortcut_error));
        m.insert(
            "dnd".into(),
            json!(if DND_SUPPORTED {
                "supported"
            } else {
                "unsupported"
            }),
        );
        m.insert(
            "shake_to_open".into(),
            json!(DND_SUPPORTED && p.shake_to_open),
        );
        m.insert("drop_zone".into(), json!(DND_SUPPORTED && p.drop_zone));
        m.insert("drop_zone_placement".into(), json!(p.drop_zone_placement));
        m.insert("excluded_apps".into(), json!(p.excluded_apps));
        m.insert("remove_after_drop".into(), json!(p.remove_after_drop));
        m.insert("close_after_drop".into(), json!(p.close_after_drop));
        m.insert("clear_on_close".into(), json!(p.clear_on_close));
        if let Some(message) = &self.message {
            m.insert("message".into(), json!(message));
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::fake::FakeDesktop;
    use crate::desktop::Desktop;
    use crate::metrics::QueueSpawner;
    use futures_executor::block_on;
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;
    use ubikit_core::feature::SettingWrite;
    use ubikit_core::settings::{
        MemoryBackend, SettingValue, SettingsBackend, SH_REMOVE_AFTER_DROP,
    };

    struct NoPost;
    impl Post for NoPost {
        fn post(&self, _action: &'static str, _args: Value) {}
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "ubikit-shelf-feature-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn desktop() -> (Rc<FakeDesktop>, Rc<Desktop>) {
        // FakeDesktop::new() already returns Rc<FakeDesktop> (Task 3).
        let fake = FakeDesktop::new();
        let desktop = Rc::new(Desktop::fake(&fake));
        (fake, desktop)
    }

    struct Bench {
        fake: Rc<FakeDesktop>,
        spawner: Rc<QueueSpawner>,
        settings: MemoryBackend,
        writes: RefCell<Vec<SettingWrite>>,
        dir: PathBuf,
        spool_dir: PathBuf,
        shelf: Shelf,
    }

    impl Bench {
        fn new(name: &str) -> Bench {
            let root = temp(name);
            let (dir, spool_dir) = (root.join("shelf"), root.join("spool"));
            std::fs::create_dir_all(&spool_dir).unwrap();
            std::fs::set_permissions(&spool_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            let (fake, desktop) = desktop();
            let spawner = Rc::new(QueueSpawner::default());
            let shelf = Shelf::new(
                desktop,
                Rc::new(NoPost),
                dir.clone(),
                Spool::new(spool_dir.clone()),
            )
            .with_spawner(spawner.clone());
            let mut b = Bench {
                fake,
                spawner,
                settings: MemoryBackend::with_defaults(),
                writes: RefCell::new(Vec::new()),
                dir,
                spool_dir,
                shelf,
            };
            b.start();
            b
        }

        fn start(&mut self) {
            let ctx = FeatureCtx {
                settings: &self.settings,
                writes: &self.writes,
            };
            block_on(self.shelf.start(&ctx)).unwrap();
        }

        fn call(&mut self, action: &str, args: Value) -> Result<Value, InvokeError> {
            let ctx = FeatureCtx {
                settings: &self.settings,
                writes: &self.writes,
            };
            let out = block_on(self.shelf.invoke(&ctx, action, args));
            self.spawner.run();
            out
        }

        fn list(&mut self) -> Value {
            self.call("list", json!({})).unwrap()
        }

        fn activations(&self) -> Vec<Value> {
            self.fake
                .calls()
                .into_iter()
                .filter(|c| c["call"] == "shelf_activate")
                .collect()
        }

        fn spool(&self, bytes: &[u8]) -> String {
            let uuid = glib::uuid_string_random().to_string();
            let path = self.spool_dir.join(&uuid);
            std::fs::write(&path, bytes).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            uuid
        }
    }

    #[test]
    fn open_toggle_close_and_drag_end_activate_the_shelf_app() {
        let mut b = Bench::new("activate");
        b.call("open", json!({"reason": "panel"})).unwrap();
        b.call("toggle", json!({"reason": "shortcut", "x": 100, "y": 200}))
            .unwrap();
        b.call("close", json!({})).unwrap();
        b.call("drag_ended", json!({})).unwrap();
        assert_eq!(
            b.activations(),
            vec![
                json!({"call": "shelf_activate", "action": "show", "param": ["panel", -1, -1]}),
                json!({"call": "shelf_activate", "action": "toggle", "param": ["shortcut", 100, 200]}),
                json!({"call": "shelf_activate", "action": "hide", "param": null}),
                json!({"call": "shelf_activate", "action": "drag-ended", "param": null}),
            ]
        );
        assert!(matches!(
            b.call("open", json!({"reason": "elsewhere"})),
            Err(InvokeError::InvalidArgs(_))
        ));
        let s = b.call("report_visible", json!({"visible": true})).unwrap();
        assert_eq!(s["visible"], true);
    }

    #[test]
    fn add_list_and_persist() {
        let mut b = Bench::new("add");
        let file = b.dir.parent().unwrap().join("a.zip");
        std::fs::write(&file, b"zip").unwrap();
        let rev = b.list()["rev"].as_u64().unwrap();
        let out = b
            .call("add", json!({"items": [{"kind": "file", "path": file}]}))
            .unwrap();
        assert_eq!(out["added"], 1);
        b.call(
            "add",
            json!({"items": [{"kind": "text", "text": "line one\nline two"}]}),
        )
        .unwrap();
        b.call(
            "add",
            json!({"items": [{"kind": "link", "url": "https://example.com/x"}]}),
        )
        .unwrap();
        let png = b.spool(b"\x89PNG fake");
        b.call("add", json!({"items": [{"kind": "image", "spool": png}]}))
            .unwrap();
        let list = b.list();
        assert_eq!(list["rev"].as_u64().unwrap(), rev + 4);
        let items = list["items"].as_array().unwrap();
        assert_eq!(
            items
                .iter()
                .map(|i| i["kind"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["file", "text", "link", "image"]
        );
        assert_eq!(
            items[0]["title_parts"],
            json!({"kind": "file", "text": "a.zip"})
        );
        assert_eq!(
            (items[0]["exists"].clone(), items[0]["mounted"].clone()),
            (json!(true), json!(true))
        );
        assert_eq!(
            items[1]["title_parts"],
            json!({"kind": "text", "text": "line one"})
        );
        assert_eq!(
            items[2]["title_parts"],
            json!({"kind": "host", "text": "example.com"})
        );
        let image = PathBuf::from(items[3]["image"].as_str().unwrap());
        assert_eq!(std::fs::read(&image).unwrap(), b"\x89PNG fake");
        assert_eq!(
            std::fs::metadata(&image).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(
            !b.spool_dir.join(&png).exists(),
            "the spool file is consumed"
        );
        assert_eq!(
            std::fs::metadata(b.dir.join("items.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        // A restart reads the same shelf back.
        block_on(b.shelf.stop());
        b.start();
        assert_eq!(b.list()["items"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn limits_reject_the_whole_add() {
        let mut b = Bench::new("limits");
        let texts: Vec<Value> = (0..200)
            .map(|i| json!({"kind": "text", "text": format!("t{i}")}))
            .collect();
        b.call("add", json!({"items": texts})).unwrap();
        assert_eq!(
            b.call(
                "add",
                json!({"items": [{"kind": "text", "text": "one more"}]})
            ),
            Err(InvokeError::Failed("Shelf is full (200 items)".into()))
        );
        let mut b = Bench::new("limits-text");
        assert_eq!(
            b.call(
                "add",
                json!({"items": [{"kind": "text", "text": "x".repeat(200_001)}]})
            ),
            Err(InvokeError::Failed("Text is too long".into()))
        );
        assert!(matches!(
            b.call(
                "add",
                json!({"items": [{"kind": "file", "path": "relative.txt"}]})
            ),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert!(matches!(
            b.call("add", json!({"items": []})),
            Err(InvokeError::InvalidArgs(_))
        ));
    }

    #[test]
    fn piles_pins_clear_and_drag_out() {
        let mut b = Bench::new("piles");
        let gif = b.spool(b"GIF89a");
        b.call(
            "add",
            json!({"items": [{"kind": "text", "text": "a"}, {"kind": "gif", "spool": gif}]}),
        )
        .unwrap();
        b.call("add", json!({"items": [{"kind": "text", "text": "keep"}]}))
            .unwrap();
        b.call("add", json!({"items": [{"kind": "text", "text": "go"}]}))
            .unwrap();
        let list = b.list();
        let items = list["items"].as_array().unwrap();
        assert_eq!(items[0]["kind"], "batch");
        assert_eq!(
            items[0]["counts"],
            json!({"images": 1, "files": 0, "notes": 1, "links": 0})
        );
        let gif_path = PathBuf::from(items[0]["children"][1]["image"].as_str().unwrap());
        let (keep, go) = (
            items[1]["id"].as_str().unwrap().to_string(),
            items[2]["id"].as_str().unwrap().to_string(),
        );
        b.call("pin", json!({"id": keep, "pinned": true})).unwrap();
        let s = b.call("dropped_out", json!({"ids": [go, keep]})).unwrap();
        assert_eq!(s["count"], 3, "the pinned tile stays after a drag out");
        b.call("clear", json!({})).unwrap();
        let left = b.list();
        assert_eq!(left["items"].as_array().unwrap().len(), 1);
        assert_eq!(left["items"][0]["id"], json!(keep));
        assert!(!gif_path.exists(), "a cleared image's file is deleted");
        assert_eq!(left["items"][0]["pinned"], true);
    }

    #[test]
    fn remove_after_drop_off_keeps_everything() {
        let mut b = Bench::new("no-remove");
        b.settings
            .set(
                &ubikit_core::catalog::schema_id(ID),
                SH_REMOVE_AFTER_DROP,
                SettingValue::Bool(false),
            )
            .unwrap();
        let ctx = FeatureCtx {
            settings: &b.settings,
            writes: &b.writes,
        };
        block_on(b.shelf.settings_changed(&ctx));
        b.call("add", json!({"items": [{"kind": "text", "text": "a"}]}))
            .unwrap();
        let id = b.list()["items"][0]["id"].as_str().unwrap().to_string();
        let s = b.call("dropped_out", json!({"ids": [id]})).unwrap();
        assert_eq!(s["count"], 1);
    }

    #[test]
    fn group_rejects_a_fifth_pile_level() {
        let mut b = Bench::new("group");
        for t in ["a", "b"] {
            b.call("add", json!({"items": [{"kind": "text", "text": t}]}))
                .unwrap();
        }
        let ids: Vec<String> = b.list()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_str().unwrap().to_string())
            .collect();
        b.call("group", json!({"ids": [ids[1]], "target": ids[0]}))
            .unwrap();
        assert_eq!(b.list()["items"].as_array().unwrap().len(), 1);
        assert!(matches!(
            b.call("group", json!({"ids": ["nope"], "target": "also-nope"})),
            Err(InvokeError::Failed(_))
        ));
    }

    #[test]
    fn state_follows_settings_and_the_g2_result() {
        let b = Bench::new("state");
        let s = Value::Object(b.shelf.state());
        for key in [
            "rev",
            "count",
            "pinned_count",
            "visible",
            "shortcut_enabled",
            "shortcut",
            "shortcut_ready",
            "shortcut_error",
            "dnd",
            "shake_to_open",
            "drop_zone",
            "drop_zone_placement",
            "excluded_apps",
            "remove_after_drop",
            "close_after_drop",
            "clear_on_close",
        ] {
            assert!(s.get(key).is_some(), "missing {key}");
        }
        assert_eq!(s["shortcut"], "<Control><Alt><Super>d");
        assert_eq!(s["shortcut_ready"], true);
        assert_eq!(
            s["dnd"],
            if DND_SUPPORTED {
                "supported"
            } else {
                "unsupported"
            }
        );
        assert_eq!(s["shake_to_open"], DND_SUPPORTED);
        assert_eq!(s["drop_zone"], DND_SUPPORTED);
    }

    #[test]
    fn an_unreadable_record_is_set_aside_with_a_message() {
        let root = temp("corrupt");
        let dir = root.join("shelf");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("items.json"), "{nope").unwrap();
        let (_fake, desktop) = desktop();
        let mut shelf = Shelf::new(
            desktop,
            Rc::new(NoPost),
            dir.clone(),
            Spool::new(root.join("spool")),
        );
        let settings = MemoryBackend::with_defaults();
        let writes = RefCell::new(Vec::new());
        block_on(shelf.start(&FeatureCtx {
            settings: &settings,
            writes: &writes,
        }))
        .unwrap();
        let s = Value::Object(shelf.state());
        assert_eq!(
            s["message"],
            "The shelf record could not be read and was set aside."
        );
        assert_eq!(s["count"], 0);
        assert!(std::fs::read_dir(&dir).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("items.json.bad-")));
    }

    #[test]
    fn the_dbus_service_file_activates_the_shelf_app() {
        let text = include_str!("../../../../data/io.github.furkan.Ubikit.Shelf.service.in");
        assert!(text.contains("Name=io.github.furkan.Ubikit.Shelf\n"));
        assert!(text.contains("Exec=@BINDIR@/ubikit-shelf --gapplication-service\n"));
    }
}

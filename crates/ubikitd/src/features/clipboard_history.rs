// SPDX-License-Identifier: GPL-3.0-or-later
//! clipboard_history: the history store, limits, auto-clear and Super+V (§7, §15.1).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gettextrs::{gettext, ngettext};
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::clipboard::autoclear::{AutoClear, Trigger};
use ubikit_core::clipboard::batch::{build_batch, Batch};
use ubikit_core::clipboard::keybinding::{
    self, conflicts, load_snapshot, plan_apply, plan_restore, remove_snapshot, save_snapshot,
    LoadError, Plan, Snapshot,
};
use ubikit_core::clipboard::paste_rules::app_key;
use ubikit_core::clipboard::persist::{self, Loaded};
use ubikit_core::clipboard::prefs::{HistoryPrefs, MAX_WINDOW, MIN_WINDOW};
use ubikit_core::clipboard::preview::{color_value, list_preview, pretty_json, topbar_label};
use ubikit_core::clipboard::search::{highlight_segments, rank, tokens};
use ubikit_core::clipboard::store::{Content, HistoryStore, ImageMeta, Item, Recorded, StoreError};
use ubikit_core::clipboard::{SkipReason, MAX_PNG, MAX_RAW_IMAGE};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    MemoryBackend, SettingValue, CH_QUICK_PREVIEW, CH_SAVE_HISTORY, CH_WINDOW_HEIGHT,
    CH_WINDOW_WIDTH,
};

use super::args::{bool_arg, invalid, str_arg};
use super::output_switcher::rejected_shortcut;
use crate::desktop::images::{self, ImageError, ProcessedImage};
use crate::desktop::keybindings::recover_corrupt;
use crate::desktop::spool::{valid_name, Spool, SpoolError};
use crate::desktop::{Desktop, Post, SessionEvent, SessionWants, WatchHandle};
use crate::i18n::fill;
use crate::metrics::{GlibSpawner, Spawner, TickHandle};

pub const ID: &str = "clipboard_history";
pub const SAVE_DELAY: Duration = Duration::from_millis(250);
pub const LIST_DEFAULT: u64 = 50;
pub const LIST_MAX: u64 = 200;

type ImageResults = Rc<RefCell<HashMap<u64, Result<ProcessedImage, ImageError>>>>;

pub fn image_label(w: u32, h: u32) -> String {
    fill(&gettext("Image · {}×{}"), &[&w.to_string(), &h.to_string()])
}

pub fn files_label(n: usize) -> String {
    fill(
        &ngettext("{} file", "{} files", n as u32),
        &[&n.to_string()],
    )
}

fn unavailable() -> InvokeError {
    InvokeError::Failed(gettext("This item is no longer available."))
}

fn store_error(e: StoreError) -> InvokeError {
    match e {
        StoreError::NotFound | StoreError::Unavailable => unavailable(),
        StoreError::PinnedOverBudget => {
            InvokeError::Failed(gettext("Pinned items exceed the storage limit."))
        }
        StoreError::NotText => invalid("id"),
        StoreError::Empty | StoreError::TooLong => invalid("text"),
    }
}

fn str_list(args: &Value, name: &str) -> Result<Vec<String>, InvokeError> {
    args.get(name)
        .and_then(Value::as_array)
        .and_then(|a| {
            a.iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| invalid(name))
}

/// An optional count, clamped to `min..=max` (negative → `min`).
fn opt_count(
    args: &Value,
    name: &str,
    default: u64,
    min: u64,
    max: u64,
) -> Result<u64, InvokeError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => {
            if let Some(n) = v.as_u64() {
                Ok(n.clamp(min, max))
            } else if v.as_i64().is_some() {
                Ok(min)
            } else {
                Err(invalid(name))
            }
        }
    }
}

fn new_id() -> String {
    glib::uuid_string_random().to_string()
}

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// An image copy whose decoding is still running.
struct PendingImage {
    app_id: Option<String>,
    copied_at: f64,
    /// `copies` and `wipes` when the copy was made: a newer copy, a clear
    /// or a cleared history in between makes the result late.
    copies: u64,
    wipes: u64,
}

pub struct ClipboardHistory {
    desktop: Rc<Desktop>,
    post: Rc<dyn Post>,
    spawner: Rc<dyn Spawner>,
    dir: PathBuf,
    spool: Spool,
    snapshot_path: PathBuf,
    prefs: HistoryPrefs,
    store: HistoryStore,
    running: bool,
    rev: u64,
    latest: Option<Content>,
    autoclear: AutoClear,
    clear_seq: u64,
    /// The highest `clear_seq` a Shell reported as done (`cleared`). The
    /// extension is disabled while the screen is locked, so a lock clear
    /// is usually requested while no Shell side is listening (§7.7).
    cleared_seq: u64,
    delay_timer: Option<TickHandle>,
    delay_token: u64,
    session: Option<(SessionWants, WatchHandle)>,
    save_timer: Option<TickHandle>,
    dirty: bool,
    message: Option<String>,
    shortcut_error: Option<String>,
    takeover_error: Option<String>,
    shortcut_ready: bool,
    takeover: Option<Snapshot>,
    results: ImageResults,
    pending: HashMap<u64, PendingImage>,
    next_job: u64,
    /// Clipboard changes seen: every record, use and auto-clear.
    copies: u64,
    /// `clear_unpinned` calls.
    wipes: u64,
}

impl ClipboardHistory {
    /// `data_dir` is `~/.local/share/ubikit/clipboard`.
    pub fn new(desktop: Rc<Desktop>, post: Rc<dyn Post>, data_dir: PathBuf, spool: Spool) -> Self {
        let now = desktop.clock.now();
        ClipboardHistory {
            desktop,
            post,
            spawner: Rc::new(GlibSpawner),
            dir: data_dir,
            spool,
            snapshot_path: keybinding::snapshot_path(),
            prefs: HistoryPrefs::read(&MemoryBackend::with_defaults()),
            store: HistoryStore::default(),
            running: false,
            rev: 0,
            latest: None,
            autoclear: AutoClear::new(now),
            clear_seq: 0,
            cleared_seq: 0,
            delay_timer: None,
            delay_token: 0,
            session: None,
            save_timer: None,
            dirty: false,
            message: None,
            shortcut_error: None,
            takeover_error: None,
            shortcut_ready: false,
            takeover: None,
            results: Rc::default(),
            pending: HashMap::new(),
            next_job: 0,
            copies: 0,
            wipes: 0,
        }
    }

    #[cfg(test)]
    pub fn with_snapshot_path(mut self, path: PathBuf) -> Self {
        self.snapshot_path = path;
        self
    }

    #[cfg(test)]
    pub fn with_spawner(mut self, spawner: Rc<dyn Spawner>) -> Self {
        self.spawner = spawner;
        self
    }

    fn images_dir(&self) -> PathBuf {
        self.dir.join(persist::IMAGES)
    }

    fn now(&self) -> f64 {
        self.desktop.clock.now()
    }

    // --- saving (§14.1: coalesced 250 ms, flushed on stop) ---

    fn changed(&mut self) {
        self.rev += 1;
        self.schedule_save();
    }

    fn schedule_save(&mut self) {
        self.dirty = true;
        if self.save_timer.is_none() {
            let post = self.post.clone();
            self.save_timer = Some(self.desktop.timers.once(
                SAVE_DELAY,
                Box::new(move || post.post("_save_done", json!({}))),
            ));
        }
    }

    fn save_now(&mut self) {
        self.save_timer = None;
        if !self.dirty {
            return;
        }
        match persist::save(&self.dir, self.store.items()) {
            Ok(()) => {
                self.dirty = false;
                persist::sweep_images(&self.dir, self.store.items());
                if self.message.is_some() {
                    self.message = None;
                }
            }
            Err(e) => {
                // Kept in memory; the next change tries again.
                tracing::warn!("cannot save the clipboard history: {}", e.kind());
                self.message = Some(fill(
                    &gettext("The clipboard history could not be saved: {}"),
                    &[&e.to_string()],
                ));
            }
        }
    }

    // --- auto-clear (§7.7) ---

    fn reschedule_delay(&mut self) {
        self.delay_timer = None;
        if !self.running {
            return;
        }
        let Some(deadline) = self.autoclear.deadline(&self.prefs.auto_clear) else {
            return;
        };
        self.delay_token += 1;
        let token = self.delay_token;
        let wait = (deadline - self.now()).max(0.0);
        let post = self.post.clone();
        self.delay_timer = Some(self.desktop.timers.once(
            Duration::from_secs_f64(wait),
            Box::new(move || post.post("_autoclear", json!({"token": token}))),
        ));
    }

    fn sync_session(&mut self) {
        let a = self.prefs.auto_clear;
        // Waking up re-checks the delay against the wall clock.
        let wants = SessionWants {
            sleep: a.sleep || a.delay,
            lock: a.lock,
            screen: a.screen_off,
        };
        if !self.running || !wants.any() {
            self.session = None;
            return;
        }
        if self.session.as_ref().is_some_and(|(w, _)| *w == wants) {
            return;
        }
        let post = self.post.clone();
        let handle = self.desktop.session.watch(
            wants,
            Rc::new(move |e: SessionEvent| post.post("_session", json!({"event": e.as_str()}))),
        );
        self.session = Some((wants, handle));
    }

    fn trigger(&mut self, t: Trigger) {
        let now = self.now();
        if self.autoclear.on_trigger(t, now, &self.prefs.auto_clear) {
            self.clear_seq += 1;
            self.copies += 1;
            self.autoclear.cleared(now);
            self.latest = None;
        }
        self.reschedule_delay();
    }

    // --- Super+V takeover (§7.8) ---

    fn sync_takeover(&mut self) {
        let kb = self.desktop.keybindings.clone();
        let wanted = self.prefs.shortcut.clone();
        let want = self.running && self.prefs.shortcut_enabled;
        let failed = |e: String| fill(&gettext("Could not change the GNOME shortcut: {}"), &[&e]);
        let (snapshot, corrupt) = match load_snapshot(&self.snapshot_path) {
            Ok(s) => (s, false),
            Err(LoadError::Unreadable(e)) => {
                // Without the snapshot neither taking nor giving back is
                // safe: leave GNOME's binding alone until it reads again.
                tracing::warn!("cannot read the keybinding takeover snapshot: {e}");
                self.takeover_error = Some(failed(e));
                self.shortcut_ready = false;
                return;
            }
            Err(LoadError::Corrupt) => (None, true),
        };
        let current = match kb.get() {
            Ok(c) => c,
            Err(e) => {
                // No GNOME keybindings: nothing to take over.
                tracing::debug!("toggle-message-tray unavailable: {e}");
                self.takeover = None;
                self.takeover_error = None;
                self.shortcut_ready = want;
                return;
            }
        };
        // §20: Super+V comes back first; the file is set aside only after
        // that worked, then a takeover starts afresh with a new snapshot.
        let current = if corrupt {
            match recover_corrupt(&*kb, &self.snapshot_path) {
                Ok(value) => value,
                Err(e) => {
                    self.takeover_error = Some(failed(e));
                    self.takeover = None;
                    self.shortcut_ready = false;
                    return;
                }
            }
        } else {
            current
        };
        let moved_away = snapshot.as_ref().is_some_and(|s| {
            conflicts(&s.removed, &wanted).is_empty() && conflicts(&current, &wanted).is_empty()
        });
        if !want || moved_away {
            if let Some(s) = snapshot {
                let value = plan_restore(&current, &s);
                if value != current {
                    if let Err(e) = kb.set(&value) {
                        self.takeover_error = Some(failed(e));
                        self.takeover = Some(s);
                        self.shortcut_ready = false;
                        return;
                    }
                }
                remove_snapshot(&self.snapshot_path);
            }
            self.takeover = None;
            self.takeover_error = None;
            self.shortcut_ready = want;
            return;
        }
        let first = snapshot.is_none();
        match plan_apply(&current, &wanted, snapshot.as_ref()) {
            Plan::Nothing => {
                self.takeover = snapshot;
                self.takeover_error = None;
                self.shortcut_ready = true;
            }
            Plan::Write {
                value,
                snapshot: next,
            } => {
                if let Some(next) = &next {
                    if let Err(e) = save_snapshot(&self.snapshot_path, next) {
                        self.takeover_error = Some(failed(e.to_string()));
                        self.shortcut_ready = false;
                        return;
                    }
                }
                if let Err(e) = kb.set(&value) {
                    self.takeover_error = Some(failed(e));
                    self.shortcut_ready = false;
                    return;
                }
                self.takeover = next.or(snapshot);
                self.takeover_error = None;
                self.shortcut_ready = true;
                if first {
                    self.notify_takeover();
                }
            }
        }
    }

    fn notify_takeover(&self) {
        let notifier = self.desktop.notifier.clone();
        let title = gettext("Super+V now opens clipboard history");
        let body = gettext(
            "Use Super+M for the GNOME notification list. Super+V goes back to GNOME when Ubikit clipboard history is removed.",
        );
        self.spawner.spawn(Box::pin(async move {
            if let Err(e) = notifier.notify_actions(&title, &body, &[]).await {
                tracing::warn!("cannot show the Super+V notification: {e}");
            }
        }));
    }

    // --- recording (§7.2, §15.1) ---

    /// `newest`: no newer copy or clear happened since this copy, so it is
    /// what the clipboard holds now (`latest`).
    fn after_record(&mut self, recorded: Recorded, newest: bool) -> Value {
        let (outcome, reason, id) = match &recorded {
            Recorded::Added(id) => ("added", None, Some(id.clone())),
            Recorded::Updated(id) => ("updated", None, Some(id.clone())),
            Recorded::Skipped(r) => ("skipped", Some(r.as_str()), None),
        };
        match &id {
            Some(id) => {
                if newest {
                    self.latest = self.store.find(id).map(|i| i.content.clone());
                }
                self.store.retain(self.prefs.limit);
                self.changed();
            }
            None if newest => self.latest = None,
            None => {}
        }
        self.reschedule_delay();
        let mut m = self.state();
        m.insert("outcome".into(), json!(outcome));
        if let Some(r) = reason {
            m.insert("reason".into(), json!(r));
        }
        if let Some(id) = id {
            m.insert("id".into(), json!(id));
        }
        Value::Object(m)
    }

    fn record(&mut self, args: &Value) -> Result<Value, InvokeError> {
        let kind = str_arg(args, "kind")?;
        let app_id = match args.get("app_id") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(app_key(s)).filter(|k| !k.is_empty()),
            Some(_) => return Err(invalid("app_id")),
        };
        let now = self.now();
        let recorded = match kind {
            "skip" => {
                let reason =
                    SkipReason::parse(str_arg(args, "reason")?).ok_or_else(|| invalid("reason"))?;
                Recorded::Skipped(reason)
            }
            "text" => {
                let text = str_arg(args, "text")?.to_string();
                self.store
                    .record(Content::Text(text), app_id, now, new_id, &self.prefs)
            }
            "files" => {
                let paths = str_list(args, "paths")?;
                self.store
                    .record(Content::Files(paths), app_id, now, new_id, &self.prefs)
            }
            "image" => {
                let spool = str_arg(args, "spool")?;
                if !valid_name(spool) {
                    return Err(invalid("spool"));
                }
                let mime = str_arg(args, "mime")?.to_string();
                self.copies += 1;
                self.autoclear.on_change(now);
                self.start_image(spool, mime, app_id, now);
                self.reschedule_delay();
                let mut m = self.state();
                m.insert("outcome".into(), json!("pending"));
                return Ok(Value::Object(m));
            }
            _ => return Err(invalid("kind")),
        };
        // Every copy, skipped or not, restarts the auto-clear delay.
        self.copies += 1;
        self.autoclear.on_change(now);
        Ok(self.after_record(recorded, true))
    }

    fn start_image(&mut self, uuid: &str, mime: String, app_id: Option<String>, now: f64) {
        self.next_job += 1;
        let job = self.next_job;
        self.pending.insert(
            job,
            PendingImage {
                app_id,
                copied_at: now,
                copies: self.copies,
                wipes: self.wipes,
            },
        );
        let dir = self.spool.dir().to_path_buf();
        let uuid = uuid.to_string();
        let (results, post) = (self.results.clone(), self.post.clone());
        self.spawner.spawn(Box::pin(async move {
            let taken =
                gio::spawn_blocking(move || Spool::new(dir).take(&uuid, MAX_RAW_IMAGE)).await;
            let result = match taken {
                Ok(Ok(bytes)) => images::process_blocking(bytes, mime, MAX_PNG).await,
                Ok(Err(SpoolError::TooLarge)) => Err(ImageError::TooLarge),
                _ => Err(ImageError::Undecodable),
            };
            results.borrow_mut().insert(job, result);
            post.post("_image_ready", json!({"job": job}));
        }));
    }

    /// Results of jobs from before a stop are never recorded.
    fn drop_image_jobs(&mut self) {
        self.pending.clear();
        self.results.borrow_mut().clear();
    }

    fn image_ready(&mut self, args: &Value) -> Result<Value, InvokeError> {
        let job = args
            .get("job")
            .and_then(Value::as_u64)
            .ok_or_else(|| invalid("job"))?;
        let result = self.results.borrow_mut().remove(&job);
        let (Some(result), Some(copy)) = (result, self.pending.remove(&job)) else {
            return Ok(Value::Object(self.state()));
        };
        if copy.wipes != self.wipes {
            // The history was cleared after this copy: it goes too.
            return Ok(Value::Object(self.state()));
        }
        // Newer copies landed meanwhile: this one goes below them by its
        // copy time and leaves `latest` alone.
        let newest = copy.copies == self.copies;
        let (app_id, copied_at) = (copy.app_id, copy.copied_at);
        let recorded = match result {
            Ok(img) => {
                let id = new_id();
                let meta = ImageMeta {
                    file: format!("{id}.png"),
                    thumb: format!("{id}.thumb.png"),
                    sha256: img.sha256.clone(),
                    width: img.width,
                    height: img.height,
                };
                let content = Content::Image(meta.clone());
                let r = if newest {
                    self.store
                        .record(content, app_id, copied_at, || id.clone(), &self.prefs)
                } else {
                    self.store
                        .record_late(content, app_id, copied_at, || id.clone(), &self.prefs)
                };
                if r == Recorded::Added(id.clone()) {
                    let dir = self.images_dir();
                    let written = persist::write_private_atomic(&dir.join(&meta.file), &img.png)
                        .and_then(|()| {
                            persist::write_private_atomic(&dir.join(&meta.thumb), &img.thumb_png)
                        });
                    if let Err(e) = written {
                        self.store.delete(std::slice::from_ref(&id));
                        self.message = Some(fill(
                            &gettext("The clipboard history could not be saved: {}"),
                            &[&e.to_string()],
                        ));
                        Recorded::Skipped(SkipReason::Unsupported)
                    } else {
                        r
                    }
                } else {
                    r
                }
            }
            Err(ImageError::TooLarge) => Recorded::Skipped(SkipReason::TooLarge),
            Err(ImageError::Undecodable) => Recorded::Skipped(SkipReason::Unsupported),
        };
        Ok(self.after_record(recorded, newest))
    }

    // --- reading (§15.1.1) ---

    fn list_item(&self, item: &Item, toks: &[String]) -> Value {
        let mut v = json!({
            "id": item.id,
            "kind": item.content.kind().as_str(),
            "pinned": item.pinned,
            "copied_at": item.copied_at,
            "app_id": item.app_id,
        });
        match &item.content {
            Content::Text(t) => {
                let p = list_preview(t);
                v["preview"] = json!(highlight_segments(&p.text, toks));
                v["lines"] = json!(p.lines);
                v["chars"] = json!(p.chars);
                v["color"] = json!(color_value(t));
            }
            Content::Image(m) => {
                v["image"] = json!({
                    "thumb": self.images_dir().join(&m.thumb),
                    "width": m.width,
                    "height": m.height,
                });
            }
            Content::Files(paths) => {
                let missing = paths.iter().filter(|p| !Path::new(p).exists()).count();
                let names: Vec<&str> = paths.iter().map(|p| base_name(p)).collect();
                v["files"] = json!({"count": paths.len(), "names": names, "missing": missing});
            }
        }
        v
    }

    fn list(&self, args: &Value) -> Result<Value, InvokeError> {
        let query = match args.get("query") {
            None | Some(Value::Null) => "",
            Some(Value::String(q)) => q.as_str(),
            Some(_) => return Err(invalid("query")),
        };
        let offset = opt_count(args, "offset", 0, 0, u64::MAX)? as usize;
        let limit = opt_count(args, "limit", LIST_DEFAULT, 1, LIST_MAX)? as usize;
        let order = rank(self.store.items(), query, &image_label);
        let toks = tokens(query);
        let items: Vec<Value> = order
            .iter()
            .skip(offset)
            .take(limit)
            .map(|&i| self.list_item(&self.store.items()[i], &toks))
            .collect();
        Ok(json!({"rev": self.rev, "total": order.len(), "items": items}))
    }

    fn get(&self, args: &Value) -> Result<Value, InvokeError> {
        let id = str_arg(args, "id")?;
        let item = self.store.find(id).ok_or_else(unavailable)?;
        let full = match &item.content {
            Content::Text(t) => {
                json!({"id": item.id, "kind": "text", "text": t, "json": pretty_json(t)})
            }
            Content::Image(m) => json!({
                "id": item.id, "kind": "image",
                "path": self.images_dir().join(&m.file), "width": m.width, "height": m.height,
            }),
            Content::Files(paths) => json!({
                "id": item.id, "kind": "files", "paths": paths,
                "exists": paths.iter().map(|p| Path::new(p).exists()).collect::<Vec<_>>(),
            }),
        };
        Ok(json!({"item": full}))
    }

    fn use_items(&mut self, args: &Value) -> Result<Value, InvokeError> {
        let ids = str_list(args, "ids")?;
        if ids.is_empty() {
            return Err(invalid("ids"));
        }
        let found: Vec<Item> = ids
            .iter()
            .map(|id| self.store.find(id).cloned())
            .collect::<Option<_>>()
            .ok_or_else(unavailable)?;
        let images = self.images_dir();
        let all_exist = |paths: &[String]| paths.iter().all(|p| Path::new(p).exists());
        let (payload, latest) = match found.as_slice() {
            [only] => match &only.content {
                Content::Text(t) => (json!({"kind": "text", "text": t}), only.content.clone()),
                Content::Image(m) => {
                    let path = images.join(&m.file);
                    if !path.exists() {
                        return Err(unavailable());
                    }
                    (json!({"kind": "image", "path": path}), only.content.clone())
                }
                Content::Files(p) => {
                    if !all_exist(p) {
                        return Err(unavailable());
                    }
                    (json!({"kind": "files", "paths": p}), only.content.clone())
                }
            },
            many => match build_batch(many, &|m: &ImageMeta| {
                std::fs::read(images.join(&m.file)).ok()
            }) {
                Batch::Files(paths) => {
                    if !all_exist(&paths) {
                        return Err(unavailable());
                    }
                    (
                        json!({"kind": "files", "paths": paths}),
                        Content::Files(paths),
                    )
                }
                Batch::Mixed(p) => (
                    json!({"kind": "batch", "text": p.text, "html": p.html, "skipped_images": p.skipped_images}),
                    Content::Text(p.text.clone()),
                ),
            },
        };
        let now = self.now();
        self.store.use_items(&ids, now).map_err(store_error)?;
        self.latest = Some(latest);
        self.copies += 1;
        // The pasted content now sits on the clipboard: a new delay.
        self.autoclear.on_change(now);
        self.changed();
        self.reschedule_delay();
        let mut m = self.state();
        m.insert("payload".into(), payload);
        Ok(Value::Object(m))
    }

    fn read_prefs(&mut self, ctx: &FeatureCtx<'_>) -> HistoryPrefs {
        std::mem::replace(&mut self.prefs, HistoryPrefs::read(ctx.settings))
    }
}

#[async_trait(?Send)]
impl Feature for ClipboardHistory {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.read_prefs(ctx);
        self.running = true;
        self.message = None;
        self.store = match persist::load(&self.dir) {
            Loaded::Ok(items) => HistoryStore::new(items),
            Loaded::Empty => HistoryStore::default(),
            Loaded::SetAside { .. } => {
                self.message = Some(gettext(
                    "The clipboard history could not be read and was set aside.",
                ));
                HistoryStore::default()
            }
        };
        self.spool.sweep();
        persist::sweep_images(&self.dir, self.store.items());
        if !self.store.retain(self.prefs.limit).is_empty() {
            self.schedule_save();
        }
        self.autoclear = AutoClear::new(self.now());
        self.sync_session();
        self.reschedule_delay();
        self.sync_takeover();
        Ok(())
    }

    async fn stop(&mut self) {
        self.running = false;
        self.save_now();
        self.delay_timer = None;
        self.session = None;
        self.drop_image_jobs();
        self.sync_takeover();
        self.shortcut_ready = false;
    }

    /// The service stops: flush, but keep Super+V (D30).
    async fn shutdown(&mut self) {
        self.running = false;
        self.save_now();
        self.delay_timer = None;
        self.session = None;
        self.drop_image_jobs();
        self.shortcut_ready = false;
    }

    async fn invoke(
        &mut self,
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let schema = schema_id(ID);
        match action {
            "record" => return self.record(&args),
            "_image_ready" => return self.image_ready(&args),
            "list" => return self.list(&args),
            "get" => return self.get(&args),
            "use" => return self.use_items(&args),
            "pin" => {
                let id = str_arg(&args, "id")?;
                let pinned = bool_arg(&args, "pinned")?;
                self.store.pin(id, pinned).map_err(store_error)?;
                self.changed();
            }
            "move" => {
                let id = str_arg(&args, "id")?;
                let delta = match args.get("delta").and_then(Value::as_i64) {
                    Some(d @ (-1 | 1)) => d as i32,
                    _ => return Err(invalid("delta")),
                };
                self.store.move_item(id, delta).map_err(store_error)?;
                self.changed();
            }
            "delete" => {
                let ids = str_list(&args, "ids")?;
                if self.store.delete(&ids) > 0 {
                    self.changed();
                }
            }
            "edit" => {
                let id = str_arg(&args, "id")?;
                let text = str_arg(&args, "text")?;
                self.store.edit(id, text).map_err(store_error)?;
                self.changed();
            }
            "clear_unpinned" => {
                self.wipes += 1;
                let removed = self.store.clear_unpinned();
                if removed > 0 {
                    self.changed();
                }
                let mut m = self.state();
                m.insert("removed".into(), json!(removed));
                return Ok(Value::Object(m));
            }
            "set_recording" => {
                let value = bool_arg(&args, "value")?;
                self.prefs.save_history = value;
                ctx.set(&schema, CH_SAVE_HISTORY, SettingValue::Bool(value));
            }
            "set_option" => {
                let value = bool_arg(&args, "value")?;
                match str_arg(&args, "name")? {
                    "quick_preview" => {
                        self.prefs.quick_preview = value;
                        ctx.set(&schema, CH_QUICK_PREVIEW, SettingValue::Bool(value));
                    }
                    _ => return Err(invalid("name")),
                }
            }
            "set_window_size" => {
                if args.get("width").is_none_or(Value::is_null) {
                    return Err(invalid("width"));
                }
                if args.get("height").is_none_or(Value::is_null) {
                    return Err(invalid("height"));
                }
                let width = opt_count(&args, "width", 0, 0, u64::MAX)?;
                let height = opt_count(&args, "height", 0, 0, u64::MAX)?;
                let width = width.clamp(u64::from(MIN_WINDOW.0), u64::from(MAX_WINDOW)) as u32;
                let height = height.clamp(u64::from(MIN_WINDOW.1), u64::from(MAX_WINDOW)) as u32;
                self.prefs.window = (width, height);
                ctx.set(&schema, CH_WINDOW_WIDTH, SettingValue::U32(width));
                ctx.set(&schema, CH_WINDOW_HEIGHT, SettingValue::U32(height));
            }
            "cleared" => {
                let seq = args
                    .get("seq")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| invalid("seq"))?;
                if seq >= self.clear_seq {
                    self.latest = None;
                }
                self.cleared_seq = self.cleared_seq.max(seq.min(self.clear_seq));
            }
            "shortcut_status" => {
                let ok = bool_arg(&args, "ok")?;
                self.shortcut_error = (!ok).then(rejected_shortcut);
            }
            "_save_done" => self.save_now(),
            "_autoclear" => {
                if args.get("token").and_then(Value::as_u64) == Some(self.delay_token) {
                    self.trigger(Trigger::Delay);
                }
            }
            "_session" => {
                let event = args
                    .get("event")
                    .and_then(Value::as_str)
                    .and_then(SessionEvent::parse)
                    .ok_or_else(|| invalid("event"))?;
                match event {
                    SessionEvent::Sleep => self.trigger(Trigger::Sleep),
                    SessionEvent::Resume => self.trigger(Trigger::Resume),
                    SessionEvent::Lock => self.trigger(Trigger::Lock),
                    SessionEvent::ScreenOff => self.trigger(Trigger::ScreenOff),
                    SessionEvent::Unlock | SessionEvent::ScreenOn => {}
                }
            }
            "_takeover" => self.sync_takeover(),
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        let old = self.read_prefs(ctx);
        if old.limit != self.prefs.limit && !self.store.retain(self.prefs.limit).is_empty() {
            self.changed();
        }
        if !old.auto_clear.delay && self.prefs.auto_clear.delay {
            // Turning the delay on gives the current content a full delay.
            self.autoclear.on_change(self.now());
        }
        if old.auto_clear != self.prefs.auto_clear {
            self.sync_session();
            self.reschedule_delay();
        }
        if old.shortcut != self.prefs.shortcut
            || old.shortcut_enabled != self.prefs.shortcut_enabled
        {
            self.sync_takeover();
        }
    }

    fn state(&self) -> Map<String, Value> {
        let p = &self.prefs;
        let (pinned, recent) = self.store.counts();
        let (width, height) = p.effective_window();
        let latest = if p.topbar_preview {
            self.latest.as_ref().map(|c| {
                json!({
                    "kind": c.kind().as_str(),
                    "label": topbar_label(c, p.topbar_preview_length, &image_label, &files_label),
                })
            })
        } else {
            None
        };
        let takeover = self
            .takeover
            .as_ref()
            .map(|s| json!({"active": true, "removed": s.removed, "remaining": s.applied}));
        let a = p.auto_clear;
        let mut m = Map::new();
        m.insert("recording".into(), json!(p.save_history));
        m.insert("limit".into(), json!(p.limit));
        m.insert("skip_sensitive".into(), json!(p.skip_sensitive));
        m.insert("include_images_files".into(), json!(p.include_images_files));
        m.insert("ignored_apps".into(), json!(p.ignored_apps));
        m.insert("counts".into(), json!({"pinned": pinned, "recent": recent}));
        m.insert("rev".into(), json!(self.rev));
        m.insert("latest".into(), json!(latest));
        m.insert("topbar_preview".into(), json!(p.topbar_preview));
        m.insert("show_in_panel".into(), json!(p.show_in_panel));
        m.insert("quick_preview".into(), json!(p.quick_preview));
        m.insert("window".into(), json!({"width": width, "height": height}));
        m.insert("shortcut_enabled".into(), json!(p.shortcut_enabled));
        m.insert("shortcut".into(), json!(p.shortcut));
        m.insert("shortcut_ready".into(), json!(self.shortcut_ready));
        m.insert(
            "shortcut_error".into(),
            json!(self
                .takeover_error
                .as_ref()
                .or(self.shortcut_error.as_ref())),
        );
        m.insert("takeover".into(), json!(takeover));
        m.insert("clear_seq".into(), json!(self.clear_seq));
        m.insert(
            "clear_pending".into(),
            json!(self.clear_seq > self.cleared_seq),
        );
        m.insert(
            "auto_clear".into(),
            json!({"delay": a.delay, "seconds": a.seconds, "sleep": a.sleep,
                   "screen_off": a.screen_off, "lock": a.lock}),
        );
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
    use crate::desktop::keybindings::Flaky;
    use crate::desktop::{ForeignKeybindings, RecordingPost};
    use futures_executor::block_on;
    use futures_util::future::LocalBoxFuture;
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use ubikit_core::feature::SettingWrite;
    use ubikit_core::settings::{
        MemoryBackend, SettingsBackend, CH_AUTO_CLEAR_DELAY, CH_AUTO_CLEAR_ON_LOCK, CH_LIMIT,
        CH_SHORTCUT, CH_TOPBAR_PREVIEW,
    };

    /// Runs spawned futures on a private main context, so gio's blocking
    /// pool can hand results back (image decoding).
    #[derive(Default)]
    struct TestSpawner(RefCell<VecDeque<LocalBoxFuture<'static, ()>>>);

    impl Spawner for TestSpawner {
        fn spawn(&self, fut: LocalBoxFuture<'static, ()>) {
            self.0.borrow_mut().push_back(fut);
        }
    }

    impl TestSpawner {
        fn run(&self) {
            loop {
                let next = self.0.borrow_mut().pop_front();
                let Some(fut) = next else { break };
                let ctx = glib::MainContext::new();
                ctx.with_thread_default(|| ctx.block_on(fut)).unwrap();
            }
        }
    }

    struct Bench {
        root: PathBuf,
        fake: Rc<FakeDesktop>,
        post: Rc<RecordingPost>,
        spawner: Rc<TestSpawner>,
        settings: MemoryBackend,
        writes: RefCell<Vec<SettingWrite>>,
        f: ClipboardHistory,
    }

    fn root(name: &str) -> PathBuf {
        let r = std::env::temp_dir().join(format!("ubikit-hist-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        std::fs::create_dir_all(r.join("spool")).unwrap();
        std::fs::set_permissions(r.join("spool"), std::fs::Permissions::from_mode(0o700)).unwrap();
        r
    }

    impl Bench {
        fn new(name: &str) -> Bench {
            Bench::open(
                root(name),
                FakeDesktop::new(),
                MemoryBackend::with_defaults(),
            )
        }

        fn open(root: PathBuf, fake: Rc<FakeDesktop>, settings: MemoryBackend) -> Bench {
            Bench::open_with(root, fake, settings, None)
        }

        /// `kb` replaces the fake's GNOME keybindings port.
        fn open_with(
            root: PathBuf,
            fake: Rc<FakeDesktop>,
            settings: MemoryBackend,
            kb: Option<Rc<dyn ForeignKeybindings>>,
        ) -> Bench {
            let post = Rc::new(RecordingPost::default());
            let spawner = Rc::new(TestSpawner::default());
            let mut desktop = Desktop::fake(&fake);
            if let Some(kb) = kb {
                desktop.keybindings = kb;
            }
            let f = ClipboardHistory::new(
                Rc::new(desktop),
                post.clone(),
                root.join("data/clipboard"),
                Spool::new(root.join("spool")),
            )
            .with_snapshot_path(root.join("state/keybinding-takeover.json"))
            .with_spawner(spawner.clone());
            let mut b = Bench {
                root,
                fake,
                post,
                spawner,
                settings,
                writes: RefCell::new(Vec::new()),
                f,
            };
            let Bench {
                settings,
                writes,
                f,
                ..
            } = &mut b;
            block_on(f.start(&FeatureCtx { settings, writes })).unwrap();
            b
        }

        fn call(&mut self, action: &str, args: Value) -> Result<Value, InvokeError> {
            let result = {
                let Bench {
                    settings,
                    writes,
                    f,
                    ..
                } = self;
                block_on(f.invoke(&FeatureCtx { settings, writes }, action, args))
            };
            for w in self.writes.take() {
                self.settings.set(&w.schema, &w.key, w.value).unwrap();
            }
            result
        }

        fn ok(&mut self, action: &str, args: Value) -> Value {
            self.call(action, args).unwrap()
        }

        /// Runs spawned work and delivers posted internal actions, like the
        /// service's message loop.
        fn pump(&mut self) {
            loop {
                self.spawner.run();
                let posts = self.post.take();
                if posts.is_empty() {
                    break;
                }
                for (action, args) in posts {
                    self.call(action, args).unwrap();
                }
            }
        }

        fn advance(&mut self, ms: u64) {
            self.fake.advance_ms(ms);
            self.pump();
        }

        fn set(&mut self, key: &str, value: SettingValue) {
            self.settings.set(&schema_id(ID), key, value).unwrap();
            let Bench {
                settings,
                writes,
                f,
                ..
            } = self;
            block_on(f.settings_changed(&FeatureCtx { settings, writes }));
            self.pump();
        }

        fn state(&self) -> Value {
            Value::Object(self.f.state())
        }

        fn dir(&self) -> PathBuf {
            self.root.join("data/clipboard")
        }

        fn text(&mut self, text: &str) -> Value {
            self.ok("record", json!({"kind": "text", "text": text}))
        }
    }

    #[test]
    fn start_takes_super_v_from_gnome_once() {
        let mut b = Bench::new("takeover");
        b.pump();
        let calls = b.fake.calls();
        assert_eq!(
            calls[0],
            json!({"call": "keybindings_set", "value": ["<Super>m"]})
        );
        assert_eq!(calls[1]["call"], "notify");
        assert_eq!(calls[1]["title"], "Super+V now opens clipboard history");
        let s = b.state();
        assert_eq!(s["shortcut_ready"], true);
        assert_eq!(
            s["takeover"],
            json!({"active": true, "removed": ["<Super>v"], "remaining": ["<Super>m"]})
        );
        let snap = b.root.join("state/keybinding-takeover.json");
        assert_eq!(std::fs::metadata(&snap).unwrap().mode() & 0o777, 0o600);

        // A restart (crash or shutdown) finds the snapshot: no write, no notification.
        let fake = b.fake.clone();
        let Bench { root, .. } = b;
        let mut again = Bench::open(root, fake, MemoryBackend::with_defaults());
        again.pump();
        assert!(again.fake.calls().is_empty());
        assert_eq!(again.state()["takeover"]["active"], true);
    }

    #[test]
    fn stop_gives_super_v_back_and_shutdown_keeps_it() {
        let mut b = Bench::new("giveback");
        b.pump();
        b.fake.calls();
        block_on(b.f.shutdown());
        assert!(b.fake.calls().is_empty(), "shutdown does not give back");
        let fake = b.fake.clone();
        let Bench { root, .. } = b;
        let mut b = Bench::open(root, fake, MemoryBackend::with_defaults());
        block_on(b.f.stop());
        assert_eq!(
            b.fake.calls(),
            vec![json!({"call": "keybindings_set", "value": ["<Super>v", "<Super>m"]})]
        );
        assert!(!b.root.join("state/keybinding-takeover.json").exists());
    }

    fn snapshot_file(root: &Path) -> PathBuf {
        root.join("state/keybinding-takeover.json")
    }

    fn set_aside_count(root: &Path) -> usize {
        std::fs::read_dir(root.join("state"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".bad-"))
            .count()
    }

    #[test]
    fn a_corrupt_snapshot_gives_super_v_back_before_a_new_takeover() {
        let r = root("corrupt");
        let fake = FakeDesktop::new();
        fake.apply(&json!({"op": "desk_keybindings", "value": ["<Super>m"]}))
            .unwrap();
        std::fs::create_dir_all(r.join("state")).unwrap();
        std::fs::write(snapshot_file(&r), "{").unwrap();
        let mut b = Bench::open(r, fake, MemoryBackend::with_defaults());
        b.pump();
        let calls = b.fake.calls();
        assert_eq!(
            calls[0],
            json!({"call": "keybindings_set", "value": ["<Super>v", "<Super>m"]})
        );
        assert_eq!(
            calls[1],
            json!({"call": "keybindings_set", "value": ["<Super>m"]})
        );
        assert_eq!(set_aside_count(&b.root), 1);
        let snap = load_snapshot(&snapshot_file(&b.root)).unwrap().unwrap();
        assert_eq!(snap.original, vec!["<Super>v", "<Super>m"]);
        let s = b.state();
        assert_eq!(s["shortcut_ready"], true);
        assert_eq!(s["shortcut_error"], Value::Null);
    }

    #[test]
    fn a_corrupt_snapshot_is_kept_while_super_v_cannot_come_back() {
        let r = root("corrupt-locked");
        std::fs::create_dir_all(r.join("state")).unwrap();
        std::fs::write(snapshot_file(&r), "{").unwrap();
        let kb = Rc::new(Flaky::new(&["<Super>m"], true));
        let mut b = Bench::open_with(
            r,
            FakeDesktop::new(),
            MemoryBackend::with_defaults(),
            Some(kb.clone()),
        );
        b.pump();
        assert_eq!(*kb.value.borrow(), vec!["<Super>m"]);
        assert!(snapshot_file(&b.root).exists());
        assert_eq!(set_aside_count(&b.root), 0);
        let s = b.state();
        assert_eq!(s["shortcut_ready"], false);
        assert!(s["shortcut_error"].is_string(), "{s:?}");
        // GNOME takes writes again: giving back now works and sets it aside.
        kb.locked.set(false);
        block_on(b.f.stop());
        assert_eq!(*kb.value.borrow(), vec!["<Super>v", "<Super>m"]);
        assert!(!snapshot_file(&b.root).exists());
        assert_eq!(set_aside_count(&b.root), 1);
    }

    #[test]
    fn an_unreadable_snapshot_leaves_gnome_alone() {
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("skipped: root reads mode 000 files");
            return;
        }
        let r = root("eacces");
        let fake = FakeDesktop::new();
        fake.apply(&json!({"op": "desk_keybindings", "value": ["<Super>m"]}))
            .unwrap();
        let snap = Snapshot {
            version: 1,
            schema: keybinding::SCHEMA.into(),
            key: keybinding::KEY.into(),
            original: vec!["<Super>v".into(), "<Super>m".into()],
            applied: vec!["<Super>m".into()],
            removed: vec!["<Super>v".into()],
        };
        save_snapshot(&snapshot_file(&r), &snap).unwrap();
        std::fs::set_permissions(snapshot_file(&r), std::fs::Permissions::from_mode(0o000))
            .unwrap();
        let mut b = Bench::open(r, fake, MemoryBackend::with_defaults());
        b.pump();
        assert!(b.fake.calls().is_empty(), "no takeover, no write");
        let s = b.state();
        assert_eq!(s["shortcut_ready"], false);
        assert!(s["shortcut_error"].is_string(), "{s:?}");
        block_on(b.f.stop());
        assert!(b.fake.calls().is_empty(), "no blind give-back either");
        assert!(snapshot_file(&b.root).exists());
        assert_eq!(set_aside_count(&b.root), 0);
        // Readable again: the next start finds the takeover as it was.
        std::fs::set_permissions(
            snapshot_file(&b.root),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        let fake = b.fake.clone();
        let Bench { root, .. } = b;
        let mut b = Bench::open(root, fake, MemoryBackend::with_defaults());
        b.pump();
        assert!(b.fake.calls().is_empty());
        assert_eq!(b.state()["takeover"]["active"], true);
        assert_eq!(b.state()["shortcut_ready"], true);
    }

    #[test]
    fn moving_the_shortcut_onto_super_m_takes_that_and_gives_super_v_back() {
        let mut b = Bench::new("onto-m");
        b.pump();
        b.fake.calls();
        b.set(CH_SHORTCUT, SettingValue::StrList(vec!["<Super>m".into()]));
        assert_eq!(
            b.fake.calls(),
            vec![json!({"call": "keybindings_set", "value": ["<Super>v"]})]
        );
        let snap = load_snapshot(&snapshot_file(&b.root)).unwrap().unwrap();
        assert_eq!(snap.original, vec!["<Super>v", "<Super>m"]);
        assert_eq!(snap.removed, vec!["<Super>m"]);
    }

    #[test]
    fn changing_the_shortcut_away_gives_super_v_back() {
        let mut b = Bench::new("away");
        b.pump();
        b.fake.calls();
        b.set(
            CH_SHORTCUT,
            SettingValue::StrList(vec!["<Control><Alt><Super>v".into()]),
        );
        assert_eq!(
            b.fake.calls(),
            vec![json!({"call": "keybindings_set", "value": ["<Super>v", "<Super>m"]})]
        );
        assert_eq!(b.state()["takeover"], Value::Null);
        assert_eq!(b.state()["shortcut_ready"], true);
    }

    fn png(w: i32, h: i32) -> Vec<u8> {
        let p = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, w, h).unwrap();
        p.fill(0x3366ccff);
        p.save_to_bufferv("png", &[]).unwrap()
    }

    fn spool_file(b: &Bench, bytes: &[u8]) -> String {
        let uuid = glib::uuid_string_random().to_string();
        std::fs::write(b.root.join("spool").join(&uuid), bytes).unwrap();
        uuid
    }

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().mode() & 0o777
    }

    #[test]
    fn text_is_recorded_listed_and_used() {
        let mut b = Bench::new("text");
        let r = b.ok(
            "record",
            json!({"kind": "text", "text": "  Merhaba dünya ", "app_id": "org.gnome.TextEditor.desktop"}),
        );
        assert_eq!(r["outcome"], "added");
        let id = r["id"].as_str().unwrap().to_string();
        assert_eq!(r["rev"], 1);
        assert_eq!(r["counts"], json!({"pinned": 0, "recent": 1}));
        let again = b.text("Merhaba dünya");
        assert_eq!(
            (again["outcome"].clone(), again["id"].clone()),
            (json!("updated"), json!(id))
        );
        let secret = b.text("password: abc");
        assert_eq!(
            (secret["outcome"].clone(), secret["reason"].clone()),
            (json!("skipped"), json!("sensitive"))
        );
        let list = b.ok("list", json!({}));
        assert_eq!(list["total"], 1);
        assert_eq!(
            list["items"][0],
            json!({"id": id, "kind": "text", "pinned": false, "copied_at": list["items"][0]["copied_at"],
                   "app_id": "org.gnome.texteditor", "preview": [{"t": "Merhaba dünya", "m": false}],
                   "lines": 1, "chars": 13, "color": null})
        );
        let found = b.ok("list", json!({"query": "DÜNYA"}));
        assert_eq!(
            found["items"][0]["preview"],
            json!([{"t": "Merhaba ", "m": false}, {"t": "dünya", "m": true}])
        );
        assert_eq!(b.ok("list", json!({"query": "kedi"}))["total"], 0);
        assert_eq!(
            b.ok("get", json!({"id": id}))["item"],
            json!({"id": id, "kind": "text", "text": "Merhaba dünya", "json": null})
        );
        assert_eq!(
            b.ok("use", json!({"ids": [id]}))["payload"],
            json!({"kind": "text", "text": "Merhaba dünya"})
        );
    }

    #[test]
    fn json_text_and_colours_get_previews() {
        let mut b = Bench::new("json");
        let id = b.text("{\"a\":1}")["id"].as_str().unwrap().to_string();
        assert_eq!(
            b.ok("get", json!({"id": id}))["item"]["json"],
            "{\n  \"a\": 1\n}"
        );
        b.text("#fff");
        assert_eq!(b.ok("list", json!({}))["items"][0]["color"], "#FFFFFF");
    }

    #[test]
    fn files_are_paths_and_missing_files_cannot_be_used() {
        let mut b = Bench::new("files");
        let file = b.root.join("rapor.pdf");
        std::fs::write(&file, b"x").unwrap();
        let path = file.to_string_lossy().into_owned();
        let id = b.ok("record", json!({"kind": "files", "paths": [path]}))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let list = b.ok("list", json!({}));
        assert_eq!(
            list["items"][0]["files"],
            json!({"count": 1, "names": ["rapor.pdf"], "missing": 0})
        );
        assert_eq!(
            b.ok("get", json!({"id": id}))["item"]["exists"],
            json!([true])
        );
        assert_eq!(
            b.ok("use", json!({"ids": [id]}))["payload"],
            json!({"kind": "files", "paths": [path]})
        );
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            b.call("use", json!({"ids": [id]})),
            Err(InvokeError::Failed(
                "This item is no longer available.".into()
            ))
        );
        assert_eq!(b.ok("list", json!({}))["items"][0]["files"]["missing"], 1);
    }

    #[test]
    fn batches_join_texts_and_skip_missing_images() {
        let mut b = Bench::new("batch");
        let one = b.text("one")["id"].as_str().unwrap().to_string();
        let two = b.text("two")["id"].as_str().unwrap().to_string();
        let payload = b.ok("use", json!({"ids": [two, one]}))["payload"].clone();
        assert_eq!(
            payload,
            json!({"kind": "batch", "text": "two\none", "html": null, "skipped_images": 0})
        );
    }

    #[test]
    fn images_go_through_the_spool_into_private_files() {
        let mut b = Bench::new("images");
        let uuid = spool_file(&b, &png(640, 480));
        let r = b.ok(
            "record",
            json!({"kind": "image", "spool": uuid, "mime": "image/png", "app_id": "org.gnome.Screenshot"}),
        );
        assert_eq!(r["outcome"], "pending");
        b.pump();
        assert!(
            !b.root.join("spool").join(&uuid).exists(),
            "the spool file is gone"
        );
        let list = b.ok("list", json!({}));
        let item = &list["items"][0];
        assert_eq!(item["kind"], "image");
        assert_eq!(item["image"]["width"], 640);
        assert_eq!(item["image"]["height"], 480);
        let thumb = PathBuf::from(item["image"]["thumb"].as_str().unwrap());
        assert!(thumb.starts_with(b.dir().join("images")));
        assert_eq!(mode(&thumb), 0o600);
        assert_eq!(mode(&b.dir().join("images")), 0o700);
        let id = item["id"].as_str().unwrap().to_string();
        let payload = b.ok("use", json!({"ids": [id]}))["payload"].clone();
        assert_eq!(payload["kind"], "image");
        assert!(PathBuf::from(payload["path"].as_str().unwrap()).exists());
        // The same image again updates the item; no new file is written.
        let again = spool_file(&b, &png(640, 480));
        b.ok(
            "record",
            json!({"kind": "image", "spool": again, "mime": "image/png"}),
        );
        b.pump();
        assert_eq!(b.state()["counts"]["recent"], 1);
        assert_eq!(
            std::fs::read_dir(b.dir().join("images")).unwrap().count(),
            2
        );
        // Undecodable data is skipped; a bad spool name is refused.
        let junk = spool_file(&b, b"not an image");
        b.ok(
            "record",
            json!({"kind": "image", "spool": junk, "mime": "image/png"}),
        );
        b.pump();
        assert_eq!(b.state()["counts"]["recent"], 1);
        assert!(matches!(
            b.call(
                "record",
                json!({"kind": "image", "spool": "../x", "mime": "image/png"})
            ),
            Err(InvokeError::InvalidArgs(_))
        ));
    }

    #[test]
    fn saves_are_coalesced_private_and_flushed_on_stop() {
        let mut b = Bench::new("save");
        b.text("one");
        b.text("two");
        b.text("three");
        let file = b.dir().join("history.json");
        b.advance(249);
        assert!(!file.exists());
        b.advance(1);
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(doc["items"].as_array().unwrap().len(), 3);
        assert_eq!(doc["items"][0]["text"], "three");
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&b.dir()), 0o700);
        b.text("four");
        block_on(b.f.stop());
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(doc["items"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn a_smaller_limit_trims_at_once_and_a_reload_keeps_the_order() {
        let mut b = Bench::new("limit");
        for i in 0..25 {
            b.text(&format!("item {i}"));
        }
        assert_eq!(b.state()["counts"]["recent"], 25);
        b.set(CH_LIMIT, SettingValue::U32(20));
        assert_eq!(b.state()["counts"]["recent"], 20);
        b.set(CH_LIMIT, SettingValue::U32(7));
        assert_eq!(b.state()["limit"], 50, "7 is not one of the choices");
        b.advance(250);
        let fake = b.fake.clone();
        let Bench { root, .. } = b;
        let b = Bench::open(root, fake, MemoryBackend::with_defaults());
        let list = b.f.list(&json!({})).unwrap();
        assert_eq!(list["total"], 20);
        assert_eq!(list["items"][0]["preview"][0]["t"], "item 24");
    }

    #[test]
    fn the_delay_clears_on_the_wall_clock_and_triggers_do_not_repeat() {
        let mut b = Bench::new("autoclear");
        b.set(CH_AUTO_CLEAR_DELAY, SettingValue::Bool(true));
        b.text("hello there");
        b.advance(19_000);
        assert_eq!(b.state()["clear_seq"], 0);
        b.advance(1_000);
        assert_eq!(b.state()["clear_seq"], 1);
        b.set(CH_AUTO_CLEAR_ON_LOCK, SettingValue::Bool(true));
        b.fake
            .apply(&json!({"op": "desk_session", "event": "lock"}))
            .unwrap();
        b.pump();
        assert_eq!(
            b.state()["clear_seq"],
            1,
            "nothing was copied since the last clear"
        );
        b.ok("record", json!({"kind": "skip", "reason": "concealed"}));
        b.fake
            .apply(&json!({"op": "desk_session", "event": "lock"}))
            .unwrap();
        b.pump();
        assert_eq!(
            b.state()["clear_seq"],
            2,
            "a skipped copy is still a change"
        );
        b.ok("cleared", json!({"seq": 1}));
        b.ok("cleared", json!({"seq": 2}));
        assert_eq!(b.state()["latest"], Value::Null);
    }

    #[test]
    fn a_clear_stays_pending_until_the_shell_acknowledges_it() {
        let mut b = Bench::new("pending");
        assert_eq!(b.state()["clear_pending"], false, "nothing to clear yet");
        b.set(CH_AUTO_CLEAR_ON_LOCK, SettingValue::Bool(true));
        b.text("hello there");
        let lock = json!({"op": "desk_session", "event": "lock"});
        b.fake.apply(&lock).unwrap();
        b.pump();
        assert_eq!(b.state()["clear_seq"], 1);
        assert_eq!(
            b.state()["clear_pending"],
            true,
            "the Shell may be locked and away"
        );
        b.ok("cleared", json!({"seq": 0}));
        assert_eq!(
            b.state()["clear_pending"],
            true,
            "an older clear does not count"
        );
        b.ok("cleared", json!({"seq": 1}));
        assert_eq!(b.state()["clear_pending"], false);
        b.text("again");
        b.fake.apply(&lock).unwrap();
        b.pump();
        assert_eq!(b.state()["clear_seq"], 2);
        assert_eq!(b.state()["clear_pending"], true);
        b.ok("cleared", json!({"seq": 7}));
        assert_eq!(b.state()["clear_pending"], false);
    }

    #[test]
    fn waking_up_after_the_deadline_clears_at_once() {
        let mut b = Bench::new("resume");
        b.set(CH_AUTO_CLEAR_DELAY, SettingValue::Bool(true));
        b.text("hello there");
        // The machine slept an hour: the wall clock jumps and no timer ran.
        let wall = b.fake.snapshot_json()["wall"].as_f64().unwrap();
        b.fake
            .apply(&json!({"op": "desk_wall", "unix": wall + 3600.0}))
            .unwrap();
        b.fake
            .apply(&json!({"op": "desk_session", "event": "resume"}))
            .unwrap();
        b.pump();
        assert_eq!(b.state()["clear_seq"], 1);
    }

    #[test]
    fn pins_moves_edits_deletes_and_their_errors() {
        let mut b = Bench::new("edit");
        let a = b.text("alpha")["id"].as_str().unwrap().to_string();
        let c = b.text("charlie")["id"].as_str().unwrap().to_string();
        let r = b.ok("pin", json!({"id": a, "pinned": true}));
        assert_eq!(r["counts"], json!({"pinned": 1, "recent": 1}));
        b.ok("move", json!({"id": c, "delta": -1}));
        b.ok("edit", json!({"id": c, "text": " charlie 2 "}));
        let list = b.ok("list", json!({}));
        assert_eq!(list["items"][0]["id"], json!(a));
        assert_eq!(list["items"][1]["preview"][0]["t"], "charlie 2");
        assert!(matches!(
            b.call("edit", json!({"id": c, "text": "  "})),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert!(matches!(
            b.call("move", json!({"id": c, "delta": 2})),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert_eq!(
            b.call("pin", json!({"id": "nope", "pinned": true})),
            Err(InvokeError::Failed(
                "This item is no longer available.".into()
            ))
        );
        assert_eq!(b.ok("clear_unpinned", json!({}))["removed"], 1);
        assert_eq!(
            b.ok("delete", json!({"ids": [a]}))["counts"],
            json!({"pinned": 0, "recent": 0})
        );
    }

    #[test]
    fn panel_actions_write_settings_through_the_runtime() {
        let mut b = Bench::new("settings");
        let schema = schema_id(ID);
        assert_eq!(
            b.ok("set_recording", json!({"value": false}))["recording"],
            false
        );
        assert_eq!(
            b.settings.get(&schema, CH_SAVE_HISTORY),
            Some(SettingValue::Bool(false))
        );
        assert_eq!(b.text("x y z")["reason"], "paused");
        b.ok(
            "set_option",
            json!({"name": "quick_preview", "value": true}),
        );
        assert_eq!(
            b.settings.get(&schema, CH_QUICK_PREVIEW),
            Some(SettingValue::Bool(true))
        );
        assert!(matches!(
            b.call("set_option", json!({"name": "nope", "value": true})),
            Err(InvokeError::InvalidArgs(_))
        ));
        let r = b.ok("set_window_size", json!({"width": 100, "height": 9000}));
        assert_eq!(r["window"], json!({"width": 560, "height": 4096}));
        assert_eq!(
            b.settings.get(&schema, CH_WINDOW_WIDTH),
            Some(SettingValue::U32(560))
        );
        assert!(matches!(
            b.call("set_window_size", json!({"width": 600})),
            Err(InvokeError::InvalidArgs(_))
        ));
    }

    #[test]
    fn a_broken_history_is_set_aside() {
        let r = root("broken");
        std::fs::create_dir_all(r.join("data/clipboard")).unwrap();
        std::fs::write(r.join("data/clipboard/history.json"), "{").unwrap();
        let b = Bench::open(r, FakeDesktop::new(), MemoryBackend::with_defaults());
        assert_eq!(
            b.state()["message"],
            "The clipboard history could not be read and was set aside."
        );
        assert_eq!(b.state()["counts"], json!({"pinned": 0, "recent": 0}));
    }

    #[test]
    fn the_top_bar_label_follows_the_latest_copy() {
        let mut b = Bench::new("latest");
        b.text("Merhaba dünya, bu bir deneme");
        assert_eq!(b.state()["latest"], Value::Null, "off by default");
        b.set(CH_TOPBAR_PREVIEW, SettingValue::Bool(true));
        assert_eq!(
            b.state()["latest"],
            json!({"kind": "text", "label": "Merhaba dünya, bu bi…"})
        );
        b.ok("record", json!({"kind": "skip", "reason": "concealed"}));
        assert_eq!(b.state()["latest"], Value::Null);
    }

    #[test]
    fn shortcut_rejections_and_bad_arguments() {
        let mut b = Bench::new("args");
        let r = b.ok("shortcut_status", json!({"ok": false}));
        assert_eq!(r["shortcut_error"], rejected_shortcut());
        assert_eq!(
            b.ok("shortcut_status", json!({"ok": true}))["shortcut_error"],
            Value::Null
        );
        for args in [
            json!({"kind": "video"}),
            json!({"kind": "skip", "reason": "nope"}),
            json!({"kind": "text"}),
            json!({"kind": "files", "paths": [1]}),
            json!({"kind": "text", "text": "x", "app_id": 5}),
        ] {
            assert!(matches!(
                b.call("record", args),
                Err(InvokeError::InvalidArgs(_))
            ));
        }
        assert_eq!(
            b.call("nope", json!({})),
            Err(InvokeError::UnknownAction("nope".into()))
        );
    }

    #[test]
    fn lists_are_paged_and_clamped() {
        let mut b = Bench::new("pages");
        b.set(CH_LIMIT, SettingValue::U32(100));
        for i in 0..60 {
            b.text(&format!("entry {i}"));
        }
        let page = b.ok("list", json!({}));
        assert_eq!(page["total"], 60);
        assert_eq!(page["items"].as_array().unwrap().len(), 50);
        assert_eq!(
            b.ok("list", json!({"offset": 50}))["items"]
                .as_array()
                .unwrap()
                .len(),
            10
        );
        assert_eq!(
            b.ok("list", json!({"limit": 500}))["items"]
                .as_array()
                .unwrap()
                .len(),
            60
        );
        assert_eq!(
            b.ok("list", json!({"limit": 0}))["items"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    fn image_files(b: &Bench) -> usize {
        std::fs::read_dir(b.dir().join("images")).map_or(0, |d| d.count())
    }

    #[test]
    fn a_late_image_goes_below_newer_copies_and_keeps_their_label() {
        let mut b = Bench::new("late-image");
        b.set(CH_TOPBAR_PREVIEW, SettingValue::Bool(true));
        let uuid = spool_file(&b, &png(64, 48));
        b.ok(
            "record",
            json!({"kind": "image", "spool": uuid, "mime": "image/png"}),
        );
        // The text is copied while the image is still being decoded.
        b.fake.advance_ms(1_000);
        let text = b.text("copied after the image")["id"].clone();
        b.pump();
        let list = b.ok("list", json!({}));
        assert_eq!(list["total"], 2);
        assert_eq!(list["items"][0]["id"], text);
        assert_eq!(list["items"][1]["kind"], "image");
        let (image_at, text_at) = (
            list["items"][1]["copied_at"].as_f64().unwrap(),
            list["items"][0]["copied_at"].as_f64().unwrap(),
        );
        assert_eq!(text_at - image_at, 1.0);
        assert_eq!(
            b.state()["latest"],
            json!({"kind": "text", "label": "copied after the ima…"})
        );
        // Alone, an image still lands on top and becomes the latest copy.
        let again = spool_file(&b, &png(32, 16));
        b.ok(
            "record",
            json!({"kind": "image", "spool": again, "mime": "image/png"}),
        );
        b.pump();
        assert_eq!(b.ok("list", json!({}))["items"][0]["image"]["width"], 32);
        assert_eq!(b.state()["latest"]["kind"], "image");
    }

    #[test]
    fn a_late_image_does_not_bring_back_a_cleared_label() {
        let mut b = Bench::new("late-clear");
        b.set(CH_TOPBAR_PREVIEW, SettingValue::Bool(true));
        b.set(CH_AUTO_CLEAR_ON_LOCK, SettingValue::Bool(true));
        let uuid = spool_file(&b, &png(64, 48));
        b.ok(
            "record",
            json!({"kind": "image", "spool": uuid, "mime": "image/png"}),
        );
        b.fake
            .apply(&json!({"op": "desk_session", "event": "lock"}))
            .unwrap();
        b.pump();
        let s = b.state();
        assert_eq!(s["clear_seq"], 1);
        assert_eq!(s["latest"], Value::Null);
        // Auto-clear leaves the history alone: the image is still recorded.
        assert_eq!(s["counts"]["recent"], 1);
    }

    #[test]
    fn a_late_image_after_clearing_the_history_is_dropped() {
        let mut b = Bench::new("late-wipe");
        b.set(CH_TOPBAR_PREVIEW, SettingValue::Bool(true));
        b.text("older");
        let uuid = spool_file(&b, &png(64, 48));
        b.ok(
            "record",
            json!({"kind": "image", "spool": uuid, "mime": "image/png"}),
        );
        assert_eq!(b.ok("clear_unpinned", json!({}))["removed"], 1);
        b.pump();
        assert_eq!(b.state()["counts"], json!({"pinned": 0, "recent": 0}));
        assert_eq!(image_files(&b), 0);
        assert!(!b.root.join("spool").join(&uuid).exists());
    }

    #[test]
    fn stopping_drops_images_still_being_decoded() {
        let mut b = Bench::new("late-stop");
        let uuid = spool_file(&b, &png(64, 48));
        b.ok(
            "record",
            json!({"kind": "image", "spool": uuid, "mime": "image/png"}),
        );
        block_on(b.f.stop());
        let Bench {
            settings,
            writes,
            f,
            ..
        } = &mut b;
        block_on(f.start(&FeatureCtx { settings, writes })).unwrap();
        b.pump();
        assert_eq!(b.state()["counts"]["recent"], 0);
        assert_eq!(image_files(&b), 0);
    }

    #[test]
    fn shutdown_flushes_a_pending_save() {
        let mut b = Bench::new("shutdown-save");
        b.text("one");
        block_on(b.f.shutdown());
        let file = b.dir().join("history.json");
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(doc["items"][0]["text"], "one");
    }

    #[test]
    fn a_null_window_size_is_refused() {
        let mut b = Bench::new("null-size");
        for args in [
            json!({"width": null, "height": 600}),
            json!({"width": 600, "height": null}),
        ] {
            assert!(matches!(
                b.call("set_window_size", args),
                Err(InvokeError::InvalidArgs(_))
            ));
        }
    }
}

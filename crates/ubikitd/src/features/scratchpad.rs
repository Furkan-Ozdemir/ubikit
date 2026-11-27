// SPDX-License-Identifier: GPL-3.0-or-later
//! scratchpad: the notes store and ubikit-scratchpad activation (Phase 6
//! spec §10.2, §10.6, §13.4).
//!
//! The daemon is the only writer of pads.json (D16). Every change bumps
//! `rev` and, when the serialized document differs from what is on disk,
//! becomes the pending write; one write job at a time takes the latest
//! pending bytes and reports through `_saved`. A file that cannot be read
//! is never written or set aside on its own (D17, D38). Note text and pad
//! names never reach the logs or the state (§16); the text is only in the
//! `load` reply.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::{gettext, ngettext};
use serde_json::{json, Map, Value};
use ubikit_core::clipboard::persist::{
    ensure_private_dir, read_private, write_private_atomic, PrivateRead,
};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::scratchpad::persist::{self, Loaded, WriteError};
use ubikit_core::scratchpad::{retention, Document, PadError, ScratchpadPrefs, MAX_PADS};

use super::args::{bool_arg, i64_arg, invalid, str_arg};
use super::output_switcher::rejected_shortcut;
use crate::desktop::{Desktop, Post, SCRATCHPAD_APP_ID};
use crate::i18n::fill;
use crate::metrics::{GlibSpawner, Spawner};

pub const ID: &str = "scratchpad";
const GEOMETRY_FILE: &str = "scratchpad-geometry.json";
const GEOMETRY_MAX_BYTES: u64 = 4096;

fn new_id() -> String {
    glib::uuid_string_random().to_string()
}

/// The default pad name, stored in the language of the moment (§10.5).
fn name_template() -> String {
    gettext("Scratchpad %d")
}

fn unreadable_refusal() -> InvokeError {
    InvokeError::Failed(gettext(
        "Your notes could not be opened. They were left unchanged.",
    ))
}

fn save_failed_text() -> String {
    gettext("Your notes could not be saved. Copy them elsewhere before quitting.")
}

/// pads.json no longer holds what this service read or wrote (final review
/// R3): memory is never written over it; "Try again" reads it and the
/// window merges what it holds.
fn changed_text() -> String {
    gettext("The notes file changed outside Ubikit. Try again to merge.")
}

fn save_message(conflict: bool) -> String {
    if conflict {
        changed_text()
    } else {
        save_failed_text()
    }
}

fn refused(e: PadError) -> InvokeError {
    match e {
        PadError::Full => InvokeError::Failed(
            ngettext(
                "You can keep up to %d scratchpad.",
                "You can keep up to %d scratchpads.",
                MAX_PADS as u32,
            )
            .replace("%d", &MAX_PADS.to_string()),
        ),
        PadError::LastPad => InvokeError::Failed(gettext("The last scratchpad can't be closed.")),
        PadError::TooLarge => InvokeError::Failed(gettext(
            "This note is too large; the last change was not saved.",
        )),
        PadError::EmptyName => invalid("name"),
        PadError::UnknownId => invalid("id"),
        PadError::NotPermutation => invalid("ids"),
    }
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

/// pads.json with the data root (`~/.local/share/ubikit`) made private too.
/// `known`: what the file held when this service last read or wrote it
/// (`None`: no file); a file changed underneath is left as it is (R3).
fn write_notes(dir: &Path, bytes: &[u8], known: Option<&[u8]>) -> Result<(), WriteError> {
    if let Some(root) = dir.parent() {
        ensure_private_dir(root).map_err(WriteError::Io)?;
    }
    persist::write_checked(dir, bytes, known)?;
    tracing::debug!("scratchpad written: {} bytes", bytes.len());
    Ok(())
}

fn log_write_error(e: &WriteError) {
    match e {
        WriteError::Changed => {
            tracing::warn!("the scratchpad file changed outside this service; not written")
        }
        WriteError::Io(e) => tracing::warn!("cannot write the scratchpad: {:?}", e.kind()),
    }
}

/// The last window frame the extension reported (§10.2, D36).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Geometry {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    monitor: u32,
}

impl Geometry {
    /// Sizes are clamped to 280–8192 × 220–8192 (§13.4).
    fn clamped(x: i64, y: i64, width: i64, height: i64, monitor: i64) -> Geometry {
        let int = |v: i64| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        Geometry {
            x: int(x),
            y: int(y),
            width: width.clamp(280, 8192) as u32,
            height: height.clamp(220, 8192) as u32,
            monitor: monitor.clamp(0, i32::MAX as i64) as u32,
        }
    }

    fn from_args(v: &Value) -> Result<Geometry, InvokeError> {
        Ok(Geometry::clamped(
            i64_arg(v, "x")?,
            i64_arg(v, "y")?,
            i64_arg(v, "width")?,
            i64_arg(v, "height")?,
            i64_arg(v, "monitor")?,
        ))
    }

    fn to_json(self) -> Value {
        json!({"x": self.x, "y": self.y, "width": self.width, "height": self.height,
               "monitor": self.monitor})
    }

    /// A missing, unreadable or malformed file is no frame (default place).
    fn read(path: &Path) -> Option<Geometry> {
        let PrivateRead::Bytes(bytes) = read_private(path, GEOMETRY_MAX_BYTES) else {
            return None;
        };
        let v: Value = serde_json::from_slice(&bytes).ok()?;
        Geometry::from_args(&v).ok()
    }
}

/// What the write job shares with the feature.
#[derive(Default)]
struct Disk {
    /// The latest serialized document still to be written.
    pending: Option<Vec<u8>>,
    /// The bytes pads.json holds as far as this service knows (as read, or
    /// as written); `None`: no file. A write finds them unchanged or
    /// refuses (R3).
    written: Option<Vec<u8>>,
    /// The feature's generation: a job spawned before a stop writes nothing.
    gen: u64,
}

/// Karalama defteri, spec §10.
pub struct Scratchpad {
    desktop: Rc<Desktop>,
    post: Rc<dyn Post>,
    spawner: Rc<dyn Spawner>,
    dir: PathBuf,
    geometry_path: Option<PathBuf>,
    prefs: Option<ScratchpadPrefs>,
    /// `None` while pads.json cannot be read: nothing may change (D38).
    doc: Option<Document>,
    disk: Rc<RefCell<Disk>>,
    /// A write job is queued or running.
    busy: bool,
    /// Bumped by `start` and `stop`; results of older jobs are dropped.
    gen: u64,
    rev: u64,
    save_error: bool,
    /// The failed write found pads.json changed outside this service (R3):
    /// `message` asks for a merge, and `reload` reads the file instead of
    /// refusing.
    conflict: bool,
    activation_error: Option<String>,
    visible: bool,
    shortcut_error: Option<String>,
    geometry: Option<Geometry>,
    /// The compositor is moving or resizing the window (the extension
    /// reports it); the window holds its hide-on-focus-loss meanwhile (§10.2).
    grabbed: bool,
    /// The last flush of `stop` failed: published while stopped.
    final_save_failed: bool,
    final_conflict: bool,
}

impl Scratchpad {
    pub fn new(
        desktop: Rc<Desktop>,
        post: Rc<dyn Post>,
        data_dir: PathBuf,
        state_dir: Option<PathBuf>,
    ) -> Self {
        Scratchpad {
            desktop,
            post,
            spawner: Rc::new(GlibSpawner),
            dir: data_dir,
            geometry_path: state_dir.map(|d| d.join(GEOMETRY_FILE)),
            prefs: None,
            doc: None,
            disk: Rc::default(),
            busy: false,
            gen: 0,
            rev: 0,
            save_error: false,
            conflict: false,
            activation_error: None,
            visible: false,
            shortcut_error: None,
            geometry: None,
            grabbed: false,
            final_save_failed: false,
            final_conflict: false,
        }
    }

    /// Unit tests run the write and activation jobs from a queue.
    #[cfg(test)]
    pub fn with_spawner(mut self, spawner: Rc<dyn Spawner>) -> Self {
        self.spawner = spawner;
        self
    }

    fn prefs(&self) -> &ScratchpadPrefs {
        self.prefs.as_ref().expect("read in start()")
    }

    /// (Re)reads pads.json. An unreadable file drops the copy in memory
    /// and every pending write (D38).
    fn read_file(&mut self) {
        let mut disk = self.disk.borrow_mut();
        disk.pending = None;
        // The file's own bytes (not a re-serialization): a hand-formatted
        // file is no conflict for the next write.
        let (loaded, bytes) = persist::load_raw(&self.dir);
        match loaded {
            Loaded::Empty => {
                self.doc = Some(Document::fresh(new_id(), &name_template()));
                disk.written = bytes;
            }
            Loaded::Doc(doc) => {
                disk.written = bytes;
                self.doc = Some(doc);
            }
            Loaded::Unreadable(why) => {
                tracing::warn!("cannot read the scratchpad: {why:?}");
                self.doc = None;
                disk.written = None;
            }
        }
        self.save_error = false;
        self.conflict = false;
        self.rev += 1;
    }

    /// Auto-clear on start and on every `load` (§10.5, D25).
    fn apply_retention(&mut self) {
        let (keep, now) = (self.prefs().retention, self.desktop.clock.now());
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        let emptied = retention::apply(doc, keep, now);
        if emptied > 0 {
            tracing::info!("scratchpad auto-clear emptied {emptied} pads");
            self.changed();
        }
    }

    fn doc_mut(&mut self) -> Result<&mut Document, InvokeError> {
        self.doc.as_mut().ok_or_else(unreadable_refusal)
    }

    /// After every document change: a new rev and, if the bytes differ from
    /// pads.json, the pending write, which the write job takes.
    fn changed(&mut self) {
        self.note_change();
        self.kick();
    }

    /// The new rev and the pending bytes of a change, without a write job.
    fn note_change(&mut self) {
        self.rev += 1;
        let Some(doc) = &self.doc else {
            return;
        };
        let bytes = persist::to_bytes(doc);
        let mut disk = self.disk.borrow_mut();
        disk.pending = if disk.written.as_ref() == Some(&bytes) {
            // Back in step with the file: nothing is left unsaved.
            self.save_error = false;
            self.conflict = false;
            None
        } else {
            Some(bytes)
        };
    }

    /// Starts the write job unless one is queued or nothing is pending.
    fn kick(&mut self) {
        if self.busy || self.disk.borrow().pending.is_none() {
            return;
        }
        self.busy = true;
        let (disk, dir, post, gen) = (
            self.disk.clone(),
            self.dir.clone(),
            self.post.clone(),
            self.gen,
        );
        self.spawner.spawn(Box::pin(async move {
            // The latest bytes at the time the job runs.
            let pending = {
                let mut disk = disk.borrow_mut();
                if disk.gen == gen {
                    disk.pending.take()
                } else {
                    None
                }
            };
            let args = match pending {
                None => json!({"gen": gen, "ok": true, "skipped": true}),
                Some(bytes) => {
                    // No await in between: the borrow lasts for the write only.
                    let result = write_notes(&dir, &bytes, disk.borrow().written.as_deref());
                    match result {
                        Ok(()) => {
                            disk.borrow_mut().written = Some(bytes);
                            json!({"gen": gen, "ok": true})
                        }
                        Err(e) => {
                            log_write_error(&e);
                            // Keep the bytes for the next try (flush on stop or
                            // reload) unless newer ones came or a stop passed.
                            let mut disk = disk.borrow_mut();
                            let restored = disk.gen == gen && disk.pending.is_none();
                            if restored {
                                disk.pending = Some(bytes);
                            }
                            let conflict = matches!(e, WriteError::Changed);
                            json!({"gen": gen, "ok": false, "restored": restored,
                                   "conflict": conflict, "error_kind": format!("{e:?}")})
                        }
                    }
                }
            };
            post.post("_saved", args);
        }));
    }

    fn saved(&mut self, args: &Value) {
        self.busy = false;
        if args.get("skipped").and_then(Value::as_bool) != Some(true) {
            self.save_error = args.get("ok").and_then(Value::as_bool) != Some(true);
            self.conflict =
                self.save_error && args.get("conflict").and_then(Value::as_bool) == Some(true);
        }
        // Restored bytes wait for the next change, stop or reload (no
        // retry loop on a read-only disk); newer ones go out now.
        if args.get("restored").and_then(Value::as_bool) != Some(true) {
            self.kick();
        }
    }

    /// Writes what is pending now (stop, shutdown, reload). After a failed
    /// write the document is tried once more, so nothing typed is dropped.
    fn flush(&mut self) {
        let pending = self.disk.borrow_mut().pending.take();
        let bytes = pending.or_else(|| {
            let doc = self.doc.as_ref().filter(|_| self.save_error)?;
            let bytes = persist::to_bytes(doc);
            (self.disk.borrow().written.as_ref() != Some(&bytes)).then_some(bytes)
        });
        let Some(bytes) = bytes else {
            return;
        };
        let result = write_notes(&self.dir, &bytes, self.disk.borrow().written.as_deref());
        match result {
            Ok(()) => {
                self.disk.borrow_mut().written = Some(bytes);
                self.save_error = false;
                self.conflict = false;
            }
            Err(e) => {
                log_write_error(&e);
                self.save_error = true;
                self.conflict = matches!(e, WriteError::Changed);
            }
        }
    }

    /// The user's "Set aside and start fresh", only while unreadable (D17).
    fn set_aside(&mut self) -> Result<(), InvokeError> {
        if self.doc.is_some() {
            return Err(InvokeError::InvalidArgs(gettext(
                "Your notes can be read, so there is nothing to set aside.",
            )));
        }
        let now = self.desktop.clock.now().max(0.0) as u64;
        if let Err(e) = persist::set_aside(&self.dir, now) {
            tracing::warn!("cannot set the scratchpad aside: {:?}", e.kind());
            return Err(InvokeError::Failed(fill(
                &gettext("Could not set your notes aside: {}"),
                &[&e.to_string()],
            )));
        }
        tracing::info!("scratchpad set aside; starting fresh");
        {
            let mut disk = self.disk.borrow_mut();
            disk.pending = None;
            disk.written = None;
        }
        self.doc = Some(Document::fresh(new_id(), &name_template()));
        self.save_error = false;
        self.conflict = false;
        self.rev += 1;
        Ok(())
    }

    /// Asks ubikit-scratchpad (D-Bus activated) for `action`; the call
    /// returns at once and the outcome comes back as `_activated`.
    fn activate(&self, action: &'static str) {
        let (apps, post, gen) = (self.desktop.apps.clone(), self.post.clone(), self.gen);
        self.spawner.spawn(Box::pin(async move {
            let args = match apps.activate(SCRATCHPAD_APP_ID, action, None).await {
                Ok(()) => json!({"gen": gen, "ok": true}),
                Err(e) => {
                    tracing::warn!("cannot reach the scratchpad window ({action}): {e}");
                    json!({"gen": gen, "ok": false, "error": e})
                }
            };
            post.post("_activated", args);
        }));
    }

    fn set_geometry(&mut self, args: &Value) -> Result<(), InvokeError> {
        let g = Geometry::from_args(args)?;
        if self.geometry == Some(g) {
            return Ok(());
        }
        self.geometry = Some(g);
        if let Some(path) = &self.geometry_path {
            let bytes = serde_json::to_vec(&g.to_json()).expect("plain numbers");
            if let Err(e) = write_private_atomic(path, &bytes) {
                tracing::warn!("cannot keep the scratchpad frame: {:?}", e.kind());
            }
        }
        Ok(())
    }

    fn document_json(&self) -> Value {
        match &self.doc {
            Some(doc) => json!({"pads": doc.pads, "selected_id": doc.selected_id}),
            None => Value::Null,
        }
    }
}

#[async_trait(?Send)]
impl Feature for Scratchpad {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.gen += 1;
        self.busy = false;
        self.final_save_failed = false;
        self.final_conflict = false;
        self.disk.borrow_mut().gen = self.gen;
        self.prefs = Some(ScratchpadPrefs::read(ctx.settings));
        self.shortcut_error = None;
        self.activation_error = None;
        self.visible = false;
        self.grabbed = false;
        self.geometry = self.geometry_path.as_deref().and_then(Geometry::read);
        self.read_file();
        self.apply_retention();
        Ok(())
    }

    async fn stop(&mut self) {
        self.flush();
        // Shutdown (stop_all) publishes this as well, before the bus closes.
        self.final_save_failed = self.save_error;
        self.final_conflict = self.conflict;
        self.gen += 1;
        self.busy = false;
        self.doc = None;
        *self.disk.borrow_mut() = Disk {
            gen: self.gen,
            ..Disk::default()
        };
        self.visible = false;
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let current = args.get("gen").and_then(Value::as_u64) == Some(self.gen);
        let mut extra: Option<(&str, Value)> = None;
        match action {
            "load" => {
                self.apply_retention();
                extra = Some(("document", self.document_json()));
            }
            "save" => {
                let now = self.desktop.clock.now();
                // `sync: true` (the window's Quit/Restart path, §27/§28): the
                // text is on disk before the reply, or the call fails and the
                // window stays. A sync save flushes earlier pending bytes too.
                let sync = args.get("sync").and_then(Value::as_bool) == Some(true);
                let doc = self.doc_mut()?;
                let (id, text) = (str_arg(&args, "id")?, str_arg(&args, "text")?);
                let changed = doc.save(id, text, now).map_err(refused)?;
                if sync {
                    if changed {
                        self.note_change();
                    }
                    self.flush();
                    if self.save_error {
                        return Err(InvokeError::Failed(save_message(self.conflict)));
                    }
                } else if changed {
                    self.changed();
                }
            }
            "create" => {
                let doc = self.doc_mut()?;
                let id = new_id();
                doc.create(id.clone(), &name_template()).map_err(refused)?;
                self.changed();
                extra = Some(("id", json!(id)));
            }
            "rename" => {
                let doc = self.doc_mut()?;
                let (id, name) = (str_arg(&args, "id")?, str_arg(&args, "name")?);
                if doc.rename(id, name).map_err(refused)? {
                    self.changed();
                }
            }
            "close" => {
                let doc = self.doc_mut()?;
                doc.close(str_arg(&args, "id")?).map_err(refused)?;
                self.changed();
            }
            "select" => {
                let doc = self.doc_mut()?;
                if doc.select(str_arg(&args, "id")?).map_err(refused)? {
                    self.changed();
                }
            }
            "reorder" => {
                let doc = self.doc_mut()?;
                if doc.reorder(&ids_arg(&args)?).map_err(refused)? {
                    self.changed();
                }
            }
            "reload" => {
                if self.doc.is_some() {
                    self.flush();
                    // Never trade unsaved notes for the older file (§10.6).
                    // Over a file changed outside Ubikit, though, the file is
                    // read: the window that asked holds the memory text under
                    // its mark and merges the two (R3).
                    if self.save_error && !self.conflict {
                        return Err(InvokeError::Failed(save_failed_text()));
                    }
                }
                self.read_file();
            }
            "set_aside" => self.set_aside()?,
            "open" => self.activate("show"),
            "toggle" => self.activate("toggle"),
            "hide" => self.activate("hide"),
            "report_visible" => {
                self.visible = bool_arg(&args, "visible")?;
                // A grab cannot outlive the window it moved.
                if !self.visible {
                    self.grabbed = false;
                }
            }
            "set_geometry" => self.set_geometry(&args)?,
            "set_grab" => self.grabbed = bool_arg(&args, "active")?,
            "shortcut_status" => {
                let ok = bool_arg(&args, "ok")?;
                self.shortcut_error = (!ok).then(rejected_shortcut);
            }
            "_saved" => {
                if current {
                    self.saved(&args);
                }
            }
            "_activated" => {
                if current {
                    self.activation_error = if args.get("ok").and_then(Value::as_bool) == Some(true)
                    {
                        None
                    } else {
                        let why = args.get("error").and_then(Value::as_str).unwrap_or("");
                        Some(fill(&gettext("Could not open the scratchpad: {}"), &[why]))
                    };
                }
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        tracing::debug!(
            "scratchpad {action}: {} pads",
            self.doc.as_ref().map_or(0, |d| d.pads.len())
        );
        let mut state = self.state();
        if let Some((key, value)) = extra {
            state.insert(key.into(), value);
        }
        Ok(Value::Object(state))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        // A new retention applies at the next start or load (D25).
        self.prefs = Some(ScratchpadPrefs::read(ctx.settings));
    }

    /// A final write that failed is reported while stopped, so the window
    /// keeps the text and its band (§10.6). The next start reads the file
    /// again; memory is never written over it.
    fn stopped_state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        if self.final_save_failed {
            m.insert("save_error".into(), json!(true));
            m.insert("message".into(), json!(save_message(self.final_conflict)));
        }
        m
    }

    fn state(&self) -> Map<String, Value> {
        let p = self.prefs();
        let message = if self.save_error {
            Some(save_message(self.conflict))
        } else {
            self.activation_error.clone()
        };
        let mut m = Map::new();
        m.insert("rev".into(), json!(self.rev));
        m.insert(
            "pad_count".into(),
            json!(self.doc.as_ref().map_or(0, |d| d.pads.len())),
        );
        m.insert("writable".into(), json!(self.doc.is_some()));
        m.insert("save_error".into(), json!(self.save_error));
        m.insert("conflict".into(), json!(self.conflict));
        m.insert("message".into(), json!(message));
        m.insert("visible".into(), json!(self.visible));
        m.insert("shortcut_enabled".into(), json!(p.shortcut_enabled));
        m.insert("shortcut".into(), json!(p.shortcut.first()));
        m.insert("shortcut_ready".into(), json!(true));
        m.insert("shortcut_error".into(), json!(self.shortcut_error));
        m.insert("retention".into(), json!(p.retention.as_str()));
        m.insert(
            "close_on_click_outside".into(),
            json!(p.close_on_click_outside),
        );
        m.insert("background_opacity".into(), json!(p.background_opacity));
        m.insert("text_size".into(), json!(p.text_size));
        m.insert("show_in_panel".into(), json!(p.show_in_panel));
        m.insert(
            "geometry".into(),
            self.geometry.map_or(Value::Null, Geometry::to_json),
        );
        m.insert("grabbed".into(), json!(self.grabbed));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::fake::FakeDesktop;
    use crate::desktop::{Desktop, RecordingPost, SCRATCHPAD_APP_ID};
    use crate::metrics::QueueSpawner;
    use futures_executor::block_on;
    use serde_json::{json, Value};
    use std::cell::RefCell;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use ubikit_core::catalog::schema_id;
    use ubikit_core::feature::{Feature, FeatureCtx, InvokeError, SettingWrite};
    use ubikit_core::scratchpad::persist::{self, Loaded};
    use ubikit_core::scratchpad::{Document, Pad, MAX_DOC_BYTES};
    use ubikit_core::settings::{MemoryBackend, SettingValue, SettingsBackend, SP_RETENTION};

    const WALL: f64 = 1_800_000_000.0;
    const DAY: f64 = 86_400.0;
    const UNREADABLE: &str = "Your notes could not be opened. They were left unchanged.";

    /// A fresh temp folder, removed (after chmod 0700) when the test ends.
    struct Temp(PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp(name: &str) -> Temp {
        let d = std::env::temp_dir().join(format!(
            "ubikit-scratchpad-feature-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Temp(d)
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn doc(pads: &[(&str, &str, &str, Option<f64>)]) -> Document {
        Document {
            pads: pads
                .iter()
                .map(|(id, name, text, modified_at)| Pad {
                    id: id.to_string(),
                    name: name.to_string(),
                    text: text.to_string(),
                    modified_at: *modified_at,
                })
                .collect(),
            selected_id: pads[0].0.to_string(),
        }
    }

    struct Bench {
        fake: Rc<FakeDesktop>,
        post: Rc<RecordingPost>,
        spawner: Rc<QueueSpawner>,
        settings: MemoryBackend,
        writes: RefCell<Vec<SettingWrite>>,
        root: Temp,
        f: Scratchpad,
    }

    impl Bench {
        fn new(name: &str) -> Bench {
            let root = temp(name);
            let fake = FakeDesktop::new();
            fake.apply(&json!({"op": "desk_wall", "unix": WALL}))
                .unwrap();
            let post = Rc::new(RecordingPost::default());
            let spawner = Rc::new(QueueSpawner::default());
            let f = Bench::feature(&fake, &post, &spawner, &root.0);
            Bench {
                fake,
                post,
                spawner,
                settings: MemoryBackend::with_defaults(),
                writes: RefCell::new(Vec::new()),
                root,
                f,
            }
        }

        fn feature(
            fake: &Rc<FakeDesktop>,
            post: &Rc<RecordingPost>,
            spawner: &Rc<QueueSpawner>,
            root: &Path,
        ) -> Scratchpad {
            Scratchpad::new(
                Rc::new(Desktop::fake(fake)),
                post.clone(),
                root.join("ubikit/scratchpad"),
                Some(root.join("state/ubikit")),
            )
            .with_spawner(spawner.clone())
        }

        fn dir(&self) -> PathBuf {
            self.root.0.join("ubikit/scratchpad")
        }

        fn file(&self) -> PathBuf {
            self.dir().join("pads.json")
        }

        fn geometry_file(&self) -> PathBuf {
            self.root.0.join("state/ubikit/scratchpad-geometry.json")
        }

        fn write_file(&self, bytes: &[u8]) {
            fs::create_dir_all(self.dir()).unwrap();
            fs::write(self.file(), bytes).unwrap();
        }

        fn set(&mut self, key: &str, value: SettingValue) {
            self.settings.set(&schema_id(ID), key, value).unwrap();
        }

        fn start(&mut self) {
            let ctx = FeatureCtx {
                settings: &self.settings,
                writes: &self.writes,
            };
            block_on(self.f.start(&ctx)).unwrap();
        }

        /// A new feature on the same folders, started.
        fn restart_fresh(&mut self) {
            block_on(self.f.stop());
            self.f = Bench::feature(&self.fake, &self.post, &self.spawner, &self.root.0);
            self.start();
        }

        /// One call; queued jobs are left for `deliver`.
        fn call(&mut self, action: &str, args: Value) -> Result<Value, InvokeError> {
            let ctx = FeatureCtx {
                settings: &self.settings,
                writes: &self.writes,
            };
            block_on(self.f.invoke(&ctx, action, args))
        }

        /// Runs the queued jobs and delivers what they posted, until quiet.
        fn deliver(&mut self) {
            loop {
                self.spawner.run();
                let posted = self.post.take();
                if posted.is_empty() {
                    break;
                }
                for (action, args) in posted {
                    self.call(action, args).unwrap();
                }
            }
        }

        fn state(&self) -> Value {
            Value::Object(self.f.state())
        }

        fn load(&mut self) -> Value {
            self.call("load", json!({})).unwrap()
        }

        fn ids(&mut self) -> Vec<String> {
            self.load()["document"]["pads"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["id"].as_str().unwrap().to_string())
                .collect()
        }

        fn first_id(&mut self) -> String {
            self.ids().remove(0)
        }

        fn file_doc(&self) -> Document {
            match persist::load(&self.dir()) {
                Loaded::Doc(d) => d,
                other => panic!("expected a document, got {other:?}"),
            }
        }

        fn refuses_every_change(&mut self) {
            let refusal = Err(InvokeError::Failed(UNREADABLE.into()));
            for (action, args) in [
                ("save", json!({"id": "x", "text": "t"})),
                ("create", json!({})),
                ("rename", json!({"id": "x", "name": "n"})),
                ("close", json!({"id": "x"})),
                ("select", json!({"id": "x"})),
                ("reorder", json!({"ids": ["x"]})),
            ] {
                assert_eq!(self.call(action, args), refusal, "{action}");
            }
        }
    }

    #[test]
    fn load_applies_retention() {
        let mut b = Bench::new("retention");
        b.set(SP_RETENTION, SettingValue::Str("day".into()));
        b.write_file(&persist::to_bytes(&doc(&[
            ("x", "Old", "old text", Some(WALL - 2.0 * DAY)),
            ("y", "New", "new text", Some(WALL - 10.0)),
        ])));
        b.start();
        let out = b.load();
        let pads = &out["document"]["pads"];
        assert_eq!(pads[0]["text"], "");
        assert_eq!(pads[0]["name"], "Old");
        assert_eq!(pads[1]["text"], "new text");
        assert_eq!(out["document"]["selected_id"], "x");
        b.deliver();
        let on_disk = b.file_doc();
        assert_eq!(on_disk.pads[0].text, "");
        assert_eq!(on_disk.pads[0].name, "Old");
        assert_eq!(on_disk.pads[1].text, "new text");
        // Every load applies it again (D25: no timer while idle).
        b.fake
            .apply(&json!({"op": "desk_wall", "unix": WALL + 2.0 * DAY}))
            .unwrap();
        let rev = b.state()["rev"].as_u64().unwrap();
        let out = b.load();
        assert_eq!(out["document"]["pads"][1]["text"], "");
        assert_eq!(out["rev"], rev + 1);
        b.deliver();
        assert_eq!(b.file_doc().pads[1].text, "");
    }

    #[test]
    fn save_writes_and_bumps_rev_once_per_change() {
        let mut b = Bench::new("save");
        b.start();
        let id = b.first_id();
        let rev = b.state()["rev"].as_u64().unwrap();
        let s = b.call("save", json!({"id": id, "text": "a"})).unwrap();
        assert_eq!(s["rev"], rev + 1);
        b.deliver();
        assert_eq!(b.file_doc().pads[0].text, "a");
        assert_eq!(mode(&b.file()), 0o600);
        assert_eq!(mode(&b.dir()), 0o700);
        assert_eq!(mode(&b.root.0.join("ubikit")), 0o700);
        let mtime = fs::metadata(b.file()).unwrap().modified().unwrap();
        let s = b.call("save", json!({"id": id, "text": "a"})).unwrap();
        assert_eq!(s["rev"], rev + 1);
        b.spawner.run();
        assert!(b.post.take().is_empty(), "no write job");
        assert_eq!(fs::metadata(b.file()).unwrap().modified().unwrap(), mtime);
        assert!(matches!(
            b.call("save", json!({"id": id})),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert!(matches!(
            b.call("save", json!({"id": "nope", "text": "b"})),
            Err(InvokeError::InvalidArgs(_))
        ));
    }

    #[test]
    fn an_unreadable_file_refuses_every_change_and_stays_byte_identical() {
        let mut b = Bench::new("unreadable");
        b.write_file(b"{garbage");
        b.start();
        let s = b.load();
        assert_eq!(s["document"], Value::Null);
        assert_eq!(s["writable"], false);
        assert_eq!(s["pad_count"], 0);
        b.refuses_every_change();
        b.deliver();
        block_on(b.f.stop());
        assert_eq!(fs::read(b.file()).unwrap(), b"{garbage");
        assert_eq!(fs::read_dir(b.dir()).unwrap().count(), 1);
    }

    #[test]
    fn set_aside_moves_the_file_and_starts_fresh() {
        let mut b = Bench::new("set-aside");
        b.write_file(b"{garbage");
        b.start();
        let s = b.call("set_aside", json!({})).unwrap();
        let bad = b.dir().join(format!("pads.json.bad-{}", WALL as u64));
        assert_eq!(fs::read(&bad).unwrap(), b"{garbage");
        assert!(!b.file().exists());
        assert_eq!(s["writable"], true);
        assert_eq!(s["pad_count"], 1);
        assert!(matches!(
            b.call("set_aside", json!({})),
            Err(InvokeError::InvalidArgs(_))
        ));
        let id = b.first_id();
        b.call("save", json!({"id": id, "text": "new start"}))
            .unwrap();
        b.deliver();
        assert_eq!(b.file_doc().pads[0].text, "new start");
        assert_eq!(fs::read(&bad).unwrap(), b"{garbage");
    }

    #[test]
    fn a_failed_reload_after_a_good_read_drops_the_copy() {
        let mut b = Bench::new("reload");
        b.write_file(&persist::to_bytes(&doc(&[("a", "A", "keep", None)])));
        b.start();
        assert_eq!(b.load()["document"]["pads"][0]["text"], "keep");
        b.write_file(b"{garbage");
        let s = b.call("reload", json!({})).unwrap();
        assert_eq!(s["writable"], false);
        assert_eq!(b.load()["document"], Value::Null);
        b.refuses_every_change();
        b.deliver();
        block_on(b.f.stop());
        assert_eq!(fs::read(b.file()).unwrap(), b"{garbage");
        // Once it reads again, "Try again" brings the notes back.
        b.write_file(&persist::to_bytes(&doc(&[("a", "A", "back", None)])));
        b.start();
        let s = b.call("reload", json!({})).unwrap();
        assert_eq!(s["writable"], true);
        assert_eq!(b.load()["document"]["pads"][0]["text"], "back");
    }

    #[test]
    fn reload_after_a_failed_write_keeps_the_notes_and_the_band() {
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return; // root writes anywhere
        }
        let mut b = Bench::new("reload-failed-write");
        b.start();
        let id = b.first_id();
        b.call("save", json!({"id": id, "text": "on disk"}))
            .unwrap();
        b.deliver();
        let before = fs::read(b.file()).unwrap();
        // The data root cannot be made private: every write fails.
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o000)).unwrap();
        b.call("save", json!({"id": id, "text": "newest"})).unwrap();
        b.deliver();
        let reloaded = b.call("reload", json!({}));
        let s = b.state();
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            reloaded,
            Err(InvokeError::Failed(
                "Your notes could not be saved. Copy them elsewhere before quitting.".into()
            ))
        );
        assert_eq!(s["save_error"], true);
        assert_eq!(s["writable"], true);
        assert_eq!(b.load()["document"]["pads"][0]["text"], "newest");
        assert_eq!(fs::read(b.file()).unwrap(), before);
        // Writable again: reload writes the newest notes before reading.
        let s = b.call("reload", json!({})).unwrap();
        assert_eq!(s["save_error"], false);
        assert_eq!(b.file_doc().pads[0].text, "newest");
    }

    #[test]
    fn an_undo_back_to_the_file_clears_the_save_error() {
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let mut b = Bench::new("undo-clears");
        b.start();
        let id = b.first_id();
        b.call("save", json!({"id": id, "text": "on disk"}))
            .unwrap();
        b.deliver();
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o000)).unwrap();
        b.call("save", json!({"id": id, "text": "typo"})).unwrap();
        b.deliver();
        let failed = b.state()["save_error"].clone();
        let s = b
            .call("save", json!({"id": id, "text": "on disk"}))
            .unwrap();
        b.deliver();
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(failed, true);
        assert_eq!(s["save_error"], false);
        assert_eq!(s["message"], Value::Null);
    }

    #[test]
    fn write_errors_are_reported_and_recover() {
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return; // root writes anywhere
        }
        let mut b = Bench::new("write-error");
        b.start();
        let id = b.first_id();
        // The data root cannot be created: the write fails.
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o500)).unwrap();
        b.call("save", json!({"id": id, "text": "first"})).unwrap();
        b.deliver();
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o700)).unwrap();
        let s = b.state();
        assert_eq!(s["save_error"], true);
        assert_eq!(
            s["message"],
            "Your notes could not be saved. Copy them elsewhere before quitting."
        );
        assert!(!b.file().exists());
        let s = b.call("save", json!({"id": id, "text": "second"})).unwrap();
        assert_eq!(s["save_error"], true);
        b.deliver();
        let s = b.state();
        assert_eq!(s["save_error"], false);
        assert_eq!(s["message"], Value::Null);
        assert_eq!(b.file_doc().pads[0].text, "second");
    }

    const CHANGED: &str = "The notes file changed outside Ubikit. Try again to merge.";

    #[test]
    fn a_file_changed_underneath_is_never_overwritten() {
        // Final review R3 (the acceptance incident): a second service, a sync
        // tool or a hand edit changed pads.json; memory is kept, the file is
        // kept, and the state asks for a merge.
        let mut b = Bench::new("changed-underneath");
        b.start();
        let id = b.first_id();
        b.call("save", json!({"id": id, "text": "mine"})).unwrap();
        b.deliver();
        let theirs = persist::to_bytes(&doc(&[("x", "Theirs", "their text", None)]));
        b.write_file(&theirs);
        b.call("save", json!({"id": id, "text": "mine, newer"}))
            .unwrap();
        b.deliver();
        let s = b.state();
        assert_eq!(s["save_error"], true);
        assert_eq!(s["conflict"], true);
        assert_eq!(s["message"], CHANGED);
        assert_eq!(fs::read(b.file()).unwrap(), theirs);
        assert_eq!(b.load()["document"]["pads"][0]["text"], "mine, newer");
        // A sync save (the quit path) is refused with the same reason.
        assert_eq!(
            b.call(
                "save",
                json!({"id": id, "text": "mine, newer", "sync": true})
            ),
            Err(InvokeError::Failed(CHANGED.into()))
        );
        assert_eq!(fs::read(b.file()).unwrap(), theirs);
        // Try again (`reload`): the file is read, not written; the window,
        // which holds the memory text under its mark, merges the two.
        let s = b.call("reload", json!({})).unwrap();
        assert_eq!(s["writable"], true);
        assert_eq!(s["save_error"], false);
        assert_eq!(s["conflict"], false);
        assert_eq!(s["message"], Value::Null);
        assert_eq!(b.load()["document"]["pads"][0]["text"], "their text");
        assert_eq!(fs::read(b.file()).unwrap(), theirs);
        // In step with the file again: the next write lands.
        b.call("save", json!({"id": "x", "text": "merged"}))
            .unwrap();
        b.deliver();
        assert_eq!(b.state()["save_error"], false);
        assert_eq!(b.file_doc().pads[0].text, "merged");
    }

    #[test]
    fn a_final_write_over_a_changed_file_is_refused_and_published() {
        let mut b = Bench::new("changed-final");
        b.start();
        let id = b.first_id();
        b.call("save", json!({"id": id, "text": "mine"})).unwrap();
        b.deliver();
        let theirs = persist::to_bytes(&doc(&[("x", "Theirs", "their text", None)]));
        b.write_file(&theirs);
        b.call("save", json!({"id": id, "text": "last words"}))
            .unwrap();
        block_on(b.f.stop());
        assert_eq!(fs::read(b.file()).unwrap(), theirs);
        assert_eq!(
            Value::Object(b.f.stopped_state()),
            json!({"save_error": true, "message": CHANGED})
        );
        // The next start reads their file.
        b.start();
        assert_eq!(b.load()["document"]["pads"][0]["text"], "their text");
        assert_eq!(b.state()["conflict"], false);
        // A file that went away is not recreated behind the user's back.
        b.call("save", json!({"id": "x", "text": "mine again"}))
            .unwrap();
        b.deliver();
        fs::remove_file(b.file()).unwrap();
        b.call("save", json!({"id": "x", "text": "once more"}))
            .unwrap();
        b.deliver();
        assert_eq!(b.state()["conflict"], true);
        assert!(!b.file().exists());
        // Reload starts a fresh document; the window recreates its pads.
        let s = b.call("reload", json!({})).unwrap();
        assert_eq!(s["conflict"], false);
        assert_eq!(s["pad_count"], 1);
    }

    #[test]
    fn a_hand_formatted_file_is_not_a_conflict() {
        let mut b = Bench::new("pretty-file");
        b.write_file(
            br#"{
  "format": "ubikit-scratchpad",
  "version": 1,
  "selected_id": "x",
  "pads": [{"id": "x", "name": "X", "text": "typed by hand", "modified_at": null}]
}
"#,
        );
        b.start();
        assert_eq!(b.load()["document"]["pads"][0]["text"], "typed by hand");
        b.call("save", json!({"id": "x", "text": "edited"}))
            .unwrap();
        b.deliver();
        assert_eq!(b.state()["save_error"], false);
        assert_eq!(b.state()["conflict"], false);
        assert_eq!(b.file_doc().pads[0].text, "edited");
    }

    #[test]
    fn a_sync_save_writes_before_replying_or_fails() {
        // Final review R1: the quit path asks for `sync: true`, so the text
        // is on disk (or refused) before the window may leave.
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return; // root writes anywhere
        }
        let mut b = Bench::new("sync-save");
        b.start();
        let id = b.first_id();
        let s = b
            .call("save", json!({"id": id, "text": "landed", "sync": true}))
            .unwrap();
        assert_eq!(s["save_error"], false);
        // Written inside the call: no job had to run.
        assert_eq!(b.file_doc().pads[0].text, "landed");
        b.deliver();
        assert_eq!(b.state()["save_error"], false);
        // A plain save left pending: the next sync save flushes it even
        // though its own text changes nothing.
        b.call("save", json!({"id": id, "text": "queued"})).unwrap();
        b.call("save", json!({"id": id, "text": "queued", "sync": true}))
            .unwrap();
        assert_eq!(b.file_doc().pads[0].text, "queued");
        b.deliver();
        let before = fs::read(b.file()).unwrap();
        // The disk fails: the call itself says so, and the text stays in memory.
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o000)).unwrap();
        let refused = b.call(
            "save",
            json!({"id": id, "text": "last words", "sync": true}),
        );
        let s = b.state();
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            refused,
            Err(InvokeError::Failed(
                "Your notes could not be saved. Copy them elsewhere before quitting.".into()
            ))
        );
        assert_eq!(s["save_error"], true);
        assert_eq!(fs::read(b.file()).unwrap(), before);
        assert_eq!(b.load()["document"]["pads"][0]["text"], "last words");
        b.deliver();
        // Writable again: the retry lands.
        let s = b
            .call(
                "save",
                json!({"id": id, "text": "last words", "sync": true}),
            )
            .unwrap();
        assert_eq!(s["save_error"], false);
        assert_eq!(b.file_doc().pads[0].text, "last words");
    }

    #[test]
    fn create_rename_close_reorder_follow_the_rules() {
        let mut b = Bench::new("rules");
        b.start();
        for n in 2..=12 {
            let s = b.call("create", json!({})).unwrap();
            assert!(s["id"].as_str().is_some_and(|id| !id.is_empty()));
            assert_eq!(s["pad_count"], n);
        }
        assert_eq!(
            b.call("create", json!({})),
            Err(InvokeError::Failed(
                "You can keep up to 12 scratchpads.".into()
            ))
        );
        let ids = b.ids();
        assert_eq!(ids.len(), 12);
        let doc = b.load()["document"].clone();
        assert_eq!(doc["selected_id"], ids[11].as_str());
        assert_eq!(doc["pads"][1]["name"], "Scratchpad 2");
        assert!(matches!(
            b.call("rename", json!({"id": ids[0], "name": " "})),
            Err(InvokeError::InvalidArgs(_))
        ));
        b.call(
            "rename",
            json!({"id": ids[0], "name": "  Shopping   list "}),
        )
        .unwrap();
        assert_eq!(b.load()["document"]["pads"][0]["name"], "Shopping list");
        b.call("select", json!({"id": ids[0]})).unwrap();
        assert_eq!(b.load()["document"]["selected_id"], ids[0].as_str());
        assert!(matches!(
            b.call("select", json!({"id": "nope"})),
            Err(InvokeError::InvalidArgs(_))
        ));
        for bad in [json!({"ids": [ids[0]]}), json!({"ids": "x"}), json!({})] {
            assert!(matches!(
                b.call("reorder", bad),
                Err(InvokeError::InvalidArgs(_))
            ));
        }
        let mut reversed = ids.clone();
        reversed.reverse();
        b.call("reorder", json!({"ids": reversed})).unwrap();
        assert_eq!(b.ids(), reversed);
        for id in &ids[1..] {
            b.call("close", json!({"id": id})).unwrap();
        }
        assert_eq!(b.state()["pad_count"], 1);
        assert_eq!(
            b.call("close", json!({"id": ids[0]})),
            Err(InvokeError::Failed(
                "The last scratchpad can't be closed.".into()
            ))
        );
        b.deliver();
        let on_disk = b.file_doc();
        assert_eq!(on_disk.pads.len(), 1);
        assert_eq!(on_disk.pads[0].name, "Shopping list");
    }

    #[test]
    fn too_large_is_refused() {
        let mut b = Bench::new("too-large");
        b.start();
        let id = b.first_id();
        let rev = b.state()["rev"].clone();
        assert_eq!(
            b.call("save", json!({"id": id, "text": "x".repeat(MAX_DOC_BYTES)})),
            Err(InvokeError::Failed(
                "This note is too large; the last change was not saved.".into()
            ))
        );
        assert_eq!(b.state()["rev"], rev);
        b.deliver();
        assert!(!b.file().exists());
        assert_eq!(b.load()["document"]["pads"][0]["text"], "");
    }

    #[test]
    fn open_toggle_hide_activate_the_app() {
        let mut b = Bench::new("activate");
        b.start();
        for action in ["open", "toggle", "hide"] {
            b.call(action, json!({})).unwrap();
        }
        b.spawner.run();
        let activated = b.post.take();
        assert_eq!(activated.len(), 3);
        let calls: Vec<Value> = b
            .fake
            .calls()
            .into_iter()
            .filter(|c| c["call"] == "app_activate")
            .collect();
        assert_eq!(
            calls,
            [
                json!({"call": "app_activate", "app": SCRATCHPAD_APP_ID, "action": "show", "param": null}),
                json!({"call": "app_activate", "app": SCRATCHPAD_APP_ID, "action": "toggle", "param": null}),
                json!({"call": "app_activate", "app": SCRATCHPAD_APP_ID, "action": "hide", "param": null}),
            ]
        );
        assert_eq!(SCRATCHPAD_APP_ID, "io.github.furkan.Ubikit.Scratchpad");
        // A failed activation is reported in `message`; a later one clears it.
        let (action, ok) = activated[0].clone();
        assert_eq!(action, "_activated");
        assert_eq!(ok["ok"], true);
        let mut failed = ok.clone();
        failed["ok"] = json!(false);
        failed["error"] = json!("no such app");
        let s = b.call(action, failed).unwrap();
        assert_eq!(s["message"], "Could not open the scratchpad: no such app");
        let s = b.call(action, ok).unwrap();
        assert_eq!(s["message"], Value::Null);
        let s = b.call("report_visible", json!({"visible": true})).unwrap();
        assert_eq!(s["visible"], true);
        assert!(matches!(
            b.call("report_visible", json!({})),
            Err(InvokeError::InvalidArgs(_))
        ));
    }

    #[test]
    fn geometry_is_clamped_and_kept_in_the_state_file() {
        let mut b = Bench::new("geometry");
        b.start();
        assert_eq!(b.state()["geometry"], Value::Null);
        let s = b
            .call(
                "set_geometry",
                json!({"x": -10, "y": 5, "width": 100, "height": 99999, "monitor": 1}),
            )
            .unwrap();
        let expected = json!({"x": -10, "y": 5, "width": 280, "height": 8192, "monitor": 1});
        assert_eq!(s["geometry"], expected);
        assert_eq!(mode(&b.geometry_file()), 0o600);
        b.restart_fresh();
        assert_eq!(b.state()["geometry"], expected);
        for bad in [
            json!({"x": 1, "y": 2, "width": 300, "height": 300}),
            json!({"x": 1.5, "y": 2, "width": 300, "height": 300, "monitor": 0}),
        ] {
            assert!(matches!(
                b.call("set_geometry", bad),
                Err(InvokeError::InvalidArgs(_))
            ));
        }
        fs::write(b.geometry_file(), b"{broken").unwrap();
        b.restart_fresh();
        assert_eq!(b.state()["geometry"], Value::Null);
    }

    #[test]
    fn a_grab_is_published_and_cleared_when_the_window_hides() {
        let mut b = Bench::new("grab");
        b.start();
        assert_eq!(b.state()["grabbed"], false);
        let s = b.call("set_grab", json!({"active": true})).unwrap();
        assert_eq!(s["grabbed"], true);
        let s = b.call("set_grab", json!({"active": false})).unwrap();
        assert_eq!(s["grabbed"], false);
        // The window hid while the grab lasted: the hold ends with it.
        b.call("set_grab", json!({"active": true})).unwrap();
        let s = b.call("report_visible", json!({"visible": false})).unwrap();
        assert_eq!(s["grabbed"], false);
        b.call("set_grab", json!({"active": true})).unwrap();
        b.restart_fresh();
        assert_eq!(b.state()["grabbed"], false);
        assert!(matches!(
            b.call("set_grab", json!({})),
            Err(InvokeError::InvalidArgs(_))
        ));
    }

    #[test]
    fn stop_flushes_the_pending_write() {
        let mut b = Bench::new("flush");
        b.start();
        let id = b.first_id();
        b.call("save", json!({"id": id, "text": "pending text"}))
            .unwrap();
        assert!(!b.file().exists());
        block_on(b.f.stop());
        assert_eq!(b.file_doc().pads[0].text, "pending text");
        assert!(b.f.stopped_state().is_empty());
    }

    #[test]
    fn a_stop_before_the_failed_write_result_still_reports_it() {
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return; // root writes anywhere
        }
        let mut b = Bench::new("stop-before-saved");
        b.start();
        let id = b.first_id();
        b.call("save", json!({"id": id, "text": "on disk"}))
            .unwrap();
        b.deliver();
        let before = fs::read(b.file()).unwrap();
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o000)).unwrap();
        b.call("save", json!({"id": id, "text": "last words"}))
            .unwrap();
        // The job fails; its `_saved` is still queued when the stop comes.
        b.spawner.run();
        assert_eq!(b.post.take().len(), 1);
        block_on(b.f.stop());
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(b.f.stopped_state()["save_error"], true);
        assert_eq!(fs::read(b.file()).unwrap(), before);
    }

    #[test]
    fn a_failed_final_write_is_published_while_stopped() {
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return; // root writes anywhere
        }
        let mut b = Bench::new("final-write");
        b.start();
        let id = b.first_id();
        b.call("save", json!({"id": id, "text": "on disk"}))
            .unwrap();
        b.deliver();
        let before = fs::read(b.file()).unwrap();
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o000)).unwrap();
        b.call("save", json!({"id": id, "text": "last words"}))
            .unwrap();
        block_on(b.f.stop());
        fs::set_permissions(&b.root.0, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            Value::Object(b.f.stopped_state()),
            json!({"save_error": true,
                   "message": "Your notes could not be saved. Copy them elsewhere before quitting."})
        );
        assert_eq!(fs::read(b.file()).unwrap(), before);
        // The next start reads the file again and never writes memory over it.
        b.start();
        assert!(b.f.stopped_state().is_empty());
        assert_eq!(b.load()["document"]["pads"][0]["text"], "on disk");
        b.deliver();
        assert_eq!(fs::read(b.file()).unwrap(), before);
        assert_eq!(b.state()["save_error"], false);
    }

    #[test]
    fn a_job_from_before_a_restart_writes_nothing() {
        let mut b = Bench::new("restart-job");
        b.start();
        let id = b.first_id();
        b.call("save", json!({"id": id, "text": "one"})).unwrap();
        block_on(b.f.stop());
        assert_eq!(b.file_doc().pads[0].text, "one");
        b.start();
        b.call("save", json!({"id": id, "text": "two"})).unwrap();
        // The old job runs first: it must leave "two" to the new job,
        // whose result alone updates the state.
        b.spawner.run();
        let posted = b.post.take();
        assert_eq!(posted.len(), 2);
        assert_eq!(posted[0].1["skipped"], true);
        assert_eq!(posted[1].1["ok"], true);
        assert_ne!(posted[1].1.get("skipped"), Some(&json!(true)));
        for (action, args) in posted {
            b.call(action, args).unwrap();
        }
        assert_eq!(b.file_doc().pads[0].text, "two");
        assert_eq!(b.state()["save_error"], false);
    }

    #[test]
    fn state_carries_no_text_or_names() {
        let mut b = Bench::new("no-text");
        b.start();
        let id = b.first_id();
        let saved = b
            .call("save", json!({"id": id, "text": "UBIKIT-SECRET-TEXT"}))
            .unwrap();
        let renamed = b
            .call("rename", json!({"id": id, "name": "UBIKIT-SECRET-NAME"}))
            .unwrap();
        b.deliver();
        for out in [
            serde_json::to_string(&b.f.state()).unwrap(),
            saved.to_string(),
            renamed.to_string(),
        ] {
            assert!(!out.contains("UBIKIT-SECRET-TEXT"), "{out}");
            assert!(!out.contains("UBIKIT-SECRET-NAME"), "{out}");
        }
        let s = b.state();
        for key in [
            "rev",
            "pad_count",
            "writable",
            "save_error",
            "conflict",
            "message",
            "visible",
            "shortcut_enabled",
            "shortcut",
            "shortcut_ready",
            "shortcut_error",
            "retention",
            "close_on_click_outside",
            "background_opacity",
            "text_size",
            "show_in_panel",
            "geometry",
            "grabbed",
        ] {
            assert!(s.get(key).is_some(), "{key}");
        }
        assert_eq!(s["shortcut"], "<Control><Alt><Super>n");
        assert_eq!(s["shortcut_enabled"], false);
        assert_eq!(s["shortcut_ready"], true);
        assert_eq!(s["retention"], "never");
        assert_eq!(s["text_size"], 13);
    }

    #[test]
    fn the_dbus_service_file_activates_the_scratchpad_app() {
        let text = include_str!("../../../../data/io.github.furkan.Ubikit.Scratchpad.service.in");
        assert!(text.starts_with("# SPDX-License-Identifier: GPL-3.0-or-later\n"));
        assert!(text.contains("[D-BUS Service]\n"));
        assert!(text.contains("Name=io.github.furkan.Ubikit.Scratchpad\n"));
        assert!(text.contains("Exec=@BINDIR@/ubikit-scratchpad --gapplication-service\n"));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The scratchpad window (spec §10.2–10.4, §10.6, §18): tab strip, bands,
//! footer, autosave and the hiding rule. The window keeps no data of its
//! own; every change goes to ubikitd. It never places itself; the extension does.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use futures_util::future::join_all;
use gettextrs::{gettext, ngettext, pgettext};
use gtk::gdk;
use serde_json::{json, Value};
use ubikit_core::scratchpad::marks::Mark;
use ubikit_core::scratchpad::{
    clean_name, default_name, next_default_number, Pad, MAX_NAME_CHARS, MAX_PADS,
};

use crate::client::{CallError, Client};
use crate::editor::{Editor, Find};
use crate::export;
use crate::format_bar;
use crate::i18n::fill;
use crate::logic::{
    after_flush, after_quit_saves, band, discard_confirmed, hide_request, mark_sender, merge,
    opacity_alpha, quit_step, save_args, tab_title, Band, BandAction, FocusHold, HideStep,
    PadAction, QuitStep, SaveQueue, Settle, Unwritten, WindowPad, COPIED_MS,
};
use crate::preview::Preview;

const FEATURE: &str = "scratchpad";
const DEFAULT_TEXT_SIZE: u64 = 13;
pub const DEFAULT_SIZE: (i32, i32) = (380, 300);
pub const MIN_SIZE: (i32, i32) = (280, 220);
/// How long focus must stay away before the window hides (menus flip it).
const FOCUS_SETTLE_MS: u64 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Loading,
    Ready,
    /// `load` gave `document: null` (§10.6): only the band.
    Unreadable,
    /// The feature is not running.
    NotInstalled,
    /// ubikitd could not be asked at all.
    Unreachable,
}

fn not_saved_text() -> String {
    gettext("Your notes could not be saved. Copy them elsewhere before quitting.")
}

/// R3: the daemon refused to write over a file changed outside Ubikit.
fn changed_text() -> String {
    gettext("The notes file changed outside Ubikit. Try again to merge.")
}

/// §18: the file broke while this window holds unsent text.
fn stranded_text() -> String {
    gettext(
        "Your notes can't be saved: the notes file can't be read. What you wrote is still in this window.",
    )
}

/// Some text has no pad to go to: the document already has 12.
fn no_room_text() -> String {
    gettext(
        "There is no room for another scratchpad, so some of your notes can't be saved. What you wrote is still in this window.",
    )
}

/// The name of the pad that takes a window's unsent text when the file
/// changed under it (§18 merge rule).
fn copy_name(name: &str) -> String {
    fill(&gettext("{} (unsaved copy)"), &[name])
}

/// Ids of pads the document does not have (yet): ubikitd's ids are UUIDs.
const WINDOW_ONLY: &str = "window-only:";

fn is_window_only(id: &str) -> bool {
    id.starts_with(WINDOW_ONLY)
}

fn not_opened_text() -> String {
    gettext("Your notes could not be opened. They were left unchanged.")
}

fn pad_template() -> String {
    gettext("Scratchpad %d")
}

fn now_ms() -> u64 {
    u64::try_from(glib::monotonic_time() / 1000).unwrap_or(0)
}

struct PadView {
    id: String,
    name: String,
    /// The pad's text as this window last knew it on disk (merge base).
    base: Option<String>,
    page: adw::TabPage,
    editor: Rc<Editor>,
    preview: Rc<Preview>,
    stack: gtk::Stack,
}

#[derive(Clone)]
struct Widgets {
    window: adw::ApplicationWindow,
    tab_view: adw::TabView,
    tab_bar: adw::TabBar,
    add: gtk::Button,
    pin: gtk::ToggleButton,
    band: gtk::Revealer,
    band_label: gtk::Label,
    band_actions: gtk::FlowBox,
    band_buttons: Vec<(BandAction, gtk::Button)>,
    body: gtk::Stack,
    status: adw::StatusPage,
    status_retry: gtk::Button,
    search_bar: gtk::SearchBar,
    search_entry: gtk::SearchEntry,
    format_revealer: gtk::Revealer,
    format_toggle: gtk::ToggleButton,
    preview_toggle: gtk::ToggleButton,
    copy: adw::ButtonContent,
    footer: gtk::Box,
}

/// App-lifetime controller. The window is built on `show` and destroyed on
/// hide, so the process can leave 60 s after (§10.2).
pub struct ScratchpadUi {
    me: Weak<ScratchpadUi>,
    app: adw::Application,
    client: RefCell<Option<Client>>,
    state: RefCell<Value>,
    /// The unique bus name of the ubikitd process that sent `state`.
    state_sender: RefCell<Option<String>>,
    /// Set at startup, once GTK is up.
    css: RefCell<Option<gtk::CssProvider>>,
    css_text: RefCell<String>,
    widgets: RefCell<Option<Widgets>>,
    pads: RefCell<Vec<PadView>>,
    mode: Cell<Mode>,
    queue: RefCell<SaveQueue>,
    /// Session pin; `None` until the first state gives `close_on_click_outside`.
    pinned: Cell<Option<bool>>,
    dialogs: Cell<u32>,
    populating: Cell<bool>,
    hiding: Cell<bool>,
    creating: Cell<bool>,
    /// A load (and its merge) or a recovery action is running.
    busy: Cell<bool>,
    /// The "Unsaved notes will be lost." dialog is up.
    discard_open: Cell<bool>,
    /// A refused Quit (§28) showed the window from hidden: "Unsaved notes
    /// will be lost." follows once the pads are loaded.
    quit_prompt: Cell<bool>,
    window_only_seq: Cell<u64>,
    /// Text ubikitd accepted but may not have written (`save_error`).
    unwritten: RefCell<Unwritten>,
    /// ubikitd came back (or the file turned readable) during a load: load again after it.
    reload_after: Cell<bool>,
    /// The last failure the band shows (a save, a tab action, an export).
    notice: RefCell<Option<String>>,
    /// The last failed save's message; cleared once every save landed.
    save_notice: RefCell<Option<String>>,
    /// The page whose tab context menu is open.
    menu_page: RefCell<Option<adw::TabPage>>,
    save_timer: RefCell<Option<glib::SourceId>>,
    copied_timer: RefCell<Option<glib::SourceId>>,
    focus_timer: RefCell<Option<glib::SourceId>>,
    /// The compositor's move/resize grab, as the daemon state reports it.
    focus_hold: RefCell<FocusHold>,
}

impl ScratchpadUi {
    pub fn new(app: &adw::Application) -> Rc<ScratchpadUi> {
        Rc::new_cyclic(|me| ScratchpadUi {
            me: me.clone(),
            app: app.clone(),
            client: RefCell::new(None),
            state: RefCell::new(Value::Null),
            state_sender: RefCell::new(None),
            css: RefCell::new(None),
            css_text: RefCell::new(String::new()),
            widgets: RefCell::new(None),
            pads: RefCell::new(Vec::new()),
            mode: Cell::new(Mode::Loading),
            queue: RefCell::new(SaveQueue::new()),
            pinned: Cell::new(None),
            dialogs: Cell::new(0),
            populating: Cell::new(false),
            hiding: Cell::new(false),
            creating: Cell::new(false),
            busy: Cell::new(false),
            discard_open: Cell::new(false),
            quit_prompt: Cell::new(false),
            window_only_seq: Cell::new(0),
            unwritten: RefCell::new(Unwritten::default()),
            reload_after: Cell::new(false),
            notice: RefCell::new(None),
            save_notice: RefCell::new(None),
            menu_page: RefCell::new(None),
            save_timer: RefCell::new(None),
            copied_timer: RefCell::new(None),
            focus_timer: RefCell::new(None),
            focus_hold: RefCell::new(FocusHold::default()),
        })
    }

    /// The provider for the text size and background opacity (§10.1, D23).
    pub fn attach_css(&self, provider: gtk::CssProvider) {
        *self.css.borrow_mut() = Some(provider);
        self.css_text.borrow_mut().clear();
        let state = self.state.borrow().clone();
        self.apply_prefs(&state);
    }

    // ---- service ---------------------------------------------------------

    pub fn attach_client(&self) {
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let client = match Client::connect().await {
                Ok(client) => client,
                Err(e) => {
                    eprintln!("ubikit-scratchpad: cannot reach ubikitd: {e}");
                    if let Some(ui) = weak.upgrade().filter(|ui| ui.is_visible()) {
                        ui.set_mode(Mode::Unreachable);
                    }
                    return;
                }
            };
            // With the sender, so a `save_error` seen here can be cleared by
            // that same process's good write, like one from a signal.
            let state = client.state_from(FEATURE).await.ok();
            let Some(ui) = weak.upgrade() else { return };
            let follow = weak.clone();
            client.on_state(FEATURE, move |s, sender| {
                if let Some(ui) = follow.upgrade() {
                    ui.on_state(s, sender.as_deref());
                }
            });
            // A restarted ubikitd starts with the window hidden and without
            // our unsent text: tell it again (§18).
            let restarted = weak.clone();
            client.on_restart(move || {
                let Some(ui) = restarted.upgrade() else {
                    return;
                };
                // A new process: whether its feature runs is unknown until it
                // says so, even if the old one crashed without a "stopped"
                // state. Its first running state then starts a merge.
                ui.state.borrow_mut()["status"] = json!("stopped");
                if ui.is_visible() {
                    ui.send("report_visible", json!({"visible": true}));
                    // The new process may read another file: merge, then resend.
                    if ui.busy.get() {
                        // The running load talks to the old process: merge again after.
                        ui.reload_after.set(true);
                    } else {
                        ui.load();
                    }
                }
            });
            *ui.client.borrow_mut() = Some(client);
            if let Some((state, sender)) = state {
                ui.on_state(state, sender.as_deref());
            }
            if ui.is_visible() {
                ui.send("report_visible", json!({"visible": true}));
                ui.load();
            }
        });
    }

    fn client(&self) -> Option<Client> {
        self.client.borrow().clone()
    }

    /// `sender`: the unique bus name of the ubikitd process (signals only).
    fn on_state(&self, state: Value, sender: Option<&str>) {
        self.apply_prefs(&state);
        let save_error = state["save_error"] == true;
        let running = state["status"] == "running";
        let conflict = state["conflict"] == true;
        if self.unwritten.borrow_mut().on_state_of(
            save_error,
            running,
            mark_sender(sender, conflict),
        ) {
            // Disk may not hold what this window saved: no pad's text is
            // known to be there any more (merge base).
            for p in self.pads.borrow_mut().iter_mut() {
                p.base = None;
            }
        }
        let writable = state["writable"] != false;
        let was_writable = self.state.borrow()["writable"] != false;
        let was_running = self.state.borrow()["status"] == "running";
        let was_grabbed = self.state.borrow()["grabbed"] == true;
        let grabbed = state["grabbed"] == true;
        *self.state.borrow_mut() = state;
        *self.state_sender.borrow_mut() = sender.map(str::to_string);
        if !self.is_visible() {
            return;
        }
        // Only an edge of the state's `grabbed`: a stale `true` the daemon
        // still carries must not re-arm a hold the focus already released.
        if grabbed != was_grabbed {
            self.grab_changed(grabbed);
        }
        if running && !was_running {
            // A feature that starts (again) begins with `visible: false`,
            // also inside the same ubikitd process: tell it the window is up.
            self.send("report_visible", json!({"visible": true}));
        }
        let unsaved = self.queue.borrow().has_unsaved();
        if self.busy.get() {
            // The running load may already be past the document: merge
            // again once it is done if the file just turned readable.
            if self.mode.get() == Mode::Ready
                && running
                && (!was_running || writable && !was_writable)
            {
                self.reload_after.set(true);
            }
            self.update_band();
            return;
        }
        match self.mode.get() {
            // Open pads stay on screen whatever the service says (it also
            // reports "stopped" while it shuts down): their text may exist
            // nowhere else. A save that fails shows the band instead.
            Mode::Loading if !running => self.set_mode(Mode::NotInstalled),
            Mode::NotInstalled | Mode::Unreachable if running => self.load(),
            // A reload failed elsewhere: show only the band, unless the
            // window holds text the daemon never got (it stays visible).
            Mode::Ready if running && !writable && !unsaved => self.load(),
            // Readable again by any route: merge before anything is sent.
            Mode::Ready if running && writable && !was_writable => self.load(),
            // The feature started again (a restarted ubikitd): merge its document.
            Mode::Ready if running && !was_running => self.load(),
            _ => {}
        }
        self.update_band();
    }

    fn apply_prefs(&self, state: &Value) {
        if self.pinned.get().is_none() && state.get("close_on_click_outside").is_some() {
            let pinned = state["close_on_click_outside"] == false;
            self.pinned.set(Some(pinned));
            if let Some(w) = self.widgets() {
                w.pin.set_active(pinned);
            }
        }
        let size = state["text_size"]
            .as_u64()
            .unwrap_or(DEFAULT_TEXT_SIZE)
            .clamp(10, 22);
        let opacity = state["background_opacity"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);
        let css = format!(
            "window.ubikit-scratchpad {{ background-color: alpha(@window_bg_color, {:.3}); }}\n\
             .ubikit-scratchpad-text {{ font-size: {size}pt; }}\n",
            opacity_alpha(opacity)
        );
        let provider = self.css.borrow().clone();
        if let Some(provider) = provider.filter(|_| *self.css_text.borrow() != css) {
            provider.load_from_string(&css);
            *self.css_text.borrow_mut() = css;
        }
    }

    /// Fire-and-forget `Invoke`; a failure goes to the band (never the text).
    fn send(&self, action: &'static str, args: Value) {
        if matches!(action, "create" | "rename" | "delete" | "close" | "reorder") {
            // The pads change: what "Close anyway" gave up is not all there is.
            self.unwritten.borrow_mut().edited();
        }
        let Some(client) = self.client() else { return };
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            if let Err(e) = client.call(FEATURE, action, args).await {
                match weak.upgrade() {
                    Some(ui) if action != "report_visible" => ui.fail(&e),
                    _ => eprintln!("ubikit-scratchpad: {action} failed"),
                }
            }
        });
    }

    /// The service's own `Failed` text, or a generic one (an `UnknownId`
    /// from `create` must not read as "no such pad").
    fn fail(&self, e: &CallError) {
        let text = match e {
            CallError::Failed(m) => m.clone(),
            CallError::Other(_) => gettext("Could not complete."),
        };
        self.set_notice(Some(text));
        if let Some(w) = self.widgets() {
            w.window.error_bell();
        }
    }

    fn set_notice(&self, notice: Option<String>) {
        *self.notice.borrow_mut() = notice;
        self.update_band();
    }

    fn set_save_notice(&self, notice: Option<String>) {
        *self.save_notice.borrow_mut() = notice;
        self.update_band();
    }

    /// The pads hold text the daemon cannot take (§18).
    fn holds_text(&self) -> bool {
        let unwritten = self.mode.get() == Mode::Ready && self.unwritten.borrow().active();
        self.band_kind().holds_text() || unwritten
    }

    fn has_window_only(&self) -> bool {
        self.pads.borrow().iter().any(|p| is_window_only(&p.id))
    }

    fn next_window_only_id(&self) -> String {
        self.window_only_seq.set(self.window_only_seq.get() + 1);
        format!("{WINDOW_ONLY}{}", self.window_only_seq.get())
    }

    fn band_kind(&self) -> Band {
        // The mark outlives the state's `save_error` (a stopped or restarted
        // feature): the window still holds text disk may lack, and says so;
        // over an unreadable file that text needs the recovery actions too.
        let unwritten = self.unwritten.borrow().active();
        let message = self.notice.borrow().is_some()
            || self.save_notice.borrow().is_some()
            || self.state.borrow()["save_error"] == true
            || unwritten;
        band(
            self.mode.get() == Mode::Ready,
            self.state.borrow()["writable"] != false,
            self.queue.borrow().has_unsaved() || unwritten,
            self.has_window_only(),
            message,
            self.state.borrow()["conflict"] == true,
        )
    }

    // ---- loading -----------------------------------------------------------

    /// Asks for the document. A window that already shows pads merges it
    /// (§18 rule) instead of replacing them.
    fn load(&self) {
        let Some(client) = self.client() else { return };
        if self.mode.get() != Mode::Ready {
            self.set_mode(Mode::Loading);
        }
        self.busy.set(true);
        self.update_band();
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let result = client.call(FEATURE, "load", json!({})).await;
            let Some(ui) = weak.upgrade().filter(|ui| ui.is_visible()) else {
                if let Some(ui) = weak.upgrade() {
                    ui.busy.set(false);
                }
                return;
            };
            let shown = ui.mode.get() == Mode::Ready && ui.pad_count() > 0;
            // Text on screen that may exist nowhere else keeps the pads.
            let owes = ui.queue.borrow().has_unsaved()
                || ui.has_window_only()
                || ui.unwritten.borrow().active();
            match result {
                Ok(out) => {
                    ui.apply_prefs(&out);
                    if out["document"].is_null() && shown && owes {
                        // The text stays, with the stranded band (§18).
                        ui.done_loading();
                    } else if out["document"].is_null() {
                        ui.set_mode(Mode::Unreadable);
                        ui.done_loading();
                    } else if shown {
                        let doc = out["document"].clone();
                        drop(ui);
                        merge_document(weak, client, doc).await;
                    } else {
                        ui.populate(&out["document"]);
                        ui.done_loading();
                    }
                }
                Err(e) if shown && owes => {
                    // Never drop pads that hold unsent text.
                    eprintln!("ubikit-scratchpad: cannot load the notes: {}", e.message());
                    ui.fail(&e);
                    ui.done_loading();
                }
                Err(e) => {
                    let running = client
                        .state(FEATURE)
                        .await
                        .is_ok_and(|s| s["status"] == "running");
                    if running {
                        eprintln!("ubikit-scratchpad: cannot load the notes: {}", e.message());
                        ui.set_mode(Mode::Unreachable);
                    } else {
                        ui.set_mode(Mode::NotInstalled);
                    }
                    ui.done_loading();
                }
            }
        });
    }

    fn done_loading(&self) {
        self.busy.set(false);
        self.update_band();
        if self.quit_prompt.take() && self.holds_text() {
            self.ask_discard();
        }
        if self.mode.get() != Mode::Ready {
            self.reload_after.set(false);
        } else if self.reload_after.take() {
            // Never resend to a document no merge has seen.
            self.load();
        } else {
            self.retry_saves();
        }
    }

    /// Replaces every page with the daemon's document (all pads, even more
    /// than 12 from an older file).
    fn populate(&self, doc: &Value) {
        let Some(w) = self.widgets() else { return };
        self.clear_pages(&w);
        let pads = doc["pads"].as_array().cloned().unwrap_or_default();
        let selected = doc["selected_id"].as_str().unwrap_or_default().to_string();
        self.populating.set(true);
        for pad in &pads {
            let (Some(id), Some(text)) = (pad["id"].as_str(), pad["text"].as_str()) else {
                continue;
            };
            let name = pad["name"].as_str().unwrap_or_default();
            self.add_page(&w, id, name, text, Some(text));
        }
        let page = self
            .pads
            .borrow()
            .iter()
            .find(|p| p.id == selected)
            .map(|p| p.page.clone());
        if let Some(page) = page {
            w.tab_view.set_selected_page(&page);
        }
        self.populating.set(false);
        // The window shows this process's memory and nothing of its own now:
        // the mark is worth keeping only if that process still reports the error.
        self.unwritten.borrow_mut().populated(
            self.state.borrow()["save_error"] == true,
            mark_sender(
                self.state_sender.borrow().as_deref(),
                self.state.borrow()["conflict"] == true,
            ),
        );
        self.set_mode(Mode::Ready);
        self.selection_changed();
    }

    fn clear_pages(&self, w: &Widgets) {
        self.populating.set(true);
        let pages: Vec<adw::TabPage> = self.pads.borrow_mut().drain(..).map(|p| p.page).collect();
        for page in pages {
            w.tab_view.close_page(&page);
        }
        self.populating.set(false);
    }

    fn add_page(
        &self,
        w: &Widgets,
        id: &str,
        name: &str,
        text: &str,
        base: Option<&str>,
    ) -> adw::TabPage {
        let editor = Rc::new(Editor::new());
        editor.set_initial_text(text);
        let preview = Rc::new(Preview::new());
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        stack.add_named(&editor.widget(), Some("edit"));
        stack.add_named(&preview.widget(), Some("preview"));
        let page = w.tab_view.append(&stack);
        let position = self.pads.borrow().len();
        page.set_title(&tab_title(name, position, &pad_template()));
        // By page, not id: a stranded pad may get a new id (`adopt`).
        let weak = self.me.clone();
        let weak_page = page.downgrade();
        editor.buffer().connect_changed(move |_| {
            if let (Some(ui), Some(page)) = (weak.upgrade(), weak_page.upgrade()) {
                ui.edited(&page);
            }
        });
        self.pads.borrow_mut().push(PadView {
            id: id.to_string(),
            name: name.to_string(),
            base: base.map(str::to_string),
            page: page.clone(),
            editor,
            preview,
            stack,
        });
        page
    }

    // ---- saving ------------------------------------------------------------

    fn edited(&self, page: &adw::TabPage) {
        if self.populating.get() {
            return;
        }
        let Some(pad) = self.pad_of(page) else { return };
        self.unwritten.borrow_mut().edited();
        // A window-only pad has no id in the document yet: nothing to send.
        if !is_window_only(&pad.id) {
            self.queue
                .borrow_mut()
                .edit(&pad.id, &pad.editor.text(), now_ms());
        }
        // The user moved on from a refused action.
        if self.notice.borrow().is_some() {
            self.set_notice(None);
        }
        self.schedule_save();
        if self.current().is_some_and(|p| p.id == pad.id) {
            self.update_footer();
        }
        self.update_band();
    }

    fn schedule_save(&self) {
        if let Some(id) = self.save_timer.borrow_mut().take() {
            id.remove();
        }
        let Some(deadline) = self.queue.borrow().next_deadline() else {
            return;
        };
        let wait = deadline.saturating_sub(now_ms());
        let weak = self.me.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(wait), move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.save_timer.borrow_mut().take();
            if ui.busy.get() {
                // A merge decides first; `done_loading` sends the rest.
                return;
            }
            let due = ui.queue.borrow_mut().due(now_ms());
            ui.send_saves(due);
            ui.schedule_save();
        });
        *self.save_timer.borrow_mut() = Some(id);
    }

    fn send_saves(&self, items: Vec<(String, String)>) {
        for (id, text) in items {
            glib::spawn_future_local(save_one(self.me.clone(), self.client(), id, text, false));
        }
    }

    /// Sends everything not yet confirmed (ubikitd came back).
    fn retry_saves(&self) {
        let items = self.queue.borrow_mut().flush();
        self.send_saves(items);
    }

    // ---- visibility -------------------------------------------------------

    pub fn show(&self) {
        if let Some(w) = self.widgets().filter(|w| w.window.is_visible()) {
            w.window.present();
            return;
        }
        self.ensure_window();
        let Some(w) = self.widgets() else { return };
        w.window.present();
        self.send("report_visible", json!({"visible": true}));
        if self.client().is_some() {
            self.load();
        }
    }

    pub fn toggle(&self) {
        if self.is_visible() {
            self.request_hide(true);
        } else {
            self.show();
        }
    }

    /// Hides once every unsent edit is confirmed; any failure keeps the
    /// window open with the band and the text in memory (D16). `explicit`:
    /// asked for by the user or ubikitd, not by a focus change.
    pub fn request_hide(&self, explicit: bool) {
        if self.hiding.get() || !self.is_visible() {
            return;
        }
        if self.busy.get() {
            // A load or a recovery is moving text around: not now.
            return;
        }
        match hide_request(self.holds_text(), explicit) {
            HideStep::AskDiscard => return self.ask_discard(),
            HideStep::Flush => {}
            _ => return,
        }
        if let Some(id) = self.save_timer.borrow_mut().take() {
            id.remove();
        }
        let items = self.queue.borrow_mut().flush();
        if items.is_empty() && !self.queue.borrow().has_unsaved() {
            self.hide_now();
            return;
        }
        self.hiding.set(true);
        let weak = self.me.clone();
        let client = self.client();
        glib::spawn_future_local(async move {
            let saves = items
                .into_iter()
                .map(|(id, text)| save_one(weak.clone(), client.clone(), id, text, false));
            let all_ok = join_all(saves).await.into_iter().all(|ok| ok);
            let Some(ui) = weak.upgrade() else { return };
            ui.hiding.set(false);
            let Some(w) = ui.widgets() else { return };
            let refocused = !explicit && w.window.is_active();
            let unsaved = ui.queue.borrow().has_unsaved();
            match after_flush(all_ok, unsaved, refocused) {
                HideStep::Hide => ui.hide_now(),
                // Typed while saving: go round again.
                HideStep::Again => ui.request_hide(explicit),
                _ if !all_ok => w.window.error_bell(),
                _ => {}
            }
        });
    }

    /// A stranded window (§18) closes only after "Unsaved notes will be lost."
    fn ask_discard(&self) {
        let Some(w) = self.widgets() else { return };
        if self.discard_open.replace(true) {
            return;
        }
        let dialog = adw::AlertDialog::builder()
            .body(gettext("Unsaved notes will be lost."))
            .heading_use_markup(false)
            .body_use_markup(false)
            .build();
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("copy", &gettext("Copy all")),
            ("close", &gettext("Close anyway")),
        ]);
        dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("copy"));
        dialog.set_close_response("cancel");
        let weak = self.me.clone();
        let window = w.window.clone();
        self.dialog_opened();
        glib::spawn_future_local(async move {
            let response = dialog.clone().choose_future(Some(&window)).await;
            let Some(ui) = weak.upgrade() else { return };
            ui.dialog_closed();
            ui.discard_open.set(false);
            if discard_confirmed(&response) {
                ui.queue.borrow_mut().discard();
                // Recorded, so the daemon's continuing save error does not
                // stop the next Quit or Restart (§28) until a new edit.
                ui.unwritten.borrow_mut().discard();
                ui.hide_now();
            } else if response == "copy" {
                ui.copy_every_pad();
                // Still the user's choice whether to close now.
                ui.ask_discard();
            }
        });
    }

    /// Every pad's title and text to the clipboard.
    fn copy_every_pad(&self) {
        let Some(w) = self.widgets() else { return };
        let all: Vec<String> = self
            .pads
            .borrow()
            .iter()
            .map(|p| format!("{}\n{}", p.page.title(), p.editor.text()))
            .collect();
        w.window.clipboard().set_text(&all.join("\n\n"));
    }

    fn hide_now(&self) {
        for slot in [&self.save_timer, &self.copied_timer, &self.focus_timer] {
            if let Some(id) = slot.borrow_mut().take() {
                id.remove();
            }
        }
        let Some(w) = self.widgets.borrow_mut().take() else {
            return;
        };
        self.populating.set(true);
        self.pads.borrow_mut().clear();
        self.populating.set(false);
        self.menu_page.borrow_mut().take();
        *self.notice.borrow_mut() = None;
        *self.save_notice.borrow_mut() = None;
        self.mode.set(Mode::Loading);
        self.dialogs.set(0);
        *self.focus_hold.borrow_mut() = FocusHold::default();
        self.send("report_visible", json!({"visible": false}));
        w.window.destroy();
    }

    /// ubikitd's Restart and Quit (§27, §28): leaves only once disk has
    /// everything the window shows. Otherwise the window stays with its band
    /// (and "Unsaved notes will be lost." for a stranded one) and the app
    /// keeps its bus name, so ubikitd gives up and keeps running.
    pub fn quit_saved(&self) {
        let step = quit_step(
            self.has_window_only(),
            self.unwritten.borrow().active(),
            self.holds_text(),
            self.queue.borrow().has_unsaved(),
        );
        match step {
            QuitStep::Leave => return self.app.quit(),
            QuitStep::Refuse => return self.refuse_quit(),
            QuitStep::Save => {}
        }
        if let Some(id) = self.save_timer.borrow_mut().take() {
            id.remove();
        }
        let items = self.queue.borrow_mut().flush();
        let weak = self.me.clone();
        let client = self.client();
        glib::spawn_future_local(async move {
            let saves = items
                .into_iter()
                .map(|(id, text)| save_one(weak.clone(), client.clone(), id, text, true));
            let all_ok = join_all(saves).await.into_iter().all(|ok| ok);
            let Some(ui) = weak.upgrade() else { return };
            let unsaved = ui.queue.borrow().has_unsaved();
            let unwritten = ui.unwritten.borrow().active();
            match after_quit_saves(all_ok, unsaved, unwritten) {
                QuitStep::Leave => ui.app.quit(),
                _ => ui.refuse_quit(),
            }
        });
    }

    fn refuse_quit(&self) {
        eprintln!("ubikit-scratchpad: quit refused, the window holds unsaved notes");
        let shown = self.is_visible() && self.mode.get() == Mode::Ready;
        self.show();
        if shown {
            if self.holds_text() {
                self.ask_discard();
            }
        } else {
            // Shown from hidden: the pads arrive with the load; ask then.
            self.quit_prompt.set(true);
        }
    }

    /// SIGTERM (§21): try to send what is unsent, then leave.
    pub fn terminate(&self, grace_ms: u64) {
        let items = self.queue.borrow_mut().flush();
        let app = self.app.clone();
        if items.is_empty() {
            app.quit();
            return;
        }
        let weak = self.me.clone();
        let client = self.client();
        glib::timeout_add_local_once(Duration::from_millis(grace_ms), {
            let app = app.clone();
            move || app.quit()
        });
        glib::spawn_future_local(async move {
            let saves = items
                .into_iter()
                .map(|(id, text)| save_one(weak.clone(), client.clone(), id, text, false));
            join_all(saves).await;
            app.quit();
        });
    }

    fn is_visible(&self) -> bool {
        self.widgets
            .borrow()
            .as_ref()
            .is_some_and(|w| w.window.is_visible())
    }

    fn widgets(&self) -> Option<Widgets> {
        self.widgets.borrow().clone()
    }

    fn pinned(&self) -> bool {
        self.pinned.get().unwrap_or(false)
    }

    /// `is-active` changed. Opening or closing a menu flips it for a moment
    /// on Wayland, so the hiding rule is applied once it settles.
    fn focus_lost(&self, active: bool) {
        let settle = self.focus_hold.borrow_mut().focus_changed(active);
        self.settle(settle);
    }

    /// The daemon state's `grabbed`: the compositor is moving or resizing
    /// the window (it takes the focus away meanwhile), or has finished.
    fn grab_changed(&self, grabbed: bool) {
        let Some(w) = self.widgets() else { return };
        let settle = self
            .focus_hold
            .borrow_mut()
            .grab_changed(grabbed, w.window.is_active());
        self.settle(settle);
    }

    fn settle(&self, settle: Settle) {
        if settle == Settle::Keep {
            return;
        }
        if let Some(id) = self.focus_timer.borrow_mut().take() {
            id.remove();
        }
        if settle == Settle::Cancel {
            return;
        }
        let weak = self.me.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(FOCUS_SETTLE_MS), move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.focus_timer.borrow_mut().take();
            let Some(w) = ui.widgets() else { return };
            // An open menu (ours, the tab menu, the editor's) counts as a dialog.
            let dialog_open = ui.dialogs.get() > 0 || popover_open(w.window.upcast_ref());
            let hide =
                ui.focus_hold
                    .borrow()
                    .should_hide(ui.pinned(), dialog_open, w.window.is_active());
            if hide {
                ui.request_hide(false);
            }
        });
        *self.focus_timer.borrow_mut() = Some(id);
    }

    // ---- pads --------------------------------------------------------------

    fn current(&self) -> Option<Current> {
        let page = self.widgets()?.tab_view.selected_page()?;
        self.pad_of(&page)
    }

    fn pad_of(&self, page: &adw::TabPage) -> Option<Current> {
        self.pads
            .borrow()
            .iter()
            .find(|p| p.page == *page)
            .map(Current::of)
    }

    /// The name `create` gives a new pad: "Scratchpad <smallest free n>".
    fn next_name(&self) -> String {
        let template = pad_template();
        let pads: Vec<Pad> = self
            .pads
            .borrow()
            .iter()
            .map(|p| Pad {
                id: p.id.clone(),
                name: p.name.clone(),
                text: String::new(),
                modified_at: None,
            })
            .collect();
        default_name(&template, next_default_number(&pads, &template))
    }

    fn pad_count(&self) -> usize {
        self.pads.borrow().len()
    }

    /// `+`, Ctrl+T and the menu (§10.3, §10.4).
    fn new_pad(&self) {
        let Some(w) = self.widgets() else { return };
        if self.mode.get() != Mode::Ready || self.creating.get() {
            return;
        }
        if self.pad_count() >= MAX_PADS {
            w.window.error_bell();
            return;
        }
        let Some(client) = self.client() else { return };
        self.unwritten.borrow_mut().edited();
        self.creating.set(true);
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let created = client.call(FEATURE, "create", json!({})).await;
            let id = created
                .as_ref()
                .ok()
                .and_then(|v| v["id"].as_str())
                .map(str::to_string);
            let Some(ui) = weak.upgrade() else { return };
            ui.creating.set(false);
            let Some(w) = ui.widgets() else { return };
            match (created, id) {
                (Ok(_), Some(id)) => {
                    // The daemon's rule on the names this window shows
                    // (no `load`: it would apply retention and send every text).
                    let name = ui.next_name();
                    let page = ui.add_page(&w, &id, &name, "", Some(""));
                    w.tab_view.set_selected_page(&page);
                    ui.update_tabs();
                }
                (Err(e), _) => ui.fail(&e),
                (Ok(_), None) => ui.fail(&CallError::Other(String::new())),
            }
        });
    }

    fn rename_pad(&self, page: Option<adw::TabPage>) {
        let Some(w) = self.widgets() else { return };
        let Some(pad) = page
            .or_else(|| w.tab_view.selected_page())
            .and_then(|p| self.pad_of(&p))
        else {
            return;
        };
        let entry = gtk::Entry::builder()
            .text(pad.name.as_str())
            .max_length(MAX_NAME_CHARS as i32)
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::builder()
            .heading(gettext("Rename scratchpad"))
            .heading_use_markup(false)
            .body_use_markup(false)
            .extra_child(&entry)
            .focus_widget(&entry)
            .build();
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("rename", &gettext("Rename")),
        ]);
        dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("rename"));
        dialog.set_close_response("cancel");
        dialog.set_response_enabled("rename", !clean_name(&pad.name).is_empty());
        let weak_dialog = dialog.downgrade();
        entry.connect_changed(move |e| {
            if let Some(d) = weak_dialog.upgrade() {
                d.set_response_enabled("rename", !clean_name(&e.text()).is_empty());
            }
        });
        let weak = self.me.clone();
        let window = w.window.clone();
        self.dialog_opened();
        glib::spawn_future_local(async move {
            let response = dialog.clone().choose_future(Some(&window)).await;
            let raw = entry.text().to_string();
            let Some(ui) = weak.upgrade() else { return };
            ui.dialog_closed();
            if response != "rename" {
                return;
            }
            let name = clean_name(&raw);
            if name.is_empty() {
                return;
            }
            if is_window_only(&pad.id) {
                if let Some(p) = ui.pads.borrow_mut().iter_mut().find(|p| p.id == pad.id) {
                    p.name = name;
                }
                ui.update_tabs();
                return;
            }
            let Some(client) = ui.client() else { return };
            ui.unwritten.borrow_mut().edited();
            let result = client
                .call(FEATURE, "rename", json!({"id": pad.id, "name": raw}))
                .await;
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Ok(_) => {
                    if let Some(p) = ui.pads.borrow_mut().iter_mut().find(|p| p.id == pad.id) {
                        p.name = name;
                    }
                    ui.update_tabs();
                }
                Err(e) => ui.fail(&e),
            }
        });
    }

    /// Ctrl+W: closes the selected pad, or hides the window if it is the last.
    fn close_or_hide(&self) {
        let Some(w) = self.widgets() else { return };
        if self.mode.get() != Mode::Ready || self.pad_count() <= 1 {
            self.request_hide(true);
        } else if let Some(page) = w.tab_view.selected_page() {
            w.tab_view.close_page(&page);
        }
    }

    fn close_pad(&self, page: Option<adw::TabPage>) {
        let Some(w) = self.widgets() else { return };
        if let Some(page) = page.or_else(|| w.tab_view.selected_page()) {
            if self.pad_count() > 1 {
                w.tab_view.close_page(&page);
            }
        }
    }

    /// The tab view's close-page: answered later with `close_page_finish`.
    fn close_requested(&self, page: &adw::TabPage) -> glib::Propagation {
        if self.populating.get() {
            return glib::Propagation::Proceed;
        }
        let Some(w) = self.widgets() else {
            return glib::Propagation::Proceed;
        };
        let pad = self.pad_of(page);
        match pad {
            Some(pad) if self.pad_count() > 1 && self.mode.get() == Mode::Ready => {
                if pad.editor.is_empty() {
                    self.close_confirmed(page.clone(), pad.id);
                } else {
                    self.confirm_close(&w, page.clone(), pad);
                }
            }
            _ => w.tab_view.close_page_finish(page, false),
        }
        glib::Propagation::Stop
    }

    fn confirm_close(&self, w: &Widgets, page: adw::TabPage, pad: Current) {
        let dialog = adw::AlertDialog::builder()
            .body(fill(
                &gettext("Delete “{}” and everything in it?"),
                &[&pad.title],
            ))
            .heading_use_markup(false)
            .body_use_markup(false)
            .build();
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("delete", &gettext("Delete")),
        ]);
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let weak = self.me.clone();
        let window = w.window.clone();
        self.dialog_opened();
        glib::spawn_future_local(async move {
            let response = dialog.choose_future(Some(&window)).await;
            let Some(ui) = weak.upgrade() else { return };
            ui.dialog_closed();
            if response == "delete" {
                ui.close_confirmed(page, pad.id);
            } else if let Some(w) = ui.widgets() {
                w.tab_view.close_page_finish(&page, false);
            }
        });
    }

    fn close_confirmed(&self, page: adw::TabPage, id: String) {
        if is_window_only(&id) {
            // Not in the document: only the window has it.
            self.pads.borrow_mut().retain(|p| p.id != id);
            if let Some(w) = self.widgets() {
                w.tab_view.close_page_finish(&page, true);
            }
            self.update_tabs();
            self.update_band();
            return;
        }
        let client = self.client();
        let weak = self.me.clone();
        self.unwritten.borrow_mut().edited();
        glib::spawn_future_local(async move {
            let result = match client {
                Some(c) => c.call(FEATURE, "close", json!({"id": id})).await,
                None => Err(CallError::Other(String::new())),
            };
            let Some(ui) = weak.upgrade() else { return };
            let Some(w) = ui.widgets() else { return };
            match result {
                Ok(_) => {
                    ui.queue.borrow_mut().forget(&id);
                    ui.pads.borrow_mut().retain(|p| p.id != id);
                    w.tab_view.close_page_finish(&page, true);
                    ui.update_tabs();
                }
                Err(e) => {
                    w.tab_view.close_page_finish(&page, false);
                    ui.fail(&e);
                }
            }
        });
    }

    fn selection_changed(&self) {
        if self.populating.get() {
            return;
        }
        let Some(w) = self.widgets() else { return };
        let Some(pad) = self.current() else { return };
        if self.mode.get() == Mode::Ready && !is_window_only(&pad.id) && !self.busy.get() {
            self.send("select", json!({"id": pad.id}));
        }
        let needle = w.search_entry.text();
        if w.search_bar.is_search_mode() {
            pad.editor.set_search(&needle);
        }
        self.update_footer();
        self.update_tabs();
        if pad.stack.visible_child_name().as_deref() == Some("edit") {
            pad.editor.view().grab_focus();
        }
    }

    fn reordered(&self) {
        // Only a permutation of the document's ids may be sent.
        if self.populating.get() || self.mode.get() != Mode::Ready || self.has_window_only() {
            return;
        }
        let Some(w) = self.widgets() else { return };
        let ids: Vec<String> = (0..w.tab_view.n_pages())
            .filter_map(|i| self.pad_of(&w.tab_view.nth_page(i)).map(|p| p.id))
            .collect();
        self.send("reorder", json!({"ids": ids}));
        self.update_tabs();
    }

    // ---- view state --------------------------------------------------------

    fn set_mode(&self, mode: Mode) {
        self.mode.set(mode);
        let Some(w) = self.widgets() else { return };
        if mode != Mode::Ready {
            self.clear_pages(&w);
            w.search_bar.set_search_mode(false);
            w.format_toggle.set_active(false);
        }
        let ready = mode == Mode::Ready;
        w.tab_bar.set_sensitive(ready);
        w.tab_view.set_sensitive(ready);
        w.footer.set_sensitive(ready);
        match mode {
            Mode::Ready => w.body.set_visible_child_name("pads"),
            Mode::Unreadable => w.body.set_visible_child_name("unreadable"),
            Mode::Loading => w.body.set_visible_child_name("blank"),
            Mode::NotInstalled => {
                w.status.set_title(&gettext("Scratchpad is not installed"));
                w.status.set_description(None);
                w.status_retry.set_visible(false);
                w.body.set_visible_child_name("status");
            }
            Mode::Unreachable => {
                // Only our own text: the status page's description is markup.
                w.status.set_title(&not_opened_text());
                w.status.set_description(None);
                w.status_retry.set_visible(true);
                w.body.set_visible_child_name("status");
            }
        }
        for name in [
            "new-pad",
            "rename-pad",
            "close-pad",
            "save-file",
            "tab-rename",
            "tab-close",
        ] {
            if let Some(action) = w
                .window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(ready);
            }
        }
        self.update_tabs();
        self.update_footer();
        self.update_band();
    }

    fn update_tabs(&self) {
        let Some(w) = self.widgets() else { return };
        let count = self.pad_count();
        let full = count >= MAX_PADS;
        w.add.set_sensitive(!full && self.mode.get() == Mode::Ready);
        w.add.set_tooltip_text(Some(&if full {
            fill(
                &ngettext(
                    "You can keep up to {} scratchpad",
                    "You can keep up to {} scratchpads",
                    MAX_PADS as u32,
                ),
                &[&MAX_PADS.to_string()],
            )
        } else {
            gettext("New scratchpad")
        }));
        let template = pad_template();
        for i in 0..w.tab_view.n_pages() {
            let page = w.tab_view.nth_page(i);
            if let Some(pad) = self.pad_of(&page) {
                page.set_title(&tab_title(&pad.name, i as usize, &template));
            }
        }
        let closable = count > 1 && self.mode.get() == Mode::Ready;
        for name in ["close-pad", "tab-close"] {
            if let Some(action) = w
                .window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(closable);
            }
        }
    }

    fn update_footer(&self) {
        let Some(w) = self.widgets() else { return };
        let Some(pad) = self.current() else {
            w.preview_toggle.set_visible(false);
            return;
        };
        let previewing = pad.stack.visible_child_name().as_deref() == Some("preview");
        // Preview is hidden while the pad is empty.
        w.preview_toggle
            .set_visible(previewing || !pad.editor.is_empty());
        if w.preview_toggle.is_active() != previewing {
            w.preview_toggle.set_active(previewing);
        }
        w.preview_toggle.set_tooltip_text(Some(&if previewing {
            gettext("Edit text")
        } else {
            gettext("Show formatting")
        }));
        w.preview_toggle.set_icon_name(if previewing {
            "document-edit-symbolic"
        } else {
            "view-reveal-symbolic"
        });
        w.format_revealer.set_sensitive(!previewing);
    }

    fn update_band(&self) {
        let Some(w) = self.widgets() else { return };
        let kind = self.band_kind();
        let text = match kind {
            Band::Hidden => None,
            Band::Stranded => Some(stranded_text()),
            Band::NoRoom => Some(no_room_text()),
            Band::Conflict => Some(changed_text()),
            Band::Message => self
                .notice
                .borrow()
                .clone()
                .or_else(|| self.save_notice.borrow().clone())
                .or_else(|| Some(not_saved_text())),
        };
        if let Some(text) = &text {
            w.band_label.set_text(text);
            w.band_label.set_tooltip_text(Some(text));
        }
        let actions = kind.actions();
        for (action, button) in &w.band_buttons {
            button.set_visible(actions.contains(action));
        }
        // One recovery at a time: no second click while one runs.
        w.band_actions.set_sensitive(!self.busy.get());
        w.band_actions.set_visible(!actions.is_empty());
        w.band.set_reveal_child(text.is_some());
    }

    fn set_preview(&self, on: bool) {
        let Some(pad) = self.current() else { return };
        let previewing = pad.stack.visible_child_name().as_deref() == Some("preview");
        if on != previewing {
            if on {
                pad.preview.show(&pad.editor.text());
                pad.stack.set_visible_child_name("preview");
            } else {
                pad.stack.set_visible_child_name("edit");
                pad.editor.view().grab_focus();
            }
        }
        self.update_footer();
    }

    fn apply_mark(&self, mark: Mark) {
        if let Some(pad) = self.current() {
            format_bar::apply(&pad.editor, mark);
        }
    }

    fn copy_all(&self) {
        let Some(w) = self.widgets() else { return };
        let Some(pad) = self.current() else { return };
        w.window.clipboard().set_text(&pad.editor.text());
        w.copy.set_label(&gettext("Copied"));
        w.copy.set_icon_name("object-select-symbolic");
        if let Some(id) = self.copied_timer.borrow_mut().take() {
            id.remove();
        }
        let weak = self.me.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(COPIED_MS), move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.copied_timer.borrow_mut().take();
            if let Some(w) = ui.widgets() {
                w.copy.set_label(&gettext("Copy all"));
                w.copy.set_icon_name("edit-copy-symbolic");
            }
        });
        *self.copied_timer.borrow_mut() = Some(id);
    }

    fn save_file(&self) {
        let Some(w) = self.widgets() else { return };
        let Some(pad) = self.current() else { return };
        let window: gtk::Window = w.window.clone().upcast();
        let weak = self.me.clone();
        self.dialog_opened();
        glib::spawn_future_local(async move {
            let result = export::save(&window, &pad.title, pad.editor.text()).await;
            let Some(ui) = weak.upgrade() else { return };
            ui.dialog_closed();
            if let Err(message) = result {
                ui.set_notice(Some(message));
            }
        });
    }

    fn clear_text(&self) {
        if let Some(pad) = self.current() {
            pad.editor.clear();
            pad.editor.view().grab_focus();
        }
    }

    fn open_settings(&self) {
        let Some(client) = self.client() else { return };
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            if let Err(e) = client.open_settings(FEATURE).await {
                eprintln!("ubikit-scratchpad: cannot open the settings: {e}");
                if let Some(ui) = weak.upgrade() {
                    ui.fail(&CallError::Other(e));
                }
            }
        });
    }

    fn dialog_opened(&self) {
        self.dialogs.set(self.dialogs.get() + 1);
    }

    /// A dialog closed. If focus went elsewhere meanwhile, the window waits
    /// for the next focus change instead of vanishing under the user.
    fn dialog_closed(&self) {
        self.dialogs.set(self.dialogs.get().saturating_sub(1));
    }

    // ---- find --------------------------------------------------------------

    fn find(&self, how: Find) {
        let Some(w) = self.widgets() else { return };
        if self.mode.get() != Mode::Ready {
            return;
        }
        if !w.search_bar.is_search_mode() {
            w.search_bar.set_search_mode(true);
            w.search_entry.grab_focus();
            return;
        }
        if let Some(pad) = self.current() {
            if !pad.editor.find(how) && !w.search_entry.text().is_empty() {
                w.window.error_bell();
            }
        }
    }

    fn search_changed(&self) {
        let Some(w) = self.widgets() else { return };
        if let Some(pad) = self.current() {
            pad.editor.set_search(&w.search_entry.text());
            pad.editor.find(Find::Here);
        }
    }

    fn search_closed(&self) {
        let editors: Vec<Rc<Editor>> = self
            .pads
            .borrow()
            .iter()
            .map(|p| p.editor.clone())
            .collect();
        for editor in editors {
            editor.set_search("");
        }
        if let Some(pad) = self.current() {
            pad.editor.view().grab_focus();
        }
    }

    /// Esc (§10.4): the find bar first, else hide. Input methods see the key
    /// before this handler, so a preedit keeps its Esc.
    fn escape(&self) {
        let Some(w) = self.widgets() else { return };
        if w.search_bar.is_search_mode() {
            w.search_bar.set_search_mode(false);
        } else {
            self.request_hide(true);
        }
    }

    // ---- band actions ------------------------------------------------------

    /// "Try again": re-read the file. A stranded window keeps its pads and
    /// hands them to the readable document (§18).
    fn try_again(&self) {
        let Some(client) = self.client() else { return };
        if self.busy.replace(true) {
            return;
        }
        self.update_band();
        let keep = self.mode.get() == Mode::Ready;
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let result = client.call(FEATURE, "reload", json!({})).await;
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Err(e) => {
                    ui.fail(&e);
                    ui.done_loading();
                }
                Ok(state) if keep && state["writable"] == false => {
                    if let Some(w) = ui.widgets() {
                        w.window.error_bell();
                    }
                    ui.done_loading();
                }
                // Merges into the pads on screen when there are any.
                Ok(_) => ui.load(),
            }
        });
    }

    fn open_folder(&self) {
        let Some(w) = self.widgets() else { return };
        let dir = glib::user_data_dir().join("ubikit").join("scratchpad");
        // The shared helper gives the file manager the session's LANGUAGE,
        // not Ubikit's own (§27).
        ubikit_core::language::launch::open_uri(
            &gio::File::for_path(dir).uri(),
            &gtk::prelude::WidgetExt::display(&w.window).app_launch_context(),
            |result| {
                if let Err(e) = result {
                    eprintln!(
                        "ubikit-scratchpad: cannot open the notes folder: {:?}",
                        e.kind::<gio::IOErrorEnum>()
                    );
                }
            },
        );
    }

    fn set_aside(&self) {
        let Some(w) = self.widgets() else { return };
        if self.busy.get() {
            return;
        }
        let keep = self.mode.get() == Mode::Ready && self.pad_count() > 0;
        let body = if keep {
            gettext(
                "The unreadable file is kept as pads.json.bad-<time> and the scratchpads in this window are saved to a new file.",
            )
        } else {
            gettext(
                "The unreadable file is kept as pads.json.bad-<time> and you start with an empty scratchpad.",
            )
        };
        let dialog = adw::AlertDialog::builder()
            .heading(gettext("Set aside and start over"))
            .body(body)
            .heading_use_markup(false)
            .body_use_markup(false)
            .build();
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("set_aside", &gettext("Set aside and start over")),
        ]);
        dialog.set_response_appearance("set_aside", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let weak = self.me.clone();
        let window = w.window.clone();
        self.dialog_opened();
        glib::spawn_future_local(async move {
            let response = dialog.choose_future(Some(&window)).await;
            let Some(ui) = weak.upgrade() else { return };
            ui.dialog_closed();
            if response != "set_aside" || ui.busy.replace(true) {
                return;
            }
            ui.update_band();
            let Some(client) = ui.client() else {
                ui.done_loading();
                return;
            };
            let result = client.call(FEATURE, "set_aside", json!({})).await;
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Err(e) => {
                    ui.fail(&e);
                    if keep {
                        ui.done_loading();
                    } else {
                        ui.load();
                    }
                }
                // The pads on screen merge into the fresh file (every one is
                // window-only there), not an empty start.
                Ok(_) => ui.load(),
            }
        });
    }
}

/// A copy of one pad's handles, so no borrow of the list is held while GTK
/// runs signal handlers.
#[derive(Clone)]
struct Current {
    id: String,
    name: String,
    /// What the tab shows (a fallback for an empty name).
    title: String,
    editor: Rc<Editor>,
    preview: Rc<Preview>,
    stack: gtk::Stack,
}

impl Current {
    fn of(p: &PadView) -> Current {
        Current {
            id: p.id.clone(),
            name: p.name.clone(),
            title: p.page.title().to_string(),
            editor: p.editor.clone(),
            preview: p.preview.clone(),
            stack: p.stack.clone(),
        }
    }
}

/// The §18 merge rule applied to a document that arrived while the window
/// shows pads (Try again, Set aside, a restarted ubikitd, any load): the
/// file's text is shown wherever the window owes nothing; unsent text over a
/// changed file moves to a copy pad; pads the document lacks are recreated;
/// text without room stays in the window only. Then everything owed is sent.
async fn merge_document(weak: Weak<ScratchpadUi>, client: Client, doc: Value) {
    let Some(ui) = weak.upgrade() else { return };
    let Some(w) = ui.widgets() else {
        ui.busy.set(false);
        return;
    };
    let file: Vec<(String, String, String)> = doc["pads"]
        .as_array()
        .map(|pads| {
            pads.iter()
                .filter_map(|p| {
                    Some((
                        p["id"].as_str()?.to_string(),
                        p["name"].as_str().unwrap_or_default().to_string(),
                        p["text"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let shown: Vec<(String, String, String, Option<String>, adw::TabPage)> = ui
        .pads
        .borrow()
        .iter()
        .map(|p| {
            (
                p.id.clone(),
                p.page.title().to_string(),
                p.editor.text(),
                p.base.clone(),
                p.page.clone(),
            )
        })
        .collect();
    // The mark as planned with: a failure reported during the awaits below
    // is kept (`merged_unless_changed`).
    let unwritten_planned = ui.unwritten.borrow().clone();
    let unwritten = unwritten_planned.active();
    let plan = {
        let queue = ui.queue.borrow();
        let window: Vec<WindowPad> = shown
            .iter()
            .map(|(id, title, text, base, _)| WindowPad {
                id,
                title,
                text,
                base: base.as_deref(),
                unsent: is_window_only(id) || queue.owes(id) || unwritten,
            })
            .collect();
        let file_refs: Vec<(&str, &str)> = file
            .iter()
            .map(|(id, _, text)| (id.as_str(), text.as_str()))
            .collect();
        merge(&file_refs, &window, MAX_PADS, &copy_name)
    };

    // The window changes at once, before any further call.
    ui.populating.set(true);
    let mut targets: Vec<Option<adw::TabPage>> = vec![None; shown.len()];
    for (i, action) in plan.actions.iter().enumerate() {
        let (id, _, _, _, page) = &shown[i];
        ui.queue.borrow_mut().forget(id);
        match action {
            PadAction::FileWins | PadAction::KeepWindow => {
                let Some((_, name, text)) = file.iter().find(|(fid, _, _)| fid == id) else {
                    continue;
                };
                let mut pads = ui.pads.borrow_mut();
                if let Some(p) = pads.iter_mut().find(|p| p.page == *page) {
                    p.name = name.clone();
                    if *action == PadAction::FileWins {
                        if p.editor.text() != *text {
                            p.editor.set_initial_text(text);
                        }
                        p.base = Some(text.clone());
                    } else {
                        // The unsent text continues the file: send it again.
                        ui.queue.borrow_mut().edit(id, &p.editor.text(), 0);
                    }
                }
            }
            PadAction::Recreate => {
                let fresh = ui.next_window_only_id();
                if let Some(p) = ui.pads.borrow_mut().iter_mut().find(|p| p.page == *page) {
                    p.id = fresh;
                    p.base = None;
                }
                targets[i] = Some(page.clone());
            }
            PadAction::Drop => {
                ui.pads.borrow_mut().retain(|p| p.page != *page);
                w.tab_view.close_page(page);
            }
        }
    }
    // Conflict copies (with or without room) get a page of their own.
    let mut fills: Vec<(crate::logic::NewPad, adw::TabPage)> = Vec::new();
    for (pad, room) in plan
        .new_pads
        .into_iter()
        .map(|p| (p, true))
        .chain(plan.no_room.into_iter().map(|p| (p, false)))
    {
        let page = match &targets[pad.from] {
            Some(page) => page.clone(),
            None => {
                let id = ui.next_window_only_id();
                ui.add_page(&w, &id, &pad.name, &pad.text, None)
            }
        };
        if room {
            fills.push((pad, page));
        }
    }
    // Document pads the window did not show, except the empty ones reused.
    let reused: Vec<String> = fills.iter().filter_map(|(p, _)| p.reuse.clone()).collect();
    for (id, name, text) in &file {
        let known = ui.pads.borrow().iter().any(|p| p.id == *id);
        if !known && !reused.contains(id) {
            ui.add_page(&w, id, name, text, Some(text));
        }
    }
    ui.populating.set(false);
    drop(ui);

    // Then each new pad gets its id in the document.
    for (pad, page) in fills {
        let target = match pad.reuse.clone() {
            Some(id) => Some(id),
            None => match client.call(FEATURE, "create", json!({})).await {
                Ok(v) => v["id"].as_str().map(str::to_string),
                Err(e) => {
                    if let Some(ui) = weak.upgrade() {
                        ui.fail(&e);
                    }
                    None
                }
            },
        };
        let Some(target) = target else { continue };
        // The name the page has now: the user may have renamed it meanwhile.
        let Some(ui) = weak.upgrade() else { return };
        let name = ui
            .pads
            .borrow()
            .iter()
            .find(|p| p.page == page)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| pad.name.clone());
        drop(ui);
        if !name.is_empty() {
            // A refused name leaves the default one; the text still lands.
            let _ = client
                .invoke(FEATURE, "rename", json!({"id": target, "name": name}))
                .await;
        }
        let Some(ui) = weak.upgrade() else { return };
        let mut pads = ui.pads.borrow_mut();
        if let Some(p) = pads.iter_mut().find(|p| p.page == page) {
            p.id = target.clone();
            p.base = Some(String::new());
            // What the editor shows now, keystrokes typed meanwhile included.
            ui.queue.borrow_mut().edit(&target, &p.editor.text(), 0);
        }
    }
    let Some(ui) = weak.upgrade() else { return };
    ui.set_notice(None);
    ui.set_save_notice(None);
    // The window's text is kept (as copies where the file differs).
    ui.unwritten
        .borrow_mut()
        .merged_unless_changed(&unwritten_planned);
    // A new process (or a file turned readable) came in meanwhile: the
    // reload's own merge sends selection and order to it, after it has seen
    // this window's pads.
    let reloading = ui.reload_after.get();
    ui.done_loading();
    if !reloading {
        if let Some(pad) = ui.current() {
            if !is_window_only(&pad.id) {
                ui.send("select", json!({"id": pad.id}));
            }
        }
        // Keep the window's order once every pad is in the document.
        ui.reordered();
    }
    ui.update_tabs();
}

/// One `save`, answered into the queue; true if the daemon took it. `sync`
/// (the quit path) makes the daemon write before it answers, so "took it"
/// means "disk has it".
async fn save_one(
    weak: Weak<ScratchpadUi>,
    client: Option<Client>,
    id: String,
    text: String,
    sync: bool,
) -> bool {
    let result = match client {
        Some(client) => client
            .call(FEATURE, "save", save_args(&id, &text, sync))
            .await
            .map(|_| ()),
        None => Err(CallError::Other(String::new())),
    };
    let Some(ui) = weak.upgrade() else {
        return result.is_ok();
    };
    let ok = result.is_ok();
    ui.queue.borrow_mut().sent(&id, ok);
    match result {
        Ok(()) => {
            // This text is what the file holds now (the next merge's base),
            // unless writes are failing: then it is only accepted.
            if !ui.unwritten.borrow().active() {
                if let Some(p) = ui.pads.borrow_mut().iter_mut().find(|p| p.id == id) {
                    p.base = Some(text.clone());
                }
            }
            let clear = !ui.queue.borrow().has_failed();
            if clear {
                ui.set_save_notice(None);
            }
        }
        // The daemon's own message: unreadable, or too large (§18).
        Err(CallError::Failed(m)) => ui.set_save_notice(Some(m)),
        Err(CallError::Other(_)) => ui.set_save_notice(Some(not_saved_text())),
    }
    ok
}

// ---- building the window ------------------------------------------------------

fn flat_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .css_classes(["flat"])
        .build();
    // Icon-only: the tooltip is also its accessible name.
    button.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    button
}

fn labelled(icon: &str, label: &str) -> (gtk::Button, adw::ButtonContent) {
    let content = adw::ButtonContent::builder()
        .icon_name(icon)
        .label(label)
        .can_shrink(true)
        .build();
    let button = gtk::Button::builder()
        .child(&content)
        .css_classes(["flat"])
        .build();
    (button, content)
}

fn pad_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let pads = gio::Menu::new();
    pads.append(Some(&gettext("New scratchpad")), Some("win.new-pad"));
    pads.append(Some(&gettext("Rename scratchpad")), Some("win.rename-pad"));
    pads.append(Some(&gettext("Close scratchpad")), Some("win.close-pad"));
    menu.append_section(None, &pads);
    let rest = gio::Menu::new();
    rest.append(Some(&gettext("Save as file")), Some("win.save-file"));
    rest.append(Some(&gettext("Settings")), Some("win.settings"));
    menu.append_section(None, &rest);
    menu
}

fn tab_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append(Some(&gettext("Rename scratchpad")), Some("win.tab-rename"));
    menu.append(Some(&gettext("Close scratchpad")), Some("win.tab-close"));
    menu
}

pub type UiAction = fn(&ScratchpadUi);
type PageAction = fn(&ScratchpadUi, Option<adw::TabPage>);

/// Window actions; the application gives them their accelerators (main.rs).
pub const ACCELS: [(&str, &str); 5] = [
    ("win.new-pad", "<Control>t"),
    ("win.close-or-hide", "<Control>w"),
    ("win.find", "<Control>f"),
    ("win.find-next", "<Control>g"),
    ("win.find-previous", "<Control><Shift>g"),
];

/// Is a popover anywhere under `widget` showing?
fn popover_open(widget: &gtk::Widget) -> bool {
    let mut child = widget.first_child();
    while let Some(c) = child {
        if (c.is::<gtk::Popover>() && c.is_visible()) || popover_open(&c) {
            return true;
        }
        child = c.next_sibling();
    }
    false
}

/// Does (x, y) in `bar` fall on a tab (not the empty strip or a button)?
fn on_tab(bar: &adw::TabBar, x: f64, y: f64) -> bool {
    let mut widget = bar.pick(x, y, gtk::PickFlags::DEFAULT);
    while let Some(w) = widget {
        if w.css_name() == "tab" {
            return true;
        }
        // The tab's close button is not the tab.
        if w.is::<gtk::Button>() {
            return false;
        }
        if w == *bar.upcast_ref::<gtk::Widget>() {
            return false;
        }
        widget = w.parent();
    }
    false
}

impl ScratchpadUi {
    fn ensure_window(&self) {
        if self.widgets.borrow().is_some() {
            return;
        }
        let tab_view = adw::TabView::builder().vexpand(true).build();
        tab_view.set_menu_model(Some(&tab_menu()));
        let add = flat_button("list-add-symbolic", &gettext("New scratchpad"));
        let tab_bar = adw::TabBar::builder()
            .view(&tab_view)
            .autohide(false)
            // Expanded tabs squeezed into 380 px make libadwaita 1.5 warn.
            .expand_tabs(false)
            .hexpand(true)
            .end_action_widget(&add)
            .build();
        let menu = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .menu_model(&pad_menu())
            .css_classes(["flat"])
            .build();
        let pinned = self.pinned();
        let pin = gtk::ToggleButton::builder()
            .icon_name("view-pin-symbolic")
            .active(pinned)
            .css_classes(["flat"])
            .build();
        pin.set_tooltip_text(Some(&pin_tooltip(pinned)));
        let close = flat_button("window-close-symbolic", &gettext("Close"));
        let header = gtk::Box::builder()
            .css_classes(["ubikit-scratchpad-header"])
            .build();
        header.append(&tab_bar);
        header.append(&menu);
        header.append(&pin);
        header.append(&close);
        // The strip is the handle: the window moves by it, not by its body.
        let handle = gtk::WindowHandle::builder().child(&header).build();

        // The band over the pads: one message, at most three lines.
        let band_label = gtk::Label::builder()
            .wrap(true)
            .lines(3)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .xalign(0.0)
            .hexpand(true)
            .build();
        let band_row = gtk::Box::builder()
            .spacing(8)
            .css_classes(["ubikit-scratchpad-band"])
            .build();
        band_row.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
        band_row.append(&band_label);
        // A stranded window (§18) adds the recovery actions under the message.
        let band_try = gtk::Button::with_label(&gettext("Try again"));
        let band_folder = gtk::Button::with_label(&gettext("Open folder"));
        let band_aside = gtk::Button::with_label(&gettext("Set aside and start over"));
        band_aside.add_css_class("destructive-action");
        let band_copy = gtk::Button::with_label(&gettext("Copy all"));
        let band_actions = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(6)
            .row_spacing(6)
            .max_children_per_line(3)
            .margin_start(6)
            .margin_end(6)
            .margin_bottom(4)
            .build();
        for b in [&band_try, &band_folder, &band_aside, &band_copy] {
            band_actions.insert(b, -1);
        }
        let band_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        band_box.append(&band_row);
        band_box.append(&band_actions);
        // Scrolls when tall, so the window keeps its 220 px minimum.
        let band_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(160)
            .child(&band_box)
            .build();
        let band = gtk::Revealer::builder().child(&band_scroller).build();

        // An unreadable file (§10.6): the band is all the window shows, in
        // the body, scrolled so the window keeps its minimum size.
        let unreadable_label = gtk::Label::builder()
            .label(not_opened_text())
            .wrap(true)
            .xalign(0.0)
            .hexpand(true)
            .build();
        let unreadable_row = gtk::Box::builder().spacing(8).build();
        unreadable_row.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
        unreadable_row.append(&unreadable_label);
        let try_again = gtk::Button::with_label(&gettext("Try again"));
        let open_folder = gtk::Button::with_label(&gettext("Open folder"));
        let set_aside = gtk::Button::with_label(&gettext("Set aside and start over"));
        set_aside.add_css_class("destructive-action");
        let unreadable_actions = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(6)
            .row_spacing(6)
            .max_children_per_line(3)
            .build();
        for b in [&try_again, &open_folder, &set_aside] {
            unreadable_actions.insert(b, -1);
        }
        let unreadable_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .valign(gtk::Align::Start)
            .css_classes(["ubikit-scratchpad-band"])
            .build();
        unreadable_box.append(&unreadable_row);
        unreadable_box.append(&unreadable_actions);
        let unreadable = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&unreadable_box)
            .build();

        let search_entry = gtk::SearchEntry::builder().hexpand(true).build();
        let search_bar = gtk::SearchBar::builder()
            .child(&search_entry)
            .show_close_button(true)
            .build();
        search_bar.connect_entry(&search_entry);

        let status_retry = gtk::Button::builder()
            .label(gettext("Try again"))
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        let status = adw::StatusPage::builder()
            .icon_name("text-x-generic-symbolic")
            .child(&status_retry)
            .css_classes(["compact"])
            .build();
        let body = gtk::Stack::builder().vexpand(true).build();
        body.add_named(&tab_view, Some("pads"));
        body.add_named(&status, Some("status"));
        body.add_named(&unreadable, Some("unreadable"));
        body.add_named(&gtk::Box::new(gtk::Orientation::Vertical, 0), Some("blank"));
        body.set_visible_child_name("blank");

        let weak = self.me.clone();
        let bar = format_bar::build(move |mark| {
            if let Some(ui) = weak.upgrade() {
                ui.apply_mark(mark);
            }
        });
        // Scrolls sideways below its natural width, so the window can still
        // shrink to its 280 px minimum.
        let bar_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .child(&bar)
            .build();
        let format_revealer = gtk::Revealer::builder()
            .child(&bar_scroller)
            .transition_type(gtk::RevealerTransitionType::SlideUp)
            .build();
        let format_toggle = gtk::ToggleButton::builder()
            .icon_name("format-text-bold-symbolic")
            .tooltip_text(gettext("Formatting"))
            .css_classes(["flat"])
            .build();
        let preview_toggle = gtk::ToggleButton::builder()
            .icon_name("view-reveal-symbolic")
            .tooltip_text(gettext("Show formatting"))
            .css_classes(["flat"])
            .visible(false)
            .build();
        let (copy, copy_content) = labelled("edit-copy-symbolic", &gettext("Copy all"));
        let save = flat_button("document-save-symbolic", &gettext("Save as file"));
        let (clear, _) = labelled("edit-clear-all-symbolic", &gettext("Clear"));
        let footer = gtk::Box::builder()
            .spacing(2)
            .css_classes(["ubikit-scratchpad-footer"])
            .build();
        footer.append(&format_toggle);
        footer.append(&preview_toggle);
        footer.append(&copy);
        footer.append(&save);
        footer.append(&clear);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&handle);
        content.append(&band);
        content.append(&search_bar);
        content.append(&body);
        content.append(&format_revealer);
        content.append(&footer);

        let window = adw::ApplicationWindow::builder()
            .application(&self.app)
            .title(pgettext("tool", "Scratchpad"))
            .default_width(DEFAULT_SIZE.0)
            .default_height(DEFAULT_SIZE.1)
            .width_request(MIN_SIZE.0)
            .height_request(MIN_SIZE.1)
            .content(&content)
            .build();
        // Added, not set: the builder's css-classes would drop `background` and `csd`.
        window.add_css_class("ubikit-scratchpad");

        let w = Widgets {
            window: window.clone(),
            tab_view: tab_view.clone(),
            tab_bar: tab_bar.clone(),
            add: add.clone(),
            pin: pin.clone(),
            band,
            band_label,
            band_actions,
            band_buttons: vec![
                (BandAction::TryAgain, band_try.clone()),
                (BandAction::OpenFolder, band_folder.clone()),
                (BandAction::SetAside, band_aside.clone()),
                (BandAction::CopyAll, band_copy.clone()),
            ],
            body,
            status,
            status_retry: status_retry.clone(),
            search_bar: search_bar.clone(),
            search_entry: search_entry.clone(),
            format_revealer: format_revealer.clone(),
            format_toggle: format_toggle.clone(),
            preview_toggle: preview_toggle.clone(),
            copy: copy_content,
            footer,
        };
        *self.widgets.borrow_mut() = Some(w);
        self.install_actions(&window);

        // Buttons.
        self.on_click(&add, |ui| ui.new_pad());
        self.on_click(&close, |ui| ui.request_hide(true));
        self.on_click(&try_again, |ui| ui.try_again());
        self.on_click(&status_retry, |ui| ui.try_again());
        self.on_click(&open_folder, |ui| ui.open_folder());
        self.on_click(&set_aside, |ui| ui.set_aside());
        self.on_click(&band_try, |ui| ui.try_again());
        self.on_click(&band_folder, |ui| ui.open_folder());
        self.on_click(&band_aside, |ui| ui.set_aside());
        self.on_click(&band_copy, |ui| ui.copy_every_pad());
        self.on_click(&copy, |ui| ui.copy_all());
        self.on_click(&save, |ui| ui.save_file());
        self.on_click(&clear, |ui| ui.clear_text());
        let weak = self.me.clone();
        pin.connect_toggled(move |b| {
            let Some(ui) = weak.upgrade() else { return };
            ui.pinned.set(Some(b.is_active()));
            b.set_tooltip_text(Some(&pin_tooltip(b.is_active())));
        });
        let weak = self.me.clone();
        format_toggle.connect_toggled(move |b| {
            if let Some(w) = weak.upgrade().and_then(|ui| ui.widgets()) {
                w.format_revealer.set_reveal_child(b.is_active());
            }
        });
        let weak = self.me.clone();
        preview_toggle.connect_toggled(move |b| {
            if let Some(ui) = weak.upgrade() {
                ui.set_preview(b.is_active());
            }
        });

        // Tabs.
        let weak = self.me.clone();
        tab_view.connect_selected_page_notify(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.selection_changed();
            }
        });
        let weak = self.me.clone();
        tab_view.connect_page_reordered(move |_, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.reordered();
            }
        });
        let weak = self.me.clone();
        tab_view.connect_close_page(move |_, page| match weak.upgrade() {
            Some(ui) => ui.close_requested(page),
            None => glib::Propagation::Proceed,
        });
        let weak = self.me.clone();
        tab_view.connect_setup_menu(move |_, page| {
            if let (Some(ui), Some(page)) = (weak.upgrade(), page) {
                *ui.menu_page.borrow_mut() = Some(page.clone());
            }
        });
        let double = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let weak = self.me.clone();
        double.connect_pressed(move |g, n, x, y| {
            let Some(bar) = g.widget().and_downcast::<adw::TabBar>() else {
                return;
            };
            if n == 2 && on_tab(&bar, x, y) {
                // Ours, not the window handle's (it would maximize).
                g.set_state(gtk::EventSequenceState::Claimed);
                // The first press selected the tab; rename it once that settled.
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.rename_pad(None);
                    }
                });
            }
        });
        tab_bar.add_controller(double);

        // Find.
        let weak = self.me.clone();
        search_entry.connect_search_changed(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.search_changed();
            }
        });
        for (signal, how) in [
            ("activate", Find::Next),
            ("next-match", Find::Next),
            ("previous-match", Find::Previous),
        ] {
            let weak = self.me.clone();
            search_entry.connect_local(signal, false, move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.find(how);
                }
                None
            });
        }
        let weak = self.me.clone();
        search_bar.connect_search_mode_enabled_notify(move |b| {
            if !b.is_search_mode() {
                if let Some(ui) = weak.upgrade() {
                    ui.search_closed();
                }
            }
        });

        // Window.
        let keys = gtk::EventControllerKey::new();
        let weak = self.me.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            let plain = !mods.intersects(
                gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SHIFT_MASK
                    | gdk::ModifierType::SUPER_MASK,
            );
            match weak.upgrade() {
                Some(ui) if key == gdk::Key::Escape && plain => {
                    ui.escape();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        window.add_controller(keys);
        let weak = self.me.clone();
        window.connect_is_active_notify(move |w| {
            if let Some(ui) = weak.upgrade() {
                ui.focus_lost(w.is_active());
            }
        });
        // Alt+F4 and the like go through the same hiding rule.
        let weak = self.me.clone();
        window.connect_close_request(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.request_hide(true);
            }
            glib::Propagation::Stop
        });
        self.apply_prefs(&self.state.borrow().clone());
        self.set_mode(Mode::Loading);
    }

    fn on_click(&self, button: &gtk::Button, f: impl Fn(&ScratchpadUi) + 'static) {
        let weak = self.me.clone();
        button.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                f(&ui);
            }
        });
    }

    fn install_actions(&self, window: &adw::ApplicationWindow) {
        let simple: [(&str, UiAction); 9] = [
            ("new-pad", |ui| ui.new_pad()),
            ("rename-pad", |ui| ui.rename_pad(None)),
            ("close-pad", |ui| ui.close_pad(None)),
            ("close-or-hide", |ui| ui.close_or_hide()),
            ("save-file", |ui| ui.save_file()),
            ("settings", |ui| ui.open_settings()),
            ("find", |ui| ui.find(Find::Here)),
            ("find-next", |ui| ui.find(Find::Next)),
            ("find-previous", |ui| ui.find(Find::Previous)),
        ];
        for (name, f) in simple {
            let action = gio::SimpleAction::new(name, None);
            let weak = self.me.clone();
            action.connect_activate(move |_, _| {
                if let Some(ui) = weak.upgrade() {
                    f(&ui);
                }
            });
            window.add_action(&action);
        }
        let menu: [(&str, PageAction); 2] = [
            ("tab-rename", |ui, page| ui.rename_pad(page)),
            ("tab-close", |ui, page| ui.close_pad(page)),
        ];
        for (name, f) in menu {
            let action = gio::SimpleAction::new(name, None);
            let weak = self.me.clone();
            action.connect_activate(move |_, _| {
                if let Some(ui) = weak.upgrade() {
                    let page = ui.menu_page.borrow().clone();
                    f(&ui, page);
                }
            });
            window.add_action(&action);
        }
    }
}

fn pin_tooltip(pinned: bool) -> String {
    if pinned {
        gettext("Close when I click outside")
    } else {
        gettext("Keep open")
    }
}

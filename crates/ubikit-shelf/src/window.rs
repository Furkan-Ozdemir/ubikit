// SPDX-License-Identifier: GPL-3.0-or-later
//! The shelf window: card and pill shapes, header, auto-hide and drops
//! (spec §10.2–10.4). It never places itself; the extension does.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use gtk::gdk;
use serde_json::{json, Value};

use crate::client::Client;
use crate::dnd::{self, DropError, Dropped};
use crate::i18n::fill;
use crate::tiles::{self, Selection, TILE_SIZE};

pub const CARD_WIDTH: i32 = 340;
pub const CARD_MIN_HEIGHT: i32 = 260;
pub const CARD_MAX_HEIGHT: i32 = 420;
pub const PILL_SIZE: (i32, i32) = (160, 40);
const HEADER: i32 = 46;
const PADDING: i32 = 24;
const FOOTER: i32 = 36;
const SPACING: i32 = 8;
const COLUMNS: usize = 3;
/// Pill → card after a drag hovers this long; card → pill after it leaves (D29).
pub const EXPAND_MS: u64 = 150;
pub const SHRINK_MS: u64 = 300;
pub const AUTOHIDE_MS: u64 = 5000;
pub const FADE_MS: u32 = 220;
/// A shelf opened by a Shell drag waits this long for `drag-ended` at most.
pub const EXTERNAL_DRAG_MAX_MS: u64 = 60_000;
const MESSAGE_MS: u64 = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Card,
    Pill,
}

/// Window size: the pill is fixed; the card grows by rows of three tiles.
pub fn size_for(shape: Shape, tiles: usize) -> (i32, i32) {
    match shape {
        Shape::Pill => PILL_SIZE,
        Shape::Card => {
            let rows = tiles.div_ceil(COLUMNS).max(1) as i32;
            let height = HEADER + PADDING + rows * TILE_SIZE + (rows - 1) * SPACING + FOOTER;
            (CARD_WIDTH, height.clamp(CARD_MIN_HEIGHT, CARD_MAX_HEIGHT))
        }
    }
}

pub fn header_title(selected: usize) -> String {
    if selected == 0 {
        gettext("Shelf")
    } else {
        fill(
            &ngettext("{} selected", "{} selected", selected as u32),
            &[&selected.to_string()],
        )
    }
}

pub fn should_autohide(pointer_inside: bool, dragging: bool, keep_open: bool) -> bool {
    !pointer_inside && !dragging && !keep_open
}

/// The drop zone asking for a shelf that is already open (a card the user is
/// using, or one that just received a drop) only brings it forward: no pill,
/// no reset of what it received.
pub fn only_present(visible: bool, reason: &str) -> bool {
    visible && reason == "drop_zone"
}

/// Shown by the drop zone or a shake: a Shell drag is running until `drag-ended`.
pub fn opened_by_drag(reason: &str) -> bool {
    matches!(reason, "drop_zone" | "shake")
}

/// A shelf opened as the drop zone that received nothing goes away when the drag ends.
pub fn hide_after_drag_end(opened_for_drop_zone: bool, received: bool) -> bool {
    opened_for_drop_zone && !received
}

#[derive(Clone, Copy)]
enum Timer {
    Hide,
    Shape,
    Message,
    ExternalDrag,
}

struct Widgets {
    window: adw::ApplicationWindow,
    body: gtk::Stack,
    title: gtk::Label,
    trash: gtk::Button,
    back_bar: gtk::Box,
    back_title: gtk::Label,
    flow: gtk::FlowBox,
    empty: gtk::Label,
    message: gtk::Label,
}

/// App-lifetime controller. The window is created on `show` and destroyed on
/// hide, so the process can leave after 60 s without windows (§10.2).
pub struct ShelfUi {
    me: Weak<ShelfUi>,
    app: adw::Application,
    client: RefCell<Option<Client>>,
    prefs: RefCell<Value>,
    nodes: RefCell<Vec<Value>>,
    rev: Cell<Option<u64>>,
    widgets: RefCell<Option<Widgets>>,
    selection: RefCell<Selection>,
    open_stack: RefCell<Option<String>>,
    shape: Cell<Shape>,
    keep_open: Cell<bool>,
    for_drop_zone: Cell<bool>,
    received: Cell<bool>,
    pointer_inside: Cell<bool>,
    dragging: Cell<bool>,
    /// A Shell drag that opened the shelf is still running (§10.2: no auto-hide).
    external_drag: Cell<bool>,
    /// The window fading out after `hide`, until it is destroyed.
    fading: RefCell<Option<adw::ApplicationWindow>>,
    drag_cancelled: Cell<bool>,
    internal_drop: Cell<bool>,
    dragged: RefCell<Vec<String>>,
    /// A press on a selected tile, applied on release unless a drag starts.
    pending_click: RefCell<Option<(String, bool)>>,
    /// A context menu is open: its tile must survive, so renders wait.
    menu_open: Cell<bool>,
    render_pending: Cell<bool>,
    /// Thumbnails by stored image path, kept across renders.
    thumbs: RefCell<HashMap<String, gdk::Texture>>,
    thumbs_loading: RefCell<HashSet<String>>,
    /// The pictures of the current tiles waiting for a thumbnail.
    thumb_targets: RefCell<Vec<(String, glib::WeakRef<gtk::Picture>)>>,
    hide_timer: RefCell<Option<glib::SourceId>>,
    shape_timer: RefCell<Option<glib::SourceId>>,
    message_timer: RefCell<Option<glib::SourceId>>,
    external_timer: RefCell<Option<glib::SourceId>>,
}

impl ShelfUi {
    pub fn new(app: &adw::Application) -> Rc<ShelfUi> {
        Rc::new_cyclic(|me| ShelfUi {
            me: me.clone(),
            app: app.clone(),
            client: RefCell::new(None),
            prefs: RefCell::new(Value::Null),
            nodes: RefCell::new(Vec::new()),
            rev: Cell::new(None),
            widgets: RefCell::new(None),
            selection: RefCell::new(Selection::default()),
            open_stack: RefCell::new(None),
            shape: Cell::new(Shape::Card),
            keep_open: Cell::new(false),
            for_drop_zone: Cell::new(false),
            received: Cell::new(false),
            pointer_inside: Cell::new(false),
            dragging: Cell::new(false),
            external_drag: Cell::new(false),
            fading: RefCell::new(None),
            drag_cancelled: Cell::new(false),
            internal_drop: Cell::new(false),
            dragged: RefCell::new(Vec::new()),
            pending_click: RefCell::new(None),
            menu_open: Cell::new(false),
            render_pending: Cell::new(false),
            thumbs: RefCell::new(HashMap::new()),
            thumbs_loading: RefCell::new(HashSet::new()),
            thumb_targets: RefCell::new(Vec::new()),
            hide_timer: RefCell::new(None),
            shape_timer: RefCell::new(None),
            message_timer: RefCell::new(None),
            external_timer: RefCell::new(None),
        })
    }

    // ---- service ---------------------------------------------------------

    pub fn attach_client(&self) {
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let client = match Client::connect().await {
                Ok(client) => client,
                Err(e) => return eprintln!("ubikit-shelf: cannot reach ubikitd: {e}"),
            };
            let state = client.state("shelf").await.ok();
            let Some(ui) = weak.upgrade() else { return };
            let follow = weak.clone();
            client.on_state("shelf", move |s| {
                if let Some(ui) = follow.upgrade() {
                    ui.on_state(s);
                }
            });
            // A restarted ubikitd starts with the shelf hidden: tell it again.
            let restarted = weak.clone();
            client.on_restart(move || {
                if let Some(ui) = restarted.upgrade().filter(|ui| ui.is_visible()) {
                    ui.send("report_visible", json!({"visible": true}));
                    ui.reload();
                }
            });
            *ui.client.borrow_mut() = Some(client);
            if ui.is_visible() {
                ui.send("report_visible", json!({"visible": true}));
            }
            // The first state reloads a visible shelf (its rev is new).
            if let Some(state) = state {
                ui.on_state(state);
            }
        });
    }

    fn on_state(&self, state: Value) {
        let rev = state["rev"].as_u64();
        let changed = rev != self.rev.get();
        self.rev.set(rev);
        let running = state["status"] == "running";
        *self.prefs.borrow_mut() = state;
        if !running {
            self.hide();
        } else if changed && self.is_visible() {
            self.reload();
        }
    }

    fn pref(&self, key: &str) -> bool {
        self.prefs.borrow()[key] == true
    }

    /// Fire-and-forget `Invoke`; a failure beeps and shows the message.
    fn send(&self, action: &'static str, args: Value) {
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            if let Err(e) = client.invoke("shelf", action, args).await {
                match weak.upgrade() {
                    Some(ui) if action != "report_visible" => ui.fail(&e),
                    _ => eprintln!("ubikit-shelf: {action}: {e}"),
                }
            }
        });
    }

    fn reload(&self) {
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let result = client.invoke("shelf", "list", json!({})).await;
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Ok(list) => {
                    let nodes = list["items"].as_array().cloned().unwrap_or_default();
                    let paths: HashSet<String> = tiles::image_paths(&nodes).into_iter().collect();
                    ui.thumbs
                        .borrow_mut()
                        .retain(|path, _| paths.contains(path));
                    *ui.nodes.borrow_mut() = nodes;
                    ui.render();
                }
                Err(e) => ui.fail(&e),
            }
        });
    }

    // ---- actions from ubikitd ------------------------------------------

    pub fn show(&self, reason: &str) {
        if only_present(self.is_visible(), reason) {
            if let Some(window) = self.window() {
                window.present();
            }
            return;
        }
        let drop_zone = reason == "drop_zone";
        self.for_drop_zone.set(drop_zone);
        self.received.set(false);
        self.external_drag.set(opened_by_drag(reason));
        if opened_by_drag(reason) {
            // Safety net in case `drag-ended` never comes.
            self.later(Timer::ExternalDrag, EXTERNAL_DRAG_MAX_MS, |ui| {
                ui.external_drag.set(false);
                ui.schedule_autohide();
            });
        } else {
            self.cancel(Timer::ExternalDrag);
        }
        // A window still fading out goes now, so only one shelf toplevel exists.
        if let Some(old) = self.fading.take() {
            old.destroy();
        }
        self.ensure_window();
        self.set_shape(if drop_zone { Shape::Pill } else { Shape::Card });
        if let Some(w) = self.widgets.borrow().as_ref() {
            w.window.set_opacity(1.0);
            w.window.present();
        }
        self.send("report_visible", json!({"visible": true}));
        self.reload();
        self.schedule_autohide();
    }

    pub fn toggle(&self, reason: &str) {
        if self.is_visible() {
            self.hide();
        } else {
            self.show(reason);
        }
    }

    pub fn drag_ended(&self) {
        self.external_drag.set(false);
        self.cancel(Timer::ExternalDrag);
        if hide_after_drag_end(self.for_drop_zone.get(), self.received.get()) {
            self.hide();
        } else {
            self.schedule_autohide();
        }
    }

    /// The close button and the compositor's close (Alt+F4, Activities).
    fn close(&self) {
        if self.pref("clear_on_close") {
            self.send("clear", json!({}));
        }
        self.hide();
    }

    pub fn hide(&self) {
        self.cancel(Timer::Hide);
        self.cancel(Timer::Shape);
        self.cancel(Timer::ExternalDrag);
        self.external_drag.set(false);
        self.menu_open.set(false);
        self.render_pending.set(false);
        let Some(w) = self.widgets.borrow_mut().take() else {
            return;
        };
        self.selection.borrow_mut().clear();
        *self.open_stack.borrow_mut() = None;
        self.pointer_inside.set(false);
        self.send("report_visible", json!({"visible": false}));
        let window = w.window;
        let target = adw::PropertyAnimationTarget::new(&window, "opacity");
        let fade = adw::TimedAnimation::new(&window, 1.0, 0.0, FADE_MS, target);
        *self.fading.borrow_mut() = Some(window.clone());
        let (weak, doomed) = (self.me.clone(), window.clone());
        fade.connect_done(move |_| {
            // `show` may have destroyed it already to make room for a new one.
            let ours = weak
                .upgrade()
                .is_none_or(|ui| ui.fading.borrow().as_ref() == Some(&doomed));
            if ours {
                if let Some(ui) = weak.upgrade() {
                    ui.fading.take();
                }
                doomed.destroy();
            }
        });
        fade.play();
    }

    fn is_visible(&self) -> bool {
        self.widgets
            .borrow()
            .as_ref()
            .is_some_and(|w| w.window.is_visible())
    }

    fn window(&self) -> Option<adw::ApplicationWindow> {
        self.widgets.borrow().as_ref().map(|w| w.window.clone())
    }

    // ---- timers ----------------------------------------------------------

    fn slot(&self, timer: Timer) -> &RefCell<Option<glib::SourceId>> {
        match timer {
            Timer::Hide => &self.hide_timer,
            Timer::Shape => &self.shape_timer,
            Timer::Message => &self.message_timer,
            Timer::ExternalDrag => &self.external_timer,
        }
    }

    fn cancel(&self, timer: Timer) {
        if let Some(id) = self.slot(timer).borrow_mut().take() {
            id.remove();
        }
    }

    fn later(&self, timer: Timer, ms: u64, f: impl FnOnce(&ShelfUi) + 'static) {
        self.cancel(timer);
        let weak = self.me.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            if let Some(ui) = weak.upgrade() {
                // The source is gone once it fired; forget it before acting.
                ui.slot(timer).borrow_mut().take();
                f(&ui);
            }
        });
        *self.slot(timer).borrow_mut() = Some(id);
    }

    fn autohide_due(&self) -> bool {
        should_autohide(
            self.pointer_inside.get(),
            self.dragging.get() || self.external_drag.get(),
            self.keep_open.get(),
        )
    }

    fn schedule_autohide(&self) {
        if !self.autohide_due() {
            self.cancel(Timer::Hide);
            return;
        }
        self.later(Timer::Hide, AUTOHIDE_MS, |ui| {
            if ui.autohide_due() {
                ui.hide();
            }
        });
    }

    fn fail(&self, message: &str) {
        let widgets = self.widgets.borrow();
        let Some(w) = widgets.as_ref() else {
            return eprintln!("ubikit-shelf: {message}");
        };
        gtk::prelude::WidgetExt::display(&w.window).beep();
        w.message.set_label(message);
        w.message.set_visible(true);
        drop(widgets);
        self.later(Timer::Message, MESSAGE_MS, |ui| {
            if let Some(w) = ui.widgets.borrow().as_ref() {
                w.message.set_visible(false);
            }
        });
    }

    // ---- window ------------------------------------------------------------

    fn set_shape(&self, shape: Shape) {
        self.shape.set(shape);
        let widgets = self.widgets.borrow();
        let Some(w) = widgets.as_ref() else { return };
        let tiles = self.nodes.borrow().len();
        let (width, height) = size_for(shape, tiles);
        w.body.set_visible_child_name(match shape {
            Shape::Card => "card",
            Shape::Pill => "pill",
        });
        if shape == Shape::Pill {
            w.window.add_css_class("ubikit-shelf-pill");
        } else {
            w.window.remove_css_class("ubikit-shelf-pill");
        }
        let mapped = w.window.is_mapped();
        w.window.set_size_request(width, height);
        w.window.set_default_size(width, height);
        // GTK 4 sizes a toplevel only when it is presented, and never shrinks a
        // mapped one. Growing: re-lay it out (a resizable toggle presents it
        // again). Card → pill: map it again so it takes the pill's size.
        if mapped && shape == Shape::Pill && w.window.height() > height {
            w.window.set_visible(false);
            w.window.present();
        } else if mapped {
            w.window.set_resizable(true);
            w.window.set_resizable(false);
        }
    }

    fn ensure_window(&self) {
        if self.widgets.borrow().is_some() {
            return;
        }
        let title = gtk::Label::builder()
            .label(gettext("Shelf"))
            .css_classes(["heading"])
            .build();
        let keep = gtk::ToggleButton::builder()
            .icon_name("view-pin-symbolic")
            .tooltip_text(gettext("Keep open"))
            .css_classes(["flat", "circular"])
            .active(self.keep_open.get())
            .build();
        let trash = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text(gettext("Clear all"))
            .css_classes(["flat", "circular"])
            .build();
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text(gettext("Close"))
            .css_classes(["flat", "circular"])
            .build();
        let end = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        end.append(&trash);
        end.append(&close);
        let header = gtk::CenterBox::builder()
            .start_widget(&keep)
            .center_widget(&title)
            .end_widget(&end)
            .css_classes(["ubikit-shelf-header"])
            .build();

        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text(gettext("Back"))
            .css_classes(["flat"])
            .build();
        let back_title = gtk::Label::builder().xalign(0.0).hexpand(true).build();
        let back_bar = gtk::Box::builder().spacing(6).visible(false).build();
        back_bar.append(&back);
        back_bar.append(&back_title);
        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(true)
            .min_children_per_line(3)
            .max_children_per_line(3)
            .column_spacing(8)
            .row_spacing(8)
            .valign(gtk::Align::Start)
            .build();
        let empty = gtk::Label::builder()
            .label(gettext("Drag items here"))
            .css_classes(["dim-label", "title-4"])
            .vexpand(true)
            .build();
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_start(12)
            .margin_end(12)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        column.append(&back_bar);
        column.append(&flow);
        column.append(&empty);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&column)
            .build();
        let message = gtk::Label::builder()
            .css_classes(["error", "caption"])
            .wrap(true)
            .visible(false)
            .build();
        let hint = gtk::Label::builder()
            .label(gettext(
                "Click to select. Drag out to use or right-click for more actions.",
            ))
            .css_classes(["dim-label", "caption"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .margin_bottom(8)
            .build();
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.append(&header);
        card.append(&scroller);
        card.append(&message);
        card.append(&hint);

        let pill = gtk::Box::builder()
            .spacing(6)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        pill.append(&gtk::Image::from_icon_name("ubikit-shelf-symbolic"));
        pill.append(&gtk::Label::new(Some(&gettext("Drop on shelf"))));

        // Sized by the visible child only: a homogeneous stack would keep the
        // pill as tall as the card (the window is not resizable, so it takes
        // its content's size).
        let body = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .hhomogeneous(false)
            .vhomogeneous(false)
            .build();
        body.add_named(&card, Some("card"));
        body.add_named(&pill, Some("pill"));

        let window = adw::ApplicationWindow::builder()
            .application(&self.app)
            .title(gettext("Shelf"))
            .decorated(false)
            .resizable(false)
            .css_classes(["ubikit-shelf"])
            .content(&body)
            .build();

        self.install_tile_actions(&window);
        self.wire_window(&window, &body);
        let weak = self.me.clone();
        keep.connect_toggled(move |b| {
            let Some(ui) = weak.upgrade() else { return };
            ui.keep_open.set(b.is_active());
            b.set_tooltip_text(Some(&if b.is_active() {
                gettext("Let it close after use")
            } else {
                gettext("Keep open")
            }));
            ui.schedule_autohide();
        });
        let weak = self.me.clone();
        trash.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let ids = ui.selection.borrow().ids().to_vec();
            if ids.is_empty() {
                ui.send("clear", json!({}));
            } else {
                ui.selection.borrow_mut().clear();
                ui.send("remove", json!({"ids": ids}));
            }
        });
        let weak = self.me.clone();
        close.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.close();
            }
        });
        // Without this the default handler destroys the window behind our back:
        // no `report_visible`, and a later `show` would present a dead window.
        let weak = self.me.clone();
        window.connect_close_request(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.close();
            }
            glib::Propagation::Stop
        });
        let weak = self.me.clone();
        back.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            *ui.open_stack.borrow_mut() = None;
            ui.selection.borrow_mut().clear();
            ui.render();
        });

        *self.widgets.borrow_mut() = Some(Widgets {
            window,
            body,
            title,
            trash,
            back_bar,
            back_title,
            flow,
            empty,
            message,
        });
    }

    /// Pointer tracking, keys and the drop target of a new window.
    fn wire_window(&self, window: &adw::ApplicationWindow, body: &gtk::Stack) {
        let motion = gtk::EventControllerMotion::new();
        let weak = self.me.clone();
        motion.connect_enter(move |_, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.pointer_inside.set(true);
                ui.cancel(Timer::Hide);
            }
        });
        let weak = self.me.clone();
        motion.connect_leave(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.pointer_inside.set(false);
                ui.schedule_autohide();
            }
        });
        window.add_controller(motion);

        let keys = gtk::EventControllerKey::new();
        let weak = self.me.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(ui) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if key == gdk::Key::Escape {
                let in_stack = ui.open_stack.borrow().is_some();
                if ui.selection.borrow().is_empty() && in_stack {
                    *ui.open_stack.borrow_mut() = None;
                }
                ui.selection.borrow_mut().clear();
                ui.render();
                return glib::Propagation::Stop;
            }
            if mods.contains(gdk::ModifierType::CONTROL_MASK) && key.to_lower() == gdk::Key::a {
                let order = ui.shown_ids();
                ui.selection.borrow_mut().select_all(&order);
                ui.refresh_selection();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);

        let mut formats = gdk::ContentFormatsBuilder::new()
            .add_type(gdk::FileList::static_type())
            .add_type(gdk::Texture::static_type())
            .add_type(String::static_type());
        for mime in dnd::accepted_mimes() {
            formats = formats.add_mime_type(mime);
        }
        let target = gtk::DropTargetAsync::new(Some(formats.build()), gdk::DragAction::COPY);
        let weak = self.me.clone();
        target.connect_drag_enter(move |_, drop, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.pointer_inside.set(true);
                ui.cancel(Timer::Hide);
                if ui.shape.get() == Shape::Pill {
                    ui.later(Timer::Shape, EXPAND_MS, |ui| ui.set_shape(Shape::Card));
                } else {
                    ui.cancel(Timer::Shape);
                }
            }
            if drop.actions().contains(gdk::DragAction::COPY) {
                gdk::DragAction::COPY
            } else {
                gdk::DragAction::empty()
            }
        });
        let weak = self.me.clone();
        target.connect_drag_leave(move |_, _| {
            let Some(ui) = weak.upgrade() else { return };
            ui.pointer_inside.set(false);
            if ui.for_drop_zone.get() && !ui.received.get() {
                ui.later(Timer::Shape, SHRINK_MS, |ui| ui.set_shape(Shape::Pill));
            }
            ui.schedule_autohide();
        });
        let weak = self.me.clone();
        target.connect_drop(move |t, drop, x, y| {
            let (Some(ui), Some(widget)) = (weak.upgrade(), t.widget()) else {
                return false;
            };
            ui.handle_drop(&widget, drop, x, y)
        });
        body.add_controller(target);
    }

    fn install_tile_actions(&self, window: &adw::ApplicationWindow) {
        let group = gio::SimpleActionGroup::new();
        for name in [
            "pin",
            "unpin",
            "open",
            "open-with",
            "show-folder",
            "copy",
            "remove",
        ] {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            let weak = self.me.clone();
            action.connect_activate(move |a, param| {
                let (Some(ui), Some(id)) = (weak.upgrade(), param.and_then(|p| p.get::<String>()))
                else {
                    return;
                };
                ui.tile_action(&a.name(), &id);
            });
            group.add_action(&action);
        }
        window.insert_action_group("shelf", Some(&group));
    }

    // ---- tiles -------------------------------------------------------------

    fn shown(&self) -> Vec<Value> {
        let nodes = self.nodes.borrow();
        let stack = self.open_stack.borrow().clone();
        match stack.as_deref().and_then(|id| tiles::find_node(&nodes, id)) {
            Some(node) => node["children"].as_array().cloned().unwrap_or_default(),
            None => nodes.clone(),
        }
    }

    fn shown_ids(&self) -> Vec<String> {
        self.shown()
            .iter()
            .filter_map(|n| n["id"].as_str().map(str::to_string))
            .collect()
    }

    fn render(&self) {
        if self.menu_open.get() {
            self.render_pending.set(true);
            return;
        }
        // A stack that disappeared (emptied, removed) closes its view.
        let stack_gone = {
            let stack = self.open_stack.borrow();
            stack
                .as_deref()
                .is_some_and(|id| tiles::find_node(&self.nodes.borrow(), id).is_none())
        };
        if stack_gone {
            *self.open_stack.borrow_mut() = None;
        }
        let shown = self.shown();
        let order = self.shown_ids();
        self.selection.borrow_mut().retain(&order);
        let widgets = self.widgets.borrow();
        let Some(w) = widgets.as_ref() else { return };
        w.flow.remove_all();
        self.thumb_targets.borrow_mut().clear();
        for node in &shown {
            let id = node["id"].as_str().unwrap_or_default();
            let (tile, picture) = tiles::tile_widget(node, self.selection.borrow().contains(id));
            if let (Some(picture), Some(path)) = (picture, tiles::local_path(node)) {
                self.show_thumbnail(&picture, path);
            }
            self.wire_tile(&tile, id);
            w.flow.append(&tile);
        }
        w.empty.set_visible(shown.is_empty());
        let stack = self.open_stack.borrow().clone();
        w.back_bar.set_visible(stack.is_some());
        if let Some(node) = stack
            .as_deref()
            .and_then(|id| tiles::find_node(&self.nodes.borrow(), id).cloned())
        {
            w.back_title.set_label(&tiles::tile_title(&node));
        }
        let selected = self.selection.borrow().len();
        w.title.set_label(&header_title(selected));
        w.trash.set_tooltip_text(Some(&if selected > 0 {
            gettext("Remove selected")
        } else {
            gettext("Clear all")
        }));
        drop(widgets);
        if self.shape.get() == Shape::Card {
            self.set_shape(Shape::Card);
        }
    }

    /// Puts the cached thumbnail of `path` on `picture`, or loads it scaled
    /// down on a worker thread and fills every picture waiting for it.
    fn show_thumbnail(&self, picture: &gtk::Picture, path: String) {
        if let Some(texture) = self.thumbs.borrow().get(&path) {
            picture.set_paintable(Some(texture));
            return;
        }
        self.thumb_targets
            .borrow_mut()
            .push((path.clone(), picture.downgrade()));
        if !self.thumbs_loading.borrow_mut().insert(path.clone()) {
            return;
        }
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let source = path.clone();
            let thumb = gio::spawn_blocking(move || {
                tiles::load_thumbnail(std::path::Path::new(&source), dnd::MAX_IMAGE_PIXELS)
            })
            .await
            .ok()
            .flatten();
            let Some(ui) = weak.upgrade() else { return };
            ui.thumbs_loading.borrow_mut().remove(&path);
            let Some(t) = thumb else { return };
            let format = if t.has_alpha {
                gdk::MemoryFormat::R8g8b8a8
            } else {
                gdk::MemoryFormat::R8g8b8
            };
            let texture: gdk::Texture =
                gdk::MemoryTexture::new(t.width, t.height, format, &t.bytes, t.stride).upcast();
            for (target, picture) in ui.thumb_targets.borrow().iter() {
                if *target == path {
                    if let Some(picture) = picture.upgrade() {
                        picture.set_paintable(Some(&texture));
                    }
                }
            }
            ui.thumbs.borrow_mut().insert(path, texture);
        });
    }

    /// Updates selection styling and the header without rebuilding tiles.
    fn refresh_selection(&self) {
        let widgets = self.widgets.borrow();
        let Some(w) = widgets.as_ref() else { return };
        let selection = self.selection.borrow();
        let mut child = w.flow.first_child();
        while let Some(c) = child {
            if let Some(tile) = c.first_child() {
                if selection.contains(&tile.widget_name()) {
                    tile.add_css_class("ubikit-shelf-selected");
                } else {
                    tile.remove_css_class("ubikit-shelf-selected");
                }
            }
            child = c.next_sibling();
        }
        w.title.set_label(&header_title(selection.len()));
        w.trash.set_tooltip_text(Some(&if selection.is_empty() {
            gettext("Clear all")
        } else {
            gettext("Remove selected")
        }));
    }

    fn wire_tile(&self, tile: &gtk::Box, id: &str) {
        let click = gtk::GestureClick::builder().button(0).build();
        let (weak, tile_id) = (self.me.clone(), id.to_string());
        click.connect_pressed(move |g, n, x, y| {
            let Some(ui) = weak.upgrade() else { return };
            let mods = g.current_event_state();
            if g.current_button() == gdk::BUTTON_SECONDARY {
                if let Some(anchor) = g.widget() {
                    ui.context_menu(&tile_id, &anchor, x, y);
                }
                return;
            }
            if n == 2 {
                ui.activate_tile(&tile_id);
                return;
            }
            let order = ui.shown_ids();
            let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
            let deferred = ui.selection.borrow_mut().press(
                &order,
                &tile_id,
                ctrl,
                mods.contains(gdk::ModifierType::SHIFT_MASK),
            );
            *ui.pending_click.borrow_mut() = deferred.then(|| (tile_id.clone(), ctrl));
            ui.refresh_selection();
        });
        let (weak, tile_id) = (self.me.clone(), id.to_string());
        click.connect_released(move |_, _, _, _| {
            let Some(ui) = weak.upgrade() else { return };
            let pending = ui.pending_click.take();
            if let Some((id, ctrl)) = pending.filter(|(id, _)| *id == tile_id) {
                let order = ui.shown_ids();
                ui.selection.borrow_mut().click(&order, &id, ctrl, false);
                ui.refresh_selection();
            }
        });
        tile.add_controller(click);

        let source = gtk::DragSource::new();
        let (weak, tile_id) = (self.me.clone(), id.to_string());
        source.connect_prepare(move |src, _, _| {
            let ui = weak.upgrade()?;
            let ids = tiles::drag_ids(&ui.selection.borrow(), &tile_id);
            let (payload, movable) = {
                let nodes = ui.nodes.borrow();
                (
                    tiles::drag_content(&nodes, &ids)?,
                    tiles::move_allowed(&nodes, &ids, ui.pref("remove_after_drop")),
                )
            };
            let mut actions = gdk::DragAction::COPY;
            if movable {
                actions |= gdk::DragAction::MOVE;
            }
            src.set_actions(actions);
            *ui.dragged.borrow_mut() = ids;
            Some(provider_for(&payload))
        });
        let weak = self.me.clone();
        source.connect_drag_begin(move |_, _| {
            if let Some(ui) = weak.upgrade() {
                ui.dragging.set(true);
                ui.pending_click.take();
                ui.drag_cancelled.set(false);
                ui.internal_drop.set(false);
                ui.cancel(Timer::Hide);
            }
        });
        let weak = self.me.clone();
        source.connect_drag_cancel(move |_, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.drag_cancelled.set(true);
            }
            false
        });
        let weak = self.me.clone();
        source.connect_drag_end(move |_, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.drag_finished();
            }
        });
        tile.add_controller(source);
    }

    fn drag_finished(&self) {
        self.dragging.set(false);
        let ids = self.dragged.take();
        let dropped_out = !self.drag_cancelled.get() && !self.internal_drop.get();
        self.internal_drop.set(false);
        if dropped_out {
            self.send("dropped_out", json!({"ids": ids}));
            if self.pref("close_after_drop") && !self.keep_open.get() {
                self.hide();
                return;
            }
        }
        self.schedule_autohide();
    }

    fn activate_tile(&self, id: &str) {
        let node = tiles::find_node(&self.nodes.borrow(), id).cloned();
        let Some(node) = node else { return };
        if node["kind"] == "batch" {
            *self.open_stack.borrow_mut() = Some(id.to_string());
            self.selection.borrow_mut().clear();
            self.render();
        } else {
            self.open_node(&node, false);
        }
    }

    fn context_menu(&self, id: &str, anchor: &gtk::Widget, x: f64, y: f64) {
        let node = tiles::find_node(&self.nodes.borrow(), id).cloned();
        let Some(node) = node else { return };
        let popover = gtk::PopoverMenu::from_model(Some(&tiles::menu_for(&node)));
        popover.set_parent(anchor);
        popover.set_has_arrow(false);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        self.menu_open.set(true);
        let weak = self.me.clone();
        popover.connect_closed(move |p| {
            let (p, weak) = (p.clone(), weak.clone());
            // After the menu item's action ran; then catch up on renders.
            glib::idle_add_local_once(move || {
                p.unparent();
                let Some(ui) = weak.upgrade() else { return };
                ui.menu_open.set(false);
                if ui.render_pending.take() {
                    ui.render();
                }
            });
        });
        popover.popup();
    }

    fn tile_action(&self, action: &str, id: &str) {
        let node = tiles::find_node(&self.nodes.borrow(), id).cloned();
        let Some(node) = node else { return };
        match action {
            "pin" | "unpin" => self.send("pin", json!({"id": id, "pinned": action == "pin"})),
            "remove" => self.send("remove", json!({"ids": [id]})),
            "copy" => {
                if let (Some(text), Some(window)) = (tiles::copy_text(&node), self.window()) {
                    window.clipboard().set_text(&text);
                }
            }
            "open" => {
                if node["kind"] == "batch" {
                    self.activate_tile(id);
                } else {
                    self.open_node(&node, false);
                }
            }
            "open-with" => self.open_node(&node, true),
            "show-folder" => {
                if let (Some(path), Some(window)) = (tiles::path_buf(&node), self.window()) {
                    gtk::FileLauncher::new(Some(&gio::File::for_path(path)))
                        .open_containing_folder(Some(&window), None::<&gio::Cancellable>, |r| {
                            if let Err(e) = r {
                                // Not the error text: it names the file (no shelf content in logs).
                                eprintln!(
                                    "ubikit-shelf: show in folder failed ({})",
                                    e.domain().as_str()
                                );
                            }
                        });
                }
            }
            _ => {}
        }
    }

    fn open_node(&self, node: &Value, ask: bool) {
        let Some(window) = self.window() else { return };
        let report = |r: Result<(), glib::Error>| {
            if let Err(e) = r {
                eprintln!("ubikit-shelf: open failed ({})", e.domain().as_str());
            }
        };
        // Not gtk::UriLauncher/FileLauncher: the app opens in the session's
        // language, not Ubikit's own (§27).
        let open = |uri: &str| {
            let display = gtk::prelude::WidgetExt::display(&window);
            ubikit_core::language::launch::open_uri(uri, &display.app_launch_context(), report)
        };
        if node["kind"] == "link" {
            if let Some(url) = node["url"].as_str() {
                open(url);
            }
        } else if let Some(path) = tiles::path_buf(node) {
            if ask {
                // Only GTK's launcher can ask which app to use.
                let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
                launcher.set_always_ask(true);
                launcher.launch(Some(&window), None::<&gio::Cancellable>, report);
            } else {
                open(&gio::File::for_path(path).uri());
            }
        }
    }

    // ---- drops ---------------------------------------------------------------

    fn tile_at(&self, widget: &gtk::Widget, x: f64, y: f64) -> Option<String> {
        let widgets = self.widgets.borrow();
        let flow = &widgets.as_ref()?.flow;
        let point = widget.compute_point(flow, &gtk::graphene::Point::new(x as f32, y as f32))?;
        let child = flow.child_at_pos(point.x() as i32, point.y() as i32)?;
        child.child().map(|c| c.widget_name().to_string())
    }

    fn handle_drop(&self, widget: &gtk::Widget, drop: &gdk::Drop, x: f64, y: f64) -> bool {
        let tile = self.tile_at(widget, x, y);
        if drop.drag().is_some() {
            // One of our own tiles: dropping on another tile makes a stack.
            let ids = self.dragged.borrow().clone();
            match tile {
                Some(target) if !ids.contains(&target) => {
                    self.internal_drop.set(true);
                    self.send("group", json!({"ids": ids, "target": target}));
                    drop.finish(gdk::DragAction::COPY);
                }
                _ => drop.finish(gdk::DragAction::empty()),
            }
            return true;
        }
        let mimes: Vec<String> = drop
            .formats()
            .mime_types()
            .iter()
            .map(|m| m.to_string())
            .collect();
        let refs: Vec<&str> = mimes.iter().map(String::as_str).collect();
        let offered = dnd::offered_formats(&refs);
        if offered.is_empty() {
            drop.finish(gdk::DragAction::empty());
            return false;
        }
        // Accepted now: a `drag-ended` that overtakes the read and the `add`
        // round trip must not hide a drop-zone shelf (§10.2).
        self.received.set(true);
        let (weak, drop) = (self.me.clone(), drop.clone());
        glib::spawn_future_local(async move {
            let source = drop.clone();
            let read = dnd::resolve_drop(&offered, move |format| {
                let drop = source.clone();
                async move { read_format(&drop, format).await }
            })
            .await;
            let Some(ui) = weak.upgrade() else {
                return drop.finish(gdk::DragAction::empty());
            };
            let added = match read {
                Ok(dropped) => ui.add(dropped, tile).await,
                Err(e) => {
                    ui.fail(&e.message());
                    false
                }
            };
            // Finished only after the daemon answered: a refusal is a failed drop (§10.3).
            drop.finish(if added {
                gdk::DragAction::COPY
            } else {
                gdk::DragAction::empty()
            });
            if !added {
                ui.received.set(false);
                ui.schedule_autohide();
            }
        });
        true
    }

    /// Spools and adds one drop; true when the daemon took it.
    async fn add(&self, dropped: Dropped, target: Option<String>) -> bool {
        let Some(client) = self.client.borrow().clone() else {
            self.fail(&gettext("Cannot reach the Ubikit service"));
            return false;
        };
        // Decoding, PNG encoding and spool writes stay off the main loop.
        let prepared = gio::spawn_blocking(move || {
            dnd::prepare_items(dropped, &dnd::write_spool, dnd::MAX_IMAGE_PIXELS)
        })
        .await
        .unwrap_or(Err(DropError::Spool));
        let items = match prepared {
            Ok(items) => items,
            Err(e) => {
                self.fail(&e.message());
                return false;
            }
        };
        let mut args = json!({"items": items});
        if let Some(target) = target {
            args["target"] = json!(target);
        }
        match client.invoke("shelf", "add", args).await {
            Ok(_) => {
                self.cancel(Timer::Shape);
                self.set_shape(Shape::Card);
                self.reload();
                self.schedule_autohide();
                true
            }
            // The daemon's own text: "Shelf is full (200 items)", "Text is too long", …
            Err(e) => {
                self.fail(&e);
                false
            }
        }
    }
}

/// Reads one format of a drop, refusing it as soon as it passes its limit.
async fn read_format(drop: &gdk::Drop, format: &'static str) -> Result<Vec<u8>, DropError> {
    let (stream, _) = drop
        .read_future(&[format], glib::Priority::DEFAULT)
        .await
        .map_err(|e| DropError::Read(e.message().to_string()))?;
    dnd::read_stream_capped(&stream, dnd::read_limit(format)).await
}

/// What a tile drag offers: files, a texture for one image, text, URI list.
fn provider_for(p: &tiles::DragPayload) -> gdk::ContentProvider {
    let mut providers = Vec::new();
    if let Some(texture) = p
        .image
        .as_ref()
        .and_then(|i| gdk::Texture::from_filename(i).ok())
    {
        providers.push(gdk::ContentProvider::for_value(&texture.to_value()));
    }
    if !p.files.is_empty() {
        let files: Vec<gio::File> = p.files.iter().map(gio::File::for_path).collect();
        providers.push(gdk::ContentProvider::for_value(
            &gdk::FileList::from_array(&files).to_value(),
        ));
    }
    if !p.texts.is_empty() {
        providers.push(gdk::ContentProvider::for_value(
            &p.texts.join("\n").to_value(),
        ));
    }
    if p.files.is_empty() && !p.links.is_empty() {
        let list: String = p.links.iter().map(|l| format!("{l}\r\n")).collect();
        providers.push(gdk::ContentProvider::for_bytes(
            "text/uri-list",
            &glib::Bytes::from_owned(list.into_bytes()),
        ));
    }
    gdk::ContentProvider::new_union(&providers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_grows_with_rows_between_its_limits() {
        assert_eq!(size_for(Shape::Pill, 50), (160, 40));
        assert_eq!(size_for(Shape::Card, 0), (340, 260));
        assert_eq!(size_for(Shape::Card, 3), (340, 260));
        assert_eq!(size_for(Shape::Card, 4), (340, 290));
        assert_eq!(size_for(Shape::Card, 7), (340, 386));
        assert_eq!(size_for(Shape::Card, 10), (340, 420));
        assert_eq!(size_for(Shape::Card, 200), (340, 420));
    }

    #[test]
    fn header_names_the_selection() {
        assert_eq!(header_title(0), "Shelf");
        assert_eq!(header_title(1), "1 selected");
        assert_eq!(header_title(3), "3 selected");
    }

    #[test]
    fn auto_hide_waits_for_the_pointer_drags_and_keep_open() {
        assert!(should_autohide(false, false, false));
        assert!(!should_autohide(true, false, false));
        assert!(!should_autohide(false, true, false));
        assert!(!should_autohide(false, false, true));
        assert!(hide_after_drag_end(true, false));
        assert!(!hide_after_drag_end(true, true));
        assert!(!hide_after_drag_end(false, false));
    }

    #[test]
    fn a_visible_shelf_only_comes_forward_for_the_drop_zone() {
        assert!(only_present(true, "drop_zone"));
        assert!(!only_present(false, "drop_zone"));
        assert!(!only_present(true, "panel"));
        assert!(!only_present(true, "shake"));
    }

    #[test]
    fn drag_reasons_mean_an_external_drag_is_running() {
        assert!(opened_by_drag("drop_zone"));
        assert!(opened_by_drag("shake"));
        assert!(!opened_by_drag("panel"));
        assert!(!opened_by_drag("shortcut"));
        assert!(!opened_by_drag("files"));
        const { assert!(EXTERNAL_DRAG_MAX_MS > AUTOHIDE_MS) };
    }
}

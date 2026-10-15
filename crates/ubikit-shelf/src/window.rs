// SPDX-License-Identifier: GPL-3.0-or-later
//! The shelf window: card and pill shapes, header, auto-hide and drops
//! (spec §10.2–10.4). It never places itself; the extension does.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use gtk::gdk;
use serde_json::{json, Value};

use crate::client::Client;
use crate::dnd::{self, Dropped};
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

/// A shelf opened as the drop zone that received nothing goes away when the drag ends.
pub fn hide_after_drag_end(opened_for_drop_zone: bool, received: bool) -> bool {
    opened_for_drop_zone && !received
}

#[derive(Clone, Copy)]
enum Timer {
    Hide,
    Shape,
    Message,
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
    drag_cancelled: Cell<bool>,
    internal_drop: Cell<bool>,
    dragged: RefCell<Vec<String>>,
    hide_timer: RefCell<Option<glib::SourceId>>,
    shape_timer: RefCell<Option<glib::SourceId>>,
    message_timer: RefCell<Option<glib::SourceId>>,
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
            drag_cancelled: Cell::new(false),
            internal_drop: Cell::new(false),
            dragged: RefCell::new(Vec::new()),
            hide_timer: RefCell::new(None),
            shape_timer: RefCell::new(None),
            message_timer: RefCell::new(None),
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
            *ui.client.borrow_mut() = Some(client);
            if let Some(state) = state {
                ui.on_state(state);
            }
            if ui.is_visible() {
                ui.send("report_visible", json!({"visible": true}));
                ui.reload();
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
                    *ui.nodes.borrow_mut() = list["items"].as_array().cloned().unwrap_or_default();
                    ui.render();
                }
                Err(e) => ui.fail(&e),
            }
        });
    }

    // ---- actions from ubikitd ------------------------------------------

    pub fn show(&self, reason: &str) {
        let drop_zone = reason == "drop_zone";
        self.for_drop_zone.set(drop_zone);
        self.received.set(false);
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
        if hide_after_drag_end(self.for_drop_zone.get(), self.received.get()) {
            self.hide();
        }
    }

    pub fn hide(&self) {
        self.cancel(Timer::Hide);
        self.cancel(Timer::Shape);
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
        let doomed = window.clone();
        fade.connect_done(move |_| doomed.destroy());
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

    fn schedule_autohide(&self) {
        if !should_autohide(
            self.pointer_inside.get(),
            self.dragging.get(),
            self.keep_open.get(),
        ) {
            self.cancel(Timer::Hide);
            return;
        }
        self.later(Timer::Hide, AUTOHIDE_MS, |ui| {
            if should_autohide(
                ui.pointer_inside.get(),
                ui.dragging.get(),
                ui.keep_open.get(),
            ) {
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
        w.window.set_size_request(width, height);
        w.window.set_default_size(width, height);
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

        let body = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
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
            let Some(ui) = weak.upgrade() else { return };
            if ui.pref("clear_on_close") {
                ui.send("clear", json!({}));
            }
            ui.hide();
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
        target.connect_drag_enter(move |_, _, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.pointer_inside.set(true);
                ui.cancel(Timer::Hide);
                if ui.shape.get() == Shape::Pill {
                    ui.later(Timer::Shape, EXPAND_MS, |ui| ui.set_shape(Shape::Card));
                } else {
                    ui.cancel(Timer::Shape);
                }
            }
            gdk::DragAction::COPY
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
        for node in &shown {
            let id = node["id"].as_str().unwrap_or_default();
            let tile = tiles::tile_widget(node, self.selection.borrow().contains(id));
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
            ui.selection.borrow_mut().click(
                &order,
                &tile_id,
                mods.contains(gdk::ModifierType::CONTROL_MASK),
                mods.contains(gdk::ModifierType::SHIFT_MASK),
            );
            ui.refresh_selection();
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
        popover.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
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
                                eprintln!("ubikit-shelf: show in folder: {e}");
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
                eprintln!("ubikit-shelf: open: {e}");
            }
        };
        if node["kind"] == "link" {
            if let Some(url) = node["url"].as_str() {
                gtk::UriLauncher::new(url).launch(Some(&window), None::<&gio::Cancellable>, report);
            }
        } else if let Some(path) = tiles::path_buf(node) {
            let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
            launcher.set_always_ask(ask);
            launcher.launch(Some(&window), None::<&gio::Cancellable>, report);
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
        let Some(format) = dnd::pick_format(&refs) else {
            drop.finish(gdk::DragAction::empty());
            return false;
        };
        let (weak, drop) = (self.me.clone(), drop.clone());
        glib::spawn_future_local(async move {
            let read = read_drop(&drop, format).await;
            let Some(ui) = weak.upgrade() else {
                return drop.finish(gdk::DragAction::empty());
            };
            match read {
                Ok(dropped) => {
                    drop.finish(gdk::DragAction::COPY);
                    ui.add(dropped, tile).await;
                }
                Err(e) => {
                    drop.finish(gdk::DragAction::empty());
                    ui.fail(&e);
                }
            }
        });
        true
    }

    async fn add(&self, dropped: Dropped, target: Option<String>) {
        let items = match dnd::items_for(dropped, &dnd::write_spool) {
            Ok(items) => items,
            Err(e) => {
                return self.fail(&fill(
                    &gettext("Could not add the item: {}"),
                    &[&e.to_string()],
                ))
            }
        };
        let Some(client) = self.client.borrow().clone() else {
            return self.fail(&gettext("Cannot reach the Ubikit service"));
        };
        let mut args = json!({"items": items});
        if let Some(target) = target {
            args["target"] = json!(target);
        }
        match client.invoke("shelf", "add", args).await {
            Ok(_) => {
                self.received.set(true);
                self.cancel(Timer::Shape);
                self.set_shape(Shape::Card);
                self.reload();
                self.schedule_autohide();
            }
            // The daemon's own text: "Shelf is full (200 items)", "Text is too long", …
            Err(e) => self.fail(&e),
        }
    }
}

/// Reads a whole drop format into memory, refusing more than the spool takes.
async fn read_all(drop: &gdk::Drop, mime: &str) -> Result<Vec<u8>, String> {
    let (stream, _) = drop
        .read_future(&[mime], glib::Priority::DEFAULT)
        .await
        .map_err(|e| e.to_string())?;
    let out = gio::MemoryOutputStream::new_resizable();
    out.splice_future(
        &stream,
        gio::OutputStreamSpliceFlags::CLOSE_SOURCE | gio::OutputStreamSpliceFlags::CLOSE_TARGET,
        glib::Priority::DEFAULT,
    )
    .await
    .map_err(|e| e.to_string())?;
    let bytes = out.steal_as_bytes();
    if bytes.len() > dnd::MAX_SPOOL_BYTES {
        return Err(gettext("This item is too large for the shelf."));
    }
    Ok(bytes.to_vec())
}

async fn read_drop(drop: &gdk::Drop, format: &'static str) -> Result<Dropped, String> {
    if dnd::FILE_MIMES.contains(&format) {
        let text = String::from_utf8_lossy(&read_all(drop, format).await?).into_owned();
        let (paths, link) = dnd::parse_uri_list(&text);
        if !paths.is_empty() {
            return Ok(Dropped::Files(paths));
        }
        return link
            .map(Dropped::Link)
            .ok_or_else(|| gettext("Only files on this computer can be added."));
    }
    if format == dnd::GIF_MIME {
        return Ok(Dropped::Gif(read_all(drop, format).await?));
    }
    if dnd::IMAGE_MIMES.contains(&format) {
        let value = drop
            .read_value_future(gdk::Texture::static_type(), glib::Priority::DEFAULT)
            .await
            .map_err(|e| e.to_string())?;
        let texture = value.get::<gdk::Texture>().map_err(|e| e.to_string())?;
        return Ok(Dropped::Image(texture.save_to_png_bytes().to_vec()));
    }
    if format == dnd::LINK_MIME {
        return dnd::decode_moz_url(&read_all(drop, format).await?)
            .map(Dropped::Link)
            .ok_or_else(|| gettext("Nothing to add."));
    }
    let text = String::from_utf8_lossy(&read_all(drop, format).await?).into_owned();
    Ok(match dnd::link_from_text(&text) {
        Some(url) => Dropped::Link(url),
        None => Dropped::Text(text),
    })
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
}

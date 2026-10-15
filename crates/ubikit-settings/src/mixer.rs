// SPDX-License-Identifier: GPL-3.0-or-later
//! Volume Mixer settings page: system output and microphone, per-app volume,
//! output and order, and the mixer's options.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{
    MIXER_DISCONNECT_PERCENT, MIXER_HIDE_INACTIVE, MIXER_LOWER_ON_DISCONNECT,
};
use ubikit_core::sound::percent::{is_unity, parse_percent, percent_text, UNITY_EPSILON};

use crate::client::UbikitProxy;
use crate::i18n::fill;
use crate::live::{self, is_live};
use crate::plain;
use crate::schemas;

const ID: &str = "mixer";
/// Slider moves are sent at most this often, always ending with the last one.
const SEND_DELAY: Duration = Duration::from_millis(50);
/// After the user touched a control, state echoes are ignored for this long.
const QUIET: Duration = Duration::from_millis(500);

pub fn percent_label(value: f64) -> String {
    fill(&gettext("{}%"), &[&percent_text(value).to_string()])
}

/// Everything that decides which rows exist (not their values), as a string.
pub fn app_rows_key(state: &Value) -> String {
    let apps: Vec<Value> = state["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            json!([
                a["key"],
                a["pinned"],
                a["persistent"],
                a["output"],
                a["output_available"]
            ])
        })
        .collect();
    let outputs: Vec<Value> = state["output"]["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| json!([d["id"], d["name"]]))
        .collect();
    json!([apps, outputs, state["app_list"]]).to_string()
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// Device ids and names: what a drop-down's model is made of.
fn devices_key(devices: &[Value]) -> String {
    devices
        .iter()
        .map(|d| json!([d["id"], d["name"]]))
        .collect::<Value>()
        .to_string()
}

fn device_names(devices: &[Value]) -> Vec<&str> {
    devices.iter().map(|d| text(&d["name"])).collect()
}

fn position(devices: &[Value], id: &str) -> Option<usize> {
    devices.iter().position(|d| text(&d["id"]) == id)
}

fn selection(index: Option<usize>) -> u32 {
    index.map_or(gtk::INVALID_LIST_POSITION, |i| i as u32)
}

fn set_boost(scale: &gtk::Scale, label: &gtk::EditableLabel, value: f64) {
    let boost = value > 1.0 + UNITY_EPSILON;
    for widget in [scale.upcast_ref::<gtk::Widget>(), label.upcast_ref()] {
        if boost {
            widget.add_css_class("ubikit-boost");
        } else {
            widget.remove_css_class("ubikit-boost");
        }
    }
}

fn alert_row() -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .visible(false)
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    row
}

fn set_alert(row: &adw::ActionRow, error: &Value) {
    match error.as_str() {
        Some(message) => {
            row.set_title(message);
            row.set_visible(true);
        }
        None => row.set_visible(false),
    }
}

/// A slider with an editable percent label. `on_set` receives a fraction.
struct Level {
    scale: gtk::Scale,
    label: gtk::EditableLabel,
    shown: Rc<Cell<f64>>,
    quiet_until: Rc<Cell<Option<Instant>>>,
}

impl Level {
    fn new(max: f64, on_set: Rc<dyn Fn(f64)>) -> Level {
        let max_percent = (max * 100.0).round() as u32;
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, max, 0.01);
        scale.set_draw_value(false);
        scale.set_valign(gtk::Align::Center);
        let label = gtk::EditableLabel::new(&percent_label(0.0));
        label.set_valign(gtk::Align::Center);
        label.set_width_chars(5);
        let shown = Rc::new(Cell::new(0.0));
        let quiet_until: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));

        let pending: Rc<Cell<Option<f64>>> = Rc::new(Cell::new(None));
        {
            let (label, shown, quiet, on_set) = (
                label.clone(),
                shown.clone(),
                quiet_until.clone(),
                on_set.clone(),
            );
            scale.connect_change_value(move |scale, _, value| {
                if !value.is_finite() {
                    return glib::Propagation::Stop;
                }
                let value = (value.clamp(0.0, max) * 100.0).round() / 100.0;
                shown.set(value);
                quiet.set(Some(Instant::now() + QUIET));
                if !label.is_editing() {
                    label.set_text(&percent_label(value));
                }
                set_boost(scale, &label, value);
                if pending.replace(Some(value)).is_none() {
                    let (pending, on_set) = (pending.clone(), on_set.clone());
                    glib::timeout_add_local_once(SEND_DELAY, move || {
                        if let Some(value) = pending.take() {
                            on_set(value);
                        }
                    });
                }
                glib::Propagation::Proceed
            });
        }
        {
            // Weak: the scale's own handler already holds the label.
            let (scale, shown, quiet) = (scale.downgrade(), shown.clone(), quiet_until.clone());
            label.connect_editing_notify(move |label| {
                let Some(scale) = scale.upgrade() else { return };
                if label.is_editing() {
                    return;
                }
                match parse_percent(&label.text(), max_percent) {
                    Some(value) if percent_text(value) == percent_text(shown.get()) => {
                        label.set_text(&percent_label(shown.get()));
                    }
                    Some(value) => {
                        shown.set(value);
                        quiet.set(Some(Instant::now() + QUIET));
                        scale.set_value(value);
                        label.set_text(&percent_label(value));
                        set_boost(&scale, label, value);
                        on_set(value);
                    }
                    None => {
                        label.error_bell();
                        label.set_text(&percent_label(shown.get()));
                    }
                }
            });
        }
        Level {
            scale,
            label,
            shown,
            quiet_until,
        }
    }

    /// Shows a value from the service, unless the user is busy with the control.
    fn apply(&self, value: f64) {
        let busy = self.quiet_until.get().is_some_and(|t| Instant::now() < t)
            || self.scale.state_flags().contains(gtk::StateFlags::ACTIVE);
        if busy {
            return;
        }
        self.shown.set(value);
        self.scale.set_value(value);
        if !self.label.is_editing() {
            self.label.set_text(&percent_label(value));
        }
        set_boost(&self.scale, &self.label, value);
    }
}

/// What a page section needs to talk to the service.
#[derive(Clone)]
struct Ctx {
    proxy: UbikitProxy<'static>,
    /// Weak: the page's widgets own closures that hold this.
    toast: glib::WeakRef<adw::ToastOverlay>,
}

impl Ctx {
    fn send(&self, action: &'static str, args: Value) {
        live::send(&self.proxy, ID, &self.toast, action, args);
    }
}

fn level_row(level: &Level) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(gettext("Volume")).build();
    level.scale.set_hexpand(true);
    level.scale.set_width_request(200);
    row.add_suffix(&level.scale);
    row.add_suffix(&level.label);
    row
}

// ---- system output ------------------------------------------------------

struct Output {
    group: adw::PreferencesGroup,
    combo: adw::ComboRow,
    ids: Rc<RefCell<Vec<String>>>,
    updating: Rc<Cell<bool>>,
    key: RefCell<String>,
    level_row: adw::ActionRow,
    level: Level,
    alert: adw::ActionRow,
}

impl Output {
    fn new(ctx: &Ctx) -> Output {
        let group = adw::PreferencesGroup::builder()
            .name("mixer-output")
            .title(gettext("Output"))
            .build();
        let combo = adw::ComboRow::builder()
            .title(gettext("Output"))
            .use_subtitle(false)
            .build();
        let ids: Rc<RefCell<Vec<String>>> = Rc::default();
        let updating = Rc::new(Cell::new(false));
        {
            let (ctx, ids, updating) = (ctx.clone(), ids.clone(), updating.clone());
            combo.connect_selected_notify(move |row| {
                if updating.get() {
                    return;
                }
                if let Some(id) = ids.borrow().get(row.selected() as usize) {
                    ctx.send("set_output", json!({"id": id}));
                }
            });
        }
        let level = {
            let ctx = ctx.clone();
            Level::new(
                1.0,
                Rc::new(move |v| ctx.send("set_output_volume", json!({"volume": v}))),
            )
        };
        let level_row = level_row(&level);
        let alert = alert_row();
        group.add(&combo);
        group.add(&level_row);
        group.add(&alert);
        Output {
            group,
            combo,
            ids,
            updating,
            key: RefCell::new(String::new()),
            level_row,
            level,
            alert,
        }
    }

    fn update(&self, state: &Value) {
        let output = &state["output"];
        let devices = array(&output["devices"]);
        self.updating.set(true);
        let key = devices_key(devices);
        if *self.key.borrow() != key {
            self.combo
                .set_model(Some(&gtk::StringList::new(&device_names(devices))));
            *self.ids.borrow_mut() = devices.iter().map(|d| text(&d["id"]).to_string()).collect();
            *self.key.borrow_mut() = key;
        }
        self.combo
            .set_selected(selection(position(devices, text(&output["current"]))));
        self.updating.set(false);
        self.combo.set_sensitive(!devices.is_empty());
        self.combo.set_subtitle(&if devices.is_empty() {
            gettext("No outputs found")
        } else {
            String::new()
        });
        match output["volume"].as_f64() {
            Some(v) => {
                self.level.apply(v);
                self.level_row.set_sensitive(true);
            }
            None => self.level_row.set_sensitive(false),
        }
        set_alert(&self.alert, &output["error"]);
    }
}

// ---- microphone ---------------------------------------------------------

struct Input {
    group: adw::PreferencesGroup,
    combo: adw::ComboRow,
    /// Parallel to the model: `Some("")` is Default, `None` the
    /// "unavailable" placeholder.
    ids: Rc<RefCell<Vec<Option<String>>>>,
    updating: Rc<Cell<bool>>,
    key: RefCell<String>,
    level_row: adw::ActionRow,
    level: Level,
    alert: adw::ActionRow,
}

impl Input {
    fn new(ctx: &Ctx) -> Input {
        let group = adw::PreferencesGroup::builder()
            .name("mixer-microphone")
            .title(gettext("Microphone"))
            .build();
        let combo = adw::ComboRow::builder()
            .title(gettext("Microphone"))
            .use_subtitle(false)
            .build();
        let ids: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
        let updating = Rc::new(Cell::new(false));
        {
            let (ctx, ids, updating) = (ctx.clone(), ids.clone(), updating.clone());
            combo.connect_selected_notify(move |row| {
                if updating.get() {
                    return;
                }
                if let Some(Some(id)) = ids.borrow().get(row.selected() as usize) {
                    ctx.send("set_input", json!({"id": id}));
                }
            });
        }
        let level = {
            let ctx = ctx.clone();
            Level::new(
                1.0,
                Rc::new(move |v| ctx.send("set_input_volume", json!({"volume": v}))),
            )
        };
        let level_row = level_row(&level);
        let alert = alert_row();
        group.add(&combo);
        group.add(&level_row);
        group.add(&alert);
        Input {
            group,
            combo,
            ids,
            updating,
            key: RefCell::new(String::new()),
            level_row,
            level,
            alert,
        }
    }

    fn update(&self, state: &Value) {
        let input = &state["input"];
        let devices = array(&input["devices"]);
        let priority = input["priority_active"] == true;
        let unavailable = input["preferred_unavailable"] == true && !priority;
        self.updating.set(true);
        let key = json!([devices_key(devices), priority, unavailable]).to_string();
        if *self.key.borrow() != key {
            let mut names: Vec<String> = Vec::new();
            let mut ids: Vec<Option<String>> = Vec::new();
            if !priority {
                names.push(gettext("Default"));
                ids.push(Some(String::new()));
            }
            for d in devices {
                names.push(text(&d["name"]).to_string());
                ids.push(Some(text(&d["id"]).to_string()));
            }
            if unavailable {
                names.push(gettext("Microphone unavailable"));
                ids.push(None);
            }
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            self.combo.set_model(Some(&gtk::StringList::new(&names)));
            *self.ids.borrow_mut() = ids;
            *self.key.borrow_mut() = key;
        }
        let selected = text(&input["selected"]);
        let ids = self.ids.borrow();
        let index = if unavailable {
            ids.iter().position(Option::is_none)
        } else {
            ids.iter()
                .position(|i| i.as_deref() == Some(selected))
                .or_else(|| (!priority).then_some(0))
        };
        self.combo.set_selected(selection(index));
        self.updating.set(false);
        // Nothing to choose from (a saved but absent choice still can be cleared).
        let none = devices.is_empty() && !priority && !unavailable;
        self.combo.set_sensitive(!none);
        self.combo.set_subtitle(&if unavailable {
            gettext("Using default until this microphone returns.")
        } else if none {
            gettext("No microphones found")
        } else {
            String::new()
        });
        match input["volume"].as_f64() {
            Some(v) => {
                self.level.apply(v);
                self.level_row.set_sensitive(input["locked"] != true);
            }
            None => self.level_row.set_sensitive(false),
        }
        set_alert(&self.alert, &input["error"]);
    }
}

// ---- apps ---------------------------------------------------------------

/// Pinned flag of each persistent row; a drop must stay within one group.
type PinnedMap = Rc<RefCell<HashMap<String, bool>>>;

struct AppWidgets {
    key: String,
    row: adw::ActionRow,
    level: Level,
    reset: gtk::Button,
    mute: gtk::ToggleButton,
    route: Option<gtk::DropDown>,
    updating: Rc<Cell<bool>>,
}

/// Icons of the installed desktop apps by desktop-file id.
type DesktopIcons = HashMap<String, gio::Icon>;

fn desktop_icons() -> DesktopIcons {
    gio::AppInfo::all()
        .into_iter()
        .filter_map(|info| Some((info.id()?.to_string(), info.icon()?)))
        .collect()
}

fn app_icon(key: &str, icon: &Value, desktop: &DesktopIcons) -> gtk::Image {
    let from_desktop = (!key.starts_with("stream:"))
        .then(|| desktop.get(&format!("{key}.desktop")).cloned())
        .flatten();
    let image = match (from_desktop, icon.as_str().filter(|n| !n.is_empty())) {
        (Some(icon), _) => gtk::Image::from_gicon(&icon),
        (None, Some(name))
            if gtk::gdk::Display::default()
                .is_some_and(|d| gtk::IconTheme::for_display(&d).has_icon(name)) =>
        {
            gtk::Image::from_icon_name(name)
        }
        _ => gtk::Image::from_icon_name("application-x-executable-symbolic"),
    };
    image.set_pixel_size(32);
    image
}

/// Drop-down entries: Default, every output, and a placeholder when the
/// saved output is gone.
fn route_items(outputs: &[Value], available: bool) -> Vec<String> {
    let mut items = vec![gettext("Default")];
    items.extend(device_names(outputs).into_iter().map(str::to_string));
    if !available {
        items.push(gettext("Output unavailable"));
    }
    items
}

fn route_index(outputs: &[Value], app: &Value) -> u32 {
    let route = text(&app["output"]);
    if route.is_empty() {
        0
    } else if app["output_available"] == false {
        outputs.len() as u32 + 1
    } else {
        position(outputs, route).map_or(0, |i| i as u32 + 1)
    }
}

impl AppWidgets {
    fn new(
        ctx: &Ctx,
        apps: &[Value],
        index: usize,
        outputs: &[Value],
        pinned_map: &PinnedMap,
        desktop: &DesktopIcons,
    ) -> AppWidgets {
        let app = &apps[index];
        let key = text(&app["key"]).to_string();
        let persistent = app["persistent"] == true;
        let pinned = app["pinned"] == true;
        let updating = Rc::new(Cell::new(false));

        let row = adw::ActionRow::builder().use_markup(false).build();
        row.add_prefix(&app_icon(&key, &app["icon"], desktop));
        if pinned {
            // Next to the name, which is the row's title.
            let pin = gtk::Image::from_icon_name("view-pin-symbolic");
            row.add_prefix(&pin);
        }

        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        controls.set_valign(gtk::Align::Center);

        let level = {
            let (ctx, key) = (ctx.clone(), key.clone());
            Level::new(
                2.0,
                Rc::new(move |v| ctx.send("set_app_volume", json!({"key": key, "volume": v}))),
            )
        };
        level.scale.add_mark(1.0, gtk::PositionType::Bottom, None);
        level.scale.set_width_request(160);
        controls.append(&level.scale);
        controls.append(&level.label);

        let route = persistent.then(|| {
            let available = app["output_available"] != false;
            let items = route_items(outputs, available);
            let items: Vec<&str> = items.iter().map(String::as_str).collect();
            let drop_down = gtk::DropDown::from_strings(&items);
            drop_down.set_valign(gtk::Align::Center);
            drop_down.set_tooltip_text(Some(&gettext("Output")));
            drop_down.set_selected(route_index(outputs, app));
            let (ctx, key, ids, updating) = (
                ctx.clone(),
                key.clone(),
                outputs
                    .iter()
                    .map(|d| text(&d["id"]).to_string())
                    .collect::<Vec<_>>(),
                updating.clone(),
            );
            drop_down.connect_selected_notify(move |d| {
                if updating.get() {
                    return;
                }
                match d.selected() {
                    0 => ctx.send("set_app_output", json!({"key": key, "id": ""})),
                    n => {
                        if let Some(id) = ids.get(n as usize - 1) {
                            ctx.send("set_app_output", json!({"key": key, "id": id}));
                        }
                    }
                }
            });
            controls.append(&drop_down);
            drop_down
        });

        let reset = gtk::Button::builder()
            .icon_name("edit-undo-symbolic")
            .tooltip_text(gettext("Reset to 100%"))
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        {
            let (ctx, key) = (ctx.clone(), key.clone());
            reset.connect_clicked(move |_| ctx.send("reset_app_volume", json!({"key": key})));
        }
        controls.append(&reset);

        let mute = gtk::ToggleButton::builder()
            .icon_name("audio-volume-muted-symbolic")
            .tooltip_text(gettext("Mute"))
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        {
            let (ctx, key, updating) = (ctx.clone(), key.clone(), updating.clone());
            mute.connect_toggled(move |_| {
                if !updating.get() {
                    ctx.send("toggle_app_mute", json!({"key": key}));
                }
            });
        }
        controls.append(&mute);

        if persistent {
            controls.append(&Self::menu(ctx, &row, apps, index));
            Self::add_drag_and_drop(ctx, &row, &key, pinned, pinned_map);
            pinned_map.borrow_mut().insert(key.clone(), pinned);
        }
        row.add_suffix(&controls);

        let widgets = AppWidgets {
            key,
            row,
            level,
            reset,
            mute,
            route,
            updating,
        };
        widgets.update(app, outputs);
        widgets
    }

    fn menu(ctx: &Ctx, row: &adw::ActionRow, apps: &[Value], index: usize) -> gtk::MenuButton {
        let app = &apps[index];
        let key = text(&app["key"]).to_string();
        let pinned = app["pinned"] == true;
        let same_group = |i: &usize| (apps[*i]["pinned"] == true) == pinned;
        let has_up = (0..index).rev().any(|i| same_group(&i));
        let has_down = (index + 1..apps.len()).any(|i| same_group(&i));

        let menu = gio::Menu::new();
        menu.append(
            Some(&if pinned {
                gettext("Unpin")
            } else {
                gettext("Pin to Top")
            }),
            Some("row.pin"),
        );
        menu.append(Some(&gettext("Move Up")), Some("row.up"));
        menu.append(Some(&gettext("Move Down")), Some("row.down"));
        menu.append(Some(&gettext("Hide from the List")), Some("row.hide"));

        let group = gio::SimpleActionGroup::new();
        let add = |name: &str, enabled: bool, action: &'static str, args: Value| {
            let simple = gio::SimpleAction::new(name, None);
            simple.set_enabled(enabled);
            let ctx = ctx.clone();
            simple.connect_activate(move |_, _| ctx.send(action, args.clone()));
            group.add_action(&simple);
        };
        add(
            "pin",
            true,
            "set_app_pinned",
            json!({"key": key, "pinned": !pinned}),
        );
        add("up", has_up, "move_app", json!({"key": key, "delta": -1}));
        add(
            "down",
            has_down,
            "move_app",
            json!({"key": key, "delta": 1}),
        );
        add(
            "hide",
            true,
            "set_app_hidden",
            json!({"key": key, "hidden": true}),
        );
        row.insert_action_group("row", Some(&group));
        gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text(gettext("More actions"))
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .menu_model(&menu)
            .build()
    }

    fn add_drag_and_drop(
        ctx: &Ctx,
        row: &adw::ActionRow,
        key: &str,
        pinned: bool,
        pinned_map: &PinnedMap,
    ) {
        let source = gtk::DragSource::builder()
            .actions(gtk::gdk::DragAction::MOVE)
            .build();
        let dragged = key.to_string();
        source.connect_prepare(move |_, _, _| {
            Some(gtk::gdk::ContentProvider::for_value(&dragged.to_value()))
        });
        row.add_controller(source);

        let target = gtk::DropTarget::new(String::static_type(), gtk::gdk::DragAction::MOVE);
        let (ctx, key, pinned_map, weak_row) = (
            ctx.clone(),
            key.to_string(),
            pinned_map.clone(),
            row.downgrade(),
        );
        target.connect_drop(move |_, value, _, y| {
            let (Ok(from), Some(row)) = (value.get::<String>(), weak_row.upgrade()) else {
                return false;
            };
            // Never across the pinned boundary, never onto itself.
            if from == key || pinned_map.borrow().get(&from) != Some(&pinned) {
                return false;
            }
            let after = y > f64::from(row.height()) / 2.0;
            ctx.send(
                "place_app",
                json!({"key": from, "target": key, "after": after}),
            );
            true
        });
        row.add_controller(target);
    }

    fn update(&self, app: &Value, outputs: &[Value]) {
        self.row.set_title(text(&app["name"]));
        let volume = app["volume"].as_f64().unwrap_or(1.0);
        self.level.apply(volume);
        self.reset.set_visible(!is_unity(volume));
        self.updating.set(true);
        let muted = app["muted"] == true;
        self.mute.set_active(muted);
        self.mute.set_tooltip_text(Some(&if muted {
            gettext("Unmute")
        } else {
            gettext("Mute")
        }));
        if let Some(route) = &self.route {
            route.set_selected(route_index(outputs, app));
        }
        self.updating.set(false);
        let gone = app["persistent"] == true && app["output_available"] == false;
        self.row.set_subtitle(&if gone {
            gettext("Using default until this device returns.")
        } else {
            String::new()
        });
    }
}

struct Apps {
    group: adw::PreferencesGroup,
    rows: RefCell<Vec<AppWidgets>>,
    placeholder: RefCell<Option<adw::ActionRow>>,
    pinned: PinnedMap,
    key: RefCell<String>,
}

impl Apps {
    fn new() -> Apps {
        Apps {
            group: adw::PreferencesGroup::builder()
                .name("mixer-apps")
                .title(gettext("Apps"))
                .build(),
            rows: RefCell::new(Vec::new()),
            placeholder: RefCell::new(None),
            pinned: Rc::default(),
            key: RefCell::new(String::new()),
        }
    }

    fn update(&self, ctx: &Ctx, state: &Value) {
        let apps = array(&state["apps"]);
        let outputs = array(&state["output"]["devices"]);
        let key = app_rows_key(state);
        if *self.key.borrow() != key {
            for old in self.rows.borrow_mut().drain(..) {
                self.group.remove(&old.row);
            }
            if let Some(old) = self.placeholder.borrow_mut().take() {
                self.group.remove(&old);
            }
            self.pinned.borrow_mut().clear();
            if apps.is_empty() {
                let row = adw::ActionRow::builder()
                    .title(gettext("Apps that use audio show up here"))
                    .css_classes(["dim-label"])
                    .build();
                self.group.add(&row);
                *self.placeholder.borrow_mut() = Some(row);
            }
            let desktop = desktop_icons();
            for index in 0..apps.len() {
                let widgets = AppWidgets::new(ctx, apps, index, outputs, &self.pinned, &desktop);
                self.group.add(&widgets.row);
                self.rows.borrow_mut().push(widgets);
            }
            *self.key.borrow_mut() = key;
            return;
        }
        for (widgets, app) in self.rows.borrow().iter().zip(apps) {
            debug_assert_eq!(widgets.key, text(&app["key"]));
            widgets.update(app, outputs);
        }
    }
}

// ---- apps in the list ---------------------------------------------------

struct AppList {
    group: adw::PreferencesGroup,
    expander: adw::ExpanderRow,
    rows: RefCell<Vec<adw::ActionRow>>,
    key: RefCell<String>,
}

impl AppList {
    fn new() -> AppList {
        let expander = adw::ExpanderRow::builder()
            .name("mixer-app-list")
            .title(gettext("Apps in the list"))
            .build();
        let group = adw::PreferencesGroup::new();
        group.add(&expander);
        AppList {
            group,
            expander,
            rows: RefCell::new(Vec::new()),
            key: RefCell::new(String::new()),
        }
    }

    fn update(&self, ctx: &Ctx, state: &Value) {
        let list = array(&state["app_list"]);
        let key = state["app_list"].to_string();
        if *self.key.borrow() == key {
            return;
        }
        for old in self.rows.borrow_mut().drain(..) {
            self.expander.remove(&old);
        }
        let mut hidden = 0;
        for entry in list {
            let app_key = text(&entry["key"]).to_string();
            let is_hidden = entry["hidden"] == true;
            hidden += usize::from(is_hidden);
            let check = gtk::CheckButton::builder()
                .active(!is_hidden)
                .valign(gtk::Align::Center)
                .build();
            let row = plain::row(
                adw::ActionRow::builder().activatable_widget(&check).build(),
                text(&entry["name"]),
                "",
            );
            row.add_prefix(&check);
            let ctx = ctx.clone();
            check.connect_toggled(move |c| {
                ctx.send(
                    "set_app_hidden",
                    json!({"key": app_key, "hidden": !c.is_active()}),
                );
            });
            self.expander.add_row(&row);
            self.rows.borrow_mut().push(row);
        }
        self.expander.set_subtitle(&if hidden == 0 {
            gettext("All")
        } else {
            fill(&gettext("Hidden: {}"), &[&hidden.to_string()])
        });
        self.expander.set_sensitive(!list.is_empty());
        *self.key.borrow_mut() = key;
    }
}

// ---- options ------------------------------------------------------------

fn options_group(settings: &gio::Settings) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Options"))
        .build();
    let hide_inactive = adw::SwitchRow::builder()
        .name("mixer-hide-inactive")
        .title(gettext("Hide inactive apps"))
        .build();
    settings
        .bind(MIXER_HIDE_INACTIVE, &hide_inactive, "active")
        .build();
    group.add(&hide_inactive);

    let lower = adw::ExpanderRow::builder()
        .name("mixer-lower-on-disconnect")
        .title(gettext("Lower volume when headphones disconnect"))
        .subtitle(gettext(
            "Sets the output volume when wired or Bluetooth headphones disconnect.",
        ))
        .show_enable_switch(true)
        .build();
    settings
        .bind(MIXER_LOWER_ON_DISCONNECT, &lower, "enable-expansion")
        .build();
    let percent = adw::SpinRow::with_range(10.0, 100.0, 5.0);
    percent.set_widget_name("mixer-disconnect-volume");
    percent.set_title(&gettext("Volume after disconnect"));
    percent.set_snap_to_ticks(true);
    settings
        .bind(MIXER_DISCONNECT_PERCENT, &percent, "value")
        .build();
    lower.add_row(&percent);
    group.add(&lower);
    group
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();
    let ctx = Ctx {
        proxy: proxy.clone(),
        toast: shell.root.downgrade(),
    };

    let enabled = adw::SwitchRow::builder()
        .name("mixer-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let top = adw::PreferencesGroup::builder()
        .title(gettext("Volume Mixer"))
        .build();
    top.add(&enabled);
    shell.page.add(&top);

    let output = Output::new(&ctx);
    let input = Input::new(&ctx);
    let apps = Apps::new();
    let list = AppList::new();
    shell.page.add(&output.group);
    shell.page.add(&input.group);
    shell.page.add(&apps.group);
    shell.page.add(&options_group(&settings));
    shell.page.add(&list.group);
    for group in [&output.group, &input.group, &apps.group, &list.group] {
        group.set_visible(false);
    }

    let banner = shell.banner.clone();
    let owner: gtk::Widget = shell.root.clone().upcast();
    live::watch(proxy, ID, &owner, move |state| {
        let retry_ctx = ctx.clone();
        live::show_status(&banner, &state, move || {
            retry_ctx.send("retry", json!({}));
        });
        let running = state["status"] == "running";
        let live = is_live(&state);
        for group in [&output.group, &input.group, &apps.group, &list.group] {
            group.set_visible(running);
            group.set_sensitive(live);
        }
        if running {
            output.update(&state);
            input.update(&state);
            apps.update(&ctx, &state);
            list.update(&ctx, &state);
        }
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn percent_labels_round() {
        assert_eq!(percent_label(0.996), "100%");
        assert_eq!(percent_label(1.505), "151%");
    }

    #[test]
    fn structure_key_ignores_values() {
        let a = json!({"apps": [{"key": "a", "pinned": false, "persistent": true, "volume": 1.0}],
                       "output": {"devices": [{"id": "x"}]}});
        let mut b = a.clone();
        b["apps"][0]["volume"] = json!(0.2);
        let mut c = a.clone();
        c["apps"][0]["pinned"] = json!(true);
        assert_eq!(app_rows_key(&a), app_rows_key(&b));
        assert_ne!(app_rows_key(&a), app_rows_key(&c));
    }

    #[test]
    fn renamed_outputs_change_the_row_key() {
        let a = json!({"apps": [], "output": {"devices": [{"id": "x", "name": "Speakers"}]}});
        let mut b = a.clone();
        b["output"]["devices"][0]["name"] = json!("Headphones");
        assert_ne!(app_rows_key(&a), app_rows_key(&b));
    }

    /// The only test that touches GTK: it must be the one that initializes it
    /// (on its own thread), and it is skipped without a display.
    #[test]
    fn level_widgets_are_freed_together() {
        if gtk::init().is_err() {
            return;
        }
        let level = Level::new(1.0, Rc::new(|_| {}));
        let (scale, label) = (level.scale.downgrade(), level.label.downgrade());
        drop(level);
        assert!(scale.upgrade().is_none(), "the scale leaked");
        assert!(label.upgrade().is_none(), "the label leaked");
    }
}

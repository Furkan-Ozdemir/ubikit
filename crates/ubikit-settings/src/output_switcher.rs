// SPDX-License-Identifier: GPL-3.0-or-later
//! Output Switcher settings: the cycle shortcut and which outputs it visits.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{
    MIC_SHORTCUT, QL_SHORTCUT, SP_SHORTCUT, SWITCHER_SHORTCUT, SWITCHER_SHORTCUT_ENABLED,
};

use crate::client::UbikitProxy;
use crate::live::{self, is_live};
use crate::plain;
use crate::schemas;
use crate::shortcut_row::{shortcut_row, Other};

const ID: &str = "sound_output_switcher";

const OTHERS: &[Other] = &[
    Other {
        schema: "mic_mute",
        key: MIC_SHORTCUT,
    },
    Other {
        schema: "scratchpad",
        key: SP_SHORTCUT,
    },
    Other {
        schema: "quick_launcher",
        key: QL_SHORTCUT,
    },
];

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();

    let enabled = adw::SwitchRow::builder()
        .name("switcher-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let top = adw::PreferencesGroup::builder()
        .title(gettext("Output Switcher"))
        .build();
    top.add(&enabled);

    let shortcut_on = adw::SwitchRow::builder()
        .name("switcher-shortcut-enabled")
        .title(gettext("Switch outputs with shortcut"))
        .build();
    settings
        .bind(SWITCHER_SHORTCUT_ENABLED, &shortcut_on, "active")
        .build();
    // The service seeds an empty selection when it sees the key turn on.
    top.add(&shortcut_on);
    let shortcut = shortcut_row(&settings, SWITCHER_SHORTCUT, &gettext("Shortcut"), OTHERS);
    shortcut.set_widget_name("switcher-shortcut");
    // The shortcut and the outputs it cycles only matter while it is on.
    shortcut_on
        .bind_property("active", &shortcut, "visible")
        .sync_create()
        .build();
    top.add(&shortcut);

    let alerts = adw::PreferencesGroup::new();
    let shortcut_alert = alert_row();
    let cycle_alert = alert_row();
    alerts.add(&shortcut_alert);
    alerts.add(&cycle_alert);
    alerts.set_visible(false);

    let outputs = adw::PreferencesGroup::builder()
        .name("switcher-outputs")
        .title(gettext("Outputs in cycle"))
        .description(gettext(
            "Choose outputs; the shortcut moves to the next available one.",
        ))
        .visible(false)
        .build();

    shell.page.add(&top);
    shell.page.add(&alerts);
    shell.page.add(&outputs);

    // Whether the cycle list shows: the feature runs and the shortcut is on.
    let running = Rc::new(Cell::new(false));
    let live_now: Rc<Cell<bool>> = Rc::default();
    let show_outputs = {
        let (outputs, running) = (outputs.clone(), running.clone());
        // The switch is passed in: capturing it would make a reference cycle.
        Rc::new(move |shortcut_on: bool| outputs.set_visible(running.get() && shortcut_on))
    };
    {
        let show_outputs = show_outputs.clone();
        shortcut_on.connect_active_notify(move |row| show_outputs(row.is_active()));
    }
    let shortcut_switch = shortcut_on.downgrade();

    let rows: RefCell<Vec<adw::ActionRow>> = RefCell::new(Vec::new());
    let last_devices: RefCell<Value> = RefCell::new(Value::Null);
    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let owner: gtk::Widget = shell.root.clone().upcast();
    let device_proxy = proxy.clone();
    let device_toast = shell.root.downgrade();
    let device_live = live_now.clone();
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        let is_live_now = is_live(&state);
        live_now.set(is_live_now);
        running.set(state["status"] == "running");

        set_alert(&shortcut_alert, state["shortcut_error"].as_str());
        set_alert(&cycle_alert, state["error"].as_str());
        alerts.set_visible(shortcut_alert.is_visible() || cycle_alert.is_visible());

        if let Some(switch) = shortcut_switch.upgrade() {
            show_outputs(switch.is_active());
        }
        outputs.set_sensitive(is_live_now);
        let devices = state["devices"].clone();
        if *last_devices.borrow() != devices {
            for row in rows.borrow_mut().drain(..) {
                outputs.remove(&row);
            }
            let list = devices.as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                let row = adw::ActionRow::builder()
                    .title(gettext("No outputs found"))
                    .css_classes(["dim-label"])
                    .build();
                outputs.add(&row);
                rows.borrow_mut().push(row);
            }
            for device in &list {
                let row = device_row(device, &device_proxy, &device_toast, &device_live);
                outputs.add(&row);
                rows.borrow_mut().push(row);
            }
            *last_devices.borrow_mut() = devices;
        }
    });
    shell.root.upcast()
}

fn alert_row() -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .visible(false)
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    row
}

fn set_alert(row: &adw::ActionRow, text: Option<&str>) {
    row.set_visible(text.is_some());
    if let Some(text) = text {
        row.set_title(text);
    }
}

fn device_row(
    device: &Value,
    proxy: &UbikitProxy<'static>,
    toast: &glib::WeakRef<adw::ToastOverlay>,
    live_now: &Rc<Cell<bool>>,
) -> adw::ActionRow {
    let name = device["name"].as_str().unwrap_or_default();
    let title = if device["current"] == true {
        gettext("%s (current)").replace("%s", name)
    } else {
        name.to_string()
    };
    let check = gtk::CheckButton::builder()
        .active(device["selected"] == true)
        .valign(gtk::Align::Center)
        .build();
    let row = plain::row(
        adw::ActionRow::builder().activatable_widget(&check).build(),
        &title,
        "",
    );
    row.add_prefix(&check);
    let id = device["id"].as_str().unwrap_or_default().to_string();
    let (proxy, toast, live_now) = (proxy.clone(), toast.clone(), live_now.clone());
    check.connect_toggled(move |check| {
        // Not while the service is away: that would only raise error toasts.
        if !live_now.get() {
            return;
        }
        live::send(
            &proxy,
            ID,
            &toast,
            "set_selected",
            json!({"id": id, "selected": check.is_active()}),
        );
    });
    row
}

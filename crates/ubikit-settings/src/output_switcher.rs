// SPDX-License-Identifier: GPL-3.0-or-later
//! Output Switcher settings: the cycle shortcut and which outputs it visits.

use std::cell::RefCell;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{SWITCHER_SHORTCUT, SWITCHER_SHORTCUT_ENABLED};

use crate::client::UbikitProxy;
use crate::live::{self, is_live};
use crate::schemas;
use crate::shortcut_row::shortcut_row;

const ID: &str = "sound_output_switcher";

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();

    let enabled = adw::SwitchRow::builder().title(gettext("Enabled")).build();
    settings.bind("enabled", &enabled, "active").build();
    let top = adw::PreferencesGroup::builder()
        .title(gettext("Output Switcher"))
        .build();
    top.add(&enabled);

    let shortcut_on = adw::SwitchRow::builder()
        .title(gettext("Switch outputs with shortcut"))
        .build();
    settings
        .bind(SWITCHER_SHORTCUT_ENABLED, &shortcut_on, "active")
        .build();
    // Turning it on also asks the service to seed an empty selection.
    let (toggle_proxy, toggle_toast) = (proxy.clone(), shell.root.clone());
    shortcut_on.connect_active_notify(move |row| {
        live::send(
            &toggle_proxy,
            ID,
            &toggle_toast,
            "set_shortcut_enabled",
            json!({"enabled": row.is_active()}),
        );
    });
    top.add(&shortcut_on);
    top.add(&shortcut_row(
        &settings,
        SWITCHER_SHORTCUT,
        &gettext("Shortcut"),
    ));

    let alerts = adw::PreferencesGroup::new();
    let shortcut_alert = alert_row();
    let cycle_alert = alert_row();
    alerts.add(&shortcut_alert);
    alerts.add(&cycle_alert);
    alerts.set_visible(false);

    let outputs = adw::PreferencesGroup::builder()
        .title(gettext("Outputs in cycle"))
        .description(gettext(
            "Choose outputs; the shortcut moves to the next available one.",
        ))
        .visible(false)
        .build();

    shell.page.add(&top);
    shell.page.add(&alerts);
    shell.page.add(&outputs);

    let rows: RefCell<Vec<adw::ActionRow>> = RefCell::new(Vec::new());
    let last_devices: RefCell<Value> = RefCell::new(Value::Null);
    let (banner, toast, retry_proxy) = (shell.banner.clone(), shell.root.clone(), proxy.clone());
    let owner: gtk::Widget = shell.root.clone().upcast();
    let device_proxy = proxy.clone();
    let device_toast = shell.root.clone();
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        let live_now = is_live(&state);
        let running = state["status"] == "running";

        set_alert(&shortcut_alert, state["shortcut_error"].as_str());
        set_alert(&cycle_alert, state["error"].as_str());
        alerts.set_visible(shortcut_alert.is_visible() || cycle_alert.is_visible());

        outputs.set_visible(running);
        outputs.set_sensitive(live_now);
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
                let row = device_row(device, &device_proxy, &device_toast);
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
    toast: &adw::ToastOverlay,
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
    let row = adw::ActionRow::builder()
        .title(title)
        .use_markup(false)
        .activatable_widget(&check)
        .build();
    row.add_prefix(&check);
    let id = device["id"].as_str().unwrap_or_default().to_string();
    let (proxy, toast) = (proxy.clone(), toast.clone());
    check.connect_toggled(move |check| {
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

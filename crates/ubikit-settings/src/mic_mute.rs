// SPDX-License-Identifier: GPL-3.0-or-later
//! Mute Microphone settings: the toggle, the top-bar indicator and the shortcut.

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::json;
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{
    MIC_SHORTCUT, MIC_SHORTCUT_ENABLED, MIC_SHOW_INDICATOR, QL_SHORTCUT, SP_SHORTCUT,
    SWITCHER_SHORTCUT,
};

use crate::client::UbikitProxy;
use crate::live::{self, is_live};
use crate::schemas;
use crate::shortcut_row::{shortcut_row, Other};

const ID: &str = "mic_mute";

const OTHERS: &[Other] = &[
    Other {
        schema: "sound_output_switcher",
        key: SWITCHER_SHORTCUT,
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
        .name("mic-mute-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let top = adw::PreferencesGroup::builder()
        .title(gettext("Mute Microphone"))
        .description(gettext(
            "Turns your microphone off in every app with one click or a shortcut.",
        ))
        .build();
    top.add(&enabled);
    shell.page.add(&top);

    let button = gtk::Button::builder()
        .label(gettext("Mute Microphone"))
        .css_classes(["pill", "suggested-action"])
        .halign(gtk::Align::Center)
        .sensitive(false)
        .build();
    let muted_label = gtk::Label::builder()
        .label(gettext("Microphone muted"))
        .css_classes(["warning"])
        .visible(false)
        .build();
    let control = gtk::Box::new(gtk::Orientation::Vertical, 12);
    control.set_margin_top(6);
    control.set_margin_bottom(6);
    control.append(&button);
    control.append(&muted_label);
    let control_group = adw::PreferencesGroup::new();
    control_group.add(&control);
    shell.page.add(&control_group);
    let (toggle_proxy, toggle_toast) = (proxy.clone(), shell.root.downgrade());
    button.connect_clicked(move |_| {
        live::send(&toggle_proxy, ID, &toggle_toast, "toggle", json!({}));
    });

    let options = adw::PreferencesGroup::new();
    let indicator = adw::SwitchRow::builder()
        .name("mic-mute-indicator")
        .title(gettext("Show in the top bar while muted"))
        .subtitle(gettext(
            "While this feature mutes the microphone, a red, crossed-out microphone appears next to the Ubikit icon.",
        ))
        .build();
    settings
        .bind(MIC_SHOW_INDICATOR, &indicator, "active")
        .build();
    let shortcut_on = adw::SwitchRow::builder()
        .name("mic-mute-shortcut-enabled")
        .title(gettext("Global shortcut"))
        .build();
    settings
        .bind(MIC_SHORTCUT_ENABLED, &shortcut_on, "active")
        .build();
    options.add(&indicator);
    options.add(&shortcut_on);
    let shortcut = shortcut_row(&settings, MIC_SHORTCUT, &gettext("Shortcut"), OTHERS);
    shortcut.set_widget_name("mic-mute-shortcut");
    // The recorder only matters while the shortcut is on.
    shortcut_on
        .bind_property("active", &shortcut, "visible")
        .sync_create()
        .build();
    options.add(&shortcut);
    shell.page.add(&options);

    let alerts = adw::PreferencesGroup::builder().visible(false).build();
    let shortcut_alert = adw::ActionRow::builder().use_markup(false).build();
    shortcut_alert.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    alerts.add(&shortcut_alert);
    shell.page.add(&alerts);

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let owner: gtk::Widget = shell.root.clone().upcast();
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        let muted = state["muted"] == true;
        button.set_sensitive(is_live(&state));
        button.set_label(&if muted {
            gettext("Unmute Microphone")
        } else {
            gettext("Mute Microphone")
        });
        if muted {
            button.remove_css_class("suggested-action");
            button.add_css_class("destructive-action");
        } else {
            button.remove_css_class("destructive-action");
            button.add_css_class("suggested-action");
        }
        muted_label.set_visible(muted);
        match state["shortcut_error"].as_str() {
            Some(text) => {
                shortcut_alert.set_title(text);
                alerts.set_visible(true);
            }
            None => alerts.set_visible(false),
        }
    });
    shell.root.upcast()
}

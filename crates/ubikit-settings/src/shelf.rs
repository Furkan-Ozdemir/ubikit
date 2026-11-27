// SPDX-License-Identifier: GPL-3.0-or-later
//! Shelf settings (spec §17.5). Rows for opening while dragging exist only
//! when the G2 gate passed (`ubikit_core::shelf::DND_SUPPORTED`).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::json;
use ubikit_core::catalog::schema_id;
use ubikit_core::clipboard::paste_rules::app_key;
use ubikit_core::settings::{
    CH_SHORTCUT, MIC_SHORTCUT, PP_SHORTCUT, QL_SHORTCUT, SH_CLEAR_ON_CLOSE, SH_CLOSE_AFTER_DROP,
    SH_DROP_ZONE, SH_DROP_ZONE_PLACEMENT, SH_EXCLUDED_APPS, SH_REMOVE_AFTER_DROP, SH_SHAKE_TO_OPEN,
    SH_SHORTCUT, SH_SHORTCUT_ENABLED, SP_SHORTCUT, SWITCHER_SHORTCUT,
};

use crate::app_picker;
use crate::client::UbikitProxy;
use crate::live;
use crate::monitor::{bind_choice, string_list};
use crate::plain;
use crate::schemas;
use crate::shortcut_row::{shortcut_row, Other};

const ID: &str = "shelf";

/// `drop-zone-placement` choices, in combo row order.
pub const PLACEMENTS: &[&str] = &["indicator", "top-center"];

const OTHERS: &[Other] = &[
    Other {
        schema: "mic_mute",
        key: MIC_SHORTCUT,
    },
    Other {
        schema: "sound_output_switcher",
        key: SWITCHER_SHORTCUT,
    },
    Other {
        schema: "clipboard_history",
        key: CH_SHORTCUT,
    },
    Other {
        schema: "paste_plain",
        key: PP_SHORTCUT,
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

pub fn drag_rows_visible() -> bool {
    ubikit_core::shelf::DND_SUPPORTED
}

/// `apps` plus the key of `id`, once (spec §17.1: keys come from `app_key`).
pub fn with_app(apps: &[String], id: &str) -> Vec<String> {
    let key = app_key(id);
    let mut out = apps.to_vec();
    if !key.is_empty() && !out.contains(&key) {
        out.push(key);
    }
    out
}

pub fn without_app(apps: &[String], key: &str) -> Vec<String> {
    apps.iter().filter(|a| *a != key).cloned().collect()
}

fn strv(settings: &gio::Settings, key: &str) -> Vec<String> {
    settings.strv(key).iter().map(|s| s.to_string()).collect()
}

fn set_strv(settings: &gio::Settings, key: &str, value: &[String]) {
    let refs: Vec<&str> = value.iter().map(String::as_str).collect();
    if let Err(e) = settings.set_strv(key, refs.as_slice()) {
        eprintln!("ubikit-settings: cannot save {key}: {e}");
    }
}

/// The rows of the excluded apps list, refilled when the key changes.
fn fill_excluded(list: &gtk::ListBox, settings: &gio::Settings) {
    list.remove_all();
    let apps = strv(settings, SH_EXCLUDED_APPS);
    if apps.is_empty() {
        let empty = adw::ActionRow::builder()
            .title(gettext("No apps"))
            .css_classes(["dim-label"])
            .build();
        list.append(&empty);
    }
    for key in apps {
        let (name, icon) = app_picker::app_display(&key);
        let row = plain::row(adw::ActionRow::new(), &name, &key);
        let image = match icon {
            Some(icon) => gtk::Image::from_gicon(&icon),
            None => gtk::Image::from_icon_name("application-x-executable-symbolic"),
        };
        image.set_pixel_size(24);
        row.add_prefix(&image);
        let remove = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text(gettext("Remove"))
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let weak = settings.downgrade();
        remove.connect_clicked(move |_| {
            if let Some(settings) = weak.upgrade() {
                let apps = strv(&settings, SH_EXCLUDED_APPS);
                set_strv(&settings, SH_EXCLUDED_APPS, &without_app(&apps, &key));
            }
        });
        row.add_suffix(&remove);
        list.append(&row);
    }
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();
    let owner: gtk::Widget = shell.root.clone().upcast();

    let enabled = adw::SwitchRow::builder()
        .name("shelf-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let open = adw::ActionRow::builder()
        .name("shelf-open")
        .title(gettext("Open the shelf now"))
        .build();
    let open_button = gtk::Button::builder()
        .label(gettext("Open"))
        .valign(gtk::Align::Center)
        .build();
    let (open_proxy, open_toast) = (proxy.clone(), shell.root.downgrade());
    open_button.connect_clicked(move |_| {
        live::send(
            &open_proxy,
            ID,
            &open_toast,
            "open",
            json!({"reason": "panel"}),
        );
    });
    open.add_suffix(&open_button);
    let top = adw::PreferencesGroup::builder()
        .title(gettext("Shelf"))
        .description(gettext(
            "A holding area for files, images, links and notes. Drag them in, then drag them out where you need them.",
        ))
        .build();
    top.add(&enabled);
    top.add(&open);
    shell.page.add(&top);

    let opening = adw::PreferencesGroup::builder()
        .title(gettext("Opening"))
        .build();
    let shortcut_on = adw::SwitchRow::builder()
        .name("shelf-shortcut-enabled")
        .title(gettext("Shelf shortcut"))
        .build();
    settings
        .bind(SH_SHORTCUT_ENABLED, &shortcut_on, "active")
        .build();
    opening.add(&shortcut_on);
    let shortcut = shortcut_row(&settings, SH_SHORTCUT, &gettext("Shortcut"), OTHERS);
    shortcut.set_widget_name("shelf-shortcut");
    shortcut_on
        .bind_property("active", &shortcut, "visible")
        .sync_create()
        .build();
    opening.add(&shortcut);

    let dnd = drag_rows_visible();
    let shake = adw::SwitchRow::builder()
        .name("shelf-shake")
        .title(gettext("Shake while dragging to open"))
        .visible(dnd)
        .build();
    settings.bind(SH_SHAKE_TO_OPEN, &shake, "active").build();
    opening.add(&shake);
    let drop_zone = adw::SwitchRow::builder()
        .name("shelf-drop-zone")
        .title(gettext("Keep dragged files in the top bar"))
        .visible(dnd)
        .build();
    settings.bind(SH_DROP_ZONE, &drop_zone, "active").build();
    opening.add(&drop_zone);
    let placement = adw::ComboRow::builder()
        .name("shelf-drop-zone-placement")
        .title(gettext("Position"))
        .model(&string_list(&[
            gettext("Below the Ubikit icon"),
            gettext("At the top center"),
        ]))
        .visible(dnd)
        .build();
    bind_choice(&settings, SH_DROP_ZONE_PLACEMENT, &placement, PLACEMENTS);
    drop_zone
        .bind_property("active", &placement, "sensitive")
        .sync_create()
        .build();
    opening.add(&placement);
    let note = adw::ActionRow::builder()
        .name("shelf-dnd-note")
        .title(gettext("Opening while dragging"))
        .subtitle(gettext(
            "In GNOME 46 a window that opens during a drag cannot receive the drop. Open the shelf with the shortcut or from the panel, then drag items onto it.",
        ))
        .visible(!dnd)
        .build();
    note.add_prefix(&gtk::Image::from_icon_name("dialog-information-symbolic"));
    opening.add(&note);
    shell.page.add(&opening);

    let excluded = adw::PreferencesGroup::builder()
        .name("shelf-excluded-apps")
        .title(gettext("Automatic exceptions"))
        .description(gettext(
            "The shelf does not open by itself while you drag from these apps. The shortcut and the panel work everywhere.",
        ))
        .visible(dnd)
        .build();
    let add_app = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("Add app…"))
        .css_classes(["flat"])
        .build();
    excluded.set_header_suffix(Some(&add_app));
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    excluded.add(&list);
    shell.page.add(&excluded);
    fill_excluded(&list, &settings);
    // A "Remove" click changes the key from inside the clicked row: refill later.
    let weak_list = list.downgrade();
    let changed = settings.connect_changed(Some(SH_EXCLUDED_APPS), move |settings, _| {
        let (list, weak) = (weak_list.clone(), settings.downgrade());
        glib::idle_add_local_once(move || {
            if let (Some(list), Some(settings)) = (list.upgrade(), weak.upgrade()) {
                fill_excluded(&list, &settings);
            }
        });
    });
    let (watched, changed) = (settings.clone(), RefCell::new(Some(changed)));
    owner.connect_destroy(move |_| {
        if let Some(id) = changed.borrow_mut().take() {
            watched.disconnect(id);
        }
    });
    let weak = settings.downgrade();
    add_app.connect_clicked(move |button| {
        let Some(settings) = weak.upgrade() else {
            return;
        };
        let current = strv(&settings, SH_EXCLUDED_APPS);
        let weak = settings.downgrade();
        app_picker::pick_app(button, &current, move |picked| {
            if let Some(settings) = weak.upgrade() {
                let apps = strv(&settings, SH_EXCLUDED_APPS);
                set_strv(&settings, SH_EXCLUDED_APPS, &with_app(&apps, &picked.key));
            }
        });
    });

    let after = adw::PreferencesGroup::builder()
        .title(gettext("After Dragging Out"))
        .build();
    let remove_after = adw::SwitchRow::builder()
        .name("shelf-remove-after-drop")
        .title(gettext("Remove items after dragging them out"))
        .subtitle(gettext("Pinned items always stay."))
        .build();
    settings
        .bind(SH_REMOVE_AFTER_DROP, &remove_after, "active")
        .build();
    let close_after = adw::SwitchRow::builder()
        .name("shelf-close-after-drop")
        .title(gettext("Close after dragging out"))
        .build();
    settings
        .bind(SH_CLOSE_AFTER_DROP, &close_after, "active")
        .build();
    let clear_on_close = adw::SwitchRow::builder()
        .name("shelf-clear-on-close")
        .title(gettext("Clear when closed"))
        .subtitle(gettext("Only the close button; pinned items stay."))
        .build();
    settings
        .bind(SH_CLEAR_ON_CLOSE, &clear_on_close, "active")
        .build();
    after.add(&remove_after);
    after.add(&close_after);
    after.add(&clear_on_close);
    shell.page.add(&after);

    // Service text: plain, set after construction (see `plain`).
    let alerts = adw::PreferencesGroup::builder().visible(false).build();
    let shortcut_alert = plain::row(adw::ActionRow::new(), "", "");
    shortcut_alert.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    alerts.add(&shortcut_alert);
    shell.page.add(&alerts);

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let open_button = open_button.downgrade();
    let (alerts, shortcut_alert) = (alerts.downgrade(), shortcut_alert.downgrade());
    let shown_alert: Rc<RefCell<Option<String>>> = Rc::default();
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        if let Some(button) = open_button.upgrade() {
            button.set_sensitive(state["status"] == "running");
        }
        let (Some(alerts), Some(alert)) = (alerts.upgrade(), shortcut_alert.upgrade()) else {
            return;
        };
        let text = state["shortcut_error"].as_str().map(str::to_string);
        if *shown_alert.borrow() != text {
            if let Some(text) = &text {
                alert.set_title(text);
            }
            alerts.set_visible(text.is_some());
            *shown_alert.borrow_mut() = text;
        }
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn excluded_apps_are_added_once_and_removed() {
        let apps = with_app(&list(&["org.gnome.nautilus"]), "Firefox_Firefox.desktop");
        assert_eq!(apps, list(&["org.gnome.nautilus", "firefox_firefox"]));
        assert_eq!(with_app(&apps, "org.gnome.Nautilus"), apps);
        assert_eq!(with_app(&apps, "  "), apps);
        assert_eq!(
            without_app(&apps, "org.gnome.nautilus"),
            list(&["firefox_firefox"])
        );
        assert_eq!(without_app(&apps, "nope"), apps);
    }

    #[test]
    fn placement_values_match_the_schema_choices() {
        assert_eq!(
            Some(PLACEMENTS),
            ubikit_core::settings::str_choices(
                &ubikit_core::catalog::schema_id("shelf"),
                ubikit_core::settings::SH_DROP_ZONE_PLACEMENT
            )
        );
    }

    #[test]
    fn drag_rows_follow_the_gate() {
        assert_eq!(drag_rows_visible(), ubikit_core::shelf::DND_SUPPORTED);
    }
}

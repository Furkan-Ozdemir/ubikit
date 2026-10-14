// SPDX-License-Identifier: GPL-3.0-or-later
//! "Features" (spec §10.2): one row per installed monitor with its on/off
//! switch, its access rows (§10.5) and what only that monitor has: the
//! speed test note and the drives Eject All leaves alone.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::Value;
use ubikit_core::catalog::{self, schema_id};
use ubikit_core::monitor::prefs::clean_excluded;
use ubikit_core::settings::{DISK_EJECT_EXCLUDED, KEY_ENABLED};

use super::{access, feature_row, write_list, Ctx};
use crate::client::MONITOR_IDS;
use crate::schemas;

/// Runs `f` with the changed key on every change of `settings` until
/// `owner` is destroyed. `f` must hold widgets only weakly.
pub fn follow(settings: &gio::Settings, owner: &impl IsA<gtk::Widget>, f: impl Fn(&str) + 'static) {
    let id = settings.connect_changed(None, move |_, key| f(key));
    let settings = settings.clone();
    let id = RefCell::new(Some(id));
    owner.connect_destroy(move |_| {
        if let Some(id) = id.take() {
            settings.disconnect(id);
        }
    });
}

pub fn group(ctx: &Rc<Ctx>) -> Option<adw::PreferencesGroup> {
    let group = adw::PreferencesGroup::builder()
        .name("monitor-features")
        .title(gettext("Features"))
        .build();
    for id in MONITOR_IDS.into_iter().filter(|id| ctx.is_installed(id)) {
        group.add(&feature(ctx, id));
    }
    Some(group)
}

fn feature(ctx: &Rc<Ctx>, id: &'static str) -> adw::ExpanderRow {
    let title = catalog::find(id).map_or_else(|| id.to_string(), |e| gettext(e.name));
    let row = adw::ExpanderRow::builder()
        .name(feature_row(id))
        .use_markup(false)
        .title(title)
        .build();
    let settings = schemas::open(&schema_id(id));
    let enabled = adw::SwitchRow::builder().title(gettext("Enabled")).build();
    match &settings {
        Some(settings) => settings.bind(KEY_ENABLED, &enabled, "active").build(),
        None => enabled.set_sensitive(false),
    }
    row.add_row(&enabled);

    // Rows after the access rows; they move down when access rows come.
    let tail: Vec<gtk::Widget> = match (id, &settings) {
        ("monitor_network", _) => vec![speed_test_note().upcast()],
        ("monitor_disk", Some(settings)) => vec![excluded_drives(ctx, settings).upcast()],
        _ => Vec::new(),
    };
    for widget in &tail {
        row.add_row(widget);
    }
    let tail: Vec<glib::WeakRef<gtk::Widget>> = tail.iter().map(|w| w.downgrade()).collect();

    let shown: RefCell<Option<Value>> = RefCell::new(None);
    let rows: RefCell<Vec<adw::ActionRow>> = RefCell::new(Vec::new());
    let (weak_ctx, weak_row) = (Rc::downgrade(ctx), row.downgrade());
    let update = move || {
        let (Some(ctx), Some(row)) = (weak_ctx.upgrade(), weak_row.upgrade()) else {
            return;
        };
        let access = ctx
            .states
            .borrow()
            .get(id)
            .map(|s| s["access"].clone())
            .unwrap_or(Value::Null);
        // States come every tick; the rows change only with the access map.
        if shown.borrow().as_ref() == Some(&access) {
            return;
        }
        let new_rows = access::rows(&ctx, &access);
        *shown.borrow_mut() = Some(access);
        for old in rows.borrow_mut().drain(..) {
            row.remove(&old);
        }
        let tail: Vec<gtk::Widget> = tail.iter().filter_map(|w| w.upgrade()).collect();
        for widget in &tail {
            row.remove(widget);
        }
        for new in &new_rows {
            row.add_row(new);
        }
        for widget in &tail {
            row.add_row(widget);
        }
        *rows.borrow_mut() = new_rows;
    };
    update();
    ctx.on_change(update);
    row
}

fn speed_test_note() -> adw::ActionRow {
    adw::ActionRow::builder()
        .name("monitor-speed-test-note")
        .title(gettext("Speed Test"))
        .subtitle(gettext(
            "The speed test connects to speed.cloudflare.com only when you start it. Cloudflare sees your IP address; Ubikit sends nothing else and keeps no results.",
        ))
        .build()
}

fn excluded_list(settings: &gio::Settings) -> Vec<String> {
    settings
        .strv(DISK_EJECT_EXCLUDED)
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// Adds `name` to `eject-excluded` (cleaned like ubikitd cleans it).
fn exclude(settings: &gio::Settings, name: &str) {
    let mut list = excluded_list(settings);
    list.push(name.to_string());
    write_list(settings, DISK_EJECT_EXCLUDED, &clean_excluded(&list));
}

/// Names of the ejectable volumes in the disk state that are not excluded yet.
pub fn ejectable_names(state: &Value, excluded: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for volume in state["volumes"].as_array().into_iter().flatten() {
        let Some(name) = volume["name"].as_str().map(str::trim) else {
            continue;
        };
        if volume["ejectable"] == true
            && !name.is_empty()
            && !excluded
                .iter()
                .chain(names.iter())
                .any(|e| e.eq_ignore_ascii_case(name))
        {
            names.push(name.to_string());
        }
    }
    names
}

/// "Excluded Drives": a row per name with Remove, the connected removable
/// drives in "Add Drive…", and a field for any other name.
fn excluded_drives(ctx: &Rc<Ctx>, settings: &gio::Settings) -> adw::ExpanderRow {
    let expander = adw::ExpanderRow::builder()
        .name("monitor-eject-excluded")
        .title(gettext("Excluded Drives"))
        .subtitle(gettext(
            "Drives on this list are never ejected by Eject All.",
        ))
        .build();

    let actions = gio::SimpleActionGroup::new();
    let add = gio::SimpleAction::new("add", Some(glib::VariantTy::STRING));
    let weak_settings = settings.downgrade();
    add.connect_activate(move |_, name| {
        if let (Some(settings), Some(name)) = (
            weak_settings.upgrade(),
            name.and_then(|n| n.str().map(str::to_string)),
        ) {
            exclude(&settings, &name);
        }
    });
    actions.add_action(&add);
    let menu_button = gtk::MenuButton::builder()
        .label(gettext("Add Drive…"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    menu_button.insert_action_group("excluded", Some(&actions));
    let (weak_ctx, weak_settings) = (Rc::downgrade(ctx), settings.downgrade());
    menu_button.set_create_popup_func(move |button| {
        let (Some(ctx), Some(settings)) = (weak_ctx.upgrade(), weak_settings.upgrade()) else {
            return;
        };
        let state = ctx
            .states
            .borrow()
            .get("monitor_disk")
            .cloned()
            .unwrap_or(Value::Null);
        let menu = gio::Menu::new();
        let names = ejectable_names(&state, &excluded_list(&settings));
        if names.is_empty() {
            // An item without an action shows greyed out.
            menu.append(Some(&gettext("No removable drives connected")), None);
        }
        for name in names {
            // Menu labels read `_` as a mnemonic; `__` is a plain underscore.
            let item = gio::MenuItem::new(Some(&name.replace('_', "__")), None);
            item.set_action_and_target_value(Some("excluded.add"), Some(&name.to_variant()));
            menu.append_item(&item);
        }
        button.set_menu_model(Some(&menu));
    });
    expander.add_suffix(&menu_button);

    let entry = adw::EntryRow::builder()
        .title(gettext("Other drive name…"))
        .show_apply_button(true)
        .build();
    if let Some(text) = entry.delegate().and_downcast::<gtk::Text>() {
        text.set_placeholder_text(Some(&gettext("Drive or volume name")));
    }
    let weak_settings = settings.downgrade();
    let submit = move |entry: &adw::EntryRow| {
        let Some(settings) = weak_settings.upgrade() else {
            return;
        };
        let name = entry.text().trim().to_string();
        if !name.is_empty() {
            exclude(&settings, &name);
        }
        entry.set_text("");
    };
    let submit = Rc::new(submit);
    {
        let submit = submit.clone();
        entry.connect_entry_activated(move |entry| submit(entry));
    }
    entry.connect_apply(move |entry| submit(entry));
    // The field stays first, so adding names never moves it (or its focus).
    expander.add_row(&entry);

    let rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::default();
    let (weak_expander, weak_settings) = (expander.downgrade(), settings.downgrade());
    let fill = move || {
        let (Some(expander), Some(settings)) = (weak_expander.upgrade(), weak_settings.upgrade())
        else {
            return;
        };
        for old in rows.borrow_mut().drain(..) {
            expander.remove(&old);
        }
        for name in excluded_list(&settings) {
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&name)
                .build();
            let remove = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text(gettext("Remove"))
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            let weak_settings = settings.downgrade();
            remove.connect_clicked(move |_| {
                if let Some(settings) = weak_settings.upgrade() {
                    let list: Vec<String> = excluded_list(&settings)
                        .into_iter()
                        .filter(|n| *n != name)
                        .collect();
                    write_list(&settings, DISK_EJECT_EXCLUDED, &clean_excluded(&list));
                }
            });
            row.add_suffix(&remove);
            expander.add_row(&row);
            rows.borrow_mut().push(row);
        }
    };
    fill();
    follow(settings, &expander, move |key| {
        if key == DISK_EJECT_EXCLUDED {
            fill();
        }
    });
    expander
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_new_ejectable_drives_can_be_added() {
        let state = json!({"volumes": [
            {"name": "System", "ejectable": false},
            {"name": "USB Stick", "ejectable": true},
            {"name": "Backup", "ejectable": true},
            {"name": "usb stick", "ejectable": true},
            {"name": " ", "ejectable": true},
        ]});
        assert_eq!(
            ejectable_names(&state, &["backup".to_string()]),
            vec!["USB Stick".to_string()]
        );
        assert!(ejectable_names(&json!({}), &[]).is_empty());
    }
}

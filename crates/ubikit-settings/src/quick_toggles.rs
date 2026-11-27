// SPDX-License-Identifier: GPL-3.0-or-later
//! Quick Toggles settings (spec §15.3): which one-click actions show, and
//! the drives Eject All leaves alone. The exclusion list is the disk
//! monitor's (`eject-excluded`, D7); the group is shared with the Features
//! page. The "Add Drive…" names come from this feature's own state
//! (`eject.names`), so the group works without the disk monitor installed.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{QT_SHOW_EJECT_DISKS, QT_SHOW_EMPTY_TRASH, QT_SHOW_HIDDEN_FILES};

use crate::client::UbikitProxy;
use crate::live;
use crate::monitor::features::{excluded_drives_group, excluded_drives_schema};
use crate::schemas;

const ID: &str = "quick_toggles";

/// The names offered in "Add Drive…": not blank, each once (ignoring
/// case), none already excluded; the order is kept.
pub fn addable_names(names: &[String], excluded: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let name = name.trim();
        if !name.is_empty()
            && !excluded
                .iter()
                .chain(out.iter())
                .any(|e| e.trim().eq_ignore_ascii_case(name))
        {
            out.push(name.to_string());
        }
    }
    out
}

/// Whether this state asks for a `refresh`: one per start of the feature.
/// `sent` is cleared whenever the feature is not running (the daemon forgets
/// the names when it stops), so the next start sends one again.
fn refresh_due(sent: &Cell<bool>, state: &Value) -> bool {
    if state["status"] != "running" {
        sent.set(false);
        return false;
    }
    !sent.replace(true)
}

/// `eject.names` of the feature state.
fn eject_names(state: &Value) -> Vec<String> {
    state["eject"]["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str().map(str::to_string))
        .collect()
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();
    let owner: gtk::Widget = shell.root.clone().upcast();

    let enabled = adw::SwitchRow::builder()
        .name("quick-toggles-enabled")
        .title(gettext("Enabled"))
        .subtitle(gettext(
            "One-click actions that GNOME's quick settings don't have, in the Controls tab and the quick panel.",
        ))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let top = adw::PreferencesGroup::new();
    top.add(&enabled);
    shell.page.add(&top);

    let shown = adw::PreferencesGroup::builder()
        .title(gettext("Shown actions"))
        .description(gettext(
            "Choose which actions appear in the Controls tab and the quick panel.",
        ))
        .build();
    let empty_trash = adw::SwitchRow::builder()
        .name("quick-toggles-show-empty-trash")
        .title(gettext("Empty the Trash"))
        .subtitle(gettext("Always asks first. This can't be undone."))
        .build();
    settings
        .bind(QT_SHOW_EMPTY_TRASH, &empty_trash, "active")
        .build();
    shown.add(&empty_trash);
    let eject = adw::SwitchRow::builder()
        .name("quick-toggles-show-eject")
        .title(gettext("Eject all disks"))
        .build();
    settings.bind(QT_SHOW_EJECT_DISKS, &eject, "active").build();
    shown.add(&eject);
    let hidden = adw::SwitchRow::builder()
        .name("quick-toggles-show-hidden-files")
        .title(gettext("Show or hide hidden files"))
        .subtitle(gettext("Files and file dialogs follow it right away."))
        .build();
    settings
        .bind(QT_SHOW_HIDDEN_FILES, &hidden, "active")
        .build();
    shown.add(&hidden);
    shell.page.add(&shown);

    // The names the group offers; the state watcher below keeps them.
    let names: Rc<RefCell<Vec<String>>> = Rc::default();
    // The exclusion list is the disk monitor's: its schema, its key.
    if let Some(excluded) = schemas::open(&excluded_drives_schema()) {
        let group = adw::PreferencesGroup::builder()
            .description(gettext(
                "A volume on this list also keeps the other volumes of its drive from being ejected.",
            ))
            .build();
        let current = names.clone();
        let row = excluded_drives_group(
            &excluded,
            &gettext("Excluded Drives"),
            &gettext("Drives on this list are never ejected by Eject All."),
            Rc::new(move || current.borrow().clone()),
        );
        row.set_widget_name("quick-toggles-eject-excluded");
        group.add(&row);
        shell.page.add(&group);
    }

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    // One refresh per page, when the feature first runs: it fills the names.
    let refreshed = Cell::new(false);
    let refresh_proxy = proxy.clone();
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        *names.borrow_mut() = eject_names(&state);
        if refresh_due(&refreshed, &state) {
            let proxy = refresh_proxy.clone();
            glib::spawn_future_local(async move {
                // A refused refresh only leaves the list as it was.
                let _ = live::invoke(&proxy, ID, "refresh", json!({})).await;
            });
        }
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The part of a source before its test module.
    fn code(source: &str) -> String {
        let end = source.find("#[cfg(test)]").unwrap_or(source.len());
        source[..end].split_whitespace().collect()
    }

    #[test]
    fn addable_names_skip_excluded_and_repeats() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            addable_names(
                &s(&["USB STICK", "Backup", "usb stick", " "]),
                &s(&["backup"])
            ),
            s(&["USB STICK"])
        );
        assert!(addable_names(&s(&["Backup"]), &s(&["  backup "])).is_empty());
    }

    #[test]
    fn one_refresh_follows_each_start_of_the_feature() {
        let sent = Cell::new(false);
        let running = json!({"status": "running"});
        let stopped = json!({"status": "stopped"});
        assert!(refresh_due(&sent, &running));
        // State changes while it runs send nothing more.
        assert!(!refresh_due(&sent, &running));
        assert!(!refresh_due(&sent, &stopped));
        assert!(!refresh_due(&sent, &json!({"status": "error"})));
        // Running again after a stop or a daemon restart: one more.
        assert!(refresh_due(&sent, &running));
        assert!(!refresh_due(&sent, &running));
    }

    #[test]
    fn eject_names_come_from_the_feature_state() {
        assert_eq!(
            eject_names(&json!({"eject": {"names": ["A", "B"]}})),
            vec!["A".to_string(), "B".to_string()]
        );
        assert!(eject_names(&json!({"status": "running"})).is_empty());
    }

    #[test]
    fn both_pages_use_the_one_exclusion_list() {
        assert_eq!(
            crate::monitor::features::excluded_drives_schema(),
            ubikit_core::catalog::schema_id("monitor_disk")
        );
        // Only the code before `#[cfg(test)]` counts, so this test's own
        // text cannot satisfy it; whitespace is dropped so line breaks
        // cannot hide a call.
        let toggles = code(include_str!("quick_toggles.rs"));
        let features = code(include_str!("monitor/features.rs"));
        let monitor = code(include_str!("monitor/mod.rs"));
        for (name, source) in [
            ("quick_toggles.rs", &toggles),
            ("monitor/features.rs", &features),
            ("monitor/mod.rs", &monitor),
        ] {
            if source.contains("excluded_drives_group(&") {
                assert!(
                    source.contains("schemas::open(&excluded_drives_schema())"),
                    "{name} builds the group without opening the exclusion list's schema"
                );
            }
        }
        // Both pages build the group, and neither names the key itself.
        assert!(toggles.contains("excluded_drives_group(&"));
        assert!(features.contains("excluded_drives_group(&"));
        for (name, source) in [("quick_toggles.rs", &toggles), ("monitor/mod.rs", &monitor)] {
            assert!(
                !source.contains("DISK_EJECT_EXCLUDED") && !source.contains("\"eject-excluded\""),
                "{name} reads or writes the exclusion list itself"
            );
        }
    }
}

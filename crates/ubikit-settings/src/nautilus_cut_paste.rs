// SPDX-License-Identifier: GPL-3.0-or-later
//! Files Shortcuts settings (spec §17.6).

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;

use crate::client::UbikitProxy;
use crate::live;
use crate::schemas;

const ID: &str = "nautilus_cut_paste";
const COMMAND: &str = "sudo apt install python3-nautilus";

#[derive(Debug, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    /// Show the install command with a Copy button.
    pub command: bool,
    /// Offer "Restart Files".
    pub restart: bool,
}

pub fn extension_status(state: &Value) -> Status {
    let status = |text: String, command, restart| Status {
        text,
        command,
        restart,
    };
    if state["status"] != "running" {
        return status(String::new(), false, false);
    }
    if state["python_nautilus"] != "installed" {
        return status(
            gettext("The python3-nautilus package is needed"),
            true,
            false,
        );
    }
    if state["extension_file"] != "installed" {
        return status(
            gettext("The Files extension is missing; reinstall Ubikit"),
            false,
            false,
        );
    }
    if state["extension_outdated"] == true {
        return status(
            gettext("The extension is out of date; restart Files"),
            false,
            true,
        );
    }
    if state["extension_seen"] != true {
        return status(gettext("Restart Files"), false, true);
    }
    status(gettext("Ready"), false, false)
}

/// `nautilus -q` after the user confirms; Files starts again on next use.
fn restart_files(anchor: &gtk::Widget, proxy: UbikitProxy<'static>) {
    let dialog = adw::AlertDialog::builder()
        .heading(gettext("Restart Files?"))
        .body(gettext("Open Files windows will close."))
        .build();
    dialog.add_response("cancel", &gettext("Cancel"));
    dialog.add_response("restart", &gettext("Restart Files"));
    dialog.set_response_appearance("restart", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.connect_response(None, move |_, response| {
        if response != "restart" {
            return;
        }
        if let Err(e) = gio::Subprocess::newv(
            &[std::ffi::OsStr::new("nautilus"), std::ffi::OsStr::new("-q")],
            gio::SubprocessFlags::NONE,
        ) {
            eprintln!("ubikit-settings: cannot restart Files: {e}");
        }
        let proxy = proxy.clone();
        glib::timeout_add_local_once(std::time::Duration::from_secs(2), move || {
            glib::spawn_future_local(async move {
                let _ = live::invoke(&proxy, ID, "refresh", json!({})).await;
            });
        });
    });
    dialog.present(Some(anchor));
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();

    let top = adw::PreferencesGroup::builder()
        .title(gettext("Files Shortcuts"))
        .description(gettext("Extra right-click menu items in Files."))
        .build();
    let enabled = adw::SwitchRow::builder()
        .name("nautilus-cut-paste-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    top.add(&enabled);
    let extension = adw::ActionRow::builder()
        .name("nautilus-extension")
        .use_markup(false)
        .title(gettext("Files extension"))
        .build();
    let copy = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text(gettext("Copy"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .visible(false)
        .build();
    copy.connect_clicked(|b| b.clipboard().set_text(COMMAND));
    let restart = gtk::Button::builder()
        .label(gettext("Restart Files"))
        .valign(gtk::Align::Center)
        .visible(false)
        .build();
    let restart_proxy = proxy.clone();
    restart.connect_clicked(move |b| {
        restart_files(b.upcast_ref::<gtk::Widget>(), restart_proxy.clone())
    });
    extension.add_suffix(&copy);
    extension.add_suffix(&restart);
    top.add(&extension);
    let command = adw::ActionRow::builder()
        .use_markup(false)
        .title(COMMAND)
        .subtitle(gettext("Run this in a terminal, then restart Files."))
        .css_classes(["monospace"])
        .visible(false)
        .build();
    top.add(&command);
    shell.page.add(&top);

    let items = adw::PreferencesGroup::builder()
        .title(gettext("Menu Items"))
        .build();
    let paste_image = adw::ActionRow::builder()
        .name("nautilus-paste-image")
        .title(gettext("Paste copied images as files"))
        .subtitle(gettext(
            "In Files, right-click an empty area → Paste image from clipboard here.",
        ))
        .build();
    items.add(&paste_image);
    let add_to_shelf = adw::ActionRow::builder()
        .name("nautilus-add-to-shelf")
        .title(gettext("Add to Shelf"))
        .subtitle(gettext(
            "In Files, right-click the selected items → Add to Shelf.",
        ))
        .build();
    let show_shelf = gtk::Button::builder()
        .label(gettext("Show in Features"))
        .valign(gtk::Align::Center)
        .visible(false)
        .build();
    show_shelf.connect_clicked(|b| {
        if let Some(app) = b
            .root()
            .and_downcast::<gtk::Window>()
            .and_then(|w| w.application())
            .and_downcast::<adw::Application>()
        {
            crate::window::present(&app, "hub");
        }
    });
    add_to_shelf.add_suffix(&show_shelf);
    items.add(&add_to_shelf);
    let rename = adw::ActionRow::builder()
        .name("nautilus-rename-note")
        .title(gettext("Rename"))
        .subtitle(gettext("Files already renames with F2."))
        .build();
    items.add(&rename);
    shell.page.add(&items);

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let owner: gtk::Widget = shell.root.clone().upcast();
    live::watch(proxy.clone(), ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        let status = extension_status(&state);
        extension.set_subtitle(&status.text);
        copy.set_visible(status.command);
        command.set_visible(status.command);
        restart.set_visible(status.restart);
    });
    let shelf_row = add_to_shelf.downgrade();
    live::watch(proxy.clone(), "shelf", &owner, move |state| {
        let Some(row) = shelf_row.upgrade() else {
            return;
        };
        let installed = state["status"] == "running";
        row.set_subtitle(&if installed {
            gettext("In Files, right-click the selected items → Add to Shelf.")
        } else {
            gettext("Shelf is not installed")
        });
        show_shelf.set_visible(!installed);
    });
    // The page asks the service to look again whenever it is opened (§15.5).
    let (refresh_proxy, refresh_toast) = (proxy, shell.root.downgrade());
    live::send(&refresh_proxy, ID, &refresh_toast, "refresh", json!({}));
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extension_status_says_what_to_do() {
        let s = |v| extension_status(&v);
        assert_eq!(
            s(
                json!({"status": "running", "python_nautilus": "missing", "extension_file": "installed"})
            ),
            Status {
                text: "The python3-nautilus package is needed".into(),
                command: true,
                restart: false
            }
        );
        assert_eq!(
            s(
                json!({"status": "running", "python_nautilus": "installed", "extension_file": "missing"})
            ),
            Status {
                text: "The Files extension is missing; reinstall Ubikit".into(),
                command: false,
                restart: false
            }
        );
        assert_eq!(
            s(
                json!({"status": "running", "python_nautilus": "installed", "extension_file": "installed",
                     "extension_seen": false, "extension_outdated": false})
            ),
            Status {
                text: "Restart Files".into(),
                command: false,
                restart: true
            }
        );
        assert_eq!(
            s(
                json!({"status": "running", "python_nautilus": "installed", "extension_file": "installed",
                     "extension_seen": true, "extension_outdated": true})
            ),
            Status {
                text: "The extension is out of date; restart Files".into(),
                command: false,
                restart: true
            }
        );
        assert_eq!(
            s(
                json!({"status": "running", "python_nautilus": "installed", "extension_file": "installed",
                     "extension_seen": true, "extension_outdated": false})
            ),
            Status {
                text: "Ready".into(),
                command: false,
                restart: false
            }
        );
        assert_eq!(s(json!({"status": "stopped"})).text, "");
    }
}

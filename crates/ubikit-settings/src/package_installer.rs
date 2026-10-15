// SPDX-License-Identifier: GPL-3.0-or-later
//! Package Installer settings (spec §17.7).

use std::path::PathBuf;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{PI_TRASH_AFTER_INSTALL, PI_WATCH_DOWNLOADS};

use crate::client::UbikitProxy;
use crate::i18n::fill;
use crate::install_package;
use crate::live;
use crate::nautilus_cut_paste;
use crate::plain;
use crate::schemas;

const ID: &str = "package_installer";
const FUSE_COMMAND: &str = "sudo apt install libfuse2t64";
const NAUTILUS_COMMAND: &str = "sudo apt install python3-nautilus";

/// Text of the Files extension row: what Files needs before "Install with
/// Ubikit" appears. It is the Files Shortcuts page's row (§17.6), plus the
/// case where that feature is not installed at all.
pub fn files_extension_status(nautilus: &Value) -> String {
    if nautilus["status"] != "running" {
        return gettext("The Files Shortcuts feature is not installed");
    }
    nautilus_cut_paste::extension_status(nautilus).text
}

fn copy_button(command: &'static str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text(gettext("Copy"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    button.connect_clicked(move |b| b.clipboard().set_text(command));
    button
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();

    let top = adw::PreferencesGroup::builder()
        .title(gettext("Package Installer"))
        .description(gettext(
            "Install .deb packages and AppImages you downloaded. You always confirm first.",
        ))
        .build();
    let enabled = adw::SwitchRow::builder()
        .name("package-installer-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    top.add(&enabled);
    let watch = adw::SwitchRow::builder()
        .name("package-installer-watch")
        .title(gettext("Watch the Downloads folder"))
        .subtitle(gettext(
            "When a new .deb or AppImage is downloaded, you are asked whether to install it. Nothing is installed by itself.",
        ))
        .build();
    settings.bind(PI_WATCH_DOWNLOADS, &watch, "active").build();
    top.add(&watch);
    let trash = adw::SwitchRow::builder()
        .name("package-installer-trash")
        .title(gettext("Move the download to Trash after installing"))
        .subtitle(gettext("Only for .deb packages."))
        .build();
    settings
        .bind(PI_TRASH_AFTER_INSTALL, &trash, "active")
        .build();
    top.add(&trash);
    let choose = adw::ActionRow::builder()
        .name("package-installer-choose")
        .title(gettext("Choose a file and install…"))
        .activatable(true)
        .build();
    choose.add_suffix(&gtk::Image::from_icon_name("document-open-symbolic"));
    top.add(&choose);
    let appimage_dir = adw::ActionRow::builder()
        .name("package-installer-appimage-dir")
        .title(gettext("AppImage location"))
        .subtitle("~/Applications")
        .build();
    let open_dir = gtk::Button::builder()
        .label(gettext("Open Folder"))
        .valign(gtk::Align::Center)
        .build();
    appimage_dir.add_suffix(&open_dir);
    top.add(&appimage_dir);
    shell.page.add(&top);

    let requirements = adw::PreferencesGroup::builder()
        .name("package-installer-requirements")
        .title(gettext("Requirements"))
        .build();
    let packagekit = adw::ActionRow::builder()
        .use_markup(false)
        .title(gettext("PackageKit"))
        .build();
    let fuse = adw::ActionRow::builder()
        .use_markup(false)
        .title(gettext("FUSE 2 (to run AppImages)"))
        .build();
    let fuse_copy = copy_button(FUSE_COMMAND);
    fuse.add_suffix(&fuse_copy);
    let apparmor = plain::row(
        adw::ActionRow::builder().visible(false).build(),
        &gettext("Electron AppImages"),
        &gettext(
            "Ubuntu 24.04 restricts unprivileged user namespaces, so some Electron-based AppImages fail with a “sandbox” error. The lasting fix is an app-specific AppArmor profile, which needs administrator rights; Ubikit does not do this.",
        ),
    );
    let files = adw::ActionRow::builder()
        .use_markup(false)
        .title(gettext("“Install with Ubikit” in Files"))
        .build();
    let files_copy = copy_button(NAUTILUS_COMMAND);
    files.add_suffix(&files_copy);
    requirements.add(&packagekit);
    requirements.add(&fuse);
    requirements.add(&apparmor);
    requirements.add(&files);
    shell.page.add(&requirements);

    let choose_proxy = proxy.clone();
    choose.connect_activated(move |row| {
        let Some(window) = row.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Packages")));
        filter.add_suffix("deb");
        filter.add_suffix("AppImage");
        filter.add_suffix("appimage");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title(gettext("Choose a file and install…"))
            .filters(&filters)
            .default_filter(&filter)
            .build();
        let proxy = choose_proxy.clone();
        let app = window.application().and_downcast::<adw::Application>();
        dialog.open(Some(&window), None::<&gio::Cancellable>, move |result| {
            let (Ok(file), Some(app)) = (result, app) else {
                return;
            };
            if let Some(path) = file.path() {
                install_package::present(&app, proxy, path);
            }
        });
    });
    let launch_toast = shell.root.downgrade();
    open_dir.connect_clicked(move |button| {
        let dir: PathBuf = glib::home_dir().join("Applications");
        let target = if dir.is_dir() { dir } else { glib::home_dir() };
        let window = button.root().and_downcast::<gtk::Window>();
        let toast = launch_toast.clone();
        gtk::FileLauncher::new(Some(&gio::File::for_path(target))).launch(
            window.as_ref(),
            None::<&gio::Cancellable>,
            move |result| {
                if let (Err(e), Some(overlay)) = (result, toast.upgrade()) {
                    // Dismissing an app chooser is not an error to report.
                    if !e.matches(gtk::DialogError::Dismissed) {
                        live::toast(&overlay, &e.to_string());
                    }
                }
            },
        );
    });

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let watch_row = watch.downgrade();
    let owner: gtk::Widget = shell.root.clone().upcast();
    live::watch(proxy.clone(), ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        let env = &state["env"];
        packagekit.set_subtitle(&if env["packagekit"] == true {
            gettext("Available")
        } else {
            gettext("Not found. .deb packages cannot be installed.")
        });
        let has_fuse = env["fuse2"] == true;
        fuse.set_subtitle(&fuse_subtitle(has_fuse));
        fuse_copy.set_visible(!has_fuse);
        apparmor.set_visible(env["userns_restricted"] == true);
        if let Some(row) = watch_row.upgrade() {
            if state["status"] == "running" && state["downloads"].is_null() {
                row.set_subtitle(&gettext("The Downloads folder was not found."));
            }
        }
    });
    live::watch(proxy.clone(), "nautilus_cut_paste", &owner, move |state| {
        files.set_subtitle(&files_extension_status(&state));
        files_copy.set_visible(
            state["status"] == "running" && nautilus_cut_paste::extension_status(&state).command,
        );
    });
    // FUSE or PackageKit may have been installed since the service looked.
    live::send(
        &proxy,
        ID,
        &shell.root.downgrade(),
        "refresh_env",
        json!({}),
    );
    shell.root.upcast()
}

/// The libfuse2 row: translators place the command within the sentence.
fn fuse_subtitle(has_fuse: bool) -> String {
    if has_fuse {
        gettext("Installed")
    } else {
        fill(
            &gettext("Not installed. To run AppImages, run in a terminal: {}"),
            &[FUSE_COMMAND],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fuse_row_names_the_command_in_its_sentence() {
        assert_eq!(fuse_subtitle(true), "Installed");
        assert_eq!(
            fuse_subtitle(false),
            "Not installed. To run AppImages, run in a terminal: sudo apt install libfuse2t64"
        );
    }

    #[test]
    fn files_row_explains_what_is_missing() {
        assert_eq!(
            files_extension_status(&json!({"status": "stopped"})),
            "The Files Shortcuts feature is not installed"
        );
        assert_eq!(
            files_extension_status(&json!({"status": "running", "python_nautilus": "missing",
                "extension_file": "installed"})),
            "The python3-nautilus package is needed"
        );
        // Same row as the Files Shortcuts page (§17.6).
        assert_eq!(
            files_extension_status(&json!({"status": "running", "python_nautilus": "installed",
                "extension_file": "missing", "extension_seen": true, "extension_outdated": false})),
            "The Files extension is missing; reinstall Ubikit"
        );
        assert_eq!(
            files_extension_status(&json!({"status": "running", "python_nautilus": "installed",
                "extension_file": "installed", "extension_seen": false, "extension_outdated": false})),
            "Restart Files"
        );
        assert_eq!(
            files_extension_status(&json!({"status": "running", "python_nautilus": "installed",
                "extension_file": "installed", "extension_seen": true, "extension_outdated": true})),
            "The extension is out of date; restart Files"
        );
        assert_eq!(
            files_extension_status(&json!({"status": "running", "python_nautilus": "installed",
                "extension_file": "installed", "extension_seen": true, "extension_outdated": false})),
            "Ready"
        );
    }
}

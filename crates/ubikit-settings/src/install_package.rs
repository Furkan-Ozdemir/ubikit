// SPDX-License-Identifier: GPL-3.0-or-later
//! The "Install package" window (spec §12.3): what the package is, why it
//! may not install, then progress and the result. Everything comes from the
//! package_installer feature; this window runs no tools itself.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::PI_TRASH_AFTER_INSTALL;

use crate::client::UbikitProxy;
use crate::i18n::fill;
use crate::live;
use crate::schemas;

const ID: &str = "package_installer";

#[derive(Debug, PartialEq, Eq)]
pub struct InstallView {
    pub title: String,
    pub rows: Vec<(String, String)>,
    pub warnings: Vec<String>,
    pub install_enabled: bool,
    pub disabled_reason: Option<String>,
}

fn s(info: &Value, key: &str) -> String {
    info[key].as_str().unwrap_or_default().to_string()
}

pub fn view_for(info: &Value) -> InstallView {
    let install_enabled = info["installable"] == true;
    let disabled_reason = info["reason"]
        .as_str()
        .map(str::to_string)
        .filter(|_| !install_enabled);
    if info["kind"] == "appimage" {
        let mut warnings = Vec::new();
        if info["fuse2"] != true {
            warnings.push(gettext(
                "This AppImage needs FUSE 2 to run. Run in a terminal: sudo apt install libfuse2t64",
            ));
        }
        if info["userns_restricted"] == true {
            match info["electron"].as_bool() {
                Some(true) => warnings.push(gettext(
                    "Ubuntu 24.04 restricts unprivileged user namespaces; this Electron-based app may not open, failing with a “sandbox” error. The lasting fix is an app-specific AppArmor profile, which needs administrator rights; Ubikit does not do this.",
                )),
                Some(false) => {}
                None => warnings.push(gettext(
                    "Ubuntu 24.04 restricts unprivileged user namespaces; if this app is Electron-based it may not open, failing with a “sandbox” error. The lasting fix is an app-specific AppArmor profile, which needs administrator rights; Ubikit does not do this.",
                )),
            }
        }
        return InstallView {
            title: s(info, "name"),
            rows: vec![
                (
                    gettext("Type"),
                    fill(
                        &gettext("AppImage (type {})"),
                        &[&info["type"].as_u64().unwrap_or(0).to_string()],
                    ),
                ),
                (
                    gettext("Size"),
                    glib::format_size(info["size"].as_u64().unwrap_or(0)).to_string(),
                ),
                (gettext("Install location"), s(info, "target")),
            ],
            warnings,
            install_enabled,
            disabled_reason,
        };
    }
    let status = match info["installed"].as_str().unwrap_or_default() {
        "same" => gettext("This version is already installed"),
        "older" => gettext("An older version is installed (it will be updated)"),
        "newer" => gettext("A newer version is installed (it will be downgraded)"),
        _ => gettext("Not installed"),
    };
    InstallView {
        title: s(info, "package"),
        rows: vec![
            (gettext("Version"), s(info, "version")),
            (gettext("Architecture"), s(info, "architecture")),
            (gettext("Maintainer"), s(info, "maintainer")),
            (
                gettext("Size"),
                glib::format_size(info["size_kib"].as_u64().unwrap_or(0) * 1024).to_string(),
            ),
            (gettext("Description"), s(info, "summary")),
            (gettext("Status"), status),
        ],
        warnings: vec![
            gettext(
                "This package will be installed from a file, not from a repository. Only install packages from sources you trust.",
            ),
            gettext("You will be asked for your administrator password."),
        ],
        install_enabled,
        disabled_reason,
    }
}

pub fn job_text(job: &Value) -> String {
    let message = job["message"].as_str().map(str::to_string);
    let name = s(job, "name");
    match job["phase"].as_str().unwrap_or_default() {
        "preparing" => gettext("Preparing…"),
        "authorizing" => gettext("Waiting for permission…"),
        "installing" => fill(
            &gettext("Installing… {}%"),
            &[&job["percent"].as_u64().unwrap_or(0).to_string()],
        ),
        "done" => message.unwrap_or_else(|| fill(&gettext("Installed: {}"), &[&name])),
        _ => message.unwrap_or_else(|| fill(&gettext("Could not install: {}"), &[&name])),
    }
}

/// The state's job is the one this window started.
pub fn is_ours(job: &Value, path: &Path, started: Option<u64>) -> bool {
    started.is_some()
        && job["id"].as_u64() == started
        && job["path"].as_str().map(Path::new) == Some(path)
}

/// The installed app's entry. gio 0.22 keeps `DesktopAppInfo` in the
/// separate gio-unix crate, so the entry is found among the apps GIO knows
/// by its desktop id (the file name in ~/.local/share/applications).
fn app_for_desktop_file(file: &Path) -> Option<gio::AppInfo> {
    let id = file.file_name()?.to_str()?;
    gio::AppInfo::all()
        .into_iter()
        .find(|app| app.id().as_deref() == Some(id))
}

struct Ui {
    window: adw::Window,
    proxy: UbikitProxy<'static>,
    path: RefCell<PathBuf>,
    /// The job id `install` started, to follow only our job.
    started: Cell<Option<u64>>,
    kind: RefCell<String>,
    icon: gtk::Image,
    title: gtk::Label,
    rows: adw::PreferencesGroup,
    row_widgets: RefCell<Vec<adw::ActionRow>>,
    warnings: gtk::Box,
    trash: gtk::CheckButton,
    progress: gtk::ProgressBar,
    status: gtk::Label,
    reason: gtk::Label,
    install: gtk::Button,
    cancel: gtk::Button,
    open: gtk::Button,
    desktop_file: RefCell<Option<PathBuf>>,
    phase: RefCell<String>,
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

/// Shows the window for `path`; a second request points the open window at
/// the new file (the app is single-instance).
pub fn present(app: &adw::Application, proxy: UbikitProxy<'static>, path: PathBuf) {
    let ui = CURRENT.with(|c| c.borrow().clone()).unwrap_or_else(|| {
        let ui = Ui::new(app, proxy);
        CURRENT.with(|c| *c.borrow_mut() = Some(ui.clone()));
        ui
    });
    ui.load(path);
    if ui.window.is_visible() {
        ui.window.present();
        return;
    }
    // A new window opens once `inspect` has answered, at the height of its
    // content: GTK does not grow a mapped window to a larger natural size.
    // A slow service still gets the window after a second.
    let window = ui.window.downgrade();
    glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || {
        if let Some(window) = window.upgrade().filter(|w| !w.is_visible()) {
            window.present();
        }
    });
}

impl Ui {
    fn new(app: &adw::Application, proxy: UbikitProxy<'static>) -> Rc<Ui> {
        let icon = gtk::Image::builder().pixel_size(64).build();
        let title = gtk::Label::builder()
            .css_classes(["title-2"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let rows = adw::PreferencesGroup::new();
        let warnings = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let trash = gtk::CheckButton::builder()
            .label(gettext("Move the download to Trash after installing"))
            .build();
        if let Some(settings) = schemas::open(&schema_id(ID)) {
            settings
                .bind(PI_TRASH_AFTER_INSTALL, &trash, "active")
                .build();
        }
        let progress = gtk::ProgressBar::builder().visible(false).build();
        let status = gtk::Label::builder().wrap(true).visible(false).build();
        let reason = gtk::Label::builder()
            .wrap(true)
            .css_classes(["error"])
            .visible(false)
            .build();
        let cancel = gtk::Button::with_label(&gettext("Cancel"));
        let install = gtk::Button::builder()
            .label(gettext("Install"))
            .css_classes(["suggested-action"])
            .sensitive(false)
            .build();
        let open = gtk::Button::builder()
            .label(gettext("Open"))
            .css_classes(["suggested-action"])
            .visible(false)
            .build();
        let buttons = gtk::Box::builder()
            .spacing(12)
            .halign(gtk::Align::End)
            .build();
        buttons.append(&cancel);
        buttons.append(&install);
        buttons.append(&open);

        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_start(18)
            .margin_end(18)
            .margin_top(12)
            .margin_bottom(18)
            .build();
        column.append(&icon);
        column.append(&title);
        column.append(&rows);
        column.append(&warnings);
        column.append(&trash);
        column.append(&progress);
        column.append(&status);
        column.append(&reason);
        column.append(&buttons);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&column)
            .build();
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        toolbar.set_content(Some(&scroller));
        let window = adw::Window::builder()
            .application(app)
            .title(gettext("Install package"))
            .default_width(420)
            .width_request(420)
            .content(&toolbar)
            .build();

        let ui = Rc::new(Ui {
            window,
            proxy,
            path: RefCell::new(PathBuf::new()),
            started: Cell::new(None),
            kind: RefCell::new(String::new()),
            icon,
            title,
            rows,
            row_widgets: RefCell::new(Vec::new()),
            warnings,
            trash,
            progress,
            status,
            reason,
            install,
            cancel,
            open,
            desktop_file: RefCell::new(None),
            phase: RefCell::new(String::new()),
        });
        ui.connect();
        ui
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.install.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.start_install();
            }
        });
        let weak = Rc::downgrade(self);
        self.cancel.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            // Only a job still waiting for PackageKit or the password can stop.
            if matches!(ui.phase.borrow().as_str(), "preparing" | "authorizing") {
                let proxy = ui.proxy.clone();
                glib::spawn_future_local(async move {
                    let _ = live::invoke(&proxy, ID, "cancel", json!({})).await;
                });
            }
            ui.window.close();
        });
        let weak = Rc::downgrade(self);
        self.open.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(file) = ui.desktop_file.borrow().clone() else {
                return;
            };
            match app_for_desktop_file(&file) {
                Some(info) => {
                    if let Err(e) = info.launch(&[], None::<&gio::AppLaunchContext>) {
                        ui.show_reason(&e.to_string());
                    }
                }
                None => ui.show_reason(&gettext("The app could not be opened.")),
            }
        });
        // The installation goes on after the window closes; a result
        // notification follows (§12.3).
        self.window.connect_close_request(|_| {
            CURRENT.with(|c| c.borrow_mut().take());
            glib::Propagation::Proceed
        });
        let weak = Rc::downgrade(self);
        let owner: gtk::Widget = self.window.clone().upcast();
        live::watch(self.proxy.clone(), ID, &owner, move |state| {
            if let Some(ui) = weak.upgrade() {
                ui.follow(&state);
            }
        });
    }

    fn load(self: &Rc<Self>, path: PathBuf) {
        *self.path.borrow_mut() = path.clone();
        self.started.set(None);
        self.phase.borrow_mut().clear();
        *self.desktop_file.borrow_mut() = None;
        self.install.set_visible(true);
        self.install.set_sensitive(false);
        self.open.set_visible(false);
        self.cancel.set_label(&gettext("Cancel"));
        self.progress.set_visible(false);
        self.status.set_visible(false);
        self.reason.set_visible(false);
        self.title.set_label(
            &path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        let weak = Rc::downgrade(self);
        let proxy = self.proxy.clone();
        glib::spawn_future_local(async move {
            let result = live::invoke(&proxy, ID, "inspect", json!({"path": path})).await;
            let Some(ui) = weak.upgrade() else { return };
            if *ui.path.borrow() != path {
                return; // a newer request replaced this one
            }
            match result {
                Ok(reply) => ui.show_info(&reply["info"]),
                Err(e) => ui.show_reason(&e),
            }
            if !ui.window.is_visible() {
                ui.window.present();
            }
        });
    }

    fn show_info(&self, info: &Value) {
        let view = view_for(info);
        *self.kind.borrow_mut() = info["kind"].as_str().unwrap_or_default().to_string();
        let is_deb = info["kind"] == "deb";
        self.icon.set_icon_name(Some(if is_deb {
            "package-x-generic"
        } else {
            "application-x-executable"
        }));
        self.title.set_label(&view.title);
        for row in self.row_widgets.borrow_mut().drain(..) {
            self.rows.remove(&row);
        }
        for (label, value) in &view.rows {
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(label.as_str())
                .css_classes(["property"])
                .build();
            // After construction: while the builder runs, `use-markup` has not
            // reached the subtitle label yet, so a value such as
            // "Name <mail@host>" would be parsed as markup.
            row.set_subtitle(value);
            self.rows.add(&row);
            self.row_widgets.borrow_mut().push(row);
        }
        while let Some(child) = self.warnings.first_child() {
            self.warnings.remove(&child);
        }
        for text in &view.warnings {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
            line.append(
                &gtk::Label::builder()
                    .label(text.as_str())
                    .wrap(true)
                    .xalign(0.0)
                    .selectable(true)
                    .build(),
            );
            self.warnings.append(&line);
        }
        self.trash.set_visible(is_deb);
        self.install.set_sensitive(view.install_enabled);
        match view.disabled_reason {
            Some(reason) => self.show_reason(&reason),
            None => self.reason.set_visible(false),
        }
    }

    fn show_reason(&self, text: &str) {
        self.reason.set_label(text);
        self.reason.set_visible(true);
    }

    fn start_install(self: &Rc<Self>) {
        self.install.set_sensitive(false);
        let path = self.path.borrow().clone();
        let trash = self.trash.is_visible() && self.trash.is_active();
        let (weak, proxy) = (Rc::downgrade(self), self.proxy.clone());
        glib::spawn_future_local(async move {
            let result = live::invoke(
                &proxy,
                ID,
                "install",
                json!({"path": path, "trash_download": trash}),
            )
            .await;
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Ok(state) => {
                    ui.started.set(state["job"]["id"].as_u64());
                    ui.follow(&state);
                }
                Err(e) => {
                    ui.install.set_sensitive(true);
                    ui.show_reason(&e);
                }
            }
        });
    }

    fn follow(&self, state: &Value) {
        let job = &state["job"];
        if !is_ours(job, &self.path.borrow(), self.started.get()) {
            return;
        }
        let phase = job["phase"].as_str().unwrap_or_default().to_string();
        self.status.set_label(&job_text(job));
        self.status.set_visible(true);
        self.reason.set_visible(false);
        self.progress
            .set_visible(phase == "installing" || phase == "done");
        self.progress
            .set_fraction(job["percent"].as_u64().unwrap_or(0).min(100) as f64 / 100.0);
        let finished = phase == "done" || phase == "failed";
        self.install.set_visible(!finished);
        if finished {
            self.cancel.set_label(&gettext("Close"));
        }
        if phase == "done" {
            if let Some(file) = job["desktop_file"].as_str() {
                *self.desktop_file.borrow_mut() = Some(PathBuf::from(file));
                self.open.set_visible(true);
            }
        }
        *self.phase.borrow_mut() = phase;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    fn deb(installed: &str, installable: bool, reason: Option<&str>) -> Value {
        json!({"kind": "deb", "package": "ubikit-test-pkg", "version": "1.0", "architecture": "all",
               "maintainer": "Ubikit Tests <tests@ubikit.invalid>", "size_kib": 4,
               "summary": "Ubikit test package", "installed": installed, "installed_version": "0.9",
               "arch_ok": true, "installable": installable, "reason": reason})
    }

    #[test]
    fn deb_views_show_metadata_status_and_warnings() {
        let v = view_for(&deb("none", true, None));
        assert_eq!(v.title, "ubikit-test-pkg");
        assert_eq!(
            v.rows,
            [
                row("Version", "1.0"),
                row("Architecture", "all"),
                row("Maintainer", "Ubikit Tests <tests@ubikit.invalid>"),
                // glib::format_size separates with a no-break space.
                row("Size", "4.1\u{a0}kB"),
                row("Description", "Ubikit test package"),
                row("Status", "Not installed"),
            ]
        );
        assert_eq!(
            v.warnings,
            [
                "This package will be installed from a file, not from a repository. Only install packages from sources you trust.",
                "You will be asked for your administrator password.",
            ]
        );
        assert!(v.install_enabled);
        assert_eq!(v.disabled_reason, None);
        assert_eq!(
            view_for(&deb("older", true, None)).rows[5],
            row(
                "Status",
                "An older version is installed (it will be updated)"
            )
        );
        assert_eq!(
            view_for(&deb("newer", true, None)).rows[5],
            row(
                "Status",
                "A newer version is installed (it will be downgraded)"
            )
        );
        let same = view_for(&deb(
            "same",
            false,
            Some("This version is already installed."),
        ));
        assert_eq!(
            same.rows[5],
            row("Status", "This version is already installed")
        );
        assert!(!same.install_enabled);
        assert_eq!(
            same.disabled_reason.as_deref(),
            Some("This version is already installed.")
        );
    }

    #[test]
    fn appimage_views_explain_fuse_and_apparmor() {
        let info = json!({"kind": "appimage", "type": 2, "size": 2048, "name": "Ubikit Test",
                          "target": "/home/u/Applications/Test.AppImage", "exists": false, "electron": true,
                          "fuse2": false, "userns_restricted": true, "installable": true, "reason": null});
        let v = view_for(&info);
        assert_eq!(v.title, "Ubikit Test");
        assert_eq!(
            v.rows,
            [
                row("Type", "AppImage (type 2)"),
                row("Size", "2.0\u{a0}kB"),
                row("Install location", "/home/u/Applications/Test.AppImage"),
            ]
        );
        assert_eq!(v.warnings.len(), 2);
        assert!(v.warnings[0].contains("sudo apt install libfuse2t64"));
        assert!(v.warnings[1].starts_with(
            "Ubuntu 24.04 restricts unprivileged user namespaces; this Electron-based app"
        ));
        let mut unknown = info.clone();
        unknown["electron"] = Value::Null;
        assert!(view_for(&unknown).warnings[1].contains("if this app is Electron-based"));
        let mut fine = info.clone();
        fine["electron"] = json!(false);
        fine["fuse2"] = json!(true);
        assert!(view_for(&fine).warnings.is_empty());
        let mut exists = info;
        exists["installable"] = json!(false);
        exists["reason"] = json!("Test.AppImage is already in ~/Applications.");
        let v = view_for(&exists);
        assert!(!v.install_enabled);
        assert_eq!(
            v.disabled_reason.as_deref(),
            Some("Test.AppImage is already in ~/Applications.")
        );
    }

    #[test]
    fn job_texts_follow_the_phase() {
        assert_eq!(job_text(&json!({"phase": "preparing"})), "Preparing…");
        assert_eq!(
            job_text(&json!({"phase": "authorizing"})),
            "Waiting for permission…"
        );
        assert_eq!(
            job_text(&json!({"phase": "installing", "percent": 40})),
            "Installing… 40%"
        );
        assert_eq!(
            job_text(&json!({"phase": "done", "message": "Installed: ubikit-test-pkg 1.0"})),
            "Installed: ubikit-test-pkg 1.0"
        );
        assert_eq!(
            job_text(&json!({"phase": "done", "name": "x", "message": null})),
            "Installed: x"
        );
        assert_eq!(
            job_text(
                &json!({"phase": "failed", "message": "Permission was not granted; nothing was changed."})
            ),
            "Permission was not granted; nothing was changed."
        );
        assert_eq!(
            job_text(&json!({"phase": "failed", "name": "x", "message": null})),
            "Could not install: x"
        );
    }

    #[test]
    fn a_job_belongs_to_this_window_by_path_and_start() {
        let job = json!({"id": 3, "path": "/d/x.deb", "phase": "installing"});
        assert!(is_ours(&job, std::path::Path::new("/d/x.deb"), Some(3)));
        assert!(!is_ours(&job, std::path::Path::new("/d/y.deb"), Some(3)));
        assert!(!is_ours(&job, std::path::Path::new("/d/x.deb"), Some(4)));
        assert!(!is_ours(&job, std::path::Path::new("/d/x.deb"), None));
    }
}

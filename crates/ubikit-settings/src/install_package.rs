// SPDX-License-Identifier: GPL-3.0-or-later
//! The "Install package" window (spec §12.3): what the package is, why it
//! may not install, then progress and the result. Everything comes from the
//! package_installer feature; this window runs no tools itself.

use std::cell::RefCell;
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
use crate::plain;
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

/// The requested file as the service will see it: relative to the caller's
/// directory, with symlinks, `..` and `//` resolved. The service reports
/// this canonical path back as `job.path`, and it travels in JSON, so it
/// must be UTF-8.
pub fn canonical_path(path: &Path, cwd: Option<&Path>) -> Result<PathBuf, String> {
    let joined = match cwd {
        Some(cwd) if path.is_relative() => cwd.join(path),
        _ => path.to_path_buf(),
    };
    let canonical =
        std::fs::canonicalize(joined).map_err(|_| gettext("The file was not found."))?;
    if canonical.to_str().is_none() {
        return Err(gettext(
            "This file name cannot be used. Rename the file and try again.",
        ));
    }
    Ok(canonical)
}

/// The file being confirmed, shown before the package's own claims.
pub fn source_rows(path: &Path) -> Vec<(String, String)> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    vec![
        (gettext("File"), name),
        (gettext("Path"), path.to_string_lossy().into_owned()),
    ]
}

/// Which job updates this window shows. A state signal can be handled
/// before the `install` reply that names the job, so updates for our file
/// are kept until then; the latest one wins over the reply's older job.
pub struct JobTracker {
    path: PathBuf,
    started: Option<u64>,
    in_flight: bool,
    early: Option<Value>,
}

impl JobTracker {
    pub fn new(path: PathBuf) -> JobTracker {
        JobTracker {
            path,
            started: None,
            in_flight: false,
            early: None,
        }
    }

    /// `install` was sent.
    pub fn request(&mut self) {
        self.in_flight = true;
        self.early = None;
    }

    /// `install` failed; no job was started.
    pub fn request_failed(&mut self) {
        self.in_flight = false;
        self.early = None;
    }

    /// This window asked for an install (answered or not).
    pub fn requested(&self) -> bool {
        self.in_flight || self.started.is_some()
    }

    /// A job from a state update; `Some` when it should be shown now.
    pub fn offer(&mut self, job: &Value) -> Option<Value> {
        if self.started.is_some() {
            return is_ours(job, &self.path, self.started).then(|| job.clone());
        }
        if self.in_flight && job["path"].as_str().map(Path::new) == Some(self.path.as_path()) {
            self.early = Some(job.clone());
        }
        None
    }

    /// The `install` reply's job; returns the job to show.
    pub fn started(&mut self, job: &Value) -> Option<Value> {
        self.in_flight = false;
        self.started = job["id"].as_u64();
        let early = self
            .early
            .take()
            .filter(|e| is_ours(e, &self.path, self.started));
        early.or_else(|| is_ours(job, &self.path, self.started).then(|| job.clone()))
    }
}

/// Which inspection this window waits for. `inspect` answers at once with
/// the inspection's id; the service runs its tools afterwards and puts the
/// result in its state, which may be handled before or after that reply.
#[derive(Default)]
pub struct InspectWait {
    waiting: bool,
    id: Option<u64>,
    latest: Option<Value>,
}

impl InspectWait {
    /// `inspect` was sent.
    pub fn request(&mut self) {
        self.waiting = true;
        self.id = None;
    }

    /// The `inspect` reply's inspection; the finished one to show, if any.
    pub fn started(&mut self, inspection: &Value) -> Option<Value> {
        self.id = inspection["id"].as_u64();
        let latest = self.latest.clone()?;
        self.check(&latest)
    }

    /// The inspection in a state update.
    pub fn offer(&mut self, inspection: &Value) -> Option<Value> {
        self.latest = Some(inspection.clone());
        self.check(inspection)
    }

    fn check(&mut self, inspection: &Value) -> Option<Value> {
        let id = self.id.filter(|_| self.waiting)?;
        let seen = inspection["id"].as_u64()?;
        if seen > id {
            // Another inspection replaced ours before it finished.
            self.waiting = false;
            return Some(json!({"id": id, "status": "failed", "info": null, "error": null}));
        }
        if seen != id || inspection["status"] == "running" {
            return None;
        }
        self.waiting = false;
        Some(inspection.clone())
    }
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
    /// The canonical path of the file shown, `None` when it cannot be used.
    path: RefCell<Option<PathBuf>>,
    tracker: RefCell<JobTracker>,
    inspect: RefCell<InspectWait>,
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

/// Shows the window for `path` (absolute, or relative to this process); a
/// second request points the open window at the new file (the app is
/// single-instance), unless the window's own install is still running.
pub fn present(app: &adw::Application, proxy: UbikitProxy<'static>, path: PathBuf) {
    let ui = CURRENT.with(|c| c.borrow().clone()).unwrap_or_else(|| {
        let ui = Ui::new(app, proxy);
        CURRENT.with(|c| *c.borrow_mut() = Some(ui.clone()));
        ui
    });
    if ui.job_running() {
        // The daemon runs one install at a time; keep this one in view.
        ui.show_reason(&gettext("Another installation is in progress."));
    } else {
        ui.load(path);
    }
    if ui.window.is_visible() {
        ui.window.present();
        return;
    }
    // A new window opens once `inspect` has answered, at the height of its
    // content: GTK does not grow a mapped window to a larger natural size.
    // A slow service still gets the window after a second (and then keeps
    // that height, as does a window re-pointed to a file with more rows).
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
            path: RefCell::new(None),
            tracker: RefCell::new(JobTracker::new(PathBuf::new())),
            inspect: RefCell::new(InspectWait::default()),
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
            // The service only stops a job still waiting for PackageKit or
            // the password and ignores `cancel` otherwise; sending it also
            // covers the time before the `install` reply.
            if ui.job_running() {
                let proxy = ui.proxy.clone();
                // Closing drops the app's last window: hold it until sent.
                let hold = ui.window.application().map(|app| app.hold());
                glib::spawn_future_local(async move {
                    let _hold = hold;
                    let _ = live::invoke(&proxy, ID, "cancel", json!({})).await;
                });
            }
            // Closing inside the button's own handler upsets GTK's tracking
            // of the pressed button.
            let window = ui.window.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
            });
        });
        let weak = Rc::downgrade(self);
        self.open.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(file) = ui.desktop_file.borrow().clone() else {
                return;
            };
            match app_for_desktop_file(&file) {
                Some(info) => {
                    if let Err(e) =
                        info.launch(&[], Some(&ubikit_core::language::launch::context()))
                    {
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

    /// This window asked for an install that has not finished.
    fn job_running(&self) -> bool {
        self.tracker.borrow().requested()
            && !matches!(self.phase.borrow().as_str(), "done" | "failed")
    }

    fn set_rows(&self, rows: &[(String, String)]) {
        for row in self.row_widgets.borrow_mut().drain(..) {
            self.rows.remove(&row);
        }
        for (label, value) in rows {
            let row = plain::row(
                adw::ActionRow::builder().css_classes(["property"]).build(),
                label,
                value,
            );
            self.rows.add(&row);
            self.row_widgets.borrow_mut().push(row);
        }
    }

    fn load(self: &Rc<Self>, requested: PathBuf) {
        *self.tracker.borrow_mut() = JobTracker::new(PathBuf::new());
        self.phase.borrow_mut().clear();
        *self.desktop_file.borrow_mut() = None;
        self.install.set_visible(true);
        self.install.set_sensitive(false);
        self.open.set_visible(false);
        self.cancel.set_label(&gettext("Cancel"));
        self.progress.set_visible(false);
        self.status.set_visible(false);
        self.reason.set_visible(false);
        self.trash.set_visible(false);
        self.icon.set_icon_name(Some("package-x-generic"));
        while let Some(child) = self.warnings.first_child() {
            self.warnings.remove(&child);
        }
        let shown = canonical_path(&requested, None);
        let file = shown.as_ref().unwrap_or(&requested);
        self.title.set_label(
            &file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        self.set_rows(&source_rows(file));
        let path = match shown {
            Ok(path) => path,
            Err(e) => {
                *self.path.borrow_mut() = None;
                self.show_reason(&e);
                self.present_once_loaded();
                return;
            }
        };
        *self.path.borrow_mut() = Some(path.clone());
        *self.tracker.borrow_mut() = JobTracker::new(path.clone());
        // canonical_path made sure the path is UTF-8.
        let text = path.to_string_lossy().into_owned();
        let weak = Rc::downgrade(self);
        let proxy = self.proxy.clone();
        self.inspect.borrow_mut().request();
        glib::spawn_future_local(async move {
            // The reply only names the inspection; its result comes with a
            // state update once the service's tools finished.
            let result = live::invoke(&proxy, ID, "inspect", json!({"path": text})).await;
            let Some(ui) = weak.upgrade() else { return };
            if ui.path.borrow().as_ref() != Some(&path) {
                return; // a newer request replaced this one
            }
            match result {
                Ok(reply) if reply["inspection"]["id"].is_u64() => {
                    let done = ui.inspect.borrow_mut().started(&reply["inspection"]);
                    if let Some(inspection) = done {
                        ui.show_inspection(&path, &inspection);
                    }
                }
                Ok(_) => {
                    ui.show_reason(&gettext("Unexpected reply from the Ubikit service"));
                    ui.present_once_loaded();
                }
                Err(e) => {
                    ui.show_reason(&e);
                    ui.present_once_loaded();
                }
            }
        });
    }

    fn show_inspection(&self, path: &Path, inspection: &Value) {
        if inspection["status"] == "done" && inspection["info"].is_object() {
            self.show_info(path, &inspection["info"]);
        } else {
            self.show_reason(
                &inspection["error"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| gettext("The file could not be checked.")),
            );
        }
        self.present_once_loaded();
    }

    fn present_once_loaded(&self) {
        if !self.window.is_visible() {
            self.window.present();
        }
    }

    fn show_info(&self, path: &Path, info: &Value) {
        let view = view_for(info);
        let is_deb = info["kind"] == "deb";
        self.icon.set_icon_name(Some(if is_deb {
            "package-x-generic"
        } else {
            "application-x-executable"
        }));
        self.title.set_label(&view.title);
        let mut rows = source_rows(path);
        rows.extend(view.rows);
        self.set_rows(&rows);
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
        let Some(path) = self.path.borrow().clone() else {
            return;
        };
        self.install.set_sensitive(false);
        self.reason.set_visible(false);
        self.tracker.borrow_mut().request();
        let trash = self.trash.is_visible() && self.trash.is_active();
        let text = path.to_string_lossy().into_owned();
        let (weak, proxy) = (Rc::downgrade(self), self.proxy.clone());
        glib::spawn_future_local(async move {
            let result = live::invoke(
                &proxy,
                ID,
                "install",
                json!({"path": text, "trash_download": trash}),
            )
            .await;
            let Some(ui) = weak.upgrade() else { return };
            if ui.path.borrow().as_ref() != Some(&path) {
                return;
            }
            match result {
                Ok(state) => {
                    let shown = ui.tracker.borrow_mut().started(&state["job"]);
                    if let Some(job) = shown {
                        ui.show_job(&job);
                    }
                }
                Err(e) => {
                    ui.tracker.borrow_mut().request_failed();
                    ui.install.set_sensitive(true);
                    ui.show_reason(&e);
                }
            }
        });
    }

    fn follow(&self, state: &Value) {
        if state["inspection"].is_object() {
            let done = self.inspect.borrow_mut().offer(&state["inspection"]);
            let path = self.path.borrow().clone();
            if let (Some(inspection), Some(path)) = (done, path) {
                self.show_inspection(&path, &inspection);
            }
        }
        let shown = self.tracker.borrow_mut().offer(&state["job"]);
        if let Some(job) = shown {
            self.show_job(&job);
        }
    }

    fn show_job(&self, job: &Value) {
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
        // From `installing` on nothing can be stopped (§12.4).
        self.cancel
            .set_label(&if finished || phase == "installing" {
                gettext("Close")
            } else {
                gettext("Cancel")
            });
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
    use std::os::unix::ffi::OsStrExt;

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

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir =
                std::env::temp_dir().join(format!("ubikit-settings-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            // The temp dir itself may sit behind a symlink.
            TempDir(std::fs::canonicalize(&dir).unwrap())
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn requested_paths_are_resolved_like_the_service_does() {
        let tmp = TempDir::new("canonical");
        let real = tmp.0.join("real");
        std::fs::create_dir(&real).unwrap();
        let deb = real.join("x.deb");
        std::fs::write(&deb, b"").unwrap();
        std::os::unix::fs::symlink(&real, tmp.0.join("link")).unwrap();

        assert_eq!(canonical_path(&deb, None), Ok(deb.clone()));
        // Relative to the caller's directory, not ours or the service's.
        assert_eq!(
            canonical_path(Path::new("real/x.deb"), Some(&tmp.0)),
            Ok(deb.clone())
        );
        assert_eq!(
            canonical_path(Path::new("x.deb"), Some(&real)),
            Ok(deb.clone())
        );
        // An absolute path ignores the caller's directory.
        assert_eq!(
            canonical_path(&deb, Some(Path::new("/nonexistent"))),
            Ok(deb.clone())
        );
        // Symlinked folders, `..` and `//`.
        assert_eq!(
            canonical_path(&tmp.0.join("link/x.deb"), None),
            Ok(deb.clone())
        );
        assert_eq!(
            canonical_path(&tmp.0.join("link/../real/x.deb"), None),
            Ok(deb.clone())
        );
        let doubled = format!("{}//real//x.deb", tmp.0.display());
        assert_eq!(canonical_path(Path::new(&doubled), None), Ok(deb.clone()));

        assert_eq!(
            canonical_path(&real.join("missing.deb"), None),
            Err("The file was not found.".to_string())
        );
        // A name that is not UTF-8 cannot travel in the JSON request.
        let odd = real.join(std::ffi::OsStr::from_bytes(b"\xff.deb"));
        std::fs::write(&odd, b"").unwrap();
        assert_eq!(
            canonical_path(&odd, None),
            Err("This file name cannot be used. Rename the file and try again.".to_string())
        );
    }

    #[test]
    fn the_source_file_is_shown_before_confirming() {
        assert_eq!(
            source_rows(Path::new("/home/u/Downloads/a b.deb")),
            [
                row("File", "a b.deb"),
                row("Path", "/home/u/Downloads/a b.deb"),
            ]
        );
    }

    fn job(id: u64, path: &str, phase: &str) -> Value {
        json!({"id": id, "path": path, "phase": phase})
    }

    #[test]
    fn updates_before_the_install_reply_are_kept_for_our_path() {
        let mut t = JobTracker::new(PathBuf::from("/d/x.deb"));
        // Nothing requested yet: an old job for the same file is not ours.
        assert_eq!(t.offer(&job(1, "/d/x.deb", "done")), None);
        assert!(!t.requested());
        t.request();
        assert!(t.requested());
        // The state signal for our new job is handled before the reply.
        assert_eq!(t.offer(&job(2, "/d/x.deb", "installing")), None);
        assert_eq!(t.offer(&job(2, "/d/x.deb", "done")), None);
        assert_eq!(t.offer(&job(9, "/d/y.deb", "done")), None);
        // The reply's job is older than what came first: the latest is shown.
        assert_eq!(
            t.started(&job(2, "/d/x.deb", "preparing")),
            Some(job(2, "/d/x.deb", "done"))
        );
        assert!(t.requested());
        assert_eq!(
            t.offer(&job(2, "/d/x.deb", "failed")),
            Some(job(2, "/d/x.deb", "failed"))
        );
        assert_eq!(t.offer(&job(3, "/d/x.deb", "done")), None);
    }

    #[test]
    fn an_early_update_of_another_job_is_dropped() {
        let mut t = JobTracker::new(PathBuf::from("/d/x.deb"));
        t.request();
        // A state change (e.g. the environment) still carrying the last job.
        assert_eq!(t.offer(&job(1, "/d/x.deb", "done")), None);
        assert_eq!(
            t.started(&job(2, "/d/x.deb", "preparing")),
            Some(job(2, "/d/x.deb", "preparing"))
        );
        // A failed request forgets what it kept.
        let mut t = JobTracker::new(PathBuf::from("/d/x.deb"));
        t.request();
        assert_eq!(t.offer(&job(5, "/d/x.deb", "preparing")), None);
        t.request_failed();
        assert!(!t.requested());
        assert_eq!(t.offer(&job(5, "/d/x.deb", "done")), None);
    }

    fn inspection(id: u64, status: &str) -> Value {
        json!({"id": id, "path": "/d/a.deb", "status": status,
               "info": if status == "done" { json!({"kind": "deb"}) } else { Value::Null },
               "error": if status == "failed" { json!("bad") } else { Value::Null }})
    }

    #[test]
    fn the_inspection_result_is_taken_from_state_after_the_reply() {
        let mut wait = InspectWait::default();
        wait.request();
        assert_eq!(wait.offer(&inspection(3, "done")), None, "not ours yet");
        assert_eq!(wait.started(&inspection(4, "running")), None);
        assert_eq!(wait.offer(&inspection(4, "running")), None);
        assert_eq!(
            wait.offer(&inspection(4, "done")),
            Some(inspection(4, "done"))
        );
        // Shown once.
        assert_eq!(wait.offer(&inspection(4, "done")), None);
    }

    #[test]
    fn a_result_seen_before_the_reply_is_kept() {
        let mut wait = InspectWait::default();
        wait.request();
        assert_eq!(wait.offer(&inspection(7, "failed")), None);
        assert_eq!(
            wait.started(&inspection(7, "running")),
            Some(inspection(7, "failed"))
        );
    }

    #[test]
    fn a_newer_inspection_means_ours_will_not_come() {
        let mut wait = InspectWait::default();
        wait.request();
        wait.started(&inspection(2, "running"));
        assert_eq!(
            wait.offer(&inspection(5, "running")),
            Some(json!({"id": 2, "status": "failed", "info": null, "error": null}))
        );
        assert_eq!(wait.offer(&inspection(2, "done")), None);
    }
}

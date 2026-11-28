// SPDX-License-Identifier: GPL-3.0-or-later
//! Package Installer (spec §12, §15.6): .deb files through PackageKit,
//! AppImages into ~/Applications, and an "Install / Ignore" notification for
//! new downloads. Nothing is installed without the user's confirmation.

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::packages::deb::{self, Installed};
use ubikit_core::packages::downloads::{self, Seen, Stability, StabilityVerdict};
use ubikit_core::packages::{kind_for_name, PackageKind};
use ubikit_core::settings::{get_bool, PI_TRASH_AFTER_INSTALL, PI_WATCH_DOWNLOADS};

use super::appimage_install::{self, changed_message, entry_name, run_tool, FileStamp};
use super::args::str_arg;
use super::downloads::DownloadsWatch;
use crate::desktop::packagekit::hints;
use crate::desktop::{Desktop, PkEvent, Post, WatchHandle};
use crate::i18n::fill;
use crate::metrics::TickHandle;

pub const ID: &str = "package_installer";
const TOOL_TIMEOUT: Duration = Duration::from_secs(5);
/// A finished job stays in the state this long, or until the next one.
const JOB_KEEP: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Preparing,
    Authorizing,
    Installing,
    Done,
    Failed,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Phase::Preparing => "preparing",
            Phase::Authorizing => "authorizing",
            Phase::Installing => "installing",
            Phase::Done => "done",
            Phase::Failed => "failed",
        }
    }

    fn active(self) -> bool {
        matches!(
            self,
            Phase::Preparing | Phase::Authorizing | Phase::Installing
        )
    }
}

struct Job {
    id: u64,
    path: PathBuf,
    kind: PackageKind,
    name: String,
    version: Option<String>,
    phase: Phase,
    percent: u32,
    message: Option<String>,
    desktop_file: Option<PathBuf>,
    trash: bool,
    /// `(dev, ino)` when the job started: only that file goes to the Trash.
    identity: Option<(u64, u64)>,
    error: Option<(String, String)>,
    /// Set by `cancel`/`stop`; the install future checks it before PackageKit.
    cancelled: Rc<Cell<bool>>,
    _expire: Option<TickHandle>,
}

impl Job {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "path": self.path,
            "kind": self.kind.as_str(),
            "name": self.name,
            "version": self.version,
            "phase": self.phase.as_str(),
            "percent": self.percent,
            "message": self.message,
            "desktop_file": self.desktop_file,
        })
    }
}

enum Pending {
    Downloaded(PathBuf),
    Installed(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Checked {
    Running,
    Done,
    Failed,
}

/// The file the confirmation window shows (§12.3). The tools run outside
/// the runtime; their answer comes back as `_inspected`, and `install`
/// accepts only this file, unchanged since.
struct Inspection {
    id: u64,
    path: PathBuf,
    stamp: Option<FileStamp>,
    status: Checked,
    info: Value,
    error: Option<String>,
}

impl Inspection {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "path": self.path,
            "status": match self.status {
                Checked::Running => "running",
                Checked::Done => "done",
                Checked::Failed => "failed",
            },
            "info": self.info,
            "error": self.error,
        })
    }
}

fn message_of(e: InvokeError) -> String {
    match e {
        InvokeError::Failed(m) | InvokeError::InvalidArgs(m) | InvokeError::UnknownAction(m) => m,
    }
}

fn not_checked() -> String {
    gettext("The file could not be checked.")
}

#[derive(Clone, Copy, Default)]
struct Env {
    packagekit: bool,
    unsquashfs: bool,
    fuse2: bool,
    userns_restricted: bool,
}

pub struct PackageInstaller {
    desktop: Rc<Desktop>,
    post: Rc<dyn Post>,
    downloads_dir: Option<PathBuf>,
    home: PathBuf,
    watch_downloads: bool,
    trash_after_install: bool,
    watch: Option<DownloadsWatch>,
    tracking: HashMap<PathBuf, (Stability, TickHandle)>,
    seen: Seen,
    pending: HashMap<u32, Pending>,
    action_watch: Option<WatchHandle>,
    job: Option<Job>,
    next_job: u64,
    inspection: Option<Inspection>,
    next_inspection: u64,
    env: Env,
}

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

fn invalid(text: String) -> InvokeError {
    InvokeError::InvalidArgs(text)
}

/// Canonical path of an existing, readable `.deb`/`.AppImage` regular file.
fn package_path(args: &Value) -> Result<(PathBuf, PackageKind), InvokeError> {
    let raw = str_arg(args, "path")?;
    let path =
        std::fs::canonicalize(raw).map_err(|_| invalid(gettext("The file was not found.")))?;
    let meta = std::fs::metadata(&path).map_err(|_| invalid(gettext("The file was not found.")))?;
    if !meta.is_file() {
        return Err(invalid(gettext("This is not a regular file.")));
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let kind = kind_for_name(name).ok_or_else(|| {
        invalid(gettext(
            "Only .deb packages and AppImages can be installed.",
        ))
    })?;
    std::fs::File::open(&path).map_err(|_| invalid(gettext("The file cannot be read.")))?;
    Ok((path, kind))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

async fn tool(argv: &[&OsStr]) -> Result<appimage_install::ToolOutput, InvokeError> {
    run_tool(argv, None, TOOL_TIMEOUT)
        .await
        .map_err(|e| InvokeError::Failed(e.to_string()))
}

async fn compare_versions(installed: &str, candidate: &str) -> std::cmp::Ordering {
    let ask = |op: &'static str| async move {
        tool(&[
            os("dpkg"),
            os("--compare-versions"),
            os(installed),
            os(op),
            os(candidate),
        ])
        .await
        .map(|o| o.success)
        .unwrap_or(false)
    };
    if ask("eq").await {
        std::cmp::Ordering::Equal
    } else if ask("lt").await {
        std::cmp::Ordering::Less
    } else {
        std::cmp::Ordering::Greater
    }
}

/// §12.3 `.deb` details: metadata, installed version, architecture.
async fn inspect_deb(path: &Path, packagekit: bool, busy: bool) -> Result<Value, InvokeError> {
    let not_a_deb = || InvokeError::Failed(gettext("This is not a valid .deb package."));
    let fields = tool(&[
        os("dpkg-deb"),
        os("-f"),
        path.as_os_str(),
        os("Package"),
        os("Version"),
        os("Architecture"),
        os("Maintainer"),
        os("Installed-Size"),
        os("Description"),
    ])
    .await?;
    if !fields.success {
        return Err(not_a_deb());
    }
    let info = deb::parse_control_fields(&fields.stdout).map_err(|_| not_a_deb())?;
    let native = tool(&[os("dpkg"), os("--print-architecture")])
        .await?
        .stdout;
    let foreign: Vec<String> = tool(&[os("dpkg"), os("--print-foreign-architectures")])
        .await?
        .stdout
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let query = tool(&[
        os("dpkg-query"),
        os("-W"),
        os("-f"),
        os("${db:Status-Abbrev}\t${Version}"),
        os(&info.package),
    ])
    .await?;
    let installed_version = deb::parse_query_status(&query.stdout)
        .filter(|(installed, _)| query.success && *installed)
        .map(|(_, version)| version);
    let ordering = match &installed_version {
        Some(v) => compare_versions(v, &info.version).await,
        None => std::cmp::Ordering::Equal,
    };
    let installed =
        deb::classify_installed(installed_version.as_deref(), &info.version, &|_, _| {
            ordering
        });
    let arch_ok = deb::arch_ok(&info.architecture, native.trim(), &foreign);
    let reason = if !arch_ok {
        Some(fill(
            &gettext("This package does not fit this computer's architecture ({})."),
            &[&info.architecture],
        ))
    } else if installed == Installed::Same {
        Some(gettext("This version is already installed."))
    } else if !packagekit {
        Some(gettext("The PackageKit service was not found."))
    } else if busy {
        Some(gettext("Another installation is in progress."))
    } else {
        None
    };
    Ok(json!({
        "kind": "deb",
        "package": info.package,
        "version": info.version,
        "architecture": info.architecture,
        "maintainer": info.maintainer,
        "size_kib": info.size_kib,
        "summary": info.summary,
        "installed": installed.as_str(),
        "installed_version": installed_version,
        "arch_ok": arch_ok,
        "installable": reason.is_none(),
        "reason": reason,
    }))
}

fn cancelled_message() -> String {
    gettext("The installation was cancelled; nothing was changed.")
}

fn pk_args(job: u64, event: &PkEvent) -> Value {
    match event {
        PkEvent::Percentage(p) => json!({"job": job, "event": "percent", "value": p}),
        PkEvent::Authorizing => json!({"job": job, "event": "authorizing"}),
        PkEvent::Error { code, details } => {
            json!({"job": job, "event": "error", "code": code, "details": details})
        }
        PkEvent::Finished { success } => {
            json!({"job": job, "event": "finished", "success": success})
        }
        // Phase 8 events (§6.1): nothing the installer shows; `on_pk` drops them.
        PkEvent::Package { .. } | PkEvent::Status(_) | PkEvent::RequireRestart(_) => {
            json!({"job": job, "event": "other"})
        }
    }
}

impl PackageInstaller {
    pub fn new(desktop: Rc<Desktop>, post: Rc<dyn Post>) -> PackageInstaller {
        PackageInstaller::with_dirs(
            desktop,
            post,
            glib::user_special_dir(glib::UserDirectory::Downloads),
            glib::home_dir(),
        )
    }

    pub fn with_dirs(
        desktop: Rc<Desktop>,
        post: Rc<dyn Post>,
        downloads: Option<PathBuf>,
        home: PathBuf,
    ) -> PackageInstaller {
        PackageInstaller {
            desktop,
            post,
            downloads_dir: downloads,
            home,
            watch_downloads: true,
            trash_after_install: true,
            watch: None,
            tracking: HashMap::new(),
            seen: Seen::default(),
            pending: HashMap::new(),
            action_watch: None,
            job: None,
            next_job: 0,
            inspection: None,
            next_inspection: 0,
            env: Env::default(),
        }
    }

    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        let schema = schema_id(ID);
        self.watch_downloads = get_bool(ctx.settings, &schema, PI_WATCH_DOWNLOADS).unwrap_or(true);
        self.trash_after_install =
            get_bool(ctx.settings, &schema, PI_TRASH_AFTER_INSTALL).unwrap_or(true);
    }

    fn refresh_env(&mut self) {
        let probe = &self.desktop.env;
        self.env = Env {
            packagekit: probe.packagekit(),
            unsquashfs: probe.unsquashfs(),
            fuse2: probe.fuse2(),
            userns_restricted: probe.userns_restricted(),
        };
    }

    fn downloads(&self) -> Option<&PathBuf> {
        self.downloads_dir.as_ref().filter(|d| d.is_dir())
    }

    fn sync_watch(&mut self) {
        let dir = self.downloads().cloned().filter(|_| self.watch_downloads);
        match dir {
            Some(dir) if self.watch.is_none() => {
                let post = self.post.clone();
                match DownloadsWatch::start(
                    &dir,
                    Rc::new(move |p| post.post("_download", json!({"path": p}))),
                ) {
                    Ok(watch) => self.watch = Some(watch),
                    Err(e) => tracing::warn!("cannot watch the Downloads folder: {e}"),
                }
            }
            Some(_) => {}
            None => {
                self.watch = None;
                self.tracking.clear();
            }
        }
    }

    fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.phase.active())
    }

    fn now_ms(&self) -> u64 {
        (self.desktop.clock.now() * 1000.0).max(0.0) as u64
    }

    fn schedule_check(&self, path: &Path, ms: u64) -> TickHandle {
        let (post, path) = (self.post.clone(), path.to_path_buf());
        self.desktop.timers.once(
            Duration::from_millis(ms),
            Box::new(move || post.post("_download", json!({"path": path, "check": true}))),
        )
    }

    fn schedule_expiry(&self, job: u64) -> TickHandle {
        let post = self.post.clone();
        self.desktop.timers.once(
            JOB_KEEP,
            Box::new(move || post.post("_pk", json!({"job": job, "event": "expire"}))),
        )
    }

    fn ensure_action_watch(&mut self) {
        if self.action_watch.is_none() {
            let post = self.post.clone();
            self.action_watch =
                Some(self.desktop.notifier.on_action(Rc::new(move |id, action| {
                    post.post("_notify_action", json!({"id": id, "action": action}))
                })));
        }
    }

    async fn notify(
        &mut self,
        title: &str,
        body: &str,
        actions: &[(&str, &str)],
        pending: Option<Pending>,
    ) {
        match self
            .desktop
            .notifier
            .notify_actions(title, body, actions)
            .await
        {
            Ok(id) => {
                if let Some(pending) = pending {
                    self.pending.insert(id, pending);
                    self.ensure_action_watch();
                }
            }
            Err(e) => tracing::warn!("cannot show a notification: {e}"),
        }
    }

    // ---- inspection ------------------------------------------------------

    fn start_inspection(&mut self, path: PathBuf, kind: PackageKind) {
        self.next_inspection += 1;
        let id = self.next_inspection;
        self.inspection = Some(Inspection {
            id,
            path: path.clone(),
            stamp: FileStamp::of(&path),
            status: Checked::Running,
            info: Value::Null,
            error: None,
        });
        let (desktop, post, home) = (self.desktop.clone(), self.post.clone(), self.home.clone());
        let (packagekit, busy) = (self.env.packagekit, self.busy());
        glib::spawn_future_local(async move {
            let result = match kind {
                PackageKind::Deb => inspect_deb(&path, packagekit, busy)
                    .await
                    .map_err(message_of),
                PackageKind::AppImage => {
                    appimage_install::inspect_appimage_in(&path, &*desktop.env, &home).await
                }
            };
            post.post(
                "_inspected",
                match result {
                    Ok(info) => json!({"id": id, "info": info}),
                    Err(error) => json!({"id": id, "error": error}),
                },
            );
        });
    }

    fn on_inspected(&mut self, args: &Value) {
        let id = args["id"].as_u64();
        let Some(inspection) = self
            .inspection
            .as_mut()
            .filter(|i| Some(i.id) == id && i.status == Checked::Running)
        else {
            return; // a newer inspection replaced this one
        };
        if inspection.stamp.is_none() || FileStamp::of(&inspection.path) != inspection.stamp {
            inspection.status = Checked::Failed;
            inspection.error = Some(changed_message());
            return;
        }
        match args.get("info").filter(|i| i.is_object()) {
            Some(info) => {
                inspection.status = Checked::Done;
                inspection.info = info.clone();
            }
            None => {
                inspection.status = Checked::Failed;
                inspection.error = Some(
                    args["error"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(not_checked),
                );
            }
        }
    }

    /// The file as the user saw it in the confirmation window.
    fn confirmed(&self, path: &Path) -> Result<FileStamp, InvokeError> {
        let inspection = self
            .inspection
            .as_ref()
            .filter(|i| i.path == path && i.status == Checked::Done)
            .ok_or_else(|| {
                InvokeError::Failed(gettext("Check the file in the install window first."))
            })?;
        match inspection.stamp {
            Some(stamp) if FileStamp::of(path) == Some(stamp) => Ok(stamp),
            _ => Err(InvokeError::Failed(changed_message())),
        }
    }

    // ---- installs --------------------------------------------------------

    fn start_job(&mut self, path: PathBuf, kind: PackageKind, trash: bool, stamp: FileStamp) {
        self.next_job += 1;
        let id = self.next_job;
        let name = file_name(&path);
        let stem = match kind {
            PackageKind::Deb => name.strip_suffix(".deb").unwrap_or(&name).to_string(),
            PackageKind::AppImage => {
                name[..name.len().saturating_sub(".AppImage".len())].to_string()
            }
        };
        self.job = Some(Job {
            id,
            path: path.clone(),
            kind,
            name: stem,
            version: None,
            phase: match kind {
                PackageKind::Deb => Phase::Preparing,
                PackageKind::AppImage => Phase::Installing,
            },
            percent: 0,
            message: None,
            desktop_file: None,
            trash: trash && kind == PackageKind::Deb,
            identity: identity(&path),
            error: None,
            cancelled: Rc::new(Cell::new(false)),
            _expire: None,
        });
        let cancelled = self
            .job
            .as_ref()
            .map(|j| j.cancelled.clone())
            .unwrap_or_default();
        let (desktop, post, home) = (self.desktop.clone(), self.post.clone(), self.home.clone());
        match kind {
            PackageKind::Deb => {
                glib::spawn_future_local(async move {
                    // The file may have changed since the window inspected it.
                    let checked = inspect_deb(&path, true, false).await;
                    // Cancelled while preparing: PackageKit is never asked.
                    if cancelled.get() {
                        return post.post("_pk", json!({"job": id, "event": "cancelled"}));
                    }
                    if FileStamp::of(&path) != Some(stamp) {
                        let message = changed_message();
                        return post.post(
                            "_pk",
                            json!({"job": id, "event": "failed", "message": message}),
                        );
                    }
                    match checked {
                        Ok(info) if info["installable"] == true => post.post(
                            "_pk",
                            json!({"job": id, "event": "info", "name": info["package"], "version": info["version"]}),
                        ),
                        Ok(info) => {
                            return post.post("_pk", json!({"job": id, "event": "failed", "message": info["reason"]}))
                        }
                        Err(e) => {
                            let message = message_of(e);
                            return post.post("_pk", json!({"job": id, "event": "failed", "message": message}));
                        }
                    }
                    let sink = post.clone();
                    let events: Rc<dyn Fn(PkEvent)> =
                        Rc::new(move |e| sink.post("_pk", pk_args(id, &e)));
                    let lang = std::env::var("LANG").ok();
                    if let Err(e) = desktop
                        .packagekit
                        .install_file(&path, &hints(lang.as_deref()), events)
                        .await
                    {
                        post.post("_pk", json!({"job": id, "event": "failed", "message": e}));
                    }
                });
            }
            PackageKind::AppImage => {
                glib::spawn_future_local(async move {
                    if cancelled.get() {
                        return post.post(
                            "_appimage",
                            json!({"job": id, "ok": false, "cancelled": true}),
                        );
                    }
                    // The file the user confirmed with the window's "Install".
                    match appimage_install::install_appimage(&path, &home, Some(stamp)).await {
                        Ok(r) => post.post(
                            "_appimage",
                            json!({"job": id, "ok": true, "target": r.target,
                                   "desktop_file": r.desktop_file, "icon_found": r.icon_found}),
                        ),
                        Err(message) => post.post(
                            "_appimage",
                            json!({"job": id, "ok": false, "message": message}),
                        ),
                    }
                });
            }
        }
    }

    /// Calls off a job before or while polkit asks: the install future then
    /// skips PackageKit, or PackageKit cancels the transaction. Later phases
    /// cannot be undone. `true` when the job was called off.
    fn cancel_job(&mut self) -> bool {
        let Some(job) = self.job.as_ref().filter(|j| j.phase.active()) else {
            return false;
        };
        job.cancelled.set(true);
        let deb_waiting = job.kind == PackageKind::Deb
            && matches!(job.phase, Phase::Preparing | Phase::Authorizing);
        if deb_waiting {
            self.desktop.packagekit.cancel();
        }
        deb_waiting
    }

    fn current(&mut self, args: &Value) -> Option<&mut Job> {
        let id = args["job"].as_u64()?;
        self.job.as_mut().filter(|j| j.id == id)
    }

    async fn on_pk(&mut self, args: &Value) {
        let event = args["event"].as_str().unwrap_or_default().to_string();
        let Some(job) = self.current(args) else {
            return;
        };
        match event.as_str() {
            "info" => {
                if let Some(name) = args["name"].as_str() {
                    job.name = name.to_string();
                }
                job.version = args["version"].as_str().map(str::to_string);
            }
            "percent" => {
                job.phase = Phase::Installing;
                job.percent = args["value"].as_u64().unwrap_or(0).min(100) as u32;
            }
            "authorizing" => job.phase = Phase::Authorizing,
            "error" => {
                job.error = Some((
                    args["code"].as_str().unwrap_or_default().to_string(),
                    args["details"].as_str().unwrap_or_default().to_string(),
                ))
            }
            "finished" if args["success"] == true => self.deb_done().await,
            "finished" => {
                let message = match job.error.take() {
                    Some((code, _)) if code == "not-authorized" => {
                        gettext("Permission was not granted; nothing was changed.")
                    }
                    Some((code, _)) if code == "transaction-cancelled" => cancelled_message(),
                    Some((_, details)) if !details.is_empty() => {
                        fill(&gettext("Could not install: {}"), &[&details])
                    }
                    _ => gettext("The installation failed."),
                };
                self.job_failed(message).await;
            }
            "cancelled" if job.phase.active() => self.job_failed(cancelled_message()).await,
            "failed" => {
                let reason = args["message"].as_str().unwrap_or_default().to_string();
                self.job_failed(fill(&gettext("Could not install: {}"), &[&reason]))
                    .await;
            }
            "expire" if !job.phase.active() => self.job = None,
            _ => {}
        }
    }

    async fn deb_done(&mut self) {
        let expiry = self.job.as_ref().map(|j| self.schedule_expiry(j.id));
        let Some(job) = self.job.as_mut() else { return };
        job.phase = Phase::Done;
        job.percent = 100;
        job._expire = expiry;
        let label = format!("{} {}", job.name, job.version.clone().unwrap_or_default())
            .trim()
            .to_string();
        let mut message = fill(&gettext("Installed: {}"), &[&label]);
        if job.trash && job.identity.is_some() && identity(&job.path) == job.identity {
            if let Err(e) = self.desktop.launcher.trash(&job.path) {
                tracing::warn!("cannot move the download to the Trash: {e}");
                message.push(' ');
                message.push_str(&gettext(
                    "The downloaded file could not be moved to the Trash.",
                ));
            }
        }
        job.message = Some(message.clone());
        let body = file_name(&job.path);
        self.notify(&message, &body, &[], None).await;
    }

    async fn job_failed(&mut self, message: String) {
        let expiry = self.job.as_ref().map(|j| self.schedule_expiry(j.id));
        let Some(job) = self.job.as_mut() else { return };
        job.phase = Phase::Failed;
        job.message = Some(message.clone());
        job._expire = expiry;
        let title = fill(&gettext("Could not install: {}"), &[&file_name(&job.path)]);
        self.notify(&title, &message, &[], None).await;
    }

    async fn on_appimage(&mut self, args: &Value) {
        if self.current(args).is_none() {
            return;
        }
        if args["cancelled"] == true {
            return self.job_failed(cancelled_message()).await;
        }
        if args["ok"] != true {
            let reason = args["message"].as_str().unwrap_or_default().to_string();
            return self
                .job_failed(fill(&gettext("Could not install: {}"), &[&reason]))
                .await;
        }
        let desktop_file = PathBuf::from(args["desktop_file"].as_str().unwrap_or_default());
        let expiry = self.job.as_ref().map(|j| self.schedule_expiry(j.id));
        let Some(job) = self.job.as_mut() else { return };
        if let Some(name) = std::fs::read_to_string(&desktop_file)
            .ok()
            .as_deref()
            .and_then(entry_name)
        {
            job.name = name;
        }
        job.phase = Phase::Done;
        job.percent = 100;
        job._expire = expiry;
        job.desktop_file = Some(desktop_file.clone());
        let mut message = fill(&gettext("Installed: {}"), &[&job.name]);
        if args["icon_found"] != true {
            message.push(' ');
            message.push_str(&gettext("The app icon was not found."));
        }
        job.message = Some(message.clone());
        let body = file_name(&job.path);
        let open = gettext("Open");
        self.notify(
            &message,
            &body,
            &[("open", open.as_str())],
            Some(Pending::Installed(desktop_file)),
        )
        .await;
    }

    // ---- downloads ---------------------------------------------------------

    async fn on_download(&mut self, args: &Value) -> Result<(), InvokeError> {
        let path = PathBuf::from(str_arg(args, "path")?);
        let check = args["check"] == true;
        let now = self.now_ms();
        let stat = std::fs::symlink_metadata(&path).ok();
        let Some(meta) = stat else {
            self.tracking.remove(&path);
            return Ok(());
        };
        let (size, mtime, regular) = (meta.len(), meta.mtime(), meta.file_type().is_file());
        if !check {
            if !self.tracking.contains_key(&path) {
                let handle = self.schedule_check(&path, downloads::STEP_MS);
                self.tracking
                    .insert(path, (Stability::new(size, mtime, now), handle));
            }
            return Ok(());
        }
        let Some((mut stability, _old)) = self.tracking.remove(&path) else {
            return Ok(());
        };
        match stability.observe(size, mtime, now) {
            StabilityVerdict::Wait(ms) => {
                let handle = self.schedule_check(&path, ms);
                self.tracking.insert(path, (stability, handle));
            }
            StabilityVerdict::GiveUp => {}
            StabilityVerdict::Stable => {
                let name = file_name(&path);
                if downloads::is_candidate(&name, size, regular)
                    && self.seen.first_time(&path, size, mtime)
                {
                    let (install, ignore) = (gettext("Install"), gettext("Ignore"));
                    self.notify(
                        &gettext("Package downloaded"),
                        &fill(&gettext("{} — install it?"), &[&name]),
                        &[("install", install.as_str()), ("dismiss", ignore.as_str())],
                        Some(Pending::Downloaded(path)),
                    )
                    .await;
                }
            }
        }
        Ok(())
    }

    fn on_notify_action(&mut self, args: &Value) {
        let Some(id) = args["id"].as_u64().and_then(|v| u32::try_from(v).ok()) else {
            return;
        };
        let action = args["action"].as_str().unwrap_or_default();
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        let result = match (&pending, action) {
            (Pending::Downloaded(path), "install") => {
                self.desktop.launcher.install_package_window(path)
            }
            (Pending::Installed(desktop_file), "open") => {
                self.desktop.launcher.launch_desktop_file(desktop_file)
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            tracing::warn!("notification action {action} failed: {e}");
        }
        if self.pending.is_empty() {
            self.action_watch = None;
        }
    }
}

#[async_trait(?Send)]
impl Feature for PackageInstaller {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.read(ctx);
        self.refresh_env();
        self.sync_watch();
        Ok(())
    }

    async fn stop(&mut self) {
        self.watch = None;
        self.tracking.clear();
        self.pending.clear();
        self.action_watch = None;
        // A stopped feature hears no posts: an open inspection ends here, and
        // so does a job that can still be called off.
        if let Some(i) = self
            .inspection
            .as_mut()
            .filter(|i| i.status == Checked::Running)
        {
            i.status = Checked::Failed;
            i.error = Some(not_checked());
        }
        if self.cancel_job() {
            self.job_failed(cancelled_message()).await;
        }
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read(ctx);
        self.sync_watch();
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "inspect" => {
                let (path, kind) = package_path(&args)?;
                self.start_inspection(path, kind);
            }
            "install" => {
                if self.busy() {
                    return Err(InvokeError::Failed(gettext(
                        "Another installation is in progress.",
                    )));
                }
                let (path, kind) = package_path(&args)?;
                let stamp = self.confirmed(&path)?;
                let trash = args
                    .get("trash_download")
                    .and_then(Value::as_bool)
                    .unwrap_or(self.trash_after_install);
                let name = file_name(&path);
                if kind == PackageKind::AppImage
                    && self.home.join("Applications").join(&name).exists()
                {
                    return Err(InvokeError::Failed(fill(
                        &gettext("{} is already in ~/Applications."),
                        &[&name],
                    )));
                }
                if kind == PackageKind::Deb && !self.env.packagekit {
                    return Err(InvokeError::Failed(gettext(
                        "The PackageKit service was not found.",
                    )));
                }
                self.start_job(path, kind, trash, stamp);
            }
            "cancel" => {
                self.cancel_job();
            }
            "request_install" => {
                let (path, _) = package_path(&args)?;
                self.desktop
                    .launcher
                    .install_package_window(&path)
                    .map_err(|e| {
                        InvokeError::Failed(fill(
                            &gettext("Could not open the install window: {}"),
                            &[&e],
                        ))
                    })?;
            }
            "refresh_env" => self.refresh_env(),
            "_inspected" => self.on_inspected(&args),
            "_pk" => self.on_pk(&args).await,
            "_appimage" => self.on_appimage(&args).await,
            "_download" => self.on_download(&args).await?,
            "_notify_action" => self.on_notify_action(&args),
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(Value::Object(self.state()))
    }

    fn state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("watch_downloads".into(), json!(self.watch_downloads));
        m.insert("downloads".into(), json!(self.downloads()));
        m.insert(
            "trash_after_install".into(),
            json!(self.trash_after_install),
        );
        m.insert(
            "env".into(),
            json!({
                "packagekit": self.env.packagekit,
                "unsquashfs": self.env.unsquashfs,
                "fuse2": self.env.fuse2,
                "userns_restricted": self.env.userns_restricted,
            }),
        );
        m.insert(
            "job".into(),
            self.job.as_ref().map_or(Value::Null, Job::to_json),
        );
        m.insert(
            "inspection".into(),
            self.inspection
                .as_ref()
                .map_or(Value::Null, Inspection::to_json),
        );
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::time::Instant;

    use ubikit_core::feature::SettingWrite;
    use ubikit_core::settings::{MemoryBackend, SettingsBackend};

    use crate::desktop::fake::FakeDesktop;
    use crate::desktop::RecordingPost;

    struct Bench {
        main: glib::MainContext,
        fake: Rc<FakeDesktop>,
        post: Rc<RecordingPost>,
        feature: PackageInstaller,
        settings: MemoryBackend,
        writes: RefCell<Vec<SettingWrite>>,
        root: PathBuf,
    }

    impl Bench {
        fn new(name: &str) -> Bench {
            let root =
                std::env::temp_dir().join(format!("ubikit-pi-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("Downloads")).unwrap();
            std::fs::create_dir_all(root.join("home")).unwrap();
            let fake = FakeDesktop::new();
            let post = Rc::new(RecordingPost::default());
            let feature = PackageInstaller::with_dirs(
                Rc::new(Desktop::fake(&fake)),
                post.clone(),
                Some(root.join("Downloads")),
                root.join("home"),
            );
            Bench {
                main: glib::MainContext::new(),
                fake,
                post,
                feature,
                settings: MemoryBackend::with_defaults(),
                writes: RefCell::new(Vec::new()),
                root,
            }
        }

        fn downloads(&self) -> PathBuf {
            self.root.join("Downloads")
        }

        fn home(&self) -> PathBuf {
            self.root.join("home")
        }

        fn start(&mut self) {
            let ctx = FeatureCtx {
                settings: &self.settings,
                writes: &self.writes,
            };
            self.main.block_on(self.feature.start(&ctx)).unwrap();
        }

        fn call(&mut self, action: &str, args: Value) -> Result<Value, InvokeError> {
            let ctx = FeatureCtx {
                settings: &self.settings,
                writes: &self.writes,
            };
            self.main.block_on(self.feature.invoke(&ctx, action, args))
        }

        /// Runs the main context until the feature posted something.
        fn posts(&mut self) -> Vec<(&'static str, Value)> {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                while self.main.iteration(false) {}
                let posts = self.post.take();
                if !posts.is_empty() {
                    return posts;
                }
                assert!(Instant::now() < deadline, "nothing was posted");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn deliver(&mut self, posts: Vec<(&'static str, Value)>) {
            for (action, args) in posts {
                self.call(action, args).unwrap();
            }
        }

        /// `inspect` answers at once; its result comes back as `_inspected`.
        fn inspect(&mut self, path: &Path) -> Value {
            let out = self.call("inspect", json!({"path": path})).unwrap();
            assert_eq!(out["inspection"]["status"], "running", "{out}");
            assert!(out.get("info").is_none(), "{out}");
            let id = out["inspection"]["id"].clone();
            loop {
                let posts = self.posts();
                self.deliver(posts);
                let inspection = Value::Object(self.feature.state())["inspection"].clone();
                if inspection["id"] == id && inspection["status"] != "running" {
                    return inspection;
                }
            }
        }

        fn job(&self) -> Value {
            Value::Object(self.feature.state())["job"].clone()
        }

        fn calls(&self, kind: &str) -> Vec<Value> {
            self.fake
                .calls()
                .into_iter()
                .filter(|c| c["call"] == kind)
                .collect()
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn script(name: &str, dir: &Path, extra: &[&str]) -> Option<PathBuf> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/packages")
            .join(name);
        let out = Command::new("bash")
            .arg(path)
            .arg(dir)
            .args(extra)
            .output()
            .unwrap();
        if out.status.code() == Some(77) {
            eprintln!("skipped: {name} needs a missing tool");
            return None;
        }
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Some(PathBuf::from(String::from_utf8(out.stdout).unwrap().trim()))
    }

    /// A leftover manual acceptance install makes the "same version" rule apply.
    fn test_pkg_installed() -> bool {
        Command::new("dpkg-query")
            .args(["-W", "-f", "${db:Status-Abbrev}", "ubikit-test-pkg"])
            .output()
            .is_ok_and(|o| o.status.success() && o.stdout.get(1) == Some(&b'i'))
    }

    fn with_main<T>(b: &mut Bench, f: impl FnOnce(&mut Bench) -> T) -> T {
        let main = b.main.clone();
        main.with_thread_default(|| f(b)).unwrap()
    }

    #[test]
    fn inspects_a_deb_with_dpkg_deb() {
        let mut b = Bench::new("inspect-deb");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            let inspection = b.inspect(&deb);
            assert_eq!(inspection["status"], "done");
            assert_eq!(inspection["path"], deb.to_str().unwrap());
            let info = &inspection["info"];
            assert_eq!(info["kind"], "deb");
            assert_eq!(info["package"], "ubikit-test-pkg");
            assert_eq!(info["version"], "1.0");
            assert_eq!(info["architecture"], "all");
            assert_eq!(info["maintainer"], "Ubikit Tests <tests@ubikit.invalid>");
            assert_eq!(info["size_kib"], 4);
            assert_eq!(info["summary"], "Ubikit test package");
            assert_eq!(info["arch_ok"], true);
            // A leftover manual acceptance install would make it "same".
            assert!(matches!(
                info["installed"].as_str(),
                Some("none") | Some("same")
            ));
            assert_eq!(info["installable"], info["installed"] != "same");
            let missing = b.call("inspect", json!({"path": b.root.join("nope.deb")}));
            assert!(matches!(missing, Err(InvokeError::InvalidArgs(_))));
            let text = b.root.join("notes.txt");
            std::fs::write(&text, b"x").unwrap();
            assert!(matches!(
                b.call("inspect", json!({"path": text})),
                Err(InvokeError::InvalidArgs(_))
            ));
        });
    }

    #[test]
    fn installs_a_deb_through_packagekit_and_trashes_the_download() {
        if test_pkg_installed() {
            return eprintln!(
                "skipped: ubikit-test-pkg is installed (sudo apt remove ubikit-test-pkg)"
            );
        }
        let mut b = Bench::new("install-deb");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            b.inspect(&deb);
            let out = b.call("install", json!({"path": deb})).unwrap();
            assert_eq!(out["job"]["phase"], "preparing");
            assert_eq!(out["job"]["kind"], "deb");
            let busy = b.call("install", json!({"path": deb}));
            assert_eq!(
                busy,
                Err(InvokeError::Failed(
                    "Another installation is in progress.".into()
                ))
            );
            let posts = b.posts();
            b.deliver(posts);
            let job = b.job();
            assert_eq!(job["phase"], "done");
            assert_eq!(job["percent"], 100);
            assert_eq!(job["version"], "1.0");
            assert_eq!(job["message"], "Installed: ubikit-test-pkg 1.0");
            let calls = b.fake.calls();
            let pk: Vec<&Value> = calls.iter().filter(|c| c["call"] == "pk_install").collect();
            assert_eq!(pk.len(), 1);
            assert_eq!(pk[0]["path"], deb.to_str().unwrap());
            assert_eq!(pk[0]["hints"][0], "interactive=true");
            assert!(pk[0]["hints"][1].as_str().unwrap().starts_with("locale="));
            assert!(calls
                .iter()
                .any(|c| c["call"] == "trash" && c["path"] == deb.to_str().unwrap()));
            assert!(calls
                .iter()
                .any(|c| c["call"] == "notify" && c["title"] == "Installed: ubikit-test-pkg 1.0"));
            // The finished job stays for 10 minutes, then goes.
            b.fake.advance_ms(600_000);
            let posts = b.post.take();
            b.deliver(posts);
            assert_eq!(b.job(), Value::Null);
        });
    }

    #[test]
    fn a_refused_password_changes_nothing() {
        if test_pkg_installed() {
            return eprintln!(
                "skipped: ubikit-test-pkg is installed (sudo apt remove ubikit-test-pkg)"
            );
        }
        let mut b = Bench::new("refused");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            b.fake
                .apply(&json!({"op": "desk_pk", "script": [
                    {"authorizing": true},
                    {"error": "not-authorized", "details": "Not authorized"},
                    {"finished": "failed"}
                ]}))
                .unwrap();
            b.inspect(&deb);
            b.call("install", json!({"path": deb})).unwrap();
            let posts = b.posts();
            b.deliver(posts);
            let job = b.job();
            assert_eq!(job["phase"], "failed");
            assert_eq!(
                job["message"],
                "Permission was not granted; nothing was changed."
            );
            let calls = b.fake.calls();
            assert!(!calls.iter().any(|c| c["call"] == "trash"));
            assert!(calls.iter().any(|c| c["call"] == "notify"
                && c["body"] == "Permission was not granted; nothing was changed."));
        });
    }

    const CANCELLED: &str = "The installation was cancelled; nothing was changed.";

    #[test]
    fn a_cancel_while_preparing_never_reaches_install_files() {
        if test_pkg_installed() {
            return eprintln!(
                "skipped: ubikit-test-pkg is installed (sudo apt remove ubikit-test-pkg)"
            );
        }
        let mut b = Bench::new("cancel-preparing");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            b.inspect(&deb);
            b.call("install", json!({"path": deb})).unwrap();
            assert_eq!(b.job()["phase"], "preparing");
            b.call("cancel", json!({})).unwrap();
            let posts = b.posts();
            b.deliver(posts);
            let job = b.job();
            assert_eq!(job["phase"], "failed");
            assert_eq!(job["message"], CANCELLED);
            let calls = b.fake.calls();
            assert!(
                !calls.iter().any(|c| c["call"] == "pk_install"),
                "{calls:?}"
            );
            assert!(!calls.iter().any(|c| c["call"] == "trash"));
            // Not busy any more.
            b.inspect(&deb);
            b.call("install", json!({"path": deb})).unwrap();
        });
    }

    #[test]
    fn stopping_while_preparing_never_reaches_install_files() {
        if test_pkg_installed() {
            return eprintln!(
                "skipped: ubikit-test-pkg is installed (sudo apt remove ubikit-test-pkg)"
            );
        }
        let mut b = Bench::new("stop-preparing");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            b.inspect(&deb);
            b.call("install", json!({"path": deb})).unwrap();
            b.main.block_on(b.feature.stop());
            // A stopped feature hears no posts: the job ends now.
            let job = b.job();
            assert_eq!(job["phase"], "failed");
            assert_eq!(job["message"], CANCELLED);
            // The install future ends on its own, without PackageKit.
            let posts = b.posts();
            assert!(
                posts
                    .iter()
                    .all(|(a, args)| *a == "_pk" && args["event"] == "cancelled"),
                "{posts:?}"
            );
            let calls = b.fake.calls();
            assert!(
                !calls.iter().any(|c| c["call"] == "pk_install"),
                "{calls:?}"
            );
            assert_eq!(calls.iter().filter(|c| c["call"] == "pk_cancel").count(), 1);
        });
    }

    #[test]
    fn a_cancelled_transaction_says_so() {
        if test_pkg_installed() {
            return eprintln!(
                "skipped: ubikit-test-pkg is installed (sudo apt remove ubikit-test-pkg)"
            );
        }
        let mut b = Bench::new("pk-cancelled");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            b.fake
                .apply(&json!({"op": "desk_pk", "script": [
                    {"authorizing": true},
                    {"error": "transaction-cancelled", "details": ""},
                    {"finished": "failed"}
                ]}))
                .unwrap();
            b.inspect(&deb);
            b.call("install", json!({"path": deb})).unwrap();
            let posts = b.posts();
            b.deliver(posts);
            assert_eq!(b.job()["message"], CANCELLED);
        });
    }

    #[test]
    fn packagekit_errors_keep_their_details() {
        if test_pkg_installed() {
            return eprintln!(
                "skipped: ubikit-test-pkg is installed (sudo apt remove ubikit-test-pkg)"
            );
        }
        let mut b = Bench::new("pk-error");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            b.fake
                .apply(&json!({"op": "desk_pk", "script": [
                    {"percent": 30}, {"error": "local-install-failed", "details": "dpkg was interrupted"},
                    {"finished": "failed"}
                ]}))
                .unwrap();
            b.inspect(&deb);
            b.call("install", json!({"path": deb, "trash_download": false}))
                .unwrap();
            let posts = b.posts();
            b.deliver(posts);
            assert_eq!(
                b.job()["message"],
                "Could not install: dpkg was interrupted"
            );
        });
    }

    #[test]
    fn without_packagekit_debs_cannot_be_installed() {
        let mut b = Bench::new("no-pk");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.fake
                .apply(&json!({"op": "desk_pk_available", "value": false}))
                .unwrap();
            b.start();
            let info = b.inspect(&deb)["info"].clone();
            assert_eq!(info["installable"], false);
            assert_eq!(info["reason"], "The PackageKit service was not found.");
            assert_eq!(
                b.call("install", json!({"path": deb})),
                Err(InvokeError::Failed(
                    "The PackageKit service was not found.".into()
                ))
            );
            assert_eq!(Value::Object(b.feature.state())["env"]["packagekit"], false);
        });
    }

    #[test]
    fn install_requests_open_the_window_and_cancel_reaches_packagekit() {
        let mut b = Bench::new("request");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            b.call("request_install", json!({"path": deb})).unwrap();
            assert_eq!(
                b.calls("install_package_window"),
                [json!({"call": "install_package_window", "path": deb.to_str().unwrap()})]
            );
            let zip = b.downloads().join("x.zip");
            std::fs::write(&zip, b"x").unwrap();
            assert!(matches!(
                b.call("request_install", json!({"path": zip})),
                Err(InvokeError::InvalidArgs(_))
            ));
            b.inspect(&deb);
            b.call("install", json!({"path": deb})).unwrap();
            b.call("cancel", json!({})).unwrap();
            assert_eq!(b.calls("pk_cancel").len(), 1);
        });
    }

    #[test]
    fn downloads_are_offered_once_when_stable() {
        let mut b = Bench::new("downloads");
        with_main(&mut b, |b| {
            b.start();
            assert_eq!(
                Value::Object(b.feature.state())["downloads"],
                b.downloads().to_str().unwrap()
            );
            let file = b.downloads().join("x_1.0_all.deb");
            std::fs::write(&file, b"0123456789").unwrap();
            b.call("_download", json!({"path": file})).unwrap();
            // The real watch may report the write too (no `check`); only the
            // stability check must wait for the timer.
            assert!(!b.post.take().iter().any(|(_, a)| a["check"] == true));
            b.fake.advance_ms(2000);
            let posts = b.post.take();
            assert_eq!(posts.len(), 1);
            assert_eq!(posts[0].0, "_download");
            b.deliver(posts);
            let notes = b.calls("notify");
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0]["title"], "Package downloaded");
            assert_eq!(notes[0]["body"], "x_1.0_all.deb — install it?");
            assert_eq!(
                notes[0]["actions"],
                json!([["install", "Install"], ["dismiss", "Ignore"]])
            );
            let id = notes[0]["id"].clone();
            b.call("_notify_action", json!({"id": id, "action": "install"}))
                .unwrap();
            assert_eq!(b.calls("install_package_window").len(), 1);
            // The same file again: asked once per session.
            b.call("_download", json!({"path": file})).unwrap();
            b.fake.advance_ms(2000);
            let posts = b.post.take();
            b.deliver(posts);
            assert!(b.calls("notify").is_empty());
            // Settings off: no watch, and nothing pending.
            b.settings
                .set(
                    &schema_id(ID),
                    PI_WATCH_DOWNLOADS,
                    ubikit_core::settings::SettingValue::Bool(false),
                )
                .unwrap();
            let ctx = FeatureCtx {
                settings: &b.settings,
                writes: &b.writes,
            };
            b.main.block_on(b.feature.settings_changed(&ctx));
            assert_eq!(Value::Object(b.feature.state())["watch_downloads"], false);
        });
    }

    #[test]
    fn a_growing_download_waits_and_an_empty_one_is_ignored() {
        let mut b = Bench::new("growing");
        with_main(&mut b, |b| {
            b.start();
            let file = b.downloads().join("big.AppImage");
            std::fs::write(&file, b"1").unwrap();
            b.call("_download", json!({"path": file})).unwrap();
            std::fs::write(&file, b"12").unwrap();
            b.fake.advance_ms(2000);
            let posts = b.post.take();
            b.deliver(posts);
            assert!(b.calls("notify").is_empty(), "still growing");
            b.fake.advance_ms(2000);
            let posts = b.post.take();
            b.deliver(posts);
            assert_eq!(b.calls("notify").len(), 1);
            let empty = b.downloads().join("empty.deb");
            std::fs::write(&empty, b"").unwrap();
            b.call("_download", json!({"path": empty})).unwrap();
            b.fake.advance_ms(2000);
            let posts = b.post.take();
            b.deliver(posts);
            assert!(b.calls("notify").is_empty());
        });
    }

    #[test]
    fn installs_an_appimage_and_offers_to_open_it() {
        let mut b = Bench::new("appimage");
        let Some(image) = script("make-test-appimage.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            let info = b.inspect(&image)["info"].clone();
            assert_eq!(info["name"], "Ubikit Test");
            assert_eq!(info["fuse2"], false);
            let out = b.call("install", json!({"path": image})).unwrap();
            assert_eq!(out["job"]["phase"], "installing");
            let posts = b.posts();
            b.deliver(posts);
            let job = b.job();
            assert_eq!(job["phase"], "done");
            assert_eq!(job["name"], "Ubikit Test");
            assert_eq!(job["message"], "Installed: Ubikit Test");
            let desktop = b
                .home()
                .join(".local/share/applications/ubikit-appimage-test.desktop");
            assert_eq!(job["desktop_file"], desktop.to_str().unwrap());
            let target = b.home().join("Applications/Test.AppImage");
            assert_eq!(
                std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
                0o755
            );
            let calls = b.fake.calls();
            assert!(
                !calls.iter().any(|c| c["call"] == "trash"),
                "AppImages are moved, not trashed"
            );
            let note = calls.iter().find(|c| c["call"] == "notify").unwrap();
            assert_eq!(note["actions"], json!([["open", "Open"]]));
            b.call(
                "_notify_action",
                json!({"id": note["id"], "action": "open"}),
            )
            .unwrap();
            assert_eq!(
                b.calls("launch_desktop_file"),
                [json!({"call": "launch_desktop_file", "path": desktop.to_str().unwrap()})]
            );
            let again = script("make-test-appimage.sh", &b.root.join("again"), &[]).unwrap();
            b.inspect(&again);
            assert_eq!(
                b.call("install", json!({"path": again})),
                Err(InvokeError::Failed(
                    "Test.AppImage is already in ~/Applications.".into()
                ))
            );
        });
    }

    const CHECK_FIRST: &str = "Check the file in the install window first.";
    const CHANGED: &str = "The file changed after it was checked. Open it again to confirm.";

    fn append(path: &Path) {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        f.write_all(b"x").unwrap();
    }

    #[test]
    fn inspect_answers_before_its_tools_finish() {
        let mut b = Bench::new("inspect-async");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            let out = b.call("inspect", json!({"path": deb})).unwrap();
            assert_eq!(out["inspection"]["status"], "running");
            // Other actions are answered while the tools run.
            let env = b.call("refresh_env", json!({})).unwrap();
            assert_eq!(env["inspection"]["status"], "running");
            let posts = b.posts();
            assert!(posts.iter().all(|(a, _)| *a == "_inspected"), "{posts:?}");
            // A newer inspection makes the older result stale.
            let newer = b.call("inspect", json!({"path": deb})).unwrap();
            b.deliver(posts);
            let state = Value::Object(b.feature.state());
            assert_eq!(state["inspection"]["id"], newer["inspection"]["id"]);
            assert_eq!(state["inspection"]["status"], "running");
            // Errors come back the same way.
            std::fs::write(&deb, b"not a deb").unwrap();
            let failed = b.inspect(&deb);
            assert_eq!(failed["status"], "failed");
            assert_eq!(failed["error"], "This is not a valid .deb package.");
            assert_eq!(failed["info"], Value::Null);
        });
    }

    #[test]
    fn stopping_ends_an_open_inspection() {
        let mut b = Bench::new("inspect-stop");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            b.call("inspect", json!({"path": deb})).unwrap();
            b.main.block_on(b.feature.stop());
            let inspection = Value::Object(b.feature.state())["inspection"].clone();
            assert_eq!(inspection["status"], "failed");
            assert_eq!(inspection["error"], "The file could not be checked.");
            // Its late answer changes nothing.
            let posts = b.posts();
            b.deliver(posts);
            assert_eq!(
                Value::Object(b.feature.state())["inspection"]["status"],
                "failed"
            );
        });
    }

    #[test]
    fn install_takes_only_the_file_that_was_checked() {
        if test_pkg_installed() {
            return eprintln!(
                "skipped: ubikit-test-pkg is installed (sudo apt remove ubikit-test-pkg)"
            );
        }
        let mut b = Bench::new("bound");
        let Some(deb) = script("make-test-deb.sh", &b.downloads(), &[]) else {
            return;
        };
        let Some(image) = script("make-test-appimage.sh", &b.downloads(), &[]) else {
            return;
        };
        with_main(&mut b, |b| {
            b.start();
            for path in [&deb, &image] {
                assert_eq!(
                    b.call("install", json!({"path": path})),
                    Err(InvokeError::Failed(CHECK_FIRST.into()))
                );
                assert_eq!(b.inspect(path)["status"], "done");
                append(path);
                assert_eq!(
                    b.call("install", json!({"path": path})),
                    Err(InvokeError::Failed(CHANGED.into()))
                );
            }
            // Checking one file does not confirm another.
            b.inspect(&deb);
            assert_eq!(
                b.call("install", json!({"path": image})),
                Err(InvokeError::Failed(CHECK_FIRST.into()))
            );
            let calls = b.fake.calls();
            assert!(
                !calls.iter().any(|c| c["call"] == "pk_install"),
                "{calls:?}"
            );
            assert!(image.exists());
            assert!(!b.home().join("Applications").exists());
        });
    }

    #[test]
    fn env_follows_the_probe() {
        let mut b = Bench::new("env");
        with_main(&mut b, |b| {
            b.start();
            let env = Value::Object(b.feature.state())["env"].clone();
            assert_eq!(
                env,
                json!({"packagekit": true, "unsquashfs": true, "fuse2": false, "userns_restricted": true})
            );
            b.fake
                .apply(&json!({"op": "desk_env", "fuse2": true}))
                .unwrap();
            let out = b.call("refresh_env", json!({})).unwrap();
            assert_eq!(out["env"]["fuse2"], true);
        });
    }
}

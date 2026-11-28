// SPDX-License-Identifier: GPL-3.0-or-later
//! Real desktop ports: the wall clock, launchers, activation of Ubikit's own
//! apps and environment probes. Session events, GNOME keybindings,
//! PackageKit, the Trash and the file chooser preference live in
//! `screensaver`, `keybindings`, `packagekit`, `trash` and `filechooser`.
//! `Unavailable` stands in for the process signal, systemd unit, app
//! source, package backend, tool and system file ports until their real
//! sides land: no backend is there, so every feature hides it (D19).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use gio::prelude::*;

use super::{
    AppActivator, AppFile, AppSource, Apt, Delivery, DesktopLauncher, EnvProbe, Flatpaks, PkEvent,
    PkFailure, PkQuery, PkReply, PkWrite, ServiceUnit, Sig, Signals, SnapError, SnapReply, Snaps,
    SocketUnit, SysFile, SysFiles, SysGlob, Tool, Tools, UnitBus, UnitError, Units, WallClock,
    WatchHandle,
};
use serde_json::Value;
use ubikit_core::packages::flatpak::FlatpakCmd;
use ubikit_core::procs_kill::Identity;

pub struct SystemClock;

impl WallClock for SystemClock {
    fn now(&self) -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }
}

pub struct GioLauncher;

impl DesktopLauncher for GioLauncher {
    fn install_package_window(&self, path: &Path) -> Result<(), String> {
        crate::launcher::install_package_window(path).map_err(|e| e.to_string())
    }

    fn trash(&self, path: &Path) -> Result<(), String> {
        gio::File::for_path(path)
            .trash(None::<&gio::Cancellable>)
            .map_err(|e| e.to_string())
    }

    /// gio 0.22 moved `DesktopAppInfo` to the separate gio-unix crate, so the
    /// file is checked with `glib::KeyFile` and started by `gio launch`
    /// (libglib2.0-bin, which gnome-shell depends on) in the app's own
    /// systemd scope, so restarting ubikitd.service leaves the app running.
    fn launch_desktop_file(&self, path: &Path) -> Result<(), String> {
        let invalid = || format!("{} is not a valid desktop file", path.display());
        let entry = glib::KeyFile::new();
        entry
            .load_from_file(path, glib::KeyFileFlags::NONE)
            .map_err(|_| invalid())?;
        let application =
            entry.string("Desktop Entry", "Type").ok().as_deref() == Some("Application");
        if !application || entry.string("Desktop Entry", "Exec").is_err() {
            return Err(invalid());
        }
        let (args, app_id) = gio_launch(path)?;
        crate::launcher::spawn_scoped(Path::new("gio"), &args, Some(&app_id))
            .map_err(|e| e.to_string())
    }

    fn open_settings(&self, page: &str) -> Result<(), String> {
        crate::launcher::open_settings(page).map_err(|e| e.to_string())
    }

    fn spawn_app(&self, program: &str, args: &[&str]) -> Result<(), String> {
        let path = glib::find_program_in_path(program)
            .ok_or_else(|| format!("{program} is not installed"))?;
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        crate::launcher::spawn_scoped(&path, &args, None).map_err(|e| e.to_string())
    }
}

/// `gio launch <path>` arguments and the desktop file id (its file name
/// without `.desktop`) that names the app's scope.
fn gio_launch(path: &Path) -> Result<(Vec<String>, String), String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("{} is not a UTF-8 path", path.display()))?;
    let app_id = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_string();
    Ok((vec!["launch".to_string(), text.to_string()], app_id))
}

/// The object path GApplication exports `app_id` at: "/" + the id with dots
/// turned into slashes (and dashes into underscores, as GLib does).
pub fn app_object_path(app_id: &str) -> String {
    format!("/{}", app_id.replace('.', "/").replace('-', "_"))
}

/// D-Bus-activates Ubikit's own apps (ubikit-shelf, ubikit-scratchpad)
/// through org.freedesktop.Application.
pub struct ZbusAppActivator {
    conn: zbus::Connection,
}

impl ZbusAppActivator {
    pub fn new(conn: zbus::Connection) -> Self {
        ZbusAppActivator { conn }
    }
}

#[async_trait(?Send)]
impl AppActivator for ZbusAppActivator {
    async fn activate(
        &self,
        app_id: &str,
        action: &str,
        param: Option<(String, i32, i32)>,
    ) -> Result<(), String> {
        use zbus::zvariant::{Structure, Value};
        let params: Vec<Value<'_>> = match &param {
            Some((reason, x, y)) => vec![Value::from(Structure::from((reason.as_str(), *x, *y)))],
            None => Vec::new(),
        };
        let platform: HashMap<&str, Value<'_>> = HashMap::new();
        self.conn
            .call_method(
                Some(app_id),
                app_object_path(app_id).as_str(),
                Some("org.freedesktop.Application"),
                "ActivateAction",
                &(action, params, platform),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    async fn quit(&self, app_id: &str) -> Result<bool, String> {
        use zbus::proxy::{CacheProperties, MethodFlags};
        use zbus::zvariant::Value;
        let text = |e: zbus::Error| e.to_string();
        let name = zbus::names::BusName::try_from(app_id)
            .map_err(|e| e.to_string())?
            .into_owned();
        let bus = zbus::fdo::DBusProxy::new(&self.conn).await.map_err(text)?;
        if !has_owner(&bus, &name).await {
            return Ok(false);
        }
        let app = zbus::proxy::Builder::<zbus::Proxy<'_>>::new(&self.conn)
            .destination(name.clone())
            .map_err(text)?
            .path(app_object_path(app_id))
            .map_err(text)?
            .interface("org.freedesktop.Application")
            .map_err(text)?
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(text)?;
        let platform: HashMap<&str, Value<'_>> = HashMap::new();
        // NoAutoStart: an app that left in the meantime is not started again.
        app.call_with_flags::<_, _, ()>(
            "ActivateAction",
            MethodFlags::NoAutoStart.into(),
            &("quit", Vec::<Value<'_>>::new(), platform),
        )
        .await
        .map_err(text)?;
        for _ in 0..APP_QUIT_WAIT_MS / APP_QUIT_POLL_MS {
            glib::timeout_future(std::time::Duration::from_millis(APP_QUIT_POLL_MS)).await;
            if !has_owner(&bus, &name).await {
                return Ok(true);
            }
        }
        Err(format!(
            "{app_id} did not quit within {APP_QUIT_WAIT_MS} ms"
        ))
    }
}

async fn has_owner(bus: &zbus::fdo::DBusProxy<'_>, name: &zbus::names::BusName<'static>) -> bool {
    bus.name_has_owner(name.clone()).await.unwrap_or(false)
}

/// How long `quit` waits for an app to leave the bus: more than the 3 s the
/// scratchpad gives its last saves.
const APP_QUIT_WAIT_MS: u64 = 5000;
const APP_QUIT_POLL_MS: u64 = 100;

/// The unit ubikitd runs as (data/ubikitd.service.in).
pub const UNIT_NAME: &str = "ubikitd.service";

/// The systemd user manager on the session bus.
pub struct SystemdUnit {
    conn: zbus::Connection,
}

impl SystemdUnit {
    pub fn new(conn: zbus::Connection) -> Self {
        SystemdUnit { conn }
    }

    async fn proxy(&self, path: &str, interface: &str) -> Result<zbus::Proxy<'static>, String> {
        use zbus::proxy::CacheProperties;
        let text = |e: zbus::Error| e.to_string();
        zbus::proxy::Builder::<zbus::Proxy<'static>>::new(&self.conn)
            .destination("org.freedesktop.systemd1")
            .map_err(text)?
            .path(path.to_string())
            .map_err(text)?
            .interface(interface.to_string())
            .map_err(text)?
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(text)
    }
}

#[async_trait(?Send)]
impl ServiceUnit for SystemdUnit {
    async fn stop_own_unit(&self) -> Result<bool, String> {
        use zbus::proxy::MethodFlags;
        use zbus::zvariant::OwnedObjectPath;
        let text = |e: zbus::Error| e.to_string();
        let manager = self
            .proxy(
                "/org/freedesktop/systemd1",
                "org.freedesktop.systemd1.Manager",
            )
            .await?;
        // NoAutoStart: a bus without a systemd user manager (the tests'
        // private bus) must not try to start one.
        let path: Option<OwnedObjectPath> = manager
            .call_with_flags(
                "GetUnitByPID",
                MethodFlags::NoAutoStart.into(),
                &(std::process::id(),),
            )
            .await
            .map_err(text)?;
        let Some(path) = path else {
            return Ok(false);
        };
        // Started by hand the process is in a scope or another unit: only
        // ever stop ubikitd.service itself.
        let unit = self
            .proxy(path.as_str(), "org.freedesktop.systemd1.Unit")
            .await?;
        let id: String = unit.get_property("Id").await.map_err(text)?;
        if id != UNIT_NAME {
            return Ok(false);
        }
        manager
            .call_with_flags::<_, _, OwnedObjectPath>(
                "StopUnit",
                MethodFlags::NoAutoStart.into(),
                &(UNIT_NAME, "replace"),
            )
            .await
            .map_err(text)?;
        Ok(true)
    }
}

/// Probes under `root` ("/" in the service; a temporary tree in tests).
pub struct RealEnv {
    root: PathBuf,
}

impl RealEnv {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        RealEnv { root: root.into() }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path.trim_start_matches('/'))
    }

    /// Whether `prefix/<any directory>/suffix` exists (one `*` level).
    fn any_dir_has(&self, prefix: &str, suffix: &str) -> bool {
        let Ok(dirs) = std::fs::read_dir(self.at(prefix)) else {
            return false;
        };
        dirs.flatten().any(|d| d.path().join(suffix).exists())
    }
}

impl EnvProbe for RealEnv {
    fn packagekit(&self) -> bool {
        self.at("/usr/share/dbus-1/system-services/org.freedesktop.PackageKit.service")
            .exists()
    }

    fn unsquashfs(&self) -> bool {
        let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
        path.split(':')
            .filter(|d| !d.is_empty())
            .any(|d| self.at(d).join("unsquashfs").is_file())
    }

    fn fuse2(&self) -> bool {
        self.any_dir_has("/usr/lib", "libfuse.so.2")
            || self.any_dir_has("/lib", "libfuse.so.2")
            || self.at("/usr/lib/libfuse.so.2").exists()
    }

    fn userns_restricted(&self) -> bool {
        std::fs::read_to_string(self.at("/proc/sys/kernel/apparmor_restrict_unprivileged_userns"))
            .is_ok_and(|v| v.trim() == "1")
    }

    fn python_nautilus(&self) -> bool {
        self.any_dir_has("/usr/lib", "nautilus/extensions-4/libnautilus-python.so")
    }

    fn system_monitor(&self) -> bool {
        glib::find_program_in_path("gnome-system-monitor").is_some()
    }
}

/// The error of every `Unavailable` call.
#[cfg_attr(not(test), allow(dead_code))] // used by Task 12
const NOT_YET: &str = "not available yet";

/// Stands in for the real systemd units (Task 11), app source (Task 15),
/// apt, tools and system files (Task 21), snapd (Task 23) and Flatpak
/// (Task 24): every call fails, nothing is alive, available or found. (The
/// daemon signals through `signals::PidfdSignals`; this `Signals` stays for
/// its test.)
pub struct Unavailable;

impl Signals for Unavailable {
    fn send(&self, _id: Identity, _sig: Sig) -> Delivery {
        Delivery::Failed(NOT_YET.into())
    }

    fn alive(&self, _id: Identity) -> bool {
        false
    }
}

#[async_trait(?Send)]
impl Units for Unavailable {
    async fn kill_unit(&self, _unit: &str, _signal: i32) -> Result<(), String> {
        Err(NOT_YET.into())
    }

    async fn stop_unit(&self, _bus: UnitBus, _unit: &str) -> Result<(), UnitError> {
        Err(UnitError::Failed(NOT_YET.into()))
    }

    async fn scopes(&self) -> Result<Vec<(String, String)>, String> {
        Err(NOT_YET.into())
    }

    async fn active_state(&self, _bus: UnitBus, _unit: &str) -> Result<Option<String>, String> {
        Err(NOT_YET.into())
    }

    async fn system_sockets(&self) -> Result<Vec<SocketUnit>, String> {
        Err(NOT_YET.into())
    }

    async fn disable_user_unit(&self, _unit: &str) -> Result<(), String> {
        Err(NOT_YET.into())
    }

    fn watch_removed(&self, _sink: std::rc::Rc<dyn Fn(String)>) -> WatchHandle {
        WatchHandle::none()
    }
}

#[async_trait(?Send)]
impl AppSource for Unavailable {
    async fn scan(&self) -> Vec<AppFile> {
        Vec::new()
    }

    fn watch(&self, _sink: std::rc::Rc<dyn Fn()>) -> WatchHandle {
        WatchHandle::none()
    }
}

#[cfg_attr(not(test), allow(dead_code))] // used by Task 25
fn pk_not_yet() -> PkFailure {
    PkFailure {
        code: "not-available".into(),
        details: NOT_YET.into(),
    }
}

#[cfg_attr(not(test), allow(dead_code))] // used by Task 26
fn snap_not_yet() -> SnapError {
    SnapError {
        status: 0,
        kind: None,
        message: NOT_YET.into(),
    }
}

#[async_trait(?Send)]
impl Apt for Unavailable {
    async fn available(&self) -> bool {
        false
    }

    async fn query(&self, _q: PkQuery) -> Result<PkReply, PkFailure> {
        Err(pk_not_yet())
    }

    async fn write(
        &self,
        _w: PkWrite,
        _simulate: bool,
        _events: std::rc::Rc<dyn Fn(PkEvent)>,
    ) -> Result<(), PkFailure> {
        Err(pk_not_yet())
    }

    fn cancel(&self) {}
}

#[async_trait(?Send)]
impl Snaps for Unavailable {
    async fn available(&self) -> bool {
        false
    }

    async fn get(&self, _path_and_query: &str, _store: bool) -> Result<Value, SnapError> {
        Err(snap_not_yet())
    }

    async fn post(&self, _path: &str, _body: Value) -> Result<SnapReply, SnapError> {
        Err(snap_not_yet())
    }

    async fn change(&self, _id: &str) -> Result<Value, SnapError> {
        Err(snap_not_yet())
    }
}

#[async_trait(?Send)]
impl Flatpaks for Unavailable {
    fn available(&self) -> bool {
        false
    }

    fn probe(&self) -> bool {
        false
    }

    async fn run(
        &self,
        _cmd: FlatpakCmd,
        _lines: Option<std::rc::Rc<dyn Fn(String)>>,
    ) -> Result<String, String> {
        Err(NOT_YET.into())
    }

    fn cancel(&self) {}
}

#[async_trait(?Send)]
impl Tools for Unavailable {
    async fn run(&self, _tool: &Tool) -> Result<String, String> {
        Err(NOT_YET.into())
    }
}

impl SysFiles for Unavailable {
    fn read(&self, _f: SysFile) -> Option<String> {
        None
    }

    fn exists(&self, _f: SysFile) -> bool {
        false
    }

    fn glob_size(&self, _g: SysGlob) -> Option<(u64, u32)> {
        None
    }

    fn watch_timezone(&self, _sink: std::rc::Rc<dyn Fn()>) -> WatchHandle {
        WatchHandle::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ubikit-env-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn touch(root: &Path, path: &str, text: &str) {
        let p = root.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn an_empty_root_has_nothing() {
        let env = RealEnv::new(tree("empty"));
        assert!(!env.packagekit());
        assert!(!env.fuse2());
        assert!(!env.userns_restricted());
        assert!(!env.python_nautilus());
    }

    #[test]
    fn probes_read_the_tree() {
        let root = tree("full");
        touch(
            &root,
            "usr/share/dbus-1/system-services/org.freedesktop.PackageKit.service",
            "",
        );
        touch(&root, "usr/lib/x86_64-linux-gnu/libfuse.so.2", "");
        touch(
            &root,
            "proc/sys/kernel/apparmor_restrict_unprivileged_userns",
            "1\n",
        );
        touch(
            &root,
            "usr/lib/x86_64-linux-gnu/nautilus/extensions-4/libnautilus-python.so",
            "",
        );
        let env = RealEnv::new(&root);
        assert!(env.packagekit());
        assert!(env.fuse2());
        assert!(env.userns_restricted());
        assert!(env.python_nautilus());
        touch(
            &root,
            "proc/sys/kernel/apparmor_restrict_unprivileged_userns",
            "0\n",
        );
        assert!(!env.userns_restricted());
    }

    #[test]
    fn only_application_desktop_files_are_launched() {
        let root = tree("launch");
        touch(
            &root,
            "link.desktop",
            "[Desktop Entry]\nType=Link\nURL=file:///\n",
        );
        assert!(GioLauncher
            .launch_desktop_file(&root.join("missing.desktop"))
            .is_err());
        assert!(GioLauncher
            .launch_desktop_file(&root.join("link.desktop"))
            .is_err());
    }

    #[test]
    fn desktop_files_open_through_gio_launch() {
        assert_eq!(
            gio_launch(Path::new("/h/ubikit-appimage-x.desktop")).unwrap(),
            (
                vec![
                    "launch".to_string(),
                    "/h/ubikit-appimage-x.desktop".to_string()
                ],
                "ubikit-appimage-x".to_string()
            )
        );
    }

    #[test]
    fn app_object_paths_follow_the_app_id() {
        assert_eq!(
            app_object_path("io.github.furkan.Ubikit.Scratchpad"),
            "/io/github/furkan/Ubikit/Scratchpad"
        );
    }

    #[test]
    fn unavailable_ports_refuse_everything() {
        use futures_executor::block_on;
        // Nothing is ever signalled; the identity is made up.
        let id = Identity {
            pid: 4242,
            start: 1,
        };
        assert_eq!(
            Unavailable.send(id, Sig::Term),
            Delivery::Failed(NOT_YET.into())
        );
        assert!(!Unavailable.alive(id));
        assert_eq!(
            block_on(Unavailable.kill_unit("app-x.scope", 15)),
            Err(NOT_YET.into())
        );
        assert_eq!(
            block_on(Unavailable.stop_unit(UnitBus::System, "cups.socket")),
            Err(UnitError::Failed(NOT_YET.into()))
        );
        assert!(block_on(Unavailable.scopes()).is_err());
        assert!(block_on(Unavailable.active_state(UnitBus::User, "x.service")).is_err());
        assert!(block_on(Unavailable.system_sockets()).is_err());
        assert!(block_on(Unavailable.disable_user_unit("x.service")).is_err());
        drop(Unavailable.watch_removed(std::rc::Rc::new(|_| {})));
        assert!(block_on(Unavailable.scan()).is_empty());
        drop(AppSource::watch(&Unavailable, std::rc::Rc::new(|| {})));
        // No package backend, tool or system file: nothing real is called.
        assert!(!block_on(Apt::available(&Unavailable)));
        assert_eq!(
            block_on(Unavailable.query(PkQuery::Packages(0))),
            Err(pk_not_yet())
        );
        assert_eq!(
            block_on(Unavailable.write(PkWrite::RefreshCache, true, std::rc::Rc::new(|_| {}))),
            Err(pk_not_yet())
        );
        Apt::cancel(&Unavailable);
        assert!(!block_on(Snaps::available(&Unavailable)));
        assert_eq!(
            block_on(Unavailable.get("/v2/snaps", false)),
            Err(snap_not_yet())
        );
        assert!(block_on(Unavailable.post("/v2/snaps", Value::Null)).is_err());
        assert!(block_on(Unavailable.change("1")).is_err());
        assert!(!Flatpaks::available(&Unavailable) && !Unavailable.probe());
        assert!(block_on(Flatpaks::run(&Unavailable, FlatpakCmd::ListApps, None)).is_err());
        Flatpaks::cancel(&Unavailable);
        assert!(block_on(Tools::run(&Unavailable, &Tool::AptConfigDump)).is_err());
        assert_eq!(Unavailable.read(SysFile::Passwd), None);
        assert!(!Unavailable.exists(SysFile::RebootRequired));
        assert_eq!(Unavailable.glob_size(SysGlob::Crash), None);
        drop(Unavailable.watch_timezone(std::rc::Rc::new(|| {})));
    }

    #[test]
    fn the_system_clock_is_after_2025() {
        assert!(SystemClock.now() > 1_735_689_600.0);
    }
}

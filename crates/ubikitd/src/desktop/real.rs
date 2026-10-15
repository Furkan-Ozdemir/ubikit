// SPDX-License-Identifier: GPL-3.0-or-later
//! Real desktop ports. Session events, GNOME keybindings and PackageKit are
//! "unavailable" here until Tasks 7 and 19 add them (Task 22 wires them).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use gio::prelude::*;

use super::{
    DesktopLauncher, EnvProbe, ForeignKeybindings, PackageKit, PkEvent, SessionEvent,
    SessionEvents, SessionWants, ShelfApp, WallClock, WatchHandle,
};

pub const SHELF_BUS_NAME: &str = "io.github.furkan.Ubikit.Shelf";
pub const SHELF_PATH: &str = "/io/github/furkan/Ubikit/Shelf";

pub struct SystemClock;

impl WallClock for SystemClock {
    fn now(&self) -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }
}

pub struct UnavailableSession;

impl SessionEvents for UnavailableSession {
    fn watch(&self, _wants: SessionWants, _sink: Rc<dyn Fn(SessionEvent)>) -> WatchHandle {
        WatchHandle::none()
    }
}

pub struct UnavailableKeybindings;

impl ForeignKeybindings for UnavailableKeybindings {
    fn get(&self) -> Result<Vec<String>, String> {
        Err("GNOME keybindings are not available".into())
    }

    fn set(&self, _value: &[String]) -> Result<(), String> {
        Err("GNOME keybindings are not available".into())
    }
}

pub struct UnavailablePackageKit;

#[async_trait(?Send)]
impl PackageKit for UnavailablePackageKit {
    async fn available(&self) -> bool {
        false
    }

    async fn install_file(
        &self,
        _path: &Path,
        _hints: &[String],
        _events: Rc<dyn Fn(PkEvent)>,
    ) -> Result<(), String> {
        Err("PackageKit is not available".into())
    }

    fn cancel(&self) {}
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

/// D-Bus-activates ubikit-shelf through org.freedesktop.Application.
pub struct ZbusShelfApp {
    conn: zbus::Connection,
}

impl ZbusShelfApp {
    pub fn new(conn: zbus::Connection) -> Self {
        ZbusShelfApp { conn }
    }
}

#[async_trait(?Send)]
impl ShelfApp for ZbusShelfApp {
    async fn activate(
        &self,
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
                Some(SHELF_BUS_NAME),
                SHELF_PATH,
                Some("org.freedesktop.Application"),
                "ActivateAction",
                &(action, params, platform),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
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
    fn the_system_clock_is_after_2025() {
        assert!(SystemClock.now() > 1_735_689_600.0);
    }
}

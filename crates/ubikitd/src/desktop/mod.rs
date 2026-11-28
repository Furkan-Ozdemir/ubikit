// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop ports of the Phase 5 and Phase 6 features (spec §5.4, §15.8, D36):
//! the wall clock, session events (logind, ScreenSaver, Mutter), GNOME's
//! toggle-message-tray, PackageKit, notifications with actions, launchers,
//! the Trash, the GTK file chooser `show-hidden` preference, activation of
//! Ubikit's own apps (ubikit-shelf, ubikit-scratchpad; D20), environment
//! probes and, for app management (Phase 8 §5.4, §6.4, §6.5), process
//! signals, systemd units and the desktop app source.
//! `UBIKIT_DESKTOP_FAKE=1` swaps all of them for `fake::FakeDesktop`, which
//! the Testing object drives.

pub mod fake;
pub mod filechooser;
pub mod images;
pub mod keybindings;
pub mod logind;
pub mod packagekit;
pub mod real;
pub mod screensaver;
pub mod spool;
pub mod trash;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ubikit_core::apps::desktop::DesktopKeys;
use ubikit_core::procs_kill::Identity;

use crate::app::Msg;
use crate::metrics::{GlibTicker, Ticker};
use fake::FakeDesktop;

pub const SHELF_APP_ID: &str = "io.github.furkan.Ubikit.Shelf";
pub const SCRATCHPAD_APP_ID: &str = "io.github.furkan.Ubikit.Scratchpad";

/// UNIX time in seconds (fractional). Auto-clear uses it so a delay that
/// passed while the machine slept is noticed on wake-up (§7.7).
pub trait WallClock {
    fn now(&self) -> f64;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    Sleep,
    Resume,
    Lock,
    Unlock,
    ScreenOff,
    ScreenOn,
}

impl SessionEvent {
    pub const ALL: [SessionEvent; 6] = [
        SessionEvent::Sleep,
        SessionEvent::Resume,
        SessionEvent::Lock,
        SessionEvent::Unlock,
        SessionEvent::ScreenOff,
        SessionEvent::ScreenOn,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SessionEvent::Sleep => "sleep",
            SessionEvent::Resume => "resume",
            SessionEvent::Lock => "lock",
            SessionEvent::Unlock => "unlock",
            SessionEvent::ScreenOff => "screen_off",
            SessionEvent::ScreenOn => "screen_on",
        }
    }

    pub fn parse(s: &str) -> Option<SessionEvent> {
        Self::ALL.into_iter().find(|e| e.as_str() == s)
    }

    /// Whether a watcher that asked for `wants` hears this event.
    pub fn wanted_by(self, wants: SessionWants) -> bool {
        match self {
            SessionEvent::Sleep | SessionEvent::Resume => wants.sleep,
            SessionEvent::Lock | SessionEvent::Unlock => wants.lock,
            SessionEvent::ScreenOff | SessionEvent::ScreenOn => wants.screen,
        }
    }
}

/// Which system signals a watcher needs; connections exist only for these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionWants {
    /// logind PrepareForSleep (sleep and resume).
    pub sleep: bool,
    /// org.gnome.ScreenSaver ActiveChanged.
    pub lock: bool,
    /// Mutter PowerSaveMode.
    pub screen: bool,
}

impl SessionWants {
    pub fn any(self) -> bool {
        self.sleep || self.lock || self.screen
    }
}

pub trait SessionEvents {
    fn watch(&self, wants: SessionWants, sink: Rc<dyn Fn(SessionEvent)>) -> WatchHandle;
}

/// `org.gnome.shell.keybindings toggle-message-tray`, the daemon's only
/// write to a GNOME schema (§7.8).
pub trait ForeignKeybindings {
    fn get(&self) -> Result<Vec<String>, String>;
    fn set(&self, value: &[String]) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum PkEvent {
    Percentage(u32),
    Authorizing,
    Error { code: String, details: String },
    Finished { success: bool },
}

#[async_trait(?Send)]
pub trait PackageKit {
    async fn install_file(
        &self,
        path: &Path,
        hints: &[String],
        events: Rc<dyn Fn(PkEvent)>,
    ) -> Result<(), String>;
    fn cancel(&self);
}

#[async_trait(?Send)]
pub trait ActionNotifier {
    /// Shows a notification with `(action id, label)` buttons; returns its id.
    async fn notify_actions(
        &self,
        title: &str,
        body: &str,
        actions: &[(&str, &str)],
    ) -> Result<u32, String>;
    /// `sink(notification id, action id)` for every invoked action, until the
    /// handle drops.
    fn on_action(&self, sink: Rc<dyn Fn(u32, String)>) -> WatchHandle;
}

pub trait DesktopLauncher {
    /// `ubikit-settings --install-package=<path>`.
    fn install_package_window(&self, path: &Path) -> Result<(), String>;
    fn trash(&self, path: &Path) -> Result<(), String>;
    fn launch_desktop_file(&self, path: &Path) -> Result<(), String>;
    /// `ubikit-settings --page=<page>`.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 26
    fn open_settings(&self, page: &str) -> Result<(), String>;
    /// Starts `program` (looked up in `PATH`) with `args` in its own scope.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn spawn_app(&self, program: &str, args: &[&str]) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrashError {
    Unavailable,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrashEmptied {
    pub removed: u32,
    pub failed: u32,
}

#[async_trait(?Send)]
pub trait Trash {
    /// `trash::item-count` of trash:/// (every mounted volume's trash).
    async fn item_count(&self) -> Result<u64, TrashError>;
    /// Deletes each top-level item through trash:///, one after another; a
    /// failed item is counted and the rest go on.
    async fn empty(&self) -> Result<TrashEmptied, TrashError>;
    /// The sum of the top-level items' `standard::allocated-size` in
    /// trash:/// (Phase 8 §12.2, group 11).
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 36
    async fn allocated_size(&self) -> Result<u64, TrashError>;
}

pub trait FileChooserPrefs {
    /// `org.gtk.gtk4.Settings.FileChooser show-hidden`.
    fn show_hidden(&self) -> Result<bool, String>;
    /// Writes the GTK 4 key, then the GTK 3 one (D6).
    fn set_show_hidden(&self, value: bool) -> Result<(), String>;
    /// `changed::show-hidden` of the GTK 4 key, until the handle drops.
    fn watch(&self, sink: Rc<dyn Fn(bool)>) -> WatchHandle;
}

#[async_trait(?Send)]
pub trait AppActivator {
    /// org.freedesktop.Application.ActivateAction on `app_id` at its
    /// derived object path ("/" + dots → slashes).
    async fn activate(
        &self,
        app_id: &str,
        action: &str,
        param: Option<(String, i32, i32)>,
    ) -> Result<(), String>;
    /// Asks `app_id` to quit (its `quit` action saves first) and waits until
    /// it has left the bus. Never starts an app that is not running: then
    /// it returns `Ok(false)` at once.
    async fn quit(&self, app_id: &str) -> Result<bool, String>;
}

/// The service's own systemd user unit (spec §28).
#[async_trait(?Send)]
pub trait ServiceUnit {
    /// Asks systemd to stop this process's unit, so `Restart=always` does
    /// not bring it back. `Ok(false)`: the process does not run as
    /// `ubikitd.service` (no systemd user manager, or started by hand).
    async fn stop_own_unit(&self) -> Result<bool, String>;
}

pub trait EnvProbe {
    fn packagekit(&self) -> bool;
    fn unsquashfs(&self) -> bool;
    fn fuse2(&self) -> bool;
    fn userns_restricted(&self) -> bool;
    fn python_nautilus(&self) -> bool;
    /// `gnome-system-monitor` is in `PATH`.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn system_monitor(&self) -> bool;
}

/// The two signals the kill flow sends (§3.3).
#[cfg_attr(not(test), allow(dead_code))] // used by Task 12
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sig {
    Term,
    Kill,
}

/// What became of one signal.
#[cfg_attr(not(test), allow(dead_code))] // used by Task 12
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    /// The process (with that start time) no longer exists, or is a zombie.
    Gone,
    /// EPERM: the process belongs to someone else.
    NotOwned,
    Failed(String),
}

/// Signals to one process identity, never to a bare pid that may have been
/// reused (§3.3, D27).
pub trait Signals {
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn send(&self, id: Identity, sig: Sig) -> Delivery;
    /// The identity still names a running process; a zombie is not alive.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn alive(&self, id: Identity) -> bool;
}

/// Which systemd manager: the user's (session bus) or the system's.
#[cfg_attr(not(test), allow(dead_code))] // used by Task 12
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UnitBus {
    User,
    System,
}

impl UnitBus {
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    pub fn as_str(self) -> &'static str {
        match self {
            UnitBus::User => "user",
            UnitBus::System => "system",
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))] // used by Task 12
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnitError {
    /// polkit authorization was cancelled or refused.
    Denied,
    /// Any other error, or a job result other than `done`.
    Failed(String),
}

/// A system socket unit: its `Socket.Listen` `(type, address)` pairs and the
/// units it triggers (§6.5).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SocketUnit {
    pub id: String,
    pub listen: Vec<(String, String)>,
    pub triggers: Vec<String>,
}

/// The user and system systemd managers (§6.5).
#[async_trait(?Send)]
pub trait Units {
    /// `KillUnit(unit, "all", signal)` on the user manager.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 16
    async fn kill_unit(&self, unit: &str, signal: i32) -> Result<(), String>;
    /// `StopUnit(unit, "replace")`, then its job's `JobRemoved` (at most
    /// 30 s); on the system manager with ALLOW_INTERACTIVE_AUTHORIZATION.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    async fn stop_unit(&self, bus: UnitBus, unit: &str) -> Result<(), UnitError>;
    /// `(unit, ControlGroup)` of the user manager's `app-*.scope` and
    /// `snap.*.scope` units.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 16
    async fn scopes(&self) -> Result<Vec<(String, String)>, String>;
    /// `ActiveState` of a loaded unit; `None` when it is not loaded.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    async fn active_state(&self, bus: UnitBus, unit: &str) -> Result<Option<String>, String>;
    /// The system manager's active `*.socket` units.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    async fn system_sockets(&self) -> Result<Vec<SocketUnit>, String>;
    /// `StopUnit`, `DisableUnitFiles([unit], false)` and `Reload` on the
    /// user manager.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 37
    async fn disable_user_unit(&self, unit: &str) -> Result<(), String>;
    /// The user manager's `UnitRemoved` unit names, until the handle drops.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 16
    fn watch_removed(&self, sink: Rc<dyn Fn(String)>) -> WatchHandle;
}

/// One desktop file the app index found (§6.4): its desktop id, where it
/// is, its keys and the dpkg package that owns it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppFile {
    pub id: String,
    pub path: PathBuf,
    pub keys: DesktopKeys,
    pub owner: Option<String>,
}

/// The desktop files of every `applications/` directory (§6.4).
#[async_trait(?Send)]
pub trait AppSource {
    /// In XDG order, the first file of a desktop id wins and `Hidden=true`
    /// ones are dropped; `owner` is the dpkg package.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 15
    async fn scan(&self) -> Vec<AppFile>;
    /// Calls `sink` when an `applications/` directory changes, until the
    /// handle drops.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 15
    fn watch(&self, sink: Rc<dyn Fn()>) -> WatchHandle;
}

/// Sends a feature's internal (`_`) action back to it through the runtime.
pub trait Post {
    fn post(&self, action: &'static str, args: Value);
}

pub struct ChannelPost {
    tx: async_channel::Sender<Msg>,
    feature: &'static str,
}

impl ChannelPost {
    pub fn new(tx: async_channel::Sender<Msg>, feature: &'static str) -> Self {
        ChannelPost { tx, feature }
    }
}

impl Post for ChannelPost {
    fn post(&self, action: &'static str, args: Value) {
        let msg = Msg::Internal {
            feature: self.feature,
            action,
            args,
        };
        if self.tx.try_send(msg).is_err() {
            tracing::debug!("{}/{action} dropped: the service is stopping", self.feature);
        }
    }
}

/// Records posts for unit tests.
#[cfg(test)]
#[derive(Default)]
pub struct RecordingPost(pub std::cell::RefCell<Vec<(&'static str, Value)>>);

#[cfg(test)]
impl RecordingPost {
    pub fn take(&self) -> Vec<(&'static str, Value)> {
        self.0.take()
    }
}

#[cfg(test)]
impl Post for RecordingPost {
    fn post(&self, action: &'static str, args: Value) {
        self.0.borrow_mut().push((action, args));
    }
}

/// Ends a subscription when dropped.
pub struct WatchHandle(Option<Box<dyn FnOnce()>>);

impl WatchHandle {
    pub fn none() -> WatchHandle {
        WatchHandle(None)
    }

    pub fn new(cancel: impl FnOnce() + 'static) -> WatchHandle {
        WatchHandle(Some(Box::new(cancel)))
    }
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        if let Some(cancel) = self.0.take() {
            cancel();
        }
    }
}

pub struct Desktop {
    pub clock: Rc<dyn WallClock>,
    pub timers: Rc<dyn Ticker>,
    pub session: Rc<dyn SessionEvents>,
    pub keybindings: Rc<dyn ForeignKeybindings>,
    pub packagekit: Rc<dyn PackageKit>,
    pub notifier: Rc<dyn ActionNotifier>,
    pub launcher: Rc<dyn DesktopLauncher>,
    pub trash: Rc<dyn Trash>,
    pub file_chooser: Rc<dyn FileChooserPrefs>,
    pub apps: Rc<dyn AppActivator>,
    pub unit: Rc<dyn ServiceUnit>,
    pub env: Rc<dyn EnvProbe>,
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    pub signals: Rc<dyn Signals>,
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    pub units: Rc<dyn Units>,
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 15
    pub apps_source: Rc<dyn AppSource>,
}

impl Desktop {
    /// Every port backed by one fake (unit tests and `UBIKIT_DESKTOP_FAKE=1`).
    pub fn fake(fake: &Rc<FakeDesktop>) -> Desktop {
        Desktop {
            clock: fake.clone(),
            timers: fake.clone(),
            session: fake.clone(),
            keybindings: fake.clone(),
            packagekit: fake.clone(),
            notifier: fake.clone(),
            launcher: fake.clone(),
            trash: fake.clone(),
            file_chooser: fake.clone(),
            apps: fake.clone(),
            unit: fake.clone(),
            env: fake.clone(),
            signals: fake.clone(),
            units: fake.clone(),
            apps_source: fake.clone(),
        }
    }
}

/// The real ports, or the fake with `UBIKIT_DESKTOP_FAKE=1`.
pub fn desktop_from_env(conn: &zbus::Connection) -> (Rc<Desktop>, Option<Rc<FakeDesktop>>) {
    if std::env::var("UBIKIT_DESKTOP_FAKE").as_deref() == Ok("1") {
        tracing::warn!("using the fake desktop ports");
        let fake = FakeDesktop::new();
        return (Rc::new(Desktop::fake(&fake)), Some(fake));
    }
    let desktop = Desktop {
        clock: Rc::new(real::SystemClock),
        timers: Rc::new(GlibTicker),
        session: Rc::new(screensaver::RealSession::new(conn.clone())),
        keybindings: Rc::new(keybindings::GioKeybindings::new()),
        packagekit: Rc::new(packagekit::PkClient::new()),
        notifier: Rc::new(crate::metrics::notify::FdoNotifier::default()),
        launcher: Rc::new(real::GioLauncher),
        trash: Rc::new(trash::GioTrash),
        file_chooser: Rc::new(filechooser::GioFileChooser::new()),
        apps: Rc::new(real::ZbusAppActivator::new(conn.clone())),
        unit: Rc::new(real::SystemdUnit::new(conn.clone())),
        env: Rc::new(real::RealEnv::new("/")),
        signals: Rc::new(real::Unavailable),
        units: Rc::new(real::Unavailable),
        apps_source: Rc::new(real::Unavailable),
    };
    (Rc::new(desktop), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    #[test]
    fn session_events_round_trip_and_reach_only_their_watchers() {
        for e in SessionEvent::ALL {
            assert_eq!(SessionEvent::parse(e.as_str()), Some(e));
        }
        assert_eq!(SessionEvent::parse("hibernate"), None);
        let lock_only = SessionWants {
            lock: true,
            ..SessionWants::default()
        };
        assert!(SessionEvent::Lock.wanted_by(lock_only));
        assert!(SessionEvent::Unlock.wanted_by(lock_only));
        assert!(!SessionEvent::Sleep.wanted_by(lock_only));
        assert!(!SessionEvent::ScreenOff.wanted_by(lock_only));
        assert!(!SessionWants::default().any());
        assert!(lock_only.any());
    }

    #[test]
    fn watch_handles_cancel_once_when_dropped() {
        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        let handle = WatchHandle::new(move || c.set(c.get() + 1));
        assert_eq!(count.get(), 0);
        drop(handle);
        assert_eq!(count.get(), 1);
        drop(WatchHandle::none());
    }

    #[test]
    fn the_fake_desktop_backs_the_app_management_ports() {
        use futures_executor::block_on;
        let fake = FakeDesktop::new();
        let desktop = Desktop::fake(&fake);
        fake.apply(&json!({"op": "desk_signals", "alive": [[7, 70]]}))
            .unwrap();
        fake.apply(&json!({"op": "desk_units", "system": [{"unit": "cups.socket"}]}))
            .unwrap();
        let id = Identity { pid: 7, start: 70 };
        assert!(desktop.signals.alive(id));
        assert_eq!(desktop.signals.send(id, Sig::Kill), Delivery::Sent);
        assert!(!desktop.signals.alive(id));
        assert_eq!(
            block_on(desktop.units.active_state(UnitBus::System, "cups.socket")),
            Ok(Some("active".to_string()))
        );
        assert!(block_on(desktop.apps_source.scan()).is_empty());
        assert_eq!(UnitBus::System.as_str(), "system");
        assert_eq!(serde_json::to_value(UnitBus::User).unwrap(), json!("user"));
    }

    #[test]
    fn channel_post_sends_internal_messages() {
        let (tx, rx) = async_channel::unbounded();
        let post = ChannelPost::new(tx, "clipboard_history");
        post.post("_save_done", json!({"ok": true}));
        match rx.try_recv() {
            Ok(Msg::Internal {
                feature,
                action,
                args,
            }) => {
                assert_eq!((feature, action), ("clipboard_history", "_save_done"));
                assert_eq!(args, json!({"ok": true}));
            }
            _ => panic!("expected an internal message"),
        }
        drop(rx);
        // A closed channel (service shutting down) is not an error.
        post.post("_save_done", json!({}));
    }

    #[test]
    fn recording_post_keeps_what_was_posted() {
        let post = RecordingPost::default();
        post.post("_autoclear", json!({"token": 1}));
        assert_eq!(post.take(), vec![("_autoclear", json!({"token": 1}))]);
        assert!(post.take().is_empty());
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop ports of the Phase 5 features (spec §5.4, §15.8, D36): the wall
//! clock, session events (logind, ScreenSaver, Mutter), GNOME's
//! toggle-message-tray, PackageKit, notifications with actions, launchers,
//! ubikit-shelf activation and environment probes. `UBIKIT_DESKTOP_FAKE=1`
//! swaps all of them for `fake::FakeDesktop`, which the Testing object drives.

pub mod fake;
pub mod images;
pub mod keybindings;
pub mod logind;
pub mod packagekit;
pub mod real;
pub mod screensaver;
pub mod spool;

use std::path::Path;
use std::rc::Rc;

use async_trait::async_trait;
use serde_json::Value;

use crate::app::Msg;
use crate::metrics::{GlibTicker, Ticker};
use fake::FakeDesktop;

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
    async fn available(&self) -> bool;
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
}

/// `org.freedesktop.Application.ActivateAction` on io.github.furkan.Ubikit.Shelf.
#[async_trait(?Send)]
pub trait ShelfApp {
    async fn activate(&self, action: &str, param: Option<(String, i32, i32)>)
        -> Result<(), String>;
}

pub trait EnvProbe {
    fn packagekit(&self) -> bool;
    fn unsquashfs(&self) -> bool;
    fn fuse2(&self) -> bool;
    fn userns_restricted(&self) -> bool;
    fn python_nautilus(&self) -> bool;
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
    pub shelf_app: Rc<dyn ShelfApp>,
    pub env: Rc<dyn EnvProbe>,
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
            shelf_app: fake.clone(),
            env: fake.clone(),
        }
    }
}

/// The real ports, or the fake with `UBIKIT_DESKTOP_FAKE=1`. Session events,
/// GNOME keybindings and PackageKit stay unavailable until Tasks 7 and 19
/// add them; Task 22 connects the final set.
pub fn desktop_from_env(conn: &zbus::Connection) -> (Rc<Desktop>, Option<Rc<FakeDesktop>>) {
    if std::env::var("UBIKIT_DESKTOP_FAKE").as_deref() == Ok("1") {
        tracing::warn!("using the fake desktop ports");
        let fake = FakeDesktop::new();
        return (Rc::new(Desktop::fake(&fake)), Some(fake));
    }
    let desktop = Desktop {
        clock: Rc::new(real::SystemClock),
        timers: Rc::new(GlibTicker),
        session: Rc::new(real::UnavailableSession),
        keybindings: Rc::new(real::UnavailableKeybindings),
        packagekit: Rc::new(real::UnavailablePackageKit),
        notifier: Rc::new(crate::metrics::notify::FdoNotifier::default()),
        launcher: Rc::new(real::GioLauncher),
        shelf_app: Rc::new(real::ZbusShelfApp::new(conn.clone())),
        env: Rc::new(real::RealEnv::new("/")),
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

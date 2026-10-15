// SPDX-License-Identifier: GPL-3.0-or-later
//! org.gnome.ScreenSaver ActiveChanged and Mutter PowerSaveMode (§7.7).

use std::cell::Cell;
use std::rc::Rc;

use futures_util::StreamExt;

use super::logind::LogindEvents;
use super::{SessionEvent, SessionEvents, SessionWants, WatchHandle};

#[zbus::proxy(
    interface = "org.gnome.ScreenSaver",
    default_service = "org.gnome.ScreenSaver",
    default_path = "/org/gnome/ScreenSaver"
)]
trait ScreenSaver {
    #[zbus(signal)]
    fn active_changed(&self, active: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.gnome.Mutter.DisplayConfig",
    default_service = "org.gnome.Mutter.DisplayConfig",
    default_path = "/org/gnome/Mutter/DisplayConfig"
)]
trait DisplayConfig {
    #[zbus(property)]
    fn power_save_mode(&self) -> zbus::Result<i32>;
}

pub fn lock_event(active: bool) -> SessionEvent {
    if active {
        SessionEvent::Lock
    } else {
        SessionEvent::Unlock
    }
}

/// Mutter `PowerSaveMode`: 0 on, 1–3 off states, −1 unknown (counted as on).
pub fn power_transition(last: i32, now: i32) -> Option<SessionEvent> {
    let off = |m: i32| m > 0;
    match (off(last), off(now)) {
        (false, true) => Some(SessionEvent::ScreenOff),
        (true, false) => Some(SessionEvent::ScreenOn),
        _ => None,
    }
}

fn spawn_abortable(work: impl std::future::Future<Output = ()> + 'static) -> WatchHandle {
    let (task, handle) = futures_util::future::abortable(work);
    glib::spawn_future_local(async move {
        let _ = task.await;
    });
    WatchHandle::new(move || handle.abort())
}

/// Lock and screen-off on the session bus.
#[derive(Clone)]
pub struct ScreenEvents {
    conn: zbus::Connection,
}

impl ScreenEvents {
    pub fn new(conn: zbus::Connection) -> Self {
        ScreenEvents { conn }
    }

    pub fn watch_lock(&self, sink: Rc<dyn Fn(SessionEvent)>) -> WatchHandle {
        let conn = self.conn.clone();
        spawn_abortable(async move {
            let follow = async {
                let proxy = ScreenSaverProxy::new(&conn).await?;
                let mut signals = proxy.receive_active_changed().await?;
                while let Some(signal) = signals.next().await {
                    if let Ok(args) = signal.args() {
                        sink(lock_event(*args.active()));
                    }
                }
                tracing::warn!("screen lock signals ended");
                zbus::Result::Ok(())
            };
            if let Err(e) = follow.await {
                tracing::warn!("cannot follow screen lock signals: {e}");
            }
        })
    }

    pub fn watch_power(&self, sink: Rc<dyn Fn(SessionEvent)>) -> WatchHandle {
        let conn = self.conn.clone();
        spawn_abortable(async move {
            let follow = async {
                let proxy = DisplayConfigProxy::new(&conn).await?;
                let last = Cell::new(proxy.power_save_mode().await.unwrap_or(0));
                let mut changes = proxy.receive_power_save_mode_changed().await;
                while let Some(change) = changes.next().await {
                    let Ok(now) = change.get().await else {
                        continue;
                    };
                    if let Some(event) = power_transition(last.get(), now) {
                        sink(event);
                    }
                    last.set(now);
                }
                tracing::warn!("display power changes ended");
                zbus::Result::Ok(())
            };
            if let Err(e) = follow.await {
                tracing::warn!("cannot follow display power changes: {e}");
            }
        })
    }
}

/// logind + ScreenSaver + Mutter behind `SessionEvents`; connections exist
/// only for the wanted signals (§7.7).
pub struct RealSession {
    logind: LogindEvents,
    screen: ScreenEvents,
}

impl RealSession {
    pub fn new(conn: zbus::Connection) -> Self {
        RealSession {
            logind: LogindEvents::default(),
            screen: ScreenEvents::new(conn),
        }
    }
}

impl SessionEvents for RealSession {
    fn watch(&self, wants: SessionWants, sink: Rc<dyn Fn(SessionEvent)>) -> WatchHandle {
        let mut handles = Vec::new();
        if wants.sleep {
            handles.push(self.logind.watch(sink.clone()));
        }
        if wants.lock {
            handles.push(self.screen.watch_lock(sink.clone()));
        }
        if wants.screen {
            handles.push(self.screen.watch_power(sink));
        }
        if handles.is_empty() {
            return WatchHandle::none();
        }
        WatchHandle::new(move || drop(handles))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_events_follow_active_changed() {
        assert_eq!(lock_event(true), SessionEvent::Lock);
        assert_eq!(lock_event(false), SessionEvent::Unlock);
    }

    #[test]
    fn only_power_save_transitions_are_events() {
        assert_eq!(power_transition(0, 1), Some(SessionEvent::ScreenOff));
        assert_eq!(power_transition(0, 3), Some(SessionEvent::ScreenOff));
        assert_eq!(power_transition(3, 1), None, "still off");
        assert_eq!(power_transition(1, 0), Some(SessionEvent::ScreenOn));
        assert_eq!(power_transition(0, 0), None);
        // -1 is "unknown" in Mutter; treat as on.
        assert_eq!(power_transition(-1, 1), Some(SessionEvent::ScreenOff));
    }
}

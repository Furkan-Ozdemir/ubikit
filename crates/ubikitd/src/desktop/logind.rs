// SPDX-License-Identifier: GPL-3.0-or-later
//! logind PrepareForSleep on the system bus (§7.7).

use std::rc::Rc;

use futures_util::StreamExt;

use super::{SessionEvent, WatchHandle};
use crate::metrics::sysbus::{SystemBus, READ_TIMEOUT};

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Login1Manager {
    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
}

pub fn sleep_event(start: bool) -> SessionEvent {
    if start {
        SessionEvent::Sleep
    } else {
        SessionEvent::Resume
    }
}

/// `PrepareForSleep` on the system bus; no inhibitor lock is taken (D33).
#[derive(Clone, Default)]
pub struct LogindEvents {
    bus: SystemBus,
}

impl LogindEvents {
    pub fn new(bus: SystemBus) -> Self {
        LogindEvents { bus }
    }

    pub fn watch(&self, sink: Rc<dyn Fn(SessionEvent)>) -> WatchHandle {
        let bus = self.bus.clone();
        let (task, handle) = futures_util::future::abortable(async move {
            let follow = async {
                let conn = bus.connect(READ_TIMEOUT).await?;
                let proxy = Login1ManagerProxy::new(&conn).await?;
                let mut signals = proxy.receive_prepare_for_sleep().await?;
                while let Some(signal) = signals.next().await {
                    if let Ok(args) = signal.args() {
                        sink(sleep_event(*args.start()));
                    }
                }
                tracing::warn!("logind sleep signals ended");
                zbus::Result::Ok(())
            };
            if let Err(e) = follow.await {
                tracing::warn!("cannot follow logind sleep signals: {e}");
            }
        });
        glib::spawn_future_local(async move {
            let _ = task.await;
        });
        WatchHandle::new(move || handle.abort())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_for_sleep_maps_to_sleep_and_resume() {
        assert_eq!(sleep_event(true), SessionEvent::Sleep);
        assert_eq!(sleep_event(false), SessionEvent::Resume);
    }
}

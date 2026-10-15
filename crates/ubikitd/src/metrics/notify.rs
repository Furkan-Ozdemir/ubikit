// SPDX-License-Identifier: GPL-3.0-or-later
//! Alerts as GNOME notifications (§7.8, D4): sent by the service so they
//! work with the extension off; the desktop-entry hint ties them to the
//! app's notification switch in GNOME Settings.

use std::cell::RefCell;
use std::collections::HashMap;

use async_trait::async_trait;
use futures_util::StreamExt;
use zbus::zvariant::Value;

use super::Notifier;
use crate::desktop::{ActionNotifier, WatchHandle};

pub const APP_ID: &str = "io.github.furkan.Ubikit";

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;

    #[zbus(signal)]
    fn action_invoked(&self, id: u32, action_key: String) -> zbus::Result<()>;
}

#[derive(Default)]
pub struct FdoNotifier {
    conn: RefCell<Option<zbus::Connection>>,
}

impl FdoNotifier {
    async fn connection(&self) -> zbus::Result<zbus::Connection> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        // A notification server that never answers must not hold an alert.
        let c = zbus::connection::Builder::session()?
            .method_timeout(super::sysbus::READ_TIMEOUT)
            .build()
            .await?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }
}

#[async_trait(?Send)]
impl Notifier for FdoNotifier {
    async fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        let send = async {
            let conn = self.connection().await?;
            let proxy = NotificationsProxy::new(&conn).await?;
            let hints = HashMap::from([
                ("desktop-entry", Value::from(APP_ID)),
                ("urgency", Value::from(1u8)),
            ]);
            proxy
                .notify("Ubikit", 0, APP_ID, title, body, &[], hints, -1)
                .await
        };
        send.await.map(|_| ()).map_err(|e| {
            self.conn.borrow_mut().take();
            e.to_string()
        })
    }
}

#[async_trait(?Send)]
impl ActionNotifier for FdoNotifier {
    async fn notify_actions(
        &self,
        title: &str,
        body: &str,
        actions: &[(&str, &str)],
    ) -> Result<u32, String> {
        let flat: Vec<&str> = actions
            .iter()
            .flat_map(|(id, label)| [*id, *label])
            .collect();
        let send = async {
            let conn = self.connection().await?;
            let proxy = NotificationsProxy::new(&conn).await?;
            let hints = HashMap::from([
                ("desktop-entry", Value::from(APP_ID)),
                ("urgency", Value::from(1u8)),
            ]);
            proxy
                .notify("Ubikit", 0, APP_ID, title, body, &flat, hints, -1)
                .await
        };
        send.await.map_err(|e| {
            self.conn.borrow_mut().take();
            e.to_string()
        })
    }

    /// Follows ActionInvoked on its own connection while the handle lives
    /// (features hold it only while an actionable notification is shown).
    fn on_action(&self, sink: std::rc::Rc<dyn Fn(u32, String)>) -> WatchHandle {
        let (task, handle) = futures_util::future::abortable(async move {
            let follow = async {
                let conn = zbus::Connection::session().await?;
                let proxy = NotificationsProxy::new(&conn).await?;
                let mut invoked = proxy.receive_action_invoked().await?;
                while let Some(signal) = invoked.next().await {
                    if let Ok(args) = signal.args() {
                        sink(*args.id(), args.action_key().clone());
                    }
                }
                zbus::Result::Ok(())
            };
            if let Err(e) = follow.await {
                tracing::warn!("cannot follow notification actions: {e}");
            }
        });
        glib::spawn_future_local(async move {
            let _ = task.await;
        });
        WatchHandle::new(move || handle.abort())
    }
}

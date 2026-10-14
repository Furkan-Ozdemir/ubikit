// SPDX-License-Identifier: GPL-3.0-or-later
//! Alerts as GNOME notifications (§7.8, D4): sent by the service so they
//! work with the extension off; the desktop-entry hint ties them to the
//! app's notification switch in GNOME Settings.

use std::cell::RefCell;
use std::collections::HashMap;

use async_trait::async_trait;
use zbus::zvariant::Value;

use super::Notifier;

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

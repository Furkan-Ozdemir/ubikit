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
    /// `None`: the session bus.
    address: Option<String>,
    conn: RefCell<Option<zbus::Connection>>,
}

/// GNOME Shell advertises `body-markup`, so a body is markup: file names,
/// device names and tool errors must not be read as tags or entities.
fn body_text(body: &str) -> glib::GString {
    glib::markup_escape_text(body)
}

impl FdoNotifier {
    /// The notification server on another bus (tests run a private one).
    #[cfg(test)]
    pub fn on_bus(address: &str) -> FdoNotifier {
        FdoNotifier {
            address: Some(address.to_string()),
            conn: RefCell::default(),
        }
    }

    async fn connection(&self) -> zbus::Result<zbus::Connection> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let builder = match &self.address {
            None => zbus::connection::Builder::session()?,
            Some(address) => zbus::connection::Builder::address(address.as_str())?,
        };
        // A notification server that never answers must not hold an alert.
        let c = builder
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
            let body = body_text(body);
            proxy
                .notify("Ubikit", 0, APP_ID, title, &body, &[], hints, -1)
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
            let body = body_text(body);
            proxy
                .notify("Ubikit", 0, APP_ID, title, &body, &flat, hints, -1)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use crate::desktop::packagekit::tests::private_bus;

    type Seen = Arc<Mutex<Vec<(String, String)>>>;

    struct FakeServer(Seen);

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl FakeServer {
        #[allow(clippy::too_many_arguments)]
        fn notify(
            &self,
            _app_name: String,
            _replaces_id: u32,
            _app_icon: String,
            summary: String,
            body: String,
            _actions: Vec<String>,
            _hints: HashMap<String, zbus::zvariant::OwnedValue>,
            _expire_timeout: i32,
        ) -> u32 {
            self.0.lock().unwrap().push((summary, body));
            7
        }
    }

    #[test]
    fn bodies_are_escaped_because_the_server_renders_markup() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let seen = Seen::default();
        let _server = zbus::blocking::connection::Builder::address(bus.1.as_str())
            .unwrap()
            .name("org.freedesktop.Notifications")
            .unwrap()
            .serve_at("/org/freedesktop/Notifications", FakeServer(seen.clone()))
            .unwrap()
            .build()
            .unwrap();
        let notifier = FdoNotifier::on_bus(&bus.1);
        futures_executor::block_on(Notifier::notify(&notifier, "A & B", "a&amp;b <b>x</b>.deb"))
            .unwrap();
        let id = futures_executor::block_on(notifier.notify_actions(
            "Package downloaded",
            "x <i>1</i>.deb — install it?",
            &[("install", "Install")],
        ))
        .unwrap();
        assert_eq!(id, 7);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                // Summaries are plain text for the server; only bodies are markup.
                (
                    "A & B".to_string(),
                    "a&amp;amp;b &lt;b&gt;x&lt;/b&gt;.deb".to_string()
                ),
                (
                    "Package downloaded".to_string(),
                    "x &lt;i&gt;1&lt;/i&gt;.deb — install it?".to_string()
                ),
            ]
        );
    }
}

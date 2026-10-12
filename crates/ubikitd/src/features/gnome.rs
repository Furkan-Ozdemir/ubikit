// SPDX-License-Identifier: GPL-3.0-or-later
//! Real implementation of Keep Awake's inhibitor port: org.gnome.SessionManager.

use async_trait::async_trait;
use gettextrs::gettext;

use super::keep_awake::Inhibitor;

#[zbus::proxy(
    interface = "org.gnome.SessionManager",
    default_service = "org.gnome.SessionManager",
    default_path = "/org/gnome/SessionManager"
)]
trait SessionManager {
    fn inhibit(
        &self,
        app_id: &str,
        toplevel_xid: u32,
        reason: &str,
        flags: u32,
    ) -> zbus::Result<u32>;
    fn uninhibit(&self, inhibit_cookie: u32) -> zbus::Result<()>;
}

pub struct GnomeInhibitor {
    conn: zbus::Connection,
}

impl GnomeInhibitor {
    pub fn new(conn: zbus::Connection) -> Self {
        GnomeInhibitor { conn }
    }

    async fn proxy(&self) -> Result<SessionManagerProxy<'static>, String> {
        SessionManagerProxy::builder(&self.conn)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(|e| e.to_string())
    }
}

#[async_trait(?Send)]
impl Inhibitor for GnomeInhibitor {
    async fn inhibit(&self, reason: &str, flags: u32) -> Result<u32, String> {
        self.proxy()
            .await?
            .inhibit("io.github.furkan.Ubikit", 0, reason, flags)
            .await
            .map_err(|e| format!("{}: {e}", gettext("GNOME did not accept the request")))
    }

    async fn uninhibit(&self, cookie: u32) -> Result<(), String> {
        self.proxy()
            .await?
            .uninhibit(cookie)
            .await
            .map_err(|e| e.to_string())
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Client of the privileged helper (§9) on the system bus. "Missing" means
//! the bus name is neither owned nor activatable; any other failure to talk
//! to it is "unreachable". Grant asks polkit interactively (≤ 120 s).

use std::cell::RefCell;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::{select, Either};
use ubikit_core::monitor::access::{parse_status, Capability, HelperState, HelperStatus};
use ubikit_core::monitor::disk::SmartView;
use ubikit_core::monitor::power::{parse_power_domains, PowerDomains};

use super::{GrantError, PrivilegedSource, SourceError};

pub const BUS_NAME: &str = "io.github.furkan.UbikitHelper1";
pub const OBJECT_PATH: &str = "/io/github/furkan/UbikitHelper";
pub const INTERFACE: &str = "io.github.furkan.UbikitHelper1";
pub const ERROR_PREFIX: &str = "io.github.furkan.UbikitHelper1.Error.";
pub const GRANT_TIMEOUT: Duration = Duration::from_secs(120);

/// The helper's error name without the prefix (`NotAuthorized`).
fn error_kind(e: &zbus::Error) -> Option<String> {
    match e {
        zbus::Error::MethodError(name, _, _) => {
            Some(name.as_str().trim_start_matches(ERROR_PREFIX).to_string())
        }
        _ => None,
    }
}

fn source_error(e: zbus::Error) -> SourceError {
    match error_kind(&e).as_deref() {
        Some("NotAuthorized") => SourceError::NotAuthorized,
        Some("InvalidArgs") | Some("Unsupported") => SourceError::NotFound,
        _ => SourceError::Unavailable(e.to_string()),
    }
}

#[derive(Default)]
pub struct HelperClient {
    conn: RefCell<Option<zbus::Connection>>,
}

impl HelperClient {
    async fn connection(&self) -> zbus::Result<zbus::Connection> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let c = zbus::Connection::system().await?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }

    async fn proxy(&self) -> zbus::Result<zbus::Proxy<'static>> {
        let conn = self.connection().await?;
        zbus::Proxy::new(&conn, BUS_NAME, OBJECT_PATH, INTERFACE).await
    }

    async fn present(&self) -> zbus::Result<bool> {
        let conn = self.connection().await?;
        let dbus = zbus::fdo::DBusProxy::new(&conn).await?;
        let name = zbus::names::BusName::try_from(BUS_NAME)?;
        if dbus.name_has_owner(name).await? {
            return Ok(true);
        }
        let activatable = dbus.list_activatable_names().await?;
        Ok(activatable.iter().any(|n| n.as_str() == BUS_NAME))
    }

    async fn call_json(
        &self,
        method: &str,
        body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
    ) -> Result<String, SourceError> {
        let proxy = self
            .proxy()
            .await
            .map_err(|e| SourceError::Unavailable(e.to_string()))?;
        proxy
            .call::<_, _, String>(method, body)
            .await
            .map_err(source_error)
    }
}

#[async_trait(?Send)]
impl PrivilegedSource for HelperClient {
    async fn status(&self) -> HelperStatus {
        match self.present().await {
            Ok(false) => return HelperStatus::default(),
            Err(_) => {
                return HelperStatus {
                    state: HelperState::Unreachable,
                    ..Default::default()
                }
            }
            Ok(true) => {}
        }
        match self.call_json("GetStatus", &()).await {
            Ok(json) => parse_status(&json),
            Err(_) => HelperStatus {
                state: HelperState::Unreachable,
                ..Default::default()
            },
        }
    }

    async fn grant(&self, cap: Capability) -> Result<(), GrantError> {
        let proxy = self
            .proxy()
            .await
            .map_err(|e| GrantError::Failed(e.to_string()))?;
        let flags = zbus::proxy::MethodFlags::AllowInteractiveAuth.into();
        let body = (cap.as_str(),);
        let call = proxy.call_with_flags::<_, _, ()>("Grant", flags, &body);
        let timeout = glib::timeout_future(GRANT_TIMEOUT);
        futures_util::pin_mut!(call);
        match select(call, timeout).await {
            Either::Left((Ok(_), _)) => Ok(()),
            Either::Left((Err(e), _)) => Err(match error_kind(&e).as_deref() {
                Some("NotAuthorized") => GrantError::Denied,
                Some("Cancelled") => GrantError::Cancelled,
                Some("org.freedesktop.DBus.Error.ServiceUnknown") => GrantError::Missing,
                _ => GrantError::Failed(e.to_string()),
            }),
            Either::Right(_) => Err(GrantError::Cancelled),
        }
    }

    async fn revoke(&self, cap: Capability) -> Result<(), SourceError> {
        let proxy = self
            .proxy()
            .await
            .map_err(|e| SourceError::Unavailable(e.to_string()))?;
        proxy
            .call::<_, _, ()>("Revoke", &(cap.as_str(),))
            .await
            .map_err(source_error)
    }

    async fn read_power(&self) -> Result<PowerDomains, SourceError> {
        let json = self.call_json("ReadPower", &()).await?;
        parse_power_domains(&json).ok_or_else(|| SourceError::Failed("bad ReadPower reply".into()))
    }

    async fn read_disk_health(&self, disk: &str) -> Result<SmartView, SourceError> {
        let json = self.call_json("ReadDiskHealth", &(disk,)).await?;
        serde_json::from_str(&json).map_err(|e| SourceError::Failed(e.to_string()))
    }
}

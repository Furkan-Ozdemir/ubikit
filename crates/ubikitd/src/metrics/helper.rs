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

use super::sysbus::{SystemBus, HELPER_TIMEOUT};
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

/// Planned reads (power, SMART) keep one system bus connection until the hub
/// releases it; status, grant and revoke are rare and use a connection that
/// is dropped after the call, so they never keep the system bus open (§16.3).
/// Every call gives up after `HELPER_TIMEOUT`, Grant after `GRANT_TIMEOUT`.
#[derive(Default)]
pub struct HelperClient {
    bus: SystemBus,
    conn: RefCell<Option<zbus::Connection>>,
}

impl HelperClient {
    #[cfg(test)]
    pub fn with_bus(bus: SystemBus) -> Self {
        HelperClient {
            bus,
            conn: RefCell::default(),
        }
    }

    async fn kept(&self) -> zbus::Result<zbus::Connection> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let c = self.bus.connect(HELPER_TIMEOUT).await?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }

    async fn transient(&self) -> zbus::Result<zbus::Connection> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        self.bus.connect(HELPER_TIMEOUT).await
    }

    async fn proxy(conn: &zbus::Connection) -> zbus::Result<zbus::Proxy<'static>> {
        zbus::Proxy::new(conn, BUS_NAME, OBJECT_PATH, INTERFACE).await
    }

    async fn present(conn: &zbus::Connection) -> zbus::Result<bool> {
        let dbus = zbus::fdo::DBusProxy::new(conn).await?;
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
        let unavailable = |e: zbus::Error| SourceError::Unavailable(e.to_string());
        let conn = self.kept().await.map_err(unavailable)?;
        let proxy = Self::proxy(&conn).await.map_err(unavailable)?;
        proxy
            .call::<_, _, String>(method, body)
            .await
            .map_err(source_error)
    }
}

#[async_trait(?Send)]
impl PrivilegedSource for HelperClient {
    async fn status(&self) -> HelperStatus {
        let unreachable = HelperStatus {
            state: HelperState::Unreachable,
            ..Default::default()
        };
        let Ok(conn) = self.transient().await else {
            return unreachable;
        };
        match Self::present(&conn).await {
            Ok(false) => return HelperStatus::default(),
            Err(_) => return unreachable,
            Ok(true) => {}
        }
        let reply = match Self::proxy(&conn).await {
            Ok(proxy) => proxy.call::<_, _, String>("GetStatus", &()).await,
            Err(e) => Err(e),
        };
        match reply {
            Ok(json) => parse_status(&json),
            Err(_) => unreachable,
        }
    }

    async fn grant(&self, cap: Capability) -> Result<(), GrantError> {
        let failed = |e: zbus::Error| GrantError::Failed(e.to_string());
        let conn = self.transient().await.map_err(failed)?;
        let proxy = Self::proxy(&conn).await.map_err(failed)?;
        let flags = zbus::proxy::MethodFlags::AllowInteractiveAuth.into();
        let body = (cap.as_str(),);
        // `call_with_flags` ignores the connection's limit: the polkit
        // dialog may stay open for up to GRANT_TIMEOUT.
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
        let unavailable = |e: zbus::Error| SourceError::Unavailable(e.to_string());
        let conn = self.transient().await.map_err(unavailable)?;
        let proxy = Self::proxy(&conn).await.map_err(unavailable)?;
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

    fn release(&self) {
        self.conn.borrow_mut().take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::sysbus::{testing::silent, HELPER_TIMEOUT};
    use futures_executor::block_on;

    #[test]
    fn calls_give_up_when_the_helper_never_answers() {
        let s = silent();
        let client = HelperClient::with_bus(s.bus.clone());
        assert!(matches!(
            block_on(client.read_power()),
            Err(SourceError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(client.read_disk_health("sda")),
            Err(SourceError::Unavailable(_))
        ));
        client.release();
        assert_eq!(block_on(client.status()).state, HelperState::Unreachable);
        assert!(block_on(client.revoke(Capability::SystemPower)).is_err());
        let requested = s.requested.borrow();
        assert!(!requested.is_empty());
        assert!(
            requested.iter().all(|t| *t == HELPER_TIMEOUT),
            "{requested:?}"
        );
    }
}

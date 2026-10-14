// SPDX-License-Identifier: GPL-3.0-or-later
//! Asks polkit whether the caller may grant a capability (§9.2). The
//! subject is the caller's bus name; GNOME shows its standard dialog.

use std::collections::HashMap;

use zbus::zvariant::Value;

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
pub trait Authority {
    fn check_authorization(
        &self,
        subject: &(&str, HashMap<&str, Value<'_>>),
        action_id: &str,
        details: HashMap<&str, &str>,
        flags: u32,
        cancellation_id: &str,
    ) -> zbus::Result<(bool, bool, HashMap<String, String>)>;
}

pub const ALLOW_USER_INTERACTION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Denied,
    Cancelled,
}

pub fn action_for(capability: &str) -> Option<&'static str> {
    match capability {
        "system_power" => Some("io.github.furkan.Ubikit.grant-power-readings"),
        "disk_health" => Some("io.github.furkan.Ubikit.grant-disk-health"),
        _ => None,
    }
}

pub async fn check(
    conn: &zbus::Connection,
    sender: &str,
    action: &str,
    interactive: bool,
) -> zbus::Result<Decision> {
    let authority = AuthorityProxy::new(conn).await?;
    let subject = (
        "system-bus-name",
        HashMap::from([("name", Value::from(sender))]),
    );
    let flags = if interactive {
        ALLOW_USER_INTERACTION
    } else {
        0
    };
    let (authorized, _challenge, details) = authority
        .check_authorization(&subject, action, HashMap::new(), flags, "")
        .await?;
    Ok(if authorized {
        Decision::Allowed
    } else if details.get("polkit.dismissed").map(String::as_str) == Some("true") {
        Decision::Cancelled
    } else {
        Decision::Denied
    })
}

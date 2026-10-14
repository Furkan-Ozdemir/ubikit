// SPDX-License-Identifier: GPL-3.0-or-later
//! Privileged-measurement access states (spec §9.5): what the helper says,
//! what the service can pre-check without it, and the fixed "no button" notes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Family;

pub const HELPER_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    SystemPower,
    DiskHealth,
}

impl Capability {
    pub const ALL: [Capability; 2] = [Capability::SystemPower, Capability::DiskHealth];

    pub fn as_str(self) -> &'static str {
        match self {
            Capability::SystemPower => "system_power",
            Capability::DiskHealth => "disk_health",
        }
    }

    pub fn parse(s: &str) -> Option<Capability> {
        Capability::ALL.into_iter().find(|c| c.as_str() == s)
    }

    pub fn family(self) -> Family {
        match self {
            Capability::SystemPower => Family::Power,
            Capability::DiskHealth => Family::Disk,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessState {
    Granted,
    NeedsPermission,
    Pending,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Driver,
    Hardware,
    MissingTool,
    NotSupported,
}

/// One `access` entry of a monitor state.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Access {
    pub state: AccessState,
    pub reason: Option<Reason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
}

impl Access {
    pub fn new(state: AccessState) -> Access {
        Access {
            state,
            reason: None,
            subject: None,
        }
    }

    pub fn unavailable(reason: Reason) -> Access {
        Access {
            state: AccessState::Unavailable,
            reason: Some(reason),
            subject: None,
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("access serializes")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperState {
    #[default]
    Missing,
    Installed,
    Outdated,
    Unreachable,
}

impl HelperState {
    pub fn as_str(self) -> &'static str {
        match self {
            HelperState::Missing => "missing",
            HelperState::Installed => "installed",
            HelperState::Outdated => "outdated",
            HelperState::Unreachable => "unreachable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CapStatus {
    pub supported: bool,
    pub granted: bool,
    #[serde(default)]
    pub reason: Option<Reason>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HelperStatus {
    pub state: HelperState,
    pub caps: BTreeMap<Capability, CapStatus>,
}

#[derive(Deserialize)]
struct StatusJson {
    version: u32,
    #[serde(default)]
    caps: BTreeMap<String, CapStatus>,
}

/// Parses `GetStatus()` (§9.2). Another version is `outdated`; text that is
/// not a status at all is `unreachable`.
pub fn parse_status(json: &str) -> HelperStatus {
    let Ok(parsed) = serde_json::from_str::<StatusJson>(json) else {
        return HelperStatus {
            state: HelperState::Unreachable,
            caps: BTreeMap::new(),
        };
    };
    if parsed.version != HELPER_VERSION {
        return HelperStatus {
            state: HelperState::Outdated,
            caps: BTreeMap::new(),
        };
    }
    let caps = parsed
        .caps
        .into_iter()
        .filter_map(|(k, v)| Capability::parse(&k).map(|c| (c, v)))
        .collect();
    HelperStatus {
        state: HelperState::Installed,
        caps,
    }
}

/// §9.5: the dialog is open → pending; an installed helper decides;
/// otherwise the service's own pre-check (RAPL zone names, smartctl path)
/// tells "unavailable" from "needs permission", so a helper that could not
/// help is never offered.
pub fn access_for(
    cap: Capability,
    helper: &HelperStatus,
    precheck: Result<(), Reason>,
    pending: bool,
) -> Access {
    if pending {
        return Access::new(AccessState::Pending);
    }
    if helper.state == HelperState::Installed {
        return match helper.caps.get(&cap) {
            Some(c) if !c.supported => Access::unavailable(c.reason.unwrap_or(Reason::Hardware)),
            Some(c) if c.granted => Access::new(AccessState::Granted),
            _ => Access::new(AccessState::NeedsPermission),
        };
    }
    match precheck {
        Err(reason) => Access::unavailable(reason),
        Ok(()) => Access::new(AccessState::NeedsPermission),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn installed(granted: bool, supported: bool, reason: Option<Reason>) -> HelperStatus {
        HelperStatus {
            state: HelperState::Installed,
            caps: BTreeMap::from([(
                Capability::SystemPower,
                CapStatus {
                    supported,
                    granted,
                    reason,
                },
            )]),
        }
    }

    #[test]
    fn status_json_is_parsed_and_versions_are_checked() {
        let s = parse_status(
            r#"{"version":1,"caps":{"system_power":{"supported":true,"granted":true,"reason":null},
                "disk_health":{"supported":false,"granted":false,"reason":"missing_tool"},
                "future_cap":{"supported":true,"granted":false}}}"#,
        );
        assert_eq!(s.state, HelperState::Installed);
        assert_eq!(s.caps.len(), 2);
        assert_eq!(
            s.caps[&Capability::DiskHealth].reason,
            Some(Reason::MissingTool)
        );
        assert_eq!(
            parse_status(r#"{"version":2,"caps":{}}"#).state,
            HelperState::Outdated
        );
        assert_eq!(parse_status("nope").state, HelperState::Unreachable);
    }

    #[test]
    fn access_follows_section_9_5() {
        let none = HelperStatus::default();
        let cap = Capability::SystemPower;
        assert_eq!(
            access_for(cap, &none, Ok(()), true).state,
            AccessState::Pending
        );
        assert_eq!(
            access_for(cap, &none, Ok(()), false).state,
            AccessState::NeedsPermission
        );
        assert_eq!(
            access_for(cap, &none, Err(Reason::Hardware), false),
            Access::unavailable(Reason::Hardware)
        );
        assert_eq!(
            access_for(
                cap,
                &installed(true, true, None),
                Err(Reason::Hardware),
                false
            )
            .state,
            AccessState::Granted
        );
        assert_eq!(
            access_for(cap, &installed(false, true, None), Ok(()), false).state,
            AccessState::NeedsPermission
        );
        assert_eq!(
            access_for(
                cap,
                &installed(false, false, Some(Reason::MissingTool)),
                Ok(()),
                false
            ),
            Access::unavailable(Reason::MissingTool)
        );
    }

    #[test]
    fn access_serializes_like_the_spec() {
        assert_eq!(
            Access::new(AccessState::NeedsPermission).to_json(),
            json!({"state": "needs_permission", "reason": null})
        );
        let mut a = Access::unavailable(Reason::Driver);
        a.subject = Some("0000:01:00.0".into());
        assert_eq!(
            a.to_json(),
            json!({"state": "unavailable", "reason": "driver", "subject": "0000:01:00.0"})
        );
        assert_eq!(
            Capability::parse("disk_health"),
            Some(Capability::DiskHealth)
        );
        assert_eq!(Capability::DiskHealth.family(), Family::Disk);
    }
}

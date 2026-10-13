// SPDX-License-Identifier: GPL-3.0-or-later
//! Preferred microphone (R§4.3, §5.1.8).

use super::{Device, DeviceId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputDecision {
    /// Use whatever the system input is.
    Follow,
    /// Make this source the system default.
    SetDefault(DeviceId),
    /// The preferred source is not connected; keep the preference.
    Unavailable,
}

pub fn resolve_input(
    preferred: &str,
    priority_active: bool,
    sources: &[Device],
    current: Option<&str>,
) -> InputDecision {
    if priority_active || preferred.is_empty() {
        return InputDecision::Follow;
    }
    match sources
        .iter()
        .find(|s| s.id == preferred && s.is_available())
    {
        Some(_) if current == Some(preferred) => InputDecision::Follow,
        Some(_) => InputDecision::SetDefault(preferred.to_string()),
        None => InputDecision::Unavailable,
    }
}

/// The system input before Ubikit's first override, and what Ubikit set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputRestore {
    pub original: Option<DeviceId>,
    pub applied: DeviceId,
}

/// The source to put back when the feature stops: only if nobody changed
/// the input since Ubikit set it and the original still exists.
pub fn restorable_input(
    restore: &InputRestore,
    current: Option<&str>,
    sources: &[Device],
) -> Option<DeviceId> {
    let original = restore.original.as_deref()?;
    (current == Some(restore.applied.as_str())
        && original != restore.applied
        && sources.iter().any(|s| s.id == original))
    .then(|| original.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::tests::dev;
    use crate::sound::{Availability, Port};

    #[test]
    fn preference_resolution() {
        let sources = [dev("builtin", "Built-in"), dev("usb", "USB Mic")];
        assert_eq!(
            resolve_input("", false, &sources, Some("builtin")),
            InputDecision::Follow
        );
        assert_eq!(
            resolve_input("usb", false, &sources, Some("builtin")),
            InputDecision::SetDefault("usb".into())
        );
        assert_eq!(
            resolve_input("usb", false, &sources, Some("usb")),
            InputDecision::Follow
        );
        assert_eq!(
            resolve_input("gone", false, &sources, Some("builtin")),
            InputDecision::Unavailable
        );
        let mut unplugged = dev("usb", "USB Mic");
        unplugged.ports = vec![Port {
            available: Availability::No,
            ..Port::default()
        }];
        assert_eq!(
            resolve_input("usb", false, &[unplugged], Some("builtin")),
            InputDecision::Unavailable
        );
    }

    #[test]
    fn priority_makes_the_preference_dormant() {
        let sources = [dev("usb", "USB Mic")];
        assert_eq!(
            resolve_input("usb", true, &sources, Some("builtin")),
            InputDecision::Follow
        );
    }

    #[test]
    fn restore_only_while_still_applied_and_original_exists() {
        let sources = [dev("builtin", "Built-in"), dev("usb", "USB Mic")];
        let r = InputRestore {
            original: Some("builtin".into()),
            applied: "usb".into(),
        };
        assert_eq!(
            restorable_input(&r, Some("usb"), &sources),
            Some("builtin".into())
        );
        assert_eq!(restorable_input(&r, Some("builtin"), &sources), None);
        assert_eq!(restorable_input(&r, Some("usb"), &sources[1..]), None);
        let none = InputRestore {
            original: None,
            applied: "usb".into(),
        };
        assert_eq!(restorable_input(&none, Some("usb"), &sources), None);
    }
}

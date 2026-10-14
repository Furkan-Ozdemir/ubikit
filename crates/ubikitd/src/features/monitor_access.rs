// SPDX-License-Identifier: GPL-3.0-or-later
//! `grant_access`, `revoke_access` and `refresh_access` of the disk and
//! power monitors (spec §9.5). Granting opens GNOME's polkit dialog through
//! the helper and never blocks the runtime: the answer comes back as
//! `_access`.

use std::collections::BTreeMap;
use std::rc::Rc;

use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::feature::InvokeError;
use ubikit_core::monitor::access::{Capability, HelperState};

use super::args::{invalid, str_arg};
use crate::metrics::hub::MetricsHub;
use crate::metrics::GrantError;

/// Per-capability "Access was not granted." texts shown under the row.
pub type Messages = BTreeMap<Capability, String>;

fn capability(args: &Value, expected: Capability) -> Result<Capability, InvokeError> {
    match Capability::parse(str_arg(args, "capability")?) {
        Some(c) if c == expected => Ok(c),
        _ => Err(invalid("capability")),
    }
}

/// Handles the three access actions; `None` for anything else.
pub fn handle(
    hub: &Rc<MetricsHub>,
    feature: &'static str,
    expected: Capability,
    action: &str,
    args: &Value,
    messages: &mut Messages,
) -> Option<Result<(), InvokeError>> {
    Some(match action {
        "grant_access" => {
            capability(args, expected).and_then(|cap| grant(hub, feature, cap, messages))
        }
        "revoke_access" => capability(args, expected).map(|cap| {
            messages.remove(&cap);
            let (helper, weak) = (hub.sources().helper.clone(), Rc::downgrade(hub));
            hub.spawn(async move {
                if let Err(e) = helper.revoke(cap).await {
                    tracing::warn!("cannot remove access to {}: {e}", cap.as_str());
                }
                if let Some(hub) = weak.upgrade() {
                    hub.refresh_access();
                }
            });
        }),
        "refresh_access" => {
            if args.get("capability").is_some() {
                if let Err(e) = capability(args, expected) {
                    return Some(Err(e));
                }
            }
            hub.refresh_access();
            Ok(())
        }
        _ => return None,
    })
}

fn grant(
    hub: &Rc<MetricsHub>,
    feature: &'static str,
    cap: Capability,
    messages: &mut Messages,
) -> Result<(), InvokeError> {
    match hub.helper_state() {
        HelperState::Missing | HelperState::Outdated => {
            return Err(InvokeError::Failed(gettext(
                "The administrator helper is not installed",
            )))
        }
        HelperState::Unreachable => {
            return Err(InvokeError::Failed(gettext(
                "The administrator helper is not responding",
            )))
        }
        HelperState::Installed => {}
    }
    if hub.access_pending(cap) {
        // Its dialog is already open; its answer will come as `_access`.
        return Ok(());
    }
    messages.remove(&cap);
    hub.set_access_pending(cap, true);
    let (helper, weak) = (hub.sources().helper.clone(), Rc::downgrade(hub));
    hub.spawn(async move {
        let result = match helper.grant(cap).await {
            Ok(()) => "ok",
            Err(GrantError::Denied) => "denied",
            Err(GrantError::Cancelled) => "cancelled",
            Err(GrantError::Missing) => "missing",
            Err(GrantError::Failed(e)) => {
                tracing::warn!("granting {} failed: {e}", cap.as_str());
                "failed"
            }
        };
        if let Some(hub) = weak.upgrade() {
            hub.post(
                feature,
                "_access",
                json!({"capability": cap.as_str(), "result": result}),
            );
        }
    });
    Ok(())
}

/// `_access`: the dialog closed. The helper status is asked again: success
/// starts the measurement at once (plan rule 6), and a helper that vanished
/// during the dialog shows as missing.
pub fn on_result(hub: &MetricsHub, args: &Value, messages: &mut Messages) {
    let Some(cap) = args["capability"].as_str().and_then(Capability::parse) else {
        return;
    };
    hub.set_access_pending(cap, false);
    match args["result"].as_str() {
        Some("ok") => {
            messages.remove(&cap);
        }
        _ => {
            messages.insert(cap, gettext("Access was not granted."));
        }
    }
    hub.refresh_access();
}

/// One `access` entry with the optional message.
pub fn entry(hub: &MetricsHub, cap: Capability, messages: &Messages) -> Value {
    let mut v = hub.access(cap).to_json();
    if let Some(m) = messages.get(&cap) {
        v["message"] = json!(m);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;
    use ubikit_core::monitor::access::AccessState;
    use ubikit_core::monitor::Family;

    #[test]
    fn grant_needs_the_helper() {
        let h = MonitorHarness::new(json!({"rapl_present": true}));
        h.hub.attach(Family::Power);
        h.spawner.run();
        let mut m = Messages::new();
        let r = handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "grant_access",
            &json!({"capability": "system_power"}),
            &mut m,
        );
        assert_eq!(
            r,
            Some(Err(InvokeError::Failed(
                "The administrator helper is not installed".into()
            )))
        );
        let wrong = handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "grant_access",
            &json!({"capability": "disk_health"}),
            &mut m,
        );
        assert!(matches!(wrong, Some(Err(InvokeError::InvalidArgs(_)))));
        assert!(handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "eject",
            &json!({}),
            &mut m
        )
        .is_none());
    }

    #[test]
    fn a_second_grant_while_one_is_pending_opens_no_second_dialog() {
        let h = MonitorHarness::new(json!({
            "rapl_present": true,
            "helper": {"installed": true, "caps": {"system_power": {"supported": true, "granted": false}}}
        }));
        h.hub.attach(Family::Power);
        h.spawner.run();
        h.fake.take_calls();
        let mut m = Messages::new();
        let args = json!({"capability": "system_power"});
        for _ in 0..2 {
            assert_eq!(
                handle(
                    &h.hub,
                    "monitor_power",
                    Capability::SystemPower,
                    "grant_access",
                    &args,
                    &mut m
                ),
                Some(Ok(()))
            );
        }
        h.spawner.run();
        let grants = h
            .fake
            .take_calls()
            .into_iter()
            .filter(|c| c.op == "helper_grant")
            .count();
        assert_eq!(grants, 1);
    }

    #[test]
    fn pending_then_granted_or_back_with_a_message() {
        let h = MonitorHarness::new(json!({
            "rapl_present": true,
            "helper": {"installed": true, "caps": {"system_power": {"supported": true, "granted": false}},
                       "grant_result": "denied"}
        }));
        h.hub.attach(Family::Power);
        h.spawner.run();
        let mut m = Messages::new();
        let args = json!({"capability": "system_power"});
        assert_eq!(
            handle(
                &h.hub,
                "monitor_power",
                Capability::SystemPower,
                "grant_access",
                &args,
                &mut m
            ),
            Some(Ok(()))
        );
        assert_eq!(
            h.hub.access(Capability::SystemPower).state,
            AccessState::Pending
        );
        h.spawner.run();
        let posted: Vec<Value> = h
            .drain()
            .into_iter()
            .filter(|(_, a, _)| *a == "_access")
            .map(|(_, _, v)| v)
            .collect();
        assert_eq!(
            posted,
            [json!({"capability": "system_power", "result": "denied"})]
        );
        on_result(&h.hub, &posted[0], &mut m);
        let e = entry(&h.hub, Capability::SystemPower, &m);
        assert_eq!(
            e,
            json!({"state": "needs_permission", "reason": null, "message": "Access was not granted."})
        );

        h.fake
            .apply_op(&json!({"op": "helper", "grant_result": "ok"}))
            .unwrap();
        handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "grant_access",
            &args,
            &mut m,
        );
        h.spawner.run();
        let posted: Vec<Value> = h
            .drain()
            .into_iter()
            .filter(|(_, a, _)| *a == "_access")
            .map(|(_, _, v)| v)
            .collect();
        on_result(&h.hub, &posted[0], &mut m);
        h.spawner.run();
        assert_eq!(
            entry(&h.hub, Capability::SystemPower, &m),
            json!({"state": "granted", "reason": null})
        );

        handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "revoke_access",
            &args,
            &mut m,
        );
        h.spawner.run();
        assert_eq!(
            h.hub.access(Capability::SystemPower).state,
            AccessState::NeedsPermission
        );
    }
}

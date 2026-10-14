// SPDX-License-Identifier: GPL-3.0-or-later
//! Access rows (spec §9.4–9.5, §10.5): one row per `access` entry of a
//! monitor's state, inside that monitor's row of the "Features" group.
//! Readings that need administrator permission are opt-in per metric: the
//! row says so, offers "Grant Access", and measuring starts once granted.

use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};

use super::helper_install::{self, PkexecOutcome};
use super::Ctx;
use crate::i18n::fill;
use crate::live;

#[derive(Debug, PartialEq)]
pub enum Suffix {
    Grant,
    Revoke,
    Spinner,
    None,
}

#[derive(Debug, PartialEq)]
pub struct RowModel {
    pub title: String,
    pub subtitle: String,
    pub suffix: Suffix,
}

/// One access row (spec §10.5). `key` is the `access` map key, `entry` its
/// value; unknown keys get no row.
pub fn row_model(key: &str, entry: &Value) -> Option<RowModel> {
    let title = match key {
        "system_power" => gettext("System power"),
        "disk_health" => gettext("Disk health (SMART details)"),
        "gpu_usage" => gettext("GPU usage"),
        "network_apps" => gettext("Network use per app"),
        "energy_impact" => gettext("Energy use per app"),
        _ => return None,
    };
    let needs = match key {
        "system_power" => gettext(
            "This reading needs administrator permission. Measuring starts as soon as you grant access. Ubikit only reads average watts over at least 1 second; raw energy counters never leave the helper.",
        ),
        _ => gettext(
            "This reading needs administrator permission. Measuring starts as soon as you grant access. Adds power cycles, total read and written, and health percentage; the serial number is not read.",
        ),
    };
    let (subtitle, suffix) = match (entry["state"].as_str(), entry["reason"].as_str()) {
        (Some("needs_permission"), _) => (needs, Suffix::Grant),
        (Some("pending"), _) => (gettext("Waiting for permission…"), Suffix::Spinner),
        (Some("granted"), _) => (gettext("Permission granted. Measuring."), Suffix::Revoke),
        (Some("unavailable"), reason) => (unavailable_note(key, reason), Suffix::None),
        _ => return None,
    };
    Some(RowModel {
        title,
        subtitle,
        suffix,
    })
}

fn unavailable_note(key: &str, reason: Option<&str>) -> String {
    match (key, reason) {
        ("gpu_usage", _) => gettext(
            "This driver (nouveau) does not report GPU usage. Temperature is shown.",
        ),
        ("network_apps", _) => gettext(
            "Network use per app needs counting rules or an eBPF program in the kernel; Ubikit's read-only helper does not do that.",
        ),
        ("energy_impact", _) => gettext(
            "Linux does not measure energy per app; the list adds up each app's CPU and GPU share.",
        ),
        (_, Some("missing_tool")) => gettext(
            "This reading needs the smartmontools package (sudo apt install smartmontools).",
        ),
        _ => gettext("Not available on this hardware."),
    }
}

/// The widget name of a row (settings search lands on it); only the keys
/// of `row_model` get a row.
fn row_name(key: &str) -> &'static str {
    match key {
        "system_power" => "monitor-access-system-power",
        "disk_health" => "monitor-access-disk-health",
        "gpu_usage" => "monitor-access-gpu-usage",
        "network_apps" => "monitor-access-network-apps",
        "energy_impact" => "monitor-access-energy-impact",
        _ => "",
    }
}

/// The capability behind a grantable row and the feature that owns it.
pub fn capability(key: &str) -> Option<(&'static str, &'static str)> {
    match key {
        "system_power" => Some(("monitor_power", "system_power")),
        "disk_health" => Some(("monitor_disk", "disk_health")),
        _ => None,
    }
}

/// A grant that was refused or cancelled: the service put the row back and
/// left a `message` on the entry.
pub fn refused(entry: &Value) -> bool {
    entry["message"].as_str().is_some_and(|m| !m.is_empty())
}

/// The rows for a feature's `access` map, in key order.
pub fn rows(ctx: &Rc<Ctx>, access: &Value) -> Vec<adw::ActionRow> {
    let Some(entries) = access.as_object() else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|(key, entry)| {
            let model = row_model(key, entry)?;
            Some(build_row(ctx, key, entry, model))
        })
        .collect()
}

fn build_row(ctx: &Rc<Ctx>, key: &str, entry: &Value, model: RowModel) -> adw::ActionRow {
    let subtitle = if refused(entry) {
        format!(
            "{}\n{}",
            model.subtitle,
            gettext("Permission was not granted.")
        )
    } else {
        model.subtitle
    };
    let row = adw::ActionRow::builder()
        .name(row_name(key))
        .use_markup(false)
        .title(model.title)
        .subtitle(subtitle)
        .build();
    let cap = capability(key);
    match (model.suffix, cap) {
        (Suffix::Grant, Some((feature, cap))) => {
            let button = gtk::Button::builder()
                .label(gettext("Grant Access"))
                .valign(gtk::Align::Center)
                .css_classes(["suggested-action"])
                .build();
            let weak = Rc::downgrade(ctx);
            button.connect_clicked(move |button| {
                let Some(ctx) = weak.upgrade() else { return };
                // One click per dialog; the row is rebuilt when the state moves.
                button.set_sensitive(false);
                let button = button.downgrade();
                glib::spawn_future_local(async move {
                    let helper = helper_state(&ctx);
                    grant(ctx, feature, cap, &helper).await;
                    if let Some(button) = button.upgrade() {
                        button.set_sensitive(true);
                    }
                });
            });
            row.add_suffix(&button);
        }
        (Suffix::Revoke, Some((feature, cap))) => {
            let button = gtk::Button::builder()
                .label(gettext("Revoke Access"))
                .valign(gtk::Align::Center)
                .build();
            let weak = Rc::downgrade(ctx);
            button.connect_clicked(move |_| {
                if let Some(ctx) = weak.upgrade() {
                    live::send(
                        &ctx.proxy,
                        feature,
                        &ctx.toast,
                        "revoke_access",
                        json!({"capability": cap}),
                    );
                }
            });
            row.add_suffix(&button);
        }
        (Suffix::Spinner, _) => {
            row.add_suffix(
                &gtk::Spinner::builder()
                    .spinning(true)
                    .valign(gtk::Align::Center)
                    .build(),
            );
        }
        _ => {}
    }
    row
}

/// The helper state the power or disk feature reports (`missing` when
/// neither has said yet).
pub fn helper_state(ctx: &Ctx) -> String {
    let states = ctx.states.borrow();
    ["monitor_power", "monitor_disk"]
        .iter()
        .find_map(|id| states.get(*id)?["helper"].as_str().map(str::to_string))
        .unwrap_or_else(|| "missing".to_string())
}

pub fn toast(ctx: &Ctx, text: &str) {
    if let Some(overlay) = ctx.toast.upgrade() {
        live::toast(&overlay, text);
    }
}

/// "Grant Access": without a usable helper, install it and grant in one
/// pkexec step (§9.6); otherwise ask the service to grant.
async fn grant(ctx: Rc<Ctx>, feature: &'static str, cap: &'static str, helper: &str) {
    if helper == "missing" || helper == "outdated" {
        match helper_install::install_and_grant(&ctx, cap).await {
            PkexecOutcome::Done => {}
            PkexecOutcome::Cancelled => return toast(&ctx, &gettext("Installation cancelled.")),
            PkexecOutcome::Failed(e) => {
                return toast(&ctx, &fill(&gettext("Installation failed: {}"), &[&e]))
            }
        }
        let _ = live::invoke(
            &ctx.proxy,
            feature,
            "refresh_access",
            json!({"capability": cap}),
        )
        .await;
        return;
    }
    if let Err(e) = live::invoke(
        &ctx.proxy,
        feature,
        "grant_access",
        json!({"capability": cap}),
    )
    .await
    {
        toast(&ctx, &e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rows_follow_the_access_state() {
        let row = row_model("system_power", &json!({"state": "needs_permission"})).unwrap();
        assert_eq!(row.title, "System power");
        assert_eq!(row.suffix, Suffix::Grant);
        assert!(row.subtitle.contains("administrator permission"));
        assert!(row.subtitle.contains("Measuring starts"));
        let row = row_model("disk_health", &json!({"state": "granted"})).unwrap();
        assert_eq!(row.suffix, Suffix::Revoke);
        assert_eq!(row.subtitle, "Permission granted. Measuring.");
        let row = row_model("disk_health", &json!({"state": "pending"})).unwrap();
        assert_eq!(row.suffix, Suffix::Spinner);
    }

    #[test]
    fn unavailable_rows_explain_why_without_a_button() {
        let row = row_model(
            "disk_health",
            &json!({"state": "unavailable", "reason": "missing_tool"}),
        )
        .unwrap();
        assert_eq!(row.suffix, Suffix::None);
        assert!(row.subtitle.contains("smartmontools"));
        let row = row_model(
            "gpu_usage",
            &json!({"state": "unavailable", "reason": "driver"}),
        )
        .unwrap();
        assert!(row.subtitle.contains("nouveau"));
        let row = row_model(
            "system_power",
            &json!({"state": "unavailable", "reason": "hardware"}),
        )
        .unwrap();
        assert_eq!(row.subtitle, "Not available on this hardware.");
    }

    #[test]
    fn unknown_keys_and_states_get_no_row() {
        assert_eq!(row_model("fan_speed", &json!({"state": "granted"})), None);
        assert_eq!(row_model("system_power", &json!({})), None);
    }

    #[test]
    fn grantable_rows_name_their_feature_and_capability() {
        assert_eq!(
            capability("disk_health"),
            Some(("monitor_disk", "disk_health"))
        );
        assert_eq!(
            capability("system_power"),
            Some(("monitor_power", "system_power"))
        );
        assert_eq!(capability("gpu_usage"), None);
    }

    #[test]
    fn a_refused_grant_is_noted_under_the_row() {
        let entry = json!({"state": "needs_permission", "message": "Access was not granted."});
        assert!(refused(&entry));
        assert!(!refused(&json!({"state": "needs_permission"})));
    }
}

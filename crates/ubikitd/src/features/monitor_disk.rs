// SPDX-License-Identifier: GPL-3.0-or-later
//! Disk monitor (spec §3.6, §7.5): volumes, activity, SMART, eject, the
//! Low disk space alert and disk-health access.

use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::access::Capability;
use ubikit_core::monitor::alerts::{low_disk, AlertKind};
use ubikit_core::monitor::disk::{is_excluded, SmartView};
use ubikit_core::monitor::format;
use ubikit_core::monitor::prefs::{clean_excluded, AlertPrefs};
use ubikit_core::monitor::{int, num1, Family, Kind, Mono, Need};
use ubikit_core::settings::{get_str_list, DISK_EJECT_EXCLUDED};
use ubikit_core::toggles::{eject_candidates, eject_plan};

use super::args::{invalid, str_arg};
use super::monitor_access::{self as access, Messages};
use super::monitor_common::{self as common, View};
use crate::i18n::fill;
use crate::metrics::hub::MetricsHub;
use crate::metrics::SourceError;

pub const ID: &str = "monitor_disk";
const F: Family = Family::Disk;
const CAP: Capability = Capability::DiskHealth;
/// After UDisks2 could not be reached, ejects fail at once this long.
pub(crate) const UDISKS_RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Default, PartialEq)]
struct EjectOutcome {
    id: String,
    ok: bool,
    message: Option<String>,
}

pub struct MonitorDisk {
    hub: Rc<MetricsHub>,
    view: View,
    alerts: AlertPrefs,
    excluded: Vec<String>,
    busy: bool,
    last: Option<EjectOutcome>,
    /// When an eject last found UDisks2 unreachable.
    udisks_down_at: Option<Mono>,
    messages: Messages,
}

pub(crate) fn unreachable_text() -> String {
    gettext("Cannot reach the disk service")
}

/// The `eject.last` message. Every variant carries or maps to our own
/// translated text: `Failed` is built by the UDisks source from its
/// translated messages (never UDisks' raw error text, which can name
/// the drive's serial number).
pub(crate) fn eject_message(e: &SourceError) -> String {
    match e {
        SourceError::Failed(text) => text.clone(),
        SourceError::Unavailable(_) => unreachable_text(),
        SourceError::NotFound => gettext("The disk was not found"),
        SourceError::Denied | SourceError::NotAuthorized => {
            gettext("Not allowed to eject this disk")
        }
    }
}

fn smart_json(s: &SmartView) -> Value {
    json!({
        "status": s.status, "temperature": num1(s.temperature), "power_on_hours": s.power_on_hours,
        "power_cycles": s.power_cycles, "health": s.health, "total_read": s.total_read,
        "total_written": s.total_written,
    })
}

impl MonitorDisk {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorDisk {
            hub,
            view: View::default(),
            alerts: AlertPrefs::default(),
            excluded: Vec::new(),
            busy: false,
            last: None,
            udisks_down_at: None,
            messages: Messages::new(),
        }
    }

    /// UDisks2 was unreachable moments ago (spec §12: `eject` fails).
    fn udisks_down(&self) -> Result<(), InvokeError> {
        let now = self.hub.now();
        match self.udisks_down_at {
            Some(at) if now.saturating_sub(at) < UDISKS_RETRY => {
                Err(InvokeError::Failed(unreachable_text()))
            }
            _ => Ok(()),
        }
    }

    fn compute(&self) -> Map<String, Value> {
        let hub = &self.hub;
        let (activity, smart) = (
            hub.has_need(F, Need::Activity),
            hub.has_need(F, Need::Smart),
        );
        let r = hub.readings();
        let volumes: Vec<Value> = r
            .disk
            .volumes
            .iter()
            .map(|v| {
                let mut o = json!({
                    "id": v.id, "name": v.name, "mount": v.mount, "fs": v.fs, "internal": v.internal,
                    "ejectable": v.ejectable, "excluded": is_excluded(v, &self.excluded),
                    "total": v.total, "used": v.used, "available": v.available,
                });
                if activity {
                    let io = r.disk.volume_io(v);
                    o["read"] = int(io.read);
                    o["write"] = int(io.write);
                    o["session_read"] = json!(io.session_read);
                    o["session_written"] = json!(io.session_written);
                }
                if smart {
                    o["smart"] = r.disk.volume_smart(v).map_or(Value::Null, smart_json);
                }
                o
            })
            .collect();
        let mut m = Map::new();
        m.insert("read".into(), int(r.disk.read));
        m.insert("write".into(), int(r.disk.write));
        m.insert("volumes".into(), Value::Array(volumes));
        let last = self.last.as_ref().map(|l| {
            json!({"id": l.id, "outcome": if l.ok { "ejected" } else { "failed" }, "message": l.message})
        });
        m.insert("eject".into(), json!({"busy": self.busy, "last": last}));
        drop(r);
        m.insert(
            "access".into(),
            json!({ "disk_health": access::entry(hub, CAP, &self.messages) }),
        );
        m.insert("helper".into(), json!(hub.helper_state().as_str()));
        common::history_fields(hub, F, &mut m);
        m
    }

    fn refresh(&mut self, force: bool) {
        let fresh = self.compute();
        if force {
            self.view.force(|| fresh);
        } else {
            let hub = self.hub.clone();
            self.view.refresh(&hub, F, || fresh);
        }
    }

    fn read_prefs(&mut self, ctx: &FeatureCtx<'_>) {
        self.alerts = AlertPrefs::read(ctx.settings);
        let stored =
            get_str_list(ctx.settings, &schema_id(ID), DISK_EJECT_EXCLUDED).unwrap_or_default();
        self.excluded = clean_excluded(&stored);
    }

    fn check_alert(&self, fresh: &[Kind]) {
        let Some(limit) = self.alerts.disk_free else {
            return;
        };
        if !fresh.contains(&Kind::DiskUsage) {
            return;
        }
        let volumes: Vec<(String, u64, u64)> = self
            .hub
            .readings()
            .disk
            .volumes
            .iter()
            .map(|v| (v.name.clone(), v.total, v.available))
            .collect();
        if let Some(name) = low_disk(&volumes, limit) {
            let percent = format::percent(f64::from(limit) / 100.0, &common::locale());
            common::send_alert(
                &self.hub,
                AlertKind::Disk,
                gettext("Low disk space"),
                fill(&gettext("{} has less than {} free."), &[name, &percent]),
            );
        }
    }

    /// Ejects the given volumes one after another, reporting each.
    fn eject(&mut self, ids: Vec<String>) {
        self.busy = true;
        let (disks, weak) = (self.hub.sources().disks.clone(), Rc::downgrade(&self.hub));
        self.hub.spawn(async move {
            let count = ids.len();
            for (i, id) in ids.into_iter().enumerate() {
                let result = disks.eject(&id).await;
                let unreachable = matches!(result, Err(SourceError::Unavailable(_)));
                let message = result.as_ref().err().map(eject_message);
                let Some(hub) = weak.upgrade() else { return };
                hub.post(
                    ID,
                    "_eject",
                    json!({"id": id, "ok": result.is_ok(), "message": message,
                    "unreachable": unreachable, "done": i + 1 == count}),
                );
            }
        });
    }
}

#[async_trait(?Send)]
impl Feature for MonitorDisk {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.read_prefs(ctx);
        common::start(&self.hub, F, ctx);
        self.refresh(true);
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
        self.busy = false;
        self.last = None;
        self.udisks_down_at = None;
        self.messages.clear();
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let hub = self.hub.clone();
        match action {
            "_metrics" => {
                let (fresh, plan) = common::metrics_args(&args);
                self.check_alert(&fresh);
                self.refresh(plan);
                return Ok(Value::Null);
            }
            "_eject" => {
                self.last = Some(EjectOutcome {
                    id: args["id"].as_str().unwrap_or_default().to_string(),
                    ok: args["ok"].as_bool().unwrap_or(false),
                    message: args["message"].as_str().map(str::to_string),
                });
                if args["done"].as_bool().unwrap_or(true) {
                    self.busy = false;
                }
                self.udisks_down_at = args["unreachable"]
                    .as_bool()
                    .unwrap_or(false)
                    .then(|| hub.now());
                hub.read_now(Kind::DiskUsage);
                self.refresh(true);
                return Ok(Value::Null);
            }
            "_access" => {
                access::on_result(&hub, &args, &mut self.messages);
                self.refresh(true);
                return Ok(Value::Null);
            }
            "eject" => {
                let id = str_arg(&args, "id")?.to_string();
                let (ejectable, candidate) = {
                    let r = hub.readings();
                    let volumes = &r.disk.volumes;
                    (
                        volumes.iter().any(|v| v.id == id && v.ejectable),
                        eject_candidates(volumes, &self.excluded)
                            .iter()
                            .any(|v| v.id == id),
                    )
                };
                if !ejectable {
                    return Err(invalid("id"));
                }
                // Ejecting detaches every file system of the drive: a drive
                // with an excluded volume is left alone (the §8.2 rule).
                if !candidate {
                    return Err(InvokeError::Failed(gettext(
                        "This drive also holds an excluded volume",
                    )));
                }
                self.udisks_down()?;
                if !self.busy {
                    self.eject(vec![id]);
                }
            }
            "eject_all" => {
                // One eject per drive, skipping every drive that holds an
                // excluded volume (`toggles::eject_candidates`, spec §8.2).
                let ids: Vec<String> = {
                    let r = hub.readings();
                    eject_plan(&eject_candidates(&r.disk.volumes, &self.excluded))
                        .into_iter()
                        .map(|t| t.device)
                        .collect()
                };
                if !ids.is_empty() {
                    self.udisks_down()?;
                }
                if !ids.is_empty() && !self.busy {
                    self.eject(ids);
                }
            }
            _ => {
                if let Some(result) =
                    access::handle(&hub, ID, CAP, action, &args, &mut self.messages)
                {
                    result?;
                } else {
                    match common::common_action(&hub, F, action, &args) {
                        Some(result) => {
                            if let Some(special) = result? {
                                return Ok(special);
                            }
                        }
                        None => return Err(InvokeError::UnknownAction(action.into())),
                    }
                }
            }
        }
        self.refresh(true);
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read_prefs(ctx);
        common::settings_changed(&self.hub, F, ctx);
        self.refresh(true);
    }

    fn state(&self) -> Map<String, Value> {
        self.view.state(&self.hub, F)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;
    use futures_executor::block_on;
    use ubikit_core::settings::{SettingValue, ALERT_FREE_PERCENT, ALERT_LOW_SPACE};

    const MOUNTS: &str = "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n90 33 8:33 / /media/u/STICK rw - vfat /dev/sdc1 rw\n";

    fn harness() -> MonitorHarness {
        MonitorHarness::new(json!({
            "mountinfo": MOUNTS,
            "statvfs": {
                "/": {"blocks": 60984407, "bfree": 21923288, "bavail": 1000000, "frsize": 4096},
                "/media/u/STICK": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096}
            },
            "block_devices": [
                {"name": "sdb", "dev": "8:16"}, {"name": "sdb2", "dev": "8:18", "parent": "sdb"},
                {"name": "sdc", "dev": "8:32", "removable": true, "usb": true},
                {"name": "sdc1", "dev": "8:33", "parent": "sdc", "label": "STICK", "uuid": "AB-12"}
            ],
            "diskstats": "8 16 sdb 0 0 0 0 0 0 0 0 0 0 0\n8 32 sdc 0 0 0 0 0 0 0 0 0 0 0\n",
            "udisks": {"available": true, "smart": {"sdb": {"status": "verified", "temperature": 40.0, "power_on_hours": 2785}}}
        }))
    }

    fn deliver(h: &MonitorHarness, f: &mut MonitorDisk) {
        h.spawner.run();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    #[test]
    fn volumes_activity_and_smart() {
        let h = harness();
        let mut f = MonitorDisk::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage", "activity", "smart"]}),
        ))
        .unwrap();
        deliver(&h, &mut f);
        let s = f.state();
        let v = s["volumes"].as_array().unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(
            (
                v[0]["name"].clone(),
                v[0]["fs"].clone(),
                v[0]["internal"].clone()
            ),
            (json!("System"), json!("EXT4"), json!(true))
        );
        assert_eq!(v[0]["smart"]["status"], "verified");
        assert_eq!(v[0]["smart"]["power_on_hours"], 2785);
        assert_eq!(v[1]["ejectable"], true);
        assert_eq!(v[1]["smart"], Value::Null);
        assert_eq!(v[0]["read"], Value::Null); // first diskstats sample is a baseline
        assert_eq!(
            s["access"]["disk_health"],
            json!({"state": "unavailable", "reason": "missing_tool"})
        );
        assert_eq!(s["helper"], "missing");
    }

    #[test]
    fn eject_checks_the_volume_and_reports() {
        let h = harness();
        h.patch(json!({"udisks": {"eject_fail": {}}}));
        let mut f = MonitorDisk::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage"]}),
        ))
        .unwrap();
        assert!(matches!(
            block_on(f.invoke(&h.ctx(), "eject", json!({"id": "/dev/sdb2"}))),
            Err(InvokeError::InvalidArgs(_))
        ));
        let s = block_on(f.invoke(&h.ctx(), "eject", json!({"id": "/dev/sdc1"}))).unwrap();
        assert_eq!(s["eject"]["busy"], true);
        deliver(&h, &mut f);
        let s = f.state();
        assert_eq!(
            s["eject"],
            json!({"busy": false, "last": {"id": "/dev/sdc1", "outcome": "ejected", "message": null}})
        );
        assert_eq!(s["volumes"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn eject_failures_keep_the_udisks_text_or_name_the_missing_service() {
        let h = harness();
        h.patch(json!({"udisks": {"eject_fail": {"/dev/sdc1": "Device is busy"}}}));
        let mut f = MonitorDisk::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage"]}),
        ))
        .unwrap();
        let eject = json!({"id": "/dev/sdc1"});
        block_on(f.invoke(&h.ctx(), "eject", eject.clone())).unwrap();
        deliver(&h, &mut f);
        assert_eq!(
            f.state()["eject"],
            json!({"busy": false, "last": {"id": "/dev/sdc1", "outcome": "failed", "message": "Device is busy"}})
        );

        // UDisks2 missing: a translated text, then refused at once for 30 s.
        h.patch(json!({"udisks": {"available": false}}));
        block_on(f.invoke(&h.ctx(), "eject", eject.clone())).unwrap();
        deliver(&h, &mut f);
        assert_eq!(
            f.state()["eject"]["last"],
            json!({"id": "/dev/sdc1", "outcome": "failed", "message": "Cannot reach the disk service"})
        );
        h.calls("eject");
        let refused = Err(InvokeError::Failed("Cannot reach the disk service".into()));
        assert_eq!(
            block_on(f.invoke(&h.ctx(), "eject", eject.clone())),
            refused
        );
        assert_eq!(
            block_on(f.invoke(&h.ctx(), "eject_all", json!({}))),
            refused
        );
        assert!(h.calls("eject").is_empty());
        h.advance(30_000);
        let s = block_on(f.invoke(&h.ctx(), "eject", eject)).unwrap();
        assert_eq!(s["eject"]["busy"], true);
        assert_eq!(h.calls("eject").len(), 0); // queued, not run yet
        h.spawner.run();
        assert_eq!(h.calls("eject").len(), 1);
    }

    #[test]
    fn eject_all_skips_excluded_drives() {
        let mut h = harness();
        h.set(
            ID,
            DISK_EJECT_EXCLUDED,
            SettingValue::StrList(vec!["  stick ".into()]),
        );
        let mut f = MonitorDisk::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage"]}),
        ))
        .unwrap();
        assert_eq!(f.state()["volumes"][1]["excluded"], true);
        let s = block_on(f.invoke(&h.ctx(), "eject_all", json!({}))).unwrap();
        assert_eq!(s["eject"]["busy"], false);
        assert!(h.calls("eject").is_empty());
    }

    /// A root disk and a USB stick with two mounted partitions.
    fn two_partition_harness() -> MonitorHarness {
        MonitorHarness::new(json!({
            "mountinfo": "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n\
                90 33 8:33 / /media/u/STICK rw - vfat /dev/sdc1 rw\n\
                91 33 8:34 / /media/u/USB2 rw - vfat /dev/sdc2 rw\n",
            "statvfs": {
                "/": {"blocks": 60984407, "bfree": 21923288, "bavail": 1000000, "frsize": 4096},
                "/media/u/STICK": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096},
                "/media/u/USB2": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096}
            },
            "block_devices": [
                {"name": "sdb", "dev": "8:16"}, {"name": "sdb2", "dev": "8:18", "parent": "sdb"},
                {"name": "sdc", "dev": "8:32", "removable": true, "usb": true},
                {"name": "sdc1", "dev": "8:33", "parent": "sdc", "label": "STICK"},
                {"name": "sdc2", "dev": "8:34", "parent": "sdc", "label": "USB2"}
            ],
            "diskstats": "8 16 sdb 0 0 0 0 0 0 0 0 0 0 0\n8 32 sdc 0 0 0 0 0 0 0 0 0 0 0\n",
            "udisks": {"available": true}
        }))
    }

    fn watch(h: &MonitorHarness, f: &mut MonitorDisk) {
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage"]}),
        ))
        .unwrap();
    }

    #[test]
    fn an_excluded_partition_protects_its_whole_drive() {
        // Final review R2: UDisks2 unmounts every file system of the drive,
        // so neither Eject All nor a single eject may touch a drive that
        // holds an excluded volume (the quick_toggles rule, spec §8.2).
        let mut h = two_partition_harness();
        h.set(
            ID,
            DISK_EJECT_EXCLUDED,
            SettingValue::StrList(vec!["usb2".into()]),
        );
        let mut f = MonitorDisk::new(h.hub.clone());
        watch(&h, &mut f);
        let s = f.state();
        assert_eq!(s["volumes"][1]["excluded"], false);
        assert_eq!(s["volumes"][2]["excluded"], true);
        let s = block_on(f.invoke(&h.ctx(), "eject_all", json!({}))).unwrap();
        assert_eq!(s["eject"]["busy"], false);
        h.spawner.run();
        assert!(h.calls("eject").is_empty());
        let refused = Err(InvokeError::Failed(
            "This drive also holds an excluded volume".into(),
        ));
        assert_eq!(
            block_on(f.invoke(&h.ctx(), "eject", json!({"id": "/dev/sdc1"}))),
            refused
        );
        assert_eq!(
            block_on(f.invoke(&h.ctx(), "eject", json!({"id": "/dev/sdc2"}))),
            refused
        );
        h.spawner.run();
        assert!(h.calls("eject").is_empty());
        assert_eq!(f.state()["eject"]["busy"], false);
    }

    #[test]
    fn eject_all_ejects_each_drive_once() {
        let h = two_partition_harness();
        let mut f = MonitorDisk::new(h.hub.clone());
        watch(&h, &mut f);
        let s = block_on(f.invoke(&h.ctx(), "eject_all", json!({}))).unwrap();
        assert_eq!(s["eject"]["busy"], true);
        deliver(&h, &mut f);
        assert_eq!(h.calls("eject").len(), 1, "one eject for the drive");
        assert_eq!(
            f.state()["eject"],
            json!({"busy": false, "last": {"id": "/dev/sdc1", "outcome": "ejected", "message": null}})
        );
    }

    #[test]
    fn low_disk_space_names_the_first_large_volume() {
        let mut h = harness();
        h.set(ID, ALERT_LOW_SPACE, SettingValue::Bool(true));
        h.set(ID, ALERT_FREE_PERCENT, SettingValue::U32(10));
        let mut f = MonitorDisk::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        deliver(&h, &mut f);
        h.spawner.run();
        let notes = h.calls("notify");
        assert_eq!(
            notes,
            [json!({"title": "Low disk space", "body": "System has less than 10% free."})]
        );
    }
}

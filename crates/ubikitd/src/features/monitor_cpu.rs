// SPDX-License-Identifier: GPL-3.0-or-later
//! CPU monitor (spec §3.2, §7.1): usage, temperature, uptime, per-core
//! usage and apps, plus the High CPU and Hot CPU alerts (§3.11).

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::alerts::{AlertKind, SustainedGate};
use ubikit_core::monitor::cpu::GroupKind;
use ubikit_core::monitor::format;
use ubikit_core::monitor::prefs::AlertPrefs;
use ubikit_core::monitor::{int, num1, num3, Family, Kind, Need};

use super::monitor_common::{self as common, View};
use crate::i18n::fill;
use crate::metrics::hub::MetricsHub;

pub const ID: &str = "monitor_cpu";
const F: Family = Family::Cpu;

pub struct MonitorCpu {
    hub: Rc<MetricsHub>,
    view: View,
    alerts: AlertPrefs,
    usage_gate: SustainedGate,
    temp_gate: SustainedGate,
}

fn group_name(kind: GroupKind) -> String {
    match kind {
        GroupKind::Cpu => gettext("CPU"),
        GroupKind::Performance => gettext("Performance"),
        GroupKind::Efficiency => gettext("Efficiency"),
    }
}

impl MonitorCpu {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorCpu {
            hub,
            view: View::default(),
            alerts: AlertPrefs::default(),
            usage_gate: SustainedGate::default(),
            temp_gate: SustainedGate::default(),
        }
    }

    fn compute(hub: &MetricsHub) -> Map<String, Value> {
        let r = hub.readings();
        let mut m = Map::new();
        m.insert("usage".into(), num3(r.cpu.usage));
        m.insert("temperature".into(), num1(r.cpu.temperature));
        m.insert("uptime".into(), int(r.cpu.uptime));
        if hub.has_need(F, Need::Cores) {
            if let Some(cores) = &r.cpu.cores {
                let groups: Vec<Value> = r
                    .cpu
                    .groups
                    .iter()
                    .map(|g| json!({"name": group_name(g.kind), "kind": g.kind, "count": g.count}))
                    .collect();
                let usage: Vec<Value> = cores.iter().map(|u| num3(*u)).collect();
                m.insert("cores".into(), json!({"groups": groups, "usage": usage}));
            }
        }
        if hub.has_need(F, Need::Apps) {
            let apps = r.cpu.apps.clone().unwrap_or(crate::metrics::AppsReading {
                measuring: true,
                items: Vec::new(),
            });
            m.insert("apps".into(), apps.to_json());
        }
        drop(r);
        common::history_fields(hub, F, &mut m);
        m
    }

    fn check_alerts(&mut self, fresh: &[Kind]) {
        let (usage, usage_at, temp, temp_at) = {
            let r = self.hub.readings();
            (
                r.cpu.usage,
                r.cpu.usage_at,
                r.cpu.temperature,
                r.cpu.temperature_at,
            )
        };
        match self.alerts.cpu_usage {
            Some(limit) if fresh.contains(&Kind::Cpu) => {
                if self.usage_gate.should_alert(
                    usage.map(|u| u * 100.0),
                    f64::from(limit),
                    usage_at,
                ) {
                    let text = format::percent(f64::from(limit) / 100.0, &common::locale());
                    common::send_alert(
                        &self.hub,
                        AlertKind::Cpu,
                        gettext("High CPU"),
                        fill(&gettext("CPU stayed above {} for a few seconds."), &[&text]),
                    );
                }
            }
            Some(_) => {}
            None => self.usage_gate.reset(),
        }
        match self.alerts.cpu_temperature {
            Some(limit) if fresh.contains(&Kind::CpuTemp) => {
                if self.temp_gate.should_alert(temp, f64::from(limit), temp_at) {
                    let unit = self.hub.prefs().temperature_unit;
                    let text = format::temperature(temp.unwrap_or_default(), unit);
                    common::send_alert(
                        &self.hub,
                        AlertKind::CpuTemperature,
                        gettext("Hot CPU"),
                        fill(&gettext("CPU reached {}."), &[&text]),
                    );
                }
            }
            Some(_) => {}
            None => self.temp_gate.reset(),
        }
    }

    fn read_prefs(&mut self, ctx: &FeatureCtx<'_>) {
        self.alerts = AlertPrefs::read(ctx.settings);
    }
}

#[async_trait(?Send)]
impl Feature for MonitorCpu {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.read_prefs(ctx);
        common::start(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
        self.usage_gate.reset();
        self.temp_gate.reset();
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let hub = self.hub.clone();
        if action == "_metrics" {
            let (fresh, plan) = common::metrics_args(&args);
            self.check_alerts(&fresh);
            self.view.update(&hub, F, plan, || Self::compute(&hub));
            return Ok(Value::Null);
        }
        match common::common_action(&hub, F, action, &args) {
            Some(result) => {
                let special = result?;
                self.view.force(|| Self::compute(&hub));
                Ok(special.unwrap_or_else(|| Value::Object(self.state())))
            }
            None => Err(InvokeError::UnknownAction(action.into())),
        }
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read_prefs(ctx);
        common::settings_changed(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
    }

    fn state(&self) -> Map<String, Value> {
        self.view.state(&self.hub, F)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{proc_stat, MonitorHarness};
    use futures_executor::block_on;
    use ubikit_core::settings::{
        SettingValue, ALERT_TEMPERATURE, ALERT_TEMPERATURE_THRESHOLD, ALERT_USAGE,
        ALERT_USAGE_THRESHOLD, MON_TEMPERATURE_UNIT,
    };

    fn started(h: &MonitorHarness) -> MonitorCpu {
        let mut f = MonitorCpu::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        f
    }

    fn metrics_now(h: &MonitorHarness, f: &mut MonitorCpu) {
        h.hub.tick_now();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    #[test]
    fn a_panel_watch_shows_usage_after_two_samples() {
        let h = MonitorHarness::new(json!({"proc_stat": proc_stat(100, 100), "uptime": 273600.4}));
        let mut f = started(&h);
        let s = block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage", "uptime"]}),
        ))
        .unwrap();
        assert_eq!(s["sampling"], "foreground");
        assert_eq!(s["usage"], Value::Null);
        assert_eq!(s["uptime"], 273600);
        h.patch(json!({"proc_stat": proc_stat(150, 150)}));
        h.advance(2000);
        metrics_now(&h, &mut f);
        let s = f.state();
        assert_eq!(s["usage"], 0.5);
        assert_eq!(s["seq"], 1);
        assert_eq!(s["point"], json!({"cpu": 0.5}));
        assert!(s.get("cores").is_none() && s.get("apps").is_none());
        let hist = block_on(f.invoke(&h.ctx(), "history", json!({}))).unwrap();
        assert_eq!(hist["series"]["cpu"], json!([0.5]));
    }

    #[test]
    fn cores_and_apps_follow_the_needs() {
        let h = MonitorHarness::new(json!({
            "proc_stat": proc_stat(100, 100),
            "processes": [{"pid": 10, "ppid": 1, "comm": "yes", "ticks": 0,
                           "cgroup": "/user.slice/app.slice/app-ubikit.test.Burner.slice/vte-spawn-x.scope"}]
        }));
        let mut f = started(&h);
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage", "cores", "apps"]}),
        ))
        .unwrap();
        let s = f.state();
        assert_eq!(
            s["cores"]["groups"],
            json!([{"name": "CPU", "kind": "cpu", "count": 1}])
        );
        assert_eq!(s["cores"]["usage"], json!([null]));
        assert_eq!(s["apps"], json!({"measuring": true, "items": []}));
        h.patch(json!({"proc_stat": proc_stat(150, 150),
            "processes": [{"pid": 10, "ppid": 1, "comm": "yes", "ticks": 1200,
                           "cgroup": "/user.slice/app.slice/app-ubikit.test.Burner.slice/vte-spawn-x.scope"}]}));
        h.advance(2000);
        metrics_now(&h, &mut f);
        let s = f.state();
        assert_eq!(s["cores"]["usage"], json!([0.5]));
        let item = &s["apps"]["items"][0];
        assert_eq!(item["key"], "app:ubikit.test.Burner");
        assert_eq!(item["app_id"], "ubikit.test.Burner");
        assert_eq!(item["name"], "yes");
        // 1200 ticks / (2 s × 100 × 12 CPUs) = 50 %, capped by the 50 % machine usage.
        assert_eq!(item["value"], 50.0);
        assert!(matches!(
            block_on(f.invoke(
                &h.ctx(),
                "watch",
                json!({"client": "panel", "needs": ["rates"]})
            )),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert_eq!(
            block_on(f.invoke(&h.ctx(), "speed_test", json!({}))),
            Err(InvokeError::UnknownAction("speed_test".into()))
        );
    }

    #[test]
    fn high_cpu_alerts_after_twelve_seconds_without_touching_the_state() {
        let mut h = MonitorHarness::new(json!({"proc_stat": proc_stat(0, 0)}));
        h.set(ID, ALERT_USAGE, SettingValue::Bool(true));
        h.set(ID, ALERT_USAGE_THRESHOLD, SettingValue::U32(50));
        let mut f = started(&h);
        assert_eq!(
            h.hub.sampling(F),
            ubikit_core::monitor::Sampling::Background
        );
        metrics_now(&h, &mut f); // the plan change of start-up is published once
        let frozen = f.state();
        let mut busy = 0;
        for _ in 0..5 {
            busy += 396; // 99 % of 4 s × 100 ticks
            h.patch(json!({"proc_stat": proc_stat(busy, busy / 99)}));
            h.advance(4000);
            metrics_now(&h, &mut f);
        }
        h.spawner.run();
        let notes = h.calls("notify");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(
            notes[0],
            json!({"title": "High CPU", "body": "CPU stayed above 50% for a few seconds."})
        );
        // Alert-only sampling never changes the published state (D8).
        assert_eq!(f.state(), frozen);
    }

    #[test]
    fn hot_cpu_uses_the_chosen_unit() {
        let mut h = MonitorHarness::new(json!({
            "hwmons": [{"name": "coretemp", "temps": [{"label": "Core 0", "celsius": 95.0}]}]
        }));
        h.set(ID, ALERT_TEMPERATURE, SettingValue::Bool(true));
        h.set(ID, ALERT_TEMPERATURE_THRESHOLD, SettingValue::U32(90));
        h.set(
            "monitor",
            MON_TEMPERATURE_UNIT,
            SettingValue::Str("fahrenheit".into()),
        );
        let mut f = started(&h);
        for _ in 0..2 {
            metrics_now(&h, &mut f);
            h.advance(16_000); // background stride of temperatures is 15 s
        }
        h.spawner.run();
        assert_eq!(h.calls("notify")[0]["body"], "CPU reached 203 °F.");
    }
}

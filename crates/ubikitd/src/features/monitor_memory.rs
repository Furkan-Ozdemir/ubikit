// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory monitor (spec §3.4, §7.3): used/app/cached/compressed/swap, PSI
//! pressure, apps by memory, and the Critical memory alert.

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::alerts::AlertKind;
use ubikit_core::monitor::memory::Pressure;
use ubikit_core::monitor::prefs::AlertPrefs;
use ubikit_core::monitor::{Family, Kind, Need};

use super::monitor_common::{self as common, View};
use crate::metrics::hub::MetricsHub;
use crate::metrics::AppsReading;

pub const ID: &str = "monitor_memory";
const F: Family = Family::Memory;

pub struct MonitorMemory {
    hub: Rc<MetricsHub>,
    view: View,
    alerts: AlertPrefs,
}

impl MonitorMemory {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorMemory {
            hub,
            view: View::default(),
            alerts: AlertPrefs::default(),
        }
    }

    fn compute(hub: &MetricsHub) -> Map<String, Value> {
        let r = hub.readings();
        let mut m = Map::new();
        let v = r.memory.view.as_ref();
        m.insert("total".into(), v.map(|v| v.total).into());
        m.insert("used".into(), v.map(|v| v.used).into());
        m.insert("app".into(), v.map(|v| v.app).into());
        m.insert("cached".into(), v.map(|v| v.cached).into());
        m.insert("compressed".into(), v.and_then(|v| v.compressed).into());
        m.insert("swap_used".into(), v.and_then(|v| v.swap_used).into());
        m.insert("swap_total".into(), v.and_then(|v| v.swap_total).into());
        m.insert(
            "pressure".into(),
            r.memory.pressure.map(|p| p.as_str()).into(),
        );
        if hub.has_need(F, Need::Apps) {
            let apps = r.memory.apps.clone().unwrap_or(AppsReading {
                measuring: true,
                items: Vec::new(),
            });
            m.insert("apps".into(), apps.to_json());
        }
        drop(r);
        common::history_fields(hub, F, &mut m);
        m
    }

    /// One critical reading is enough (D18); the repeat limit spaces them.
    fn check_alert(&self, fresh: &[Kind]) {
        if !self.alerts.memory_critical || !fresh.contains(&Kind::Memory) {
            return;
        }
        if self.hub.readings().memory.pressure == Some(Pressure::Critical) {
            common::send_alert(
                &self.hub,
                AlertKind::Memory,
                gettext("Critical memory"),
                gettext("Memory pressure reached the critical level."),
            );
        }
    }
}

#[async_trait(?Send)]
impl Feature for MonitorMemory {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.alerts = AlertPrefs::read(ctx.settings);
        common::start(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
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
            self.check_alert(&fresh);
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
        self.alerts = AlertPrefs::read(ctx.settings);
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
    use crate::features::test_support::MonitorHarness;
    use futures_executor::block_on;
    use serde_json::json;
    use ubikit_core::settings::{SettingValue, ALERT_CRITICAL_PRESSURE};

    const MEMINFO: &str = "MemTotal: 16213997 kB\nMemFree: 1048576 kB\nMemAvailable: 7326281 kB\n\
Buffers: 400000 kB\nCached: 4000000 kB\nAnonPages: 6017580 kB\nShmem: 600000 kB\n\
SReclaimable: 118306 kB\nSwapTotal: 4194300 kB\nSwapFree: 2411700 kB\nZswap: 0 kB\n";

    fn psi(some: f64) -> String {
        format!("some avg10={some:.2} avg60=0.00 avg300=0.00 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=1\n")
    }

    fn deliver(h: &MonitorHarness, f: &mut MonitorMemory) {
        h.hub.tick_now();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    #[test]
    fn figures_match_proc_meminfo() {
        let h = MonitorHarness::new(json!({"meminfo": MEMINFO, "psi_memory": psi(0.0)}));
        let mut f = MonitorMemory::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage"]}),
        ))
        .unwrap();
        deliver(&h, &mut f);
        let s = f.state();
        assert_eq!(s["total"], 16213997u64 * 1024);
        assert_eq!(s["used"], (16213997u64 - 7326281) * 1024);
        assert_eq!(s["cached"], (4000000u64 + 400000 + 118306 - 600000) * 1024);
        assert_eq!(s["compressed"], Value::Null);
        assert_eq!(s["swap_used"], (4194300u64 - 2411700) * 1024);
        assert_eq!(s["pressure"], "normal");
        assert_eq!(s["point"]["memory"], 0.548);
    }

    #[test]
    fn critical_pressure_alerts_once_per_repeat_window() {
        let mut h = MonitorHarness::new(json!({"meminfo": MEMINFO, "psi_memory": psi(45.0)}));
        h.set(ID, ALERT_CRITICAL_PRESSURE, SettingValue::Bool(true));
        let mut f = MonitorMemory::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        deliver(&h, &mut f);
        h.advance(2000);
        deliver(&h, &mut f);
        h.spawner.run();
        let notes = h.calls("notify");
        assert_eq!(
            notes,
            [
                json!({"title": "Critical memory", "body": "Memory pressure reached the critical level."})
            ]
        );
    }
}

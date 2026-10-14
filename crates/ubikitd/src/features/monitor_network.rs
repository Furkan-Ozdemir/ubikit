// SPDX-License-Identifier: GPL-3.0-or-later
//! Network monitor (spec §3.5, §7.4): live rates, session totals, local
//! IPv4 and the speed test, which is the only network connection Ubikit
//! ever opens, and only on the user's click (§4.10).

use std::rc::Rc;

use async_trait::async_trait;
use futures_util::future::{abortable, AbortHandle};
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::access::{Access, Reason};
use ubikit_core::monitor::speedtest::{SpeedEvent, SpeedTestMachine};
use ubikit_core::monitor::{int, Family, Need};
use ubikit_core::settings::{SettingValue, MONITOR_SCHEMA, MON_SPEED_UNIT};

use super::args::{invalid, str_arg, token_arg};
use super::monitor_common::{self as common, View};
use crate::metrics::hub::MetricsHub;
use crate::metrics::speed;

pub const ID: &str = "monitor_network";
const F: Family = Family::Network;

pub struct MonitorNetwork {
    hub: Rc<MetricsHub>,
    view: View,
    test: SpeedTestMachine,
    task: Option<AbortHandle>,
}

fn event_json(token: u64, e: &SpeedEvent) -> Value {
    match e {
        SpeedEvent::Latency(ms) => json!({"token": token, "latency": ms}),
        SpeedEvent::Downloaded(m) => json!({"token": token, "down": m}),
        SpeedEvent::Uploaded(m) => json!({"token": token, "up": m}),
        SpeedEvent::Failed(why) => json!({"token": token, "failed": why}),
    }
}

fn event_of(args: &Value) -> Option<SpeedEvent> {
    if let Some(ms) = args["latency"].as_u64() {
        return Some(SpeedEvent::Latency(ms as u32));
    }
    if let Some(m) = args["down"].as_f64() {
        return Some(SpeedEvent::Downloaded(m));
    }
    if let Some(m) = args["up"].as_f64() {
        return Some(SpeedEvent::Uploaded(m));
    }
    args["failed"]
        .as_str()
        .map(|w| SpeedEvent::Failed(w.to_string()))
}

impl MonitorNetwork {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorNetwork {
            hub,
            view: View::default(),
            test: SpeedTestMachine::default(),
            task: None,
        }
    }

    fn compute(&self) -> Map<String, Value> {
        let hub = &self.hub;
        let r = hub.readings();
        let mut m = Map::new();
        m.insert("down".into(), int(r.network.down));
        m.insert("up".into(), int(r.network.up));
        m.insert(
            "session".into(),
            json!({"down": r.network.session_down, "up": r.network.session_up}),
        );
        if hub.has_need(F, Need::Addresses) {
            m.insert(
                "addresses".into(),
                json!(r.network.addresses.clone().unwrap_or_default()),
            );
        }
        m.insert("speed_test".into(), self.test.to_json());
        m.insert(
            "access".into(),
            json!({ "network_apps": Access::unavailable(Reason::NotSupported).to_json() }),
        );
        drop(r);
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

    fn start_test(&mut self) {
        let Some(token) = self.test.start() else {
            return;
        };
        let hub = self.hub.clone();
        let (task, handle) = abortable(async move {
            let src = hub.sources().clone();
            let post = |e: SpeedEvent| hub.post(ID, "_speed", event_json(token, &e));
            speed::run(&*src.speed, &*src.clock, &post).await;
        });
        self.task = Some(handle);
        self.hub.spawn(async move {
            let _ = task.await;
        });
    }

    fn cancel_test(&mut self) {
        if let Some(h) = self.task.take() {
            h.abort();
        }
        self.test.cancel();
    }
}

#[async_trait(?Send)]
impl Feature for MonitorNetwork {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        common::start(&self.hub, F, ctx);
        self.refresh(true);
        Ok(())
    }

    async fn stop(&mut self) {
        self.cancel_test();
        self.hub.detach(F);
        self.view.clear();
    }

    async fn invoke(
        &mut self,
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "_metrics" => {
                let (_, plan) = common::metrics_args(&args);
                self.refresh(plan);
                return Ok(Value::Null);
            }
            "_speed" => {
                if let (Some(token), Some(event)) = (token_arg(&args), event_of(&args)) {
                    let finished = matches!(event, SpeedEvent::Uploaded(_) | SpeedEvent::Failed(_));
                    if self.test.report(token, event) && finished {
                        self.task = None;
                    }
                }
                self.refresh(true);
                return Ok(Value::Null);
            }
            "speed_test" => self.start_test(),
            "cancel_speed_test" => self.cancel_test(),
            "set_speed_unit" => {
                let unit = str_arg(&args, "unit")?;
                if unit != "bytes" && unit != "bits" {
                    return Err(invalid("unit"));
                }
                ctx.set(
                    MONITOR_SCHEMA,
                    MON_SPEED_UNIT,
                    SettingValue::Str(unit.to_string()),
                );
            }
            _ => {
                let hub = self.hub.clone();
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
        self.refresh(true);
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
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
    use ubikit_core::settings::SettingsBackend;

    const NET_DEV: &str = "Inter-|   Receive |  Transmit\n face |bytes packets|bytes packets\n\
wlp0s20f3: 1000 0 0 0 0 0 0 0 500 0 0 0 0 0 0 0\n";

    fn net_dev(rx: u64, tx: u64) -> String {
        NET_DEV
            .replace("1000", &rx.to_string())
            .replace(" 500 ", &format!(" {tx} "))
    }

    fn deliver(h: &MonitorHarness, f: &mut MonitorNetwork) {
        h.spawner.run();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    fn harness() -> MonitorHarness {
        MonitorHarness::new(json!({
            "net_dev": net_dev(1000, 500),
            "interfaces": [{"name": "wlp0s20f3", "physical": true, "kind": "wifi", "up_running": true, "ipv4": ["192.168.0.19"]}]
        }))
    }

    #[test]
    fn rates_totals_and_addresses() {
        let h = harness();
        let mut f = MonitorNetwork::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        let s = block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["rates", "addresses"]}),
        ))
        .unwrap();
        assert_eq!(s["down"], Value::Null);
        assert_eq!(
            s["addresses"],
            json!([{"address": "192.168.0.19", "interface": "wlp0s20f3", "kind": "wifi"}])
        );
        assert_eq!(
            s["access"]["network_apps"],
            json!({"state": "unavailable", "reason": "not_supported"})
        );
        h.patch(json!({"net_dev": net_dev(5000, 1500)}));
        h.advance(2000);
        h.hub.tick_now();
        deliver(&h, &mut f);
        let s = f.state();
        assert_eq!(
            (s["down"].clone(), s["up"].clone()),
            (json!(2000), json!(500))
        );
        assert_eq!(s["session"], json!({"down": 4000, "up": 1000}));
        assert_eq!(s["point"], json!({"net_down": 2000.0, "net_up": 500.0}));
    }

    #[test]
    fn the_speed_test_runs_only_on_request() {
        let h = harness();
        let mut f = MonitorNetwork::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        assert!(h.calls("connect").is_empty());
        let steps: Vec<Value> = (0..5)
            .map(|_| json!({"path": "/__down?bytes=0", "ms": 12}))
            .chain([
                json!({"path": "/__down?bytes=90000000", "bytes": 90_000_000, "ms": 6000}),
                json!({"path": "/__up", "ms": 10_000}),
            ])
            .collect();
        h.fake
            .apply_op(&json!({"op": "speed_script", "steps": steps}))
            .unwrap();
        let s = block_on(f.invoke(&h.ctx(), "speed_test", json!({}))).unwrap();
        assert_eq!(s["speed_test"]["phase"], "latency");
        // A second click while running is ignored.
        block_on(f.invoke(&h.ctx(), "speed_test", json!({}))).unwrap();
        deliver(&h, &mut f);
        let t = &f.state()["speed_test"];
        assert_eq!(t["phase"], "done");
        assert_eq!(t["latency_ms"], 12);
        // The window ends inside a 64 KiB read, so allow a little overshoot.
        assert!(
            (t["down_mbps"].as_f64().unwrap() - 120.0).abs() < 1.0,
            "{t}"
        );
        assert!((t["up_mbps"].as_f64().unwrap() - 80.0).abs() < 1.0, "{t}");
        assert_eq!(t["endpoint"], "speed.cloudflare.com");
    }

    #[test]
    fn cancel_and_failure_publish_no_result() {
        let h = harness();
        let mut f = MonitorNetwork::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        h.fake.apply_op(&json!({"op": "speed_script", "steps": [{"path": "/__down?bytes=0", "status": 503}]})).unwrap();
        block_on(f.invoke(&h.ctx(), "speed_test", json!({}))).unwrap();
        deliver(&h, &mut f);
        assert_eq!(f.state()["speed_test"]["phase"], "failed");
        assert_eq!(f.state()["speed_test"]["down_mbps"], Value::Null);
        block_on(f.invoke(&h.ctx(), "speed_test", json!({}))).unwrap();
        let s = block_on(f.invoke(&h.ctx(), "cancel_speed_test", json!({}))).unwrap();
        assert_eq!(s["speed_test"]["phase"], "idle");
        deliver(&h, &mut f); // the aborted task posts nothing
        assert_eq!(f.state()["speed_test"]["phase"], "idle");
    }

    #[test]
    fn the_unit_button_writes_the_shared_setting() {
        let mut h = harness();
        let mut f = MonitorNetwork::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(&h.ctx(), "set_speed_unit", json!({"unit": "bits"}))).unwrap();
        h.commit();
        assert_eq!(
            h.settings.get(MONITOR_SCHEMA, MON_SPEED_UNIT),
            Some(SettingValue::Str("bits".into()))
        );
        assert!(matches!(
            block_on(f.invoke(&h.ctx(), "set_speed_unit", json!({"unit": "nibbles"}))),
            Err(InvokeError::InvalidArgs(_))
        ));
    }
}

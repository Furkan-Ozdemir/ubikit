// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU monitor (spec §3.3, §7.2): primary GPU usage, hottest awake GPU,
//! every GPU in `gpus`, apps, and the honest note for drivers without usage.

use std::rc::Rc;

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::access::{Access, Reason};
use ubikit_core::monitor::{num1, num3, Family, Need};

use super::monitor_common::{self as common, View};
use crate::metrics::hub::MetricsHub;
use crate::metrics::AppsReading;

pub const ID: &str = "monitor_gpu";
const F: Family = Family::Gpu;

pub struct MonitorGpu {
    hub: Rc<MetricsHub>,
    view: View,
}

impl MonitorGpu {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorGpu {
            hub,
            view: View::default(),
        }
    }

    fn compute(hub: &MetricsHub) -> Map<String, Value> {
        let r = hub.readings();
        let mut m = Map::new();
        m.insert("usage".into(), num3(r.gpu.usage));
        m.insert("temperature".into(), num1(r.gpu.temperature));
        let gpus: Vec<Value> = r
            .gpu
            .gpus
            .iter()
            .map(|g| {
                json!({
                    "id": g.id, "name": g.name, "driver": g.driver, "primary": g.primary,
                    "usage": num3(g.usage), "usage_source": g.usage_source,
                    "temperature": num1(g.temperature), "asleep": g.asleep,
                })
            })
            .collect();
        m.insert("gpus".into(), Value::Array(gpus));
        if let Some(subject) = &r.gpu.no_usage_subject {
            let mut a = Access::unavailable(Reason::Driver);
            a.subject = Some(subject.clone());
            m.insert("access".into(), json!({ "gpu_usage": a.to_json() }));
        }
        if hub.has_need(F, Need::Apps) {
            let apps = r.gpu.apps.clone().unwrap_or(AppsReading {
                measuring: true,
                items: Vec::new(),
            });
            m.insert("apps".into(), apps.to_json());
        }
        drop(r);
        common::history_fields(hub, F, &mut m);
        m
    }
}

#[async_trait(?Send)]
impl Feature for MonitorGpu {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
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
            let (_, plan) = common::metrics_args(&args);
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

    fn dell() -> Value {
        json!({
            "gpus": [
                {"pci": "0000:00:02.0", "card": "card1", "driver": "i915", "boot_vga": true,
                 "name": "CoffeeLake-H GT2 [UHD Graphics 630]"},
                {"pci": "0000:01:00.0", "card": "card2", "driver": "nouveau",
                 "name": "GP107M [GeForce GTX 1050 Ti Mobile]"}
            ],
            "hwmons": [{"name": "nouveau", "device": "0000:01:00.0", "temps": [{"celsius": 69.0}]}],
            "drm_clients": [{"pid": 2210, "pdev": "0000:00:02.0", "client_id": 19, "engines": {"render": 0}}]
        })
    }

    #[test]
    fn both_gpus_are_listed_with_the_nouveau_note() {
        let h = MonitorHarness::new(dell());
        let mut f = MonitorGpu::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "detail", "needs": ["usage", "temperature"]}),
        ))
        .unwrap();
        h.patch(
            json!({"drm_clients": [{"pid": 2210, "pdev": "0000:00:02.0", "client_id": 19,
            "engines": {"render": 40_000_000}}]}),
        );
        h.advance(1000);
        h.hub.tick_now();
        block_on(f.invoke(
            &h.ctx(),
            "_metrics",
            json!({"fresh": ["gpu"], "plan": false}),
        ))
        .unwrap();
        let s = f.state();
        assert_eq!(s["temperature"], 69.0);
        let gpus = s["gpus"].as_array().unwrap();
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0]["usage_source"], "fdinfo");
        assert_eq!(gpus[0]["primary"], true);
        assert_eq!(gpus[0]["temperature"], Value::Null);
        assert_eq!(gpus[1]["usage"], Value::Null);
        assert_eq!(gpus[1]["usage_source"], Value::Null);
        assert_eq!(gpus[1]["temperature"], 69.0);
        assert_eq!(
            s["access"]["gpu_usage"],
            json!({"state": "unavailable", "reason": "driver", "subject": "0000:01:00.0"})
        );
    }
}

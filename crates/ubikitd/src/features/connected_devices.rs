// SPDX-License-Identifier: GPL-3.0-or-later
//! Connected Devices (spec §3.8, §7.7): external USB peripherals.

use std::rc::Rc;

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::Family;

use super::monitor_common::{self as common, View};
use crate::metrics::hub::MetricsHub;

pub const ID: &str = "connected_devices";
const F: Family = Family::Usb;

pub struct ConnectedDevices {
    hub: Rc<MetricsHub>,
    view: View,
}

impl ConnectedDevices {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        ConnectedDevices {
            hub,
            view: View::default(),
        }
    }

    fn compute(hub: &MetricsHub) -> Map<String, Value> {
        let r = hub.readings();
        let mut m = Map::new();
        match &r.usb.devices {
            Some(list) => {
                m.insert("count".into(), json!(list.len()));
                m.insert("devices".into(), json!(list));
            }
            None => {
                m.insert("count".into(), Value::Null);
                m.insert("devices".into(), json!([]));
            }
        }
        m
    }
}

#[async_trait(?Send)]
impl Feature for ConnectedDevices {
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

    #[test]
    fn counts_the_external_devices_and_has_no_history() {
        let h = MonitorHarness::new(json!({"usb": [
            {"sysname": "1-2", "vendor": 1133, "product": 50475, "name": "USB Receiver", "manufacturer": "Logitech",
             "removable": "removable", "connect_type": "hotplug", "busnum": 1, "devpath": "2"},
            {"sysname": "1-5", "vendor": 3141, "product": 26392, "name": "Integrated_Webcam_HD",
             "removable": "fixed", "connect_type": "hardwired", "busnum": 1, "devpath": "5"}
        ]}));
        let mut f = ConnectedDevices::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        assert_eq!(f.state()["count"], Value::Null);
        let s = block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["devices"]}),
        ))
        .unwrap();
        assert_eq!(s["count"], 1);
        assert_eq!(
            s["devices"],
            json!([{"id": "046d:c52b@1-2", "name": "USB Receiver", "vendor": "Logitech"}])
        );
        assert!(s.get("seq").is_none());
        assert_eq!(
            block_on(f.invoke(&h.ctx(), "history", json!({}))),
            Err(InvokeError::UnknownAction("history".into()))
        );
    }
}

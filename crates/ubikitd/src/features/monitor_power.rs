// SPDX-License-Identifier: GPL-3.0-or-later
//! Power monitor (spec §3.7, §7.6): battery, adapter, system power,
//! peripheral batteries, energy apps, the two battery alerts and
//! system-power access.

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::access::{Access, Capability, Reason};
use ubikit_core::monitor::alerts::{low_battery, AlertKind, SustainedGate};
use ubikit_core::monitor::format;
use ubikit_core::monitor::power::{BatteryState, BatteryView};
use ubikit_core::monitor::prefs::AlertPrefs;
use ubikit_core::monitor::{num1, num3, Family, Kind, Need};

use super::monitor_access::{self as access, Messages};
use super::monitor_common::{self as common, View};
use crate::i18n::fill;
use crate::metrics::hub::MetricsHub;
use crate::metrics::AppsReading;

pub const ID: &str = "monitor_power";
const F: Family = Family::Power;
const CAP: Capability = Capability::SystemPower;

pub struct MonitorPower {
    hub: Rc<MetricsHub>,
    view: View,
    alerts: AlertPrefs,
    temp_gate: SustainedGate,
    messages: Messages,
}

fn battery_json(b: &BatteryView) -> Value {
    if !b.present {
        return json!({"present": false});
    }
    json!({
        "present": true, "charge": num3(b.charge), "state": b.state.as_str(),
        "external_power": b.external_power, "flow_watts": num1(b.flow_watts),
        "time_to_empty": b.time_to_empty, "calculating": b.calculating, "health": b.health,
        "cycles": b.cycles, "temperature": num1(b.temperature),
    })
}

impl MonitorPower {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorPower {
            hub,
            view: View::default(),
            alerts: AlertPrefs::default(),
            temp_gate: SustainedGate::default(),
            messages: Messages::new(),
        }
    }

    fn compute(&self) -> Map<String, Value> {
        let hub = &self.hub;
        let r = hub.readings();
        let p = &r.power;
        let mut m = Map::new();
        m.insert("battery".into(), battery_json(&p.battery));
        m.insert("system_watts".into(), num1(p.system_watts));
        m.insert("system_source".into(), json!(p.system_source));
        m.insert(
            "adapter".into(),
            json!({"connected": p.adapter.connected, "watts": num1(p.adapter.watts), "max_watts": num1(p.adapter.max_watts)}),
        );
        if hub.has_need(F, Need::Peripherals) {
            m.insert(
                "peripherals".into(),
                json!(p.peripherals.clone().unwrap_or_default()),
            );
        }
        if hub.has_need(F, Need::EnergyApps) {
            let apps = p.energy_apps.clone().unwrap_or(AppsReading {
                measuring: true,
                items: Vec::new(),
            });
            m.insert("energy_apps".into(), apps.to_json());
        }
        m.insert(
            "upower".into(),
            json!(if p.upower_error {
                "unavailable"
            } else {
                "connected"
            }),
        );
        drop(r);
        m.insert(
            "access".into(),
            json!({
                "system_power": access::entry(hub, CAP, &self.messages),
                "energy_impact": Access::unavailable(Reason::NotSupported).to_json(),
            }),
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

    fn check_alerts(&mut self, fresh: &[Kind]) {
        if !fresh.contains(&Kind::Power) {
            return;
        }
        let (battery, temp_at) = {
            let r = self.hub.readings();
            (r.power.battery.clone(), r.power.battery_temperature_at)
        };
        if let Some(limit) = self.alerts.battery_low {
            if low_battery(
                battery.present,
                battery.state == BatteryState::Charging,
                battery.charge,
                limit,
            ) {
                let percent =
                    format::percent(battery.charge.unwrap_or_default(), &common::locale());
                common::send_alert(
                    &self.hub,
                    AlertKind::Battery,
                    gettext("Low battery"),
                    fill(&gettext("Battery is at {}."), &[&percent]),
                );
            }
        }
        match self.alerts.battery_temperature {
            Some(limit) => {
                if self
                    .temp_gate
                    .should_alert(battery.temperature, f64::from(limit), temp_at)
                {
                    let unit = self.hub.prefs().temperature_unit;
                    let text = format::temperature(battery.temperature.unwrap_or_default(), unit);
                    common::send_alert(
                        &self.hub,
                        AlertKind::BatteryTemperature,
                        gettext("Hot battery"),
                        fill(&gettext("Battery reached {}."), &[&text]),
                    );
                }
            }
            None => self.temp_gate.reset(),
        }
    }
}

#[async_trait(?Send)]
impl Feature for MonitorPower {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.alerts = AlertPrefs::read(ctx.settings);
        common::start(&self.hub, F, ctx);
        self.refresh(true);
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
        self.temp_gate.reset();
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
                self.check_alerts(&fresh);
                self.refresh(plan);
                return Ok(Value::Null);
            }
            "_access" => {
                access::on_result(&hub, &args, &mut self.messages);
                self.refresh(true);
                return Ok(Value::Null);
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
        self.alerts = AlertPrefs::read(ctx.settings);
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
    use ubikit_core::settings::{
        SettingValue, ALERT_BATTERY_PERCENT, ALERT_BATTERY_TEMPERATURE, ALERT_LOW_BATTERY,
    };

    fn battery(state: u32, pct: f64, temp: f64) -> Value {
        json!({"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2, "power_supply": true,
               "is_present": true, "state": state, "percentage": pct, "energy_rate": 0.0152,
               "capacity": 2.71, "charge_cycles": -1, "temperature": temp})
    }

    fn ac(online: bool) -> Value {
        json!({"kind": 1, "power_supply": true, "online": online})
    }

    fn deliver(h: &MonitorHarness, f: &mut MonitorPower) {
        h.spawner.run();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    #[test]
    fn this_machine_on_the_charger() {
        let h = MonitorHarness::new(json!({
            "rapl_present": true,
            "upower": {"available": true, "devices": [ac(true), battery(1, 23.0, 0.0),
                {"path": "/org/freedesktop/UPower/devices/keyboard_dev_X", "kind": 6, "battery_level": 1,
                 "percentage": 100.0, "model": "Pebble K380s", "is_present": true},
                {"path": "/org/freedesktop/UPower/devices/mouse_hidpp_battery_0", "kind": 5, "battery_level": 8,
                 "percentage": 55.0, "model": "MX", "is_present": true}]}
        }));
        let mut f = MonitorPower::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["battery", "power", "peripherals"]}),
        ))
        .unwrap();
        deliver(&h, &mut f);
        let s = f.state();
        assert_eq!(
            s["battery"],
            json!({"present": true, "charge": 0.23, "state": "charging", "external_power": true, "flow_watts": null,
                   "time_to_empty": null, "calculating": false, "health": null, "cycles": null, "temperature": null})
        );
        assert_eq!(s["system_watts"], Value::Null);
        assert_eq!(s["adapter"]["connected"], true);
        assert_eq!(
            s["peripherals"],
            json!([{"id": "keyboard_dev_X", "name": "Pebble K380s", "kind": "keyboard", "percent": 100}])
        );
        assert_eq!(s["upower"], "connected");
        assert_eq!(
            s["access"]["system_power"],
            json!({"state": "needs_permission", "reason": null})
        );
        assert_eq!(
            s["access"]["energy_impact"],
            json!({"state": "unavailable", "reason": "not_supported"})
        );
        assert_eq!(s["point"], json!({"battery": 0.23}));
    }

    #[test]
    fn low_and_hot_battery_alerts() {
        let mut h = MonitorHarness::new(
            json!({"upower": {"available": true, "devices": [ac(false), battery(2, 14.0, 45.0)]}}),
        );
        h.set(ID, ALERT_LOW_BATTERY, SettingValue::Bool(true));
        h.set(ID, ALERT_BATTERY_PERCENT, SettingValue::U32(15));
        h.set(ID, ALERT_BATTERY_TEMPERATURE, SettingValue::Bool(true));
        let mut f = MonitorPower::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        for _ in 0..3 {
            deliver(&h, &mut f);
            h.advance(16_000);
            h.hub.tick_now();
        }
        deliver(&h, &mut f);
        let titles: Vec<String> = h
            .calls("notify")
            .iter()
            .map(|n| n["title"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(titles, ["Low battery", "Hot battery"]);
    }

    #[test]
    fn no_upower_means_unavailable() {
        let h = MonitorHarness::new(json!({"upower": {"available": false}}));
        let mut f = MonitorPower::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["battery"]}),
        ))
        .unwrap();
        deliver(&h, &mut f);
        assert_eq!(f.state()["upower"], "unavailable");
        assert_eq!(f.state()["battery"], json!({"present": false}));
    }

    #[test]
    fn stopping_during_the_access_dialog_does_not_leave_it_pending() {
        let h = MonitorHarness::new(json!({
            "rapl_present": true,
            "helper": {"installed": true, "caps": {"system_power": {"supported": true, "granted": false}},
                       "grant_result": "denied"}
        }));
        let mut f = MonitorPower::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        deliver(&h, &mut f); // helper status
        let grant = json!({"capability": "system_power"});
        block_on(f.invoke(&h.ctx(), "grant_access", grant.clone())).unwrap();
        deliver(&h, &mut f); // refused
        assert_eq!(
            f.state()["access"]["system_power"]["message"],
            "Access was not granted."
        );
        let s = block_on(f.invoke(&h.ctx(), "grant_access", grant)).unwrap();
        assert_eq!(s["access"]["system_power"]["state"], "pending");
        // Turned off while the dialog is open: its answer is never delivered.
        block_on(f.stop());
        block_on(f.start(&h.ctx())).unwrap();
        assert_eq!(
            f.state()["access"]["system_power"],
            json!({"state": "needs_permission", "reason": null})
        );
    }
}

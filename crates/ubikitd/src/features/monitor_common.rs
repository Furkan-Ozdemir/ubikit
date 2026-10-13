// SPDX-License-Identifier: GPL-3.0-or-later
//! What the seven monitor features share (spec §6.5, §7, D8): the lease and
//! history actions, the common state fields, frozen views while only alerts
//! sample, alert sending with the repeat limit, and the number locale.

use std::rc::Rc;

use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{FeatureCtx, InvokeError};
use ubikit_core::monitor::alerts::AlertKind;
use ubikit_core::monitor::format::Locale;
use ubikit_core::monitor::prefs::{AlertPrefs, MonitorPrefs};
use ubikit_core::monitor::{parse_needs, Client, Family, Kind, Need, Needs};

use super::args::{invalid, str_arg};
use crate::metrics::hub::MetricsHub;

pub fn parse_client(args: &Value) -> Result<Client, InvokeError> {
    Client::parse(str_arg(args, "client")?).ok_or_else(|| invalid("client"))
}

/// `{"client": …, "needs": [...]}`; an unknown need is `InvalidArgs`.
pub fn parse_watch(f: Family, args: &Value) -> Result<(Client, Needs), InvokeError> {
    let client = parse_client(args)?;
    let items = args
        .get("needs")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("needs"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| invalid("needs"))
        })
        .collect::<Result<Vec<String>, InvokeError>>()?;
    let needs = parse_needs(f, &items).map_err(|_| invalid("needs"))?;
    Ok((client, needs))
}

/// `watch`, `unwatch` and `history`. `None` for any other action;
/// `Some(Ok(None))` means "answer with the state".
pub fn common_action(
    hub: &MetricsHub,
    f: Family,
    action: &str,
    args: &Value,
) -> Option<Result<Option<Value>, InvokeError>> {
    Some(match action {
        "watch" => parse_watch(f, args).map(|(client, needs)| {
            hub.watch(f, client, needs);
            None
        }),
        "unwatch" => parse_client(args).map(|client| {
            hub.unwatch(f, client);
            None
        }),
        "history" if f != Family::Usb => Ok(Some(hub.history_json(f))),
        _ => return None,
    })
}

/// `{"fresh": [...], "plan": bool}` of `_metrics`.
pub fn metrics_args(args: &Value) -> (Vec<Kind>, bool) {
    let fresh = args["fresh"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|k| k.as_str().and_then(Kind::parse))
                .collect()
        })
        .unwrap_or_default();
    (fresh, args["plan"].as_bool().unwrap_or(false))
}

/// The feature's last computed state. While no client shows the family it
/// is frozen (D8): alert-only sampling then produces no D-Bus signal and no
/// GNOME Shell wake-up. Only `sampling` is always live.
#[derive(Debug, Default)]
pub struct View {
    cached: Map<String, Value>,
}

impl View {
    pub fn refresh(
        &mut self,
        hub: &MetricsHub,
        f: Family,
        compute: impl FnOnce() -> Map<String, Value>,
    ) {
        if hub.ui_active(f) || self.cached.is_empty() {
            self.cached = compute();
        }
    }

    /// `_metrics`: a plan or access change always recomputes (rare, and
    /// clients must see it); fresh samples only while a client watches.
    pub fn update(
        &mut self,
        hub: &MetricsHub,
        f: Family,
        plan: bool,
        compute: impl FnOnce() -> Map<String, Value>,
    ) {
        if plan {
            self.force(compute);
        } else {
            self.refresh(hub, f, compute);
        }
    }

    /// Recomputes even without a client (watch/unwatch, settings, actions).
    pub fn force(&mut self, compute: impl FnOnce() -> Map<String, Value>) {
        self.cached = compute();
    }

    pub fn clear(&mut self) {
        self.cached = Map::new();
    }

    pub fn state(&self, hub: &MetricsHub, f: Family) -> Map<String, Value> {
        let mut m = self.cached.clone();
        m.insert("sampling".into(), json!(hub.sampling(f).as_str()));
        m
    }
}

/// `seq` and `point` of the families with graphs.
pub fn history_fields(hub: &MetricsHub, f: Family, m: &mut Map<String, Value>) {
    m.insert("seq".into(), json!(hub.seq(f)));
    m.insert("point".into(), hub.point(f));
}

/// Needs that the switched-on alerts of a family add to the plan (rule 8).
pub fn alert_needs(f: Family, a: &AlertPrefs) -> Needs {
    let mut n = Needs::new();
    match f {
        Family::Cpu => {
            if a.cpu_usage.is_some() {
                n.insert(Need::Usage);
            }
            if a.cpu_temperature.is_some() {
                n.insert(Need::Temperature);
            }
        }
        Family::Memory if a.memory_critical => {
            n.insert(Need::Usage);
        }
        Family::Disk if a.disk_free.is_some() => {
            n.insert(Need::Usage);
        }
        Family::Power if a.battery_low.is_some() || a.battery_temperature.is_some() => {
            n.insert(Need::Battery);
        }
        _ => {}
    }
    n
}

/// Common start: preferences, attach, alert needs.
pub fn start(hub: &MetricsHub, f: Family, ctx: &FeatureCtx<'_>) {
    hub.set_prefs(MonitorPrefs::read(ctx.settings));
    hub.attach(f);
    hub.set_alert_needs(f, alert_needs(f, &AlertPrefs::read(ctx.settings)));
}

/// Common settings change: preferences and alert needs.
pub fn settings_changed(hub: &MetricsHub, f: Family, ctx: &FeatureCtx<'_>) {
    hub.set_prefs(MonitorPrefs::read(ctx.settings));
    hub.set_alert_needs(f, alert_needs(f, &AlertPrefs::read(ctx.settings)));
}

/// Sends a GNOME notification unless the same kind fired within the repeat
/// limit. The limit is recorded when sending is tried (D28). `true` when a
/// notification was attempted.
pub fn send_alert(hub: &Rc<MetricsHub>, kind: AlertKind, title: String, body: String) -> bool {
    let minutes = hub.prefs().cooldown_minutes;
    if !hub
        .cooldown()
        .borrow_mut()
        .try_fire(kind, hub.now(), minutes)
    {
        return false;
    }
    let notifier = hub.sources().notifier.clone();
    let weak = Rc::downgrade(hub);
    hub.spawn(async move {
        if let Err(e) = notifier.notify(&title, &body).await {
            if let Some(hub) = weak.upgrade() {
                hub.warn_rarely(
                    &format!("notify:{}", kind.as_str()),
                    &format!("cannot show the {} alert: {e}", kind.as_str()),
                );
            }
        }
    });
    true
}

/// The region's decimal separator (LC_NUMERIC, set by `i18n::init`).
pub fn radix() -> char {
    // SAFETY: nl_langinfo returns a pointer to static storage that stays
    // valid until the next setlocale; it is copied at once and the daemon
    // never calls setlocale after start-up.
    let p = unsafe { libc::nl_langinfo(libc::RADIXCHAR) };
    if p.is_null() {
        return '.';
    }
    // SAFETY: non-null and NUL-terminated per nl_langinfo's contract.
    let text = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy();
    text.chars().next().unwrap_or('.')
}

/// Number formats with the translated patterns (§4.4).
pub fn locale() -> Locale {
    Locale {
        radix: radix(),
        // Translators: a percentage; Turkish puts the sign first ("%{}").
        percent: gettext("{}%"),
        // Translators: uptime of at least a day, e.g. "3d 4h".
        days_hours: gettext("{}d {}h"),
        // Translators: uptime of at least an hour, e.g. "5h 12min".
        hours_minutes: gettext("{}h {}min"),
        // Translators: uptime under an hour, e.g. "7min".
        minutes: gettext("{}min"),
        // Translators: battery time left, e.g. "3h 5m".
        remaining: gettext("{}h {}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;

    #[test]
    fn watch_arguments_are_checked() {
        let ok = parse_watch(
            Family::Cpu,
            &json!({"client": "panel", "needs": ["usage", "cores"]}),
        )
        .unwrap();
        assert_eq!(ok, (Client::Panel, Needs::from([Need::Usage, Need::Cores])));
        let bad = [
            json!({"needs": ["usage"]}),
            json!({"client": "island", "needs": []}),
            json!({"client": "panel"}),
            json!({"client": "panel", "needs": ["rates"]}),
            json!({"client": "panel", "needs": [1]}),
        ];
        for args in bad {
            assert!(
                matches!(
                    parse_watch(Family::Cpu, &args),
                    Err(InvokeError::InvalidArgs(_))
                ),
                "{args}"
            );
        }
    }

    #[test]
    fn common_actions_drive_the_hub() {
        let h = MonitorHarness::new(
            json!({"proc_stat": crate::features::test_support::proc_stat(1, 1)}),
        );
        h.hub.attach(Family::Cpu);
        let r = common_action(
            &h.hub,
            Family::Cpu,
            "watch",
            &json!({"client": "topbar", "needs": ["usage"]}),
        );
        assert_eq!(r, Some(Ok(None)));
        assert!(h.hub.ui_active(Family::Cpu));
        let r = common_action(&h.hub, Family::Cpu, "history", &json!({}))
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(r["interval"], 2);
        assert_eq!(
            common_action(&h.hub, Family::Cpu, "unwatch", &json!({"client": "topbar"})),
            Some(Ok(None))
        );
        assert!(!h.hub.ui_active(Family::Cpu));
        assert!(common_action(&h.hub, Family::Usb, "history", &json!({})).is_none());
        assert!(common_action(&h.hub, Family::Cpu, "speed_test", &json!({})).is_none());
    }

    #[test]
    fn views_freeze_without_a_client() {
        let h = MonitorHarness::new(json!({}));
        h.hub.attach(Family::Memory);
        let mut v = View::default();
        let one = || Map::from_iter([("x".to_string(), json!(1))]);
        let two = || Map::from_iter([("x".to_string(), json!(2))]);
        v.refresh(&h.hub, Family::Memory, one);
        v.refresh(&h.hub, Family::Memory, two);
        assert_eq!(v.state(&h.hub, Family::Memory)["x"], 1);
        assert_eq!(v.state(&h.hub, Family::Memory)["sampling"], "idle");
        h.hub
            .watch(Family::Memory, Client::Panel, Needs::from([Need::Usage]));
        v.refresh(&h.hub, Family::Memory, two);
        assert_eq!(v.state(&h.hub, Family::Memory)["x"], 2);
        assert_eq!(v.state(&h.hub, Family::Memory)["sampling"], "foreground");
    }

    #[test]
    fn alert_needs_follow_the_switches() {
        let mut a = AlertPrefs::default();
        assert!(alert_needs(Family::Cpu, &a).is_empty());
        a.cpu_temperature = Some(70);
        a.battery_temperature = Some(40);
        assert_eq!(
            alert_needs(Family::Cpu, &a),
            Needs::from([Need::Temperature])
        );
        assert_eq!(alert_needs(Family::Power, &a), Needs::from([Need::Battery]));
        assert!(alert_needs(Family::Gpu, &a).is_empty());
    }

    #[test]
    fn alerts_respect_the_repeat_limit_and_survive_failures() {
        let h = MonitorHarness::new(json!({}));
        h.fake
            .apply_op(&json!({"op": "notify_fail", "times": 1}))
            .unwrap();
        assert!(send_alert(
            &h.hub,
            AlertKind::Cpu,
            "High CPU".into(),
            "body".into()
        ));
        assert!(!send_alert(
            &h.hub,
            AlertKind::Cpu,
            "High CPU".into(),
            "again".into()
        ));
        assert!(send_alert(
            &h.hub,
            AlertKind::Disk,
            "Low disk space".into(),
            "d".into()
        ));
        h.spawner.run();
        assert_eq!(h.calls("notify").len(), 2);
        h.advance(15 * 60 * 1000);
        assert!(send_alert(
            &h.hub,
            AlertKind::Cpu,
            "High CPU".into(),
            "later".into()
        ));
    }

    #[test]
    fn locale_has_a_radix() {
        assert_eq!(locale().radix, '.'); // tests run in the C locale
        assert_eq!(locale().percent, "{}%");
    }
}

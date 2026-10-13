// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio Device Priority (§5.3): ordered output and microphone lists;
//! connect/disconnect events switch to the first available entry.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    get_bool, get_str, get_str_list, SettingValue, PRIORITY_DEVICE_NAMES, PRIORITY_INPUT_DEVICES,
    PRIORITY_INPUT_ENABLED, PRIORITY_OUTPUT_DEVICES, PRIORITY_OUTPUT_ENABLED,
};
use ubikit_core::sound::prefs::{clean_id_list, map_to_json, parse_id_map};
use ubikit_core::sound::priority::{self, place_new, seed, tier, MAX_ENTRIES};
use ubikit_core::sound::Tier;

use super::args::{bool_arg, invalid, str_arg, token_arg};
use super::timer::Scheduler;
use crate::audio::hub::AudioHub;
use crate::audio::{Change, Device, DeviceId, Direction, Snapshot};
use crate::i18n::fill;

pub const ID: &str = "audio_priority";
const SETTLE: Duration = Duration::from_millis(250);
const PLACE: Duration = Duration::from_secs(2);

struct Side {
    dir: Direction,
    list_key: &'static str,
    enabled_key: &'static str,
    enabled: bool,
    list: Vec<DeviceId>,
    /// Available ids at the last settle; `None` until the first snapshot.
    settled: Option<BTreeSet<DeviceId>>,
    unplaced: BTreeSet<DeviceId>,
}

impl Side {
    fn new(dir: Direction) -> Side {
        let (list_key, enabled_key) = match dir {
            Direction::Output => (PRIORITY_OUTPUT_DEVICES, PRIORITY_OUTPUT_ENABLED),
            Direction::Input => (PRIORITY_INPUT_DEVICES, PRIORITY_INPUT_ENABLED),
        };
        Side {
            dir,
            list_key,
            enabled_key,
            enabled: true,
            list: Vec::new(),
            settled: None,
            unplaced: BTreeSet::new(),
        }
    }
}

fn available(snap: &Snapshot, dir: Direction) -> BTreeSet<DeviceId> {
    snap.devices(dir)
        .iter()
        .filter(|d| d.is_available())
        .map(|d| d.id.clone())
        .collect()
}

pub struct AudioPriority<S: Scheduler> {
    hub: Rc<AudioHub>,
    scheduler: S,
    sides: [Side; 2],
    names: BTreeMap<DeviceId, String>,
    last_seen: BTreeMap<&'static str, Vec<String>>,
    enforce_token: u64,
    place_token: u64,
}

impl<S: Scheduler> AudioPriority<S> {
    pub fn new(hub: Rc<AudioHub>, scheduler: S) -> Self {
        AudioPriority {
            hub,
            scheduler,
            sides: [Side::new(Direction::Output), Side::new(Direction::Input)],
            names: BTreeMap::new(),
            last_seen: BTreeMap::new(),
            enforce_token: 0,
            place_token: 0,
        }
    }

    fn side_index(kind: &str) -> Result<usize, InvokeError> {
        match kind {
            "output" => Ok(0),
            "input" => Ok(1),
            _ => Err(invalid("kind")),
        }
    }

    /// Reads settings; returns the indexes of sides that were just turned on
    /// or whose list changed outside the feature.
    fn read(&mut self, ctx: &FeatureCtx<'_>) -> Vec<usize> {
        let schema = schema_id(ID);
        let mut triggered = Vec::new();
        for (i, side) in self.sides.iter_mut().enumerate() {
            let enabled = get_bool(ctx.settings, &schema, side.enabled_key).unwrap_or(true);
            if enabled && !side.enabled {
                triggered.push(i);
            }
            side.enabled = enabled;
            let raw = get_str_list(ctx.settings, &schema, side.list_key).unwrap_or_default();
            if self.last_seen.get(side.list_key) != Some(&raw) {
                if self.last_seen.contains_key(side.list_key) && !triggered.contains(&i) {
                    triggered.push(i);
                }
                side.list = clean_id_list(&raw, MAX_ENTRIES);
                self.last_seen.insert(side.list_key, raw);
            }
        }
        let names = get_str(ctx.settings, &schema, PRIORITY_DEVICE_NAMES).unwrap_or_default();
        self.names = parse_id_map(&names).unwrap_or_default();
        triggered
    }

    fn save(&mut self, ctx: &FeatureCtx<'_>) {
        let schema = schema_id(ID);
        let snap = self.hub.snapshot();
        let devices: Vec<Device> = snap
            .sinks
            .iter()
            .chain(snap.sources.iter())
            .cloned()
            .collect();
        self.names = priority::device_names(
            &self.names,
            &[&self.sides[0].list, &self.sides[1].list],
            &devices,
        );
        for side in &self.sides {
            ctx.set(
                &schema,
                side.list_key,
                SettingValue::StrList(side.list.clone()),
            );
            self.last_seen.insert(side.list_key, side.list.clone());
        }
        ctx.set(
            &schema,
            PRIORITY_DEVICE_NAMES,
            SettingValue::Str(map_to_json(&self.names)),
        );
    }

    async fn enforce(&mut self, i: usize) {
        let snap = self.hub.snapshot();
        let side = &self.sides[i];
        if !side.enabled || self.hub.server() == "reconnecting" {
            return;
        }
        let current = snap.default(side.dir).map(str::to_string);
        if current.as_ref().is_some_and(|c| side.unplaced.contains(c)) {
            return; // a device that has not settled yet is in use: leave it
        }
        let Some(target) = priority::target(&side.list, snap.devices(side.dir)) else {
            return;
        };
        if Some(&target) == current.as_ref() {
            return;
        }
        if let Err(e) = self.hub.backend().set_default(side.dir, &target).await {
            tracing::warn!("cannot switch to {target}: {e}");
        }
    }

    fn on_audio(&mut self, ctx: &FeatureCtx<'_>, change: Change) {
        if change.connection {
            if self.hub.server() == "reconnecting" {
                return;
            }
            for side in &mut self.sides {
                side.settled = None; // a reconnect starts a new baseline
            }
        }
        let snap = self.hub.snapshot();
        let mut seeded = false;
        let mut moved = false;
        let mut new_devices = false;
        for side in &mut self.sides {
            let avail = available(&snap, side.dir);
            let relevant = change.connection
                || match side.dir {
                    Direction::Output => change.sinks,
                    Direction::Input => change.sources,
                };
            // A list that is still empty is seeded from whatever is there
            // (the baseline, or the first devices to show up), like
            // Vorssaint's merge; devices a non-empty list lacks wait to be
            // placed.
            let seed_now = side.list.is_empty() && !avail.is_empty();
            match &side.settled {
                None => {
                    if seed_now {
                        side.list = seed(snap.devices(side.dir), snap.default(side.dir));
                        seeded = true;
                    } else {
                        for id in avail.iter().filter(|id| !side.list.contains(*id)) {
                            if side.unplaced.insert(id.clone()) {
                                new_devices = true;
                            }
                        }
                    }
                    side.settled = Some(avail);
                }
                Some(prev) if *prev != avail => {
                    moved |= relevant;
                    if seed_now {
                        side.list = seed(snap.devices(side.dir), snap.default(side.dir));
                        seeded = true;
                    } else {
                        for id in avail.difference(prev) {
                            if !side.list.contains(id) && side.unplaced.insert(id.clone()) {
                                new_devices = true;
                            }
                        }
                    }
                }
                Some(_) => {}
            }
        }
        if seeded {
            self.save(ctx);
        }
        if moved {
            self.enforce_token += 1;
            self.scheduler
                .schedule(SETTLE, "_enforce", self.enforce_token);
        }
        if new_devices {
            self.place_token += 1;
            self.scheduler.schedule(PLACE, "_place", self.place_token);
        }
    }

    async fn settle(&mut self) {
        let snap = self.hub.snapshot();
        for i in 0..2 {
            let avail = available(&snap, self.sides[i].dir);
            if self.sides[i].settled.as_ref() != Some(&avail) {
                self.sides[i].settled = Some(avail);
                self.enforce(i).await;
            }
        }
    }

    fn place(&mut self, ctx: &FeatureCtx<'_>) {
        let snap = self.hub.snapshot();
        for side in &mut self.sides {
            let devices = snap.devices(side.dir);
            let tier_of = |id: &str| {
                devices
                    .iter()
                    .find(|d| d.id == id)
                    .map_or(Tier::Hardware, tier)
            };
            let current = snap.default(side.dir);
            for id in std::mem::take(&mut side.unplaced) {
                if devices.iter().any(|d| d.id == id && d.is_available()) {
                    side.list = place_new(&side.list, &id, current == Some(id.as_str()), &tier_of);
                }
            }
        }
        self.save(ctx);
    }

    fn side_json(&self, snap: &Snapshot, side: &Side) -> Value {
        let devices = snap.devices(side.dir);
        let current = snap.default(side.dir);
        let rows: Vec<Value> = side
            .list
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let live = devices.iter().find(|d| &d.id == id);
                let name = live
                    .map(|d| d.name().to_string())
                    .or_else(|| self.names.get(id).cloned())
                    .unwrap_or_else(|| id.clone());
                json!({
                    "id": id,
                    "name": name,
                    "rank": i + 1,
                    "available": live.is_some_and(Device::is_available),
                    "current": current == Some(id.as_str()),
                })
            })
            .collect();
        json!({ "enabled": side.enabled, "devices": rows })
    }
}

#[async_trait(?Send)]
impl<S: Scheduler> Feature for AudioPriority<S> {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.last_seen.clear();
        for side in &mut self.sides {
            side.settled = None;
            side.unplaced.clear();
        }
        self.hub.acquire(ID).await.map_err(|e| {
            fill(
                &gettext("Cannot connect to the sound server: {}"),
                &[&e.user_text()],
            )
        })?;
        self.read(ctx);
        self.on_audio(ctx, Change::ALL);
        Ok(())
    }

    async fn stop(&mut self) {
        self.enforce_token += 1;
        self.place_token += 1;
        self.hub.release(ID);
    }

    async fn invoke(
        &mut self,
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "_audio" => self.on_audio(ctx, Change::from_args(&args)),
            "_enforce" => {
                if token_arg(&args) == Some(self.enforce_token) {
                    self.settle().await;
                }
            }
            "_place" => {
                if token_arg(&args) == Some(self.place_token) {
                    self.place(ctx);
                }
            }
            // Both actions only write settings; `enforce` waits for the server.
            "set_enabled" => {
                let i = Self::side_index(str_arg(&args, "kind")?)?;
                let on = bool_arg(&args, "enabled")?;
                ctx.set(
                    &schema_id(ID),
                    self.sides[i].enabled_key,
                    SettingValue::Bool(on),
                );
                let was_on = std::mem::replace(&mut self.sides[i].enabled, on);
                if on && !was_on {
                    self.enforce(i).await;
                }
            }
            "move" => {
                let i = Self::side_index(str_arg(&args, "kind")?)?;
                let id = str_arg(&args, "id")?;
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| invalid("index"))?;
                if !self.sides[i].list.iter().any(|x| x == id) {
                    return Err(InvokeError::InvalidArgs(gettext(
                        "This device is not in the list",
                    )));
                }
                self.sides[i].list = priority::move_to(&self.sides[i].list, id, index as usize);
                self.save(ctx);
                self.enforce(i).await;
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        for i in self.read(ctx) {
            self.enforce(i).await;
        }
    }

    fn state(&self) -> Map<String, Value> {
        let snap = self.hub.snapshot();
        let mut m = Map::new();
        m.insert("server".into(), json!(self.hub.server()));
        m.insert("output".into(), self.side_json(&snap, &self.sides[0]));
        m.insert("input".into(), self.side_json(&snap, &self.sides[1]));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Change, Snapshot};
    use crate::features::test_support::{audio, resync, sink, source, Harness, RecordingScheduler};
    use futures_executor::block_on;
    use serde_json::json;
    use std::collections::BTreeMap;

    type P = AudioPriority<RecordingScheduler>;

    fn builtin() -> Device {
        let mut d = sink("builtin", "Built-in Audio");
        d.card_props = Some(BTreeMap::from([(
            "device.form_factor".to_string(),
            "internal".to_string(),
        )]));
        d
    }

    fn usb(id: &str) -> Device {
        let mut d = sink(id, "USB Headset");
        d.card_props = Some(BTreeMap::from([(
            "device.bus".to_string(),
            "usb".to_string(),
        )]));
        d
    }

    /// Starts the feature and leaves the timers its baseline scheduled.
    fn setup_with_timers(snap: Snapshot, outputs: &[&str]) -> (Harness, P) {
        let mut h = Harness::new(snap);
        if !outputs.is_empty() {
            h.set(
                ID,
                PRIORITY_OUTPUT_DEVICES,
                SettingValue::StrList(outputs.iter().map(|s| s.to_string()).collect()),
            );
        }
        let mut p = AudioPriority::new(h.hub.clone(), h.scheduler());
        block_on(p.start(&h.ctx())).unwrap();
        h.commit();
        h.fake.take_calls();
        (h, p)
    }

    fn setup(snap: Snapshot, outputs: &[&str]) -> (Harness, P) {
        let (h, p) = setup_with_timers(snap, outputs);
        h.take_timers();
        (h, p)
    }

    fn call(
        h: &mut Harness,
        p: &mut P,
        action: &str,
        args: serde_json::Value,
    ) -> serde_json::Value {
        let out = block_on(p.invoke(&h.ctx(), action, args)).unwrap();
        h.commit();
        out
    }

    fn list(h: &Harness, key: &str) -> Vec<String> {
        match h.get(ID, key) {
            Some(SettingValue::StrList(l)) => l,
            other => panic!("{other:?}"),
        }
    }

    fn defaults_set(h: &Harness) -> Vec<String> {
        h.fake
            .take_calls()
            .into_iter()
            .filter(|c| c.op == "set_default")
            .map(|c| c.id)
            .collect()
    }

    fn outputs(current: &str) -> Snapshot {
        Snapshot {
            sinks: vec![sink("virt", "Virtual"), builtin(), usb("usb")],
            default_sink: Some(current.into()),
            sources: vec![source("mic", "Mic")],
            default_source: Some("mic".into()),
            ..Default::default()
        }
    }

    #[test]
    fn installing_seeds_lists_and_changes_nothing() {
        let (h, _p) = setup(outputs("usb"), &[]);
        assert_eq!(
            list(&h, PRIORITY_OUTPUT_DEVICES),
            ["usb", "builtin", "virt"]
        );
        assert_eq!(list(&h, PRIORITY_INPUT_DEVICES), ["mic"]);
        assert!(defaults_set(&h).is_empty());
        let (h, _p) = setup(outputs("virt"), &[]);
        assert_eq!(
            list(&h, PRIORITY_OUTPUT_DEVICES),
            ["virt", "builtin", "usb"]
        );
        assert!(defaults_set(&h).is_empty());
    }

    #[test]
    fn a_default_change_alone_is_not_a_trigger() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin", "usb"]);
        h.fake.set_default_external(Direction::Output, "usb");
        call(
            &mut h,
            &mut p,
            "_audio",
            audio(Change {
                defaults: true,
                ..Change::default()
            }),
        );
        assert!(h.take_timers().is_empty());
    }

    #[test]
    fn short_disconnects_settle_to_nothing() {
        let (mut h, mut p) = setup(outputs("builtin"), &["usb", "builtin"]);
        h.fake.remove_sink("usb");
        call(&mut h, &mut p, "_audio", audio(resync()));
        h.fake.add_sink(usb("usb"));
        call(&mut h, &mut p, "_audio", audio(resync()));
        // The second event matches the settled set again: no second timer.
        assert_eq!(h.take_timers(), vec![(250, "_enforce", 1)]);
        call(&mut h, &mut p, "_enforce", json!({"token": 0})); // stale
        call(&mut h, &mut p, "_enforce", json!({"token": 1}));
        // usb left and came back within 250 ms: nothing to enforce.
        assert!(defaults_set(&h).is_empty());
    }

    #[test]
    fn a_higher_device_that_appears_becomes_the_default() {
        let (mut h, mut p) = setup(outputs("builtin"), &["usb2", "builtin"]);
        h.fake.add_sink(usb("usb2"));
        call(&mut h, &mut p, "_audio", audio(resync()));
        let token = h
            .take_timers()
            .iter()
            .rfind(|t| t.1 == "_enforce")
            .unwrap()
            .2;
        call(&mut h, &mut p, "_enforce", json!({"token": token}));
        assert_eq!(defaults_set(&h), ["usb2"]);
    }

    #[test]
    fn new_devices_are_placed_after_2_s() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin", "virt"]);
        h.fake.add_sink(usb("usb2"));
        call(&mut h, &mut p, "_audio", audio(resync()));
        let timers = h.take_timers();
        let place = timers.iter().find(|t| t.1 == "_place").unwrap();
        assert_eq!(place.0, 2000);
        let enforce = timers.iter().find(|t| t.1 == "_enforce").unwrap();
        assert_eq!(enforce.0, 250);
        call(&mut h, &mut p, "_enforce", json!({"token": enforce.2}));
        call(&mut h, &mut p, "_place", json!({"token": place.2}));
        assert_eq!(
            list(&h, PRIORITY_OUTPUT_DEVICES),
            ["builtin", "usb", "usb2", "virt"] // usb was present at the baseline
        );
        let names = h.get(ID, PRIORITY_DEVICE_NAMES).unwrap();
        assert!(matches!(names, SettingValue::Str(s) if s.contains("\"usb2\":\"USB Headset\"")));
    }

    #[test]
    fn an_unplaced_current_device_is_left_alone() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin"]);
        h.fake.add_sink(usb("usb2"));
        h.fake.set_default_external(Direction::Output, "usb2"); // WirePlumber picked it
        call(&mut h, &mut p, "_audio", audio(resync()));
        let token = h
            .take_timers()
            .iter()
            .find(|t| t.1 == "_enforce")
            .unwrap()
            .2;
        call(&mut h, &mut p, "_enforce", json!({"token": token}));
        assert!(defaults_set(&h).is_empty());
    }

    #[test]
    fn moving_and_enabling_enforce_at_once() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin", "usb"]);
        let state = call(
            &mut h,
            &mut p,
            "move",
            json!({"kind": "output", "id": "usb", "index": 0}),
        );
        assert_eq!(defaults_set(&h), ["usb"]);
        assert_eq!(
            state["output"]["devices"][0],
            json!({"id": "usb", "name": "USB Headset", "rank": 1, "available": true, "current": true})
        );
        call(
            &mut h,
            &mut p,
            "set_enabled",
            json!({"kind": "output", "enabled": false}),
        );
        assert_eq!(
            h.get(ID, PRIORITY_OUTPUT_ENABLED),
            Some(SettingValue::Bool(false))
        );
        call(
            &mut h,
            &mut p,
            "move",
            json!({"kind": "output", "id": "builtin", "index": 0}),
        );
        assert!(defaults_set(&h).is_empty());
        call(
            &mut h,
            &mut p,
            "set_enabled",
            json!({"kind": "output", "enabled": true}),
        );
        assert_eq!(defaults_set(&h), ["builtin"]);
        assert!(block_on(p.invoke(
            &h.ctx(),
            "move",
            json!({"kind": "sideways", "id": "x", "index": 0})
        ))
        .is_err());
    }

    #[test]
    fn disconnected_entries_keep_their_place_and_last_name() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin", "usb"]);
        call(
            &mut h,
            &mut p,
            "move",
            json!({"kind": "output", "id": "builtin", "index": 0}),
        ); // saves names
        h.fake.remove_sink("usb");
        let state = call(&mut h, &mut p, "_audio", audio(resync()));
        assert_eq!(
            state["output"]["devices"][1],
            json!({"id": "usb", "name": "USB Headset", "rank": 2, "available": false, "current": false})
        );
    }

    #[test]
    fn baseline_devices_missing_from_a_non_empty_list_are_placed() {
        let (mut h, mut p) = setup_with_timers(outputs("builtin"), &["builtin"]);
        let timers = h.take_timers();
        let place = timers.iter().find(|t| t.1 == "_place").unwrap();
        assert_eq!(place.0, 2000);
        call(&mut h, &mut p, "_place", json!({"token": place.2}));
        assert_eq!(
            list(&h, PRIORITY_OUTPUT_DEVICES),
            ["builtin", "usb", "virt"]
        );
        // The microphone list was seeded, so nothing there waits for placement.
        assert_eq!(list(&h, PRIORITY_INPUT_DEVICES), ["mic"]);
    }

    #[test]
    fn a_list_that_stayed_empty_at_baseline_is_seeded_when_devices_appear() {
        let snap = Snapshot {
            sources: vec![source("mic", "Mic")],
            default_source: Some("mic".into()),
            ..Default::default()
        };
        let (mut h, mut p) = setup_with_timers(snap, &[]);
        assert!(list(&h, PRIORITY_OUTPUT_DEVICES).is_empty());
        assert!(h.take_timers().is_empty());
        h.fake.add_sink(usb("usb"));
        h.fake.add_sink(builtin());
        call(&mut h, &mut p, "_audio", audio(resync()));
        // Seeded at once (builtin before other hardware), not placed one by one.
        assert_eq!(list(&h, PRIORITY_OUTPUT_DEVICES), ["builtin", "usb"]);
        assert!(h.take_timers().iter().all(|t| t.1 != "_place"));
    }

    #[test]
    fn enabling_works_while_reconnecting_without_touching_the_server() {
        let (mut h, mut p) = setup(outputs("builtin"), &["usb", "builtin"]);
        h.fake.drop_connection();
        call(
            &mut h,
            &mut p,
            "_audio",
            audio(Change {
                connection: true,
                ..Change::default()
            }),
        );
        let state = call(
            &mut h,
            &mut p,
            "set_enabled",
            json!({"kind": "output", "enabled": true}),
        );
        assert_eq!(state["output"]["enabled"], true);
        assert!(defaults_set(&h).is_empty());
    }

    #[test]
    fn a_reconnect_starts_a_new_baseline_and_enforces_nothing() {
        let (mut h, mut p) = setup(outputs("builtin"), &["usb", "builtin"]);
        h.fake.drop_connection();
        // A device showed up as the connection dropped: a baseline taken now
        // would find it unplaced and schedule a placement.
        h.fake.add_sink(usb("usb2"));
        let state = call(
            &mut h,
            &mut p,
            "_audio",
            audio(Change {
                connection: true,
                ..Change::default()
            }),
        );
        assert_eq!(state["server"], "reconnecting");
        assert!(
            h.take_timers().is_empty(),
            "nothing is baselined while reconnecting"
        );
        // A device came and went during the outage.
        h.fake.remove_sink("usb");
        h.fake.restore_connection();
        let state = call(&mut h, &mut p, "_audio", audio(Change::ALL));
        assert_eq!(state["server"], "connected");
        assert!(
            h.take_timers().iter().all(|t| t.1 != "_enforce"),
            "the reconnect is a baseline, not a change"
        );
        assert!(defaults_set(&h).is_empty());
        // The new baseline works: a later change is a trigger again.
        h.fake.add_sink(usb("usb"));
        call(&mut h, &mut p, "_audio", audio(resync()));
        let token = h
            .take_timers()
            .iter()
            .rfind(|t| t.1 == "_enforce")
            .unwrap()
            .2;
        call(&mut h, &mut p, "_enforce", json!({"token": token}));
        assert_eq!(defaults_set(&h), ["usb"]);
    }

    #[test]
    fn unrelated_events_do_not_rearm_the_settle_timer() {
        let (mut h, mut p) = setup(outputs("builtin"), &["usb", "builtin"]);
        h.fake.remove_sink("usb");
        call(&mut h, &mut p, "_audio", audio(resync()));
        assert_eq!(h.take_timers(), vec![(250, "_enforce", 1)]);
        call(
            &mut h,
            &mut p,
            "_audio",
            audio(Change {
                streams: true,
                policy: true,
                ..Change::default()
            }),
        );
        assert!(h.take_timers().is_empty());
    }

    #[test]
    fn an_input_only_change_arms_only_the_input_side() {
        let (mut h, mut p) = setup(outputs("builtin"), &["usb", "builtin"]);
        // A microphone appears: the output set is unchanged.
        h.fake.add_source(source("mic2", "Mic 2"));
        call(
            &mut h,
            &mut p,
            "_audio",
            audio(Change {
                sources: true,
                ..Change::default()
            }),
        );
        let timers = h.take_timers();
        assert!(timers.contains(&(250, "_enforce", 1)));
        call(&mut h, &mut p, "_enforce", json!({"token": 1}));
        // An output device vanishes, but only sources are reported: the
        // output side is not a trigger for this event.
        h.fake.remove_sink("usb");
        call(
            &mut h,
            &mut p,
            "_audio",
            audio(Change {
                sources: true,
                ..Change::default()
            }),
        );
        assert!(h.take_timers().is_empty());
    }

    #[test]
    fn only_turning_a_side_on_enforces() {
        let (mut h, mut p) = setup(outputs("builtin"), &["usb", "builtin"]);
        let off = json!({"kind": "output", "enabled": false});
        call(&mut h, &mut p, "set_enabled", off.clone());
        call(&mut h, &mut p, "set_enabled", off);
        assert!(defaults_set(&h).is_empty());
        let on = json!({"kind": "output", "enabled": true});
        call(&mut h, &mut p, "set_enabled", on.clone());
        assert_eq!(defaults_set(&h), ["usb"]);
        // Already enabled: no second enforcement, even with the default off the top.
        h.fake.set_default_external(Direction::Output, "builtin");
        call(&mut h, &mut p, "set_enabled", on);
        assert!(defaults_set(&h).is_empty());
    }
}

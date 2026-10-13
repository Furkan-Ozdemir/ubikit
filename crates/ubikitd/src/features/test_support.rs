// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared fixtures for the sound feature tests.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use serde_json::Value;
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{FeatureCtx, SettingWrite};
use ubikit_core::settings::{MemoryBackend, SettingValue, SettingsBackend};

use super::timer::{ManualTimer, Scheduler};
use crate::app::Msg;
use crate::audio::fake::FakeBackend;
use crate::audio::hub::AudioHub;
use crate::audio::{Change, Device, Snapshot, Stream, StreamId};

pub type Timers = Rc<RefCell<Vec<(u64, &'static str, u64)>>>;

pub struct RecordingScheduler(pub Timers);

impl Scheduler for RecordingScheduler {
    fn schedule(&self, after: Duration, action: &'static str, token: u64) {
        self.0
            .borrow_mut()
            .push((after.as_millis() as u64, action, token));
    }
}

pub struct Harness {
    pub fake: Rc<FakeBackend>,
    pub hub: Rc<AudioHub>,
    pub settings: MemoryBackend,
    pub writes: RefCell<Vec<SettingWrite>>,
    pub timers: Timers,
    /// Keeps the hub's channel open.
    _rx: async_channel::Receiver<Msg>,
}

impl Harness {
    pub fn new(snap: Snapshot) -> Harness {
        let fake = FakeBackend::new(snap);
        let hub_timer = Rc::new(ManualTimer::default());
        let (tx, rx) = async_channel::unbounded();
        let hub = AudioHub::new(fake.clone(), tx, hub_timer);
        Harness {
            fake,
            hub,
            settings: MemoryBackend::with_defaults(),
            writes: RefCell::new(Vec::new()),
            timers: Rc::new(RefCell::new(Vec::new())),
            _rx: rx,
        }
    }

    pub fn ctx(&self) -> FeatureCtx<'_> {
        FeatureCtx {
            settings: &self.settings,
            writes: &self.writes,
        }
    }

    /// Applies staged writes like the runtime does after each call.
    pub fn commit(&mut self) {
        for w in self.writes.take() {
            self.settings
                .set(&w.schema, &w.key, w.value)
                .expect("valid write");
        }
    }

    pub fn scheduler(&self) -> RecordingScheduler {
        RecordingScheduler(self.timers.clone())
    }

    pub fn take_timers(&self) -> Vec<(u64, &'static str, u64)> {
        self.timers.take()
    }

    pub fn set(&mut self, feature: &str, key: &str, value: SettingValue) {
        self.settings
            .set(&schema_id(feature), key, value)
            .expect("valid setting");
    }

    pub fn get(&self, feature: &str, key: &str) -> Option<SettingValue> {
        self.settings.get(&schema_id(feature), key)
    }
}

pub fn sink(id: &str, description: &str) -> Device {
    Device {
        id: id.into(),
        description: description.into(),
        props: BTreeMap::new(),
        card_props: None,
        active_port: None,
        ports: Vec::new(),
        level: 1.0,
        muted: false,
        running: false,
    }
}

pub fn source(id: &str, description: &str) -> Device {
    sink(id, description)
}

/// A playing stream of `app_id` on `sink`.
pub fn stream(id: StreamId, app_id: &str, sink: &str) -> Stream {
    Stream {
        id,
        props: BTreeMap::from([
            ("application.id".to_string(), app_id.to_string()),
            ("application.name".to_string(), app_id.to_string()),
        ]),
        sink: Some(sink.to_string()),
        gain: 1.0,
        muted: false,
        corked: false,
    }
}

/// Arguments of an `_audio` call.
pub fn audio(change: Change) -> Value {
    serde_json::to_value(change).expect("change serializes")
}

/// An ordinary server event: everything changed except the connection.
pub fn resync() -> Change {
    Change {
        connection: false,
        ..Change::ALL
    }
}

// Used by the monitor feature tests of Tasks 10–11; Task 13 drops these allows.
#[allow(dead_code)]
/// A monitor test bench: the fake system, a hub on manual timers and a
/// queue spawner, and the settings a feature reads.
pub struct MonitorHarness {
    pub fake: Rc<crate::metrics::fake::FakeSystem>,
    pub hub: Rc<crate::metrics::hub::MetricsHub>,
    pub spawner: Rc<crate::metrics::QueueSpawner>,
    pub settings: MemoryBackend,
    pub writes: RefCell<Vec<SettingWrite>>,
    pub rx: async_channel::Receiver<Msg>,
}

#[allow(dead_code)]
impl MonitorHarness {
    /// `patch` is merged into an empty fake snapshot.
    pub fn new(patch: Value) -> MonitorHarness {
        use crate::metrics::fake::{FakeSnapshot, FakeSystem};
        let fake = FakeSystem::new(FakeSnapshot::default());
        fake.set(&patch).expect("valid fake patch");
        let ticker = Rc::new(crate::metrics::ManualTicker::default());
        let spawner = Rc::new(crate::metrics::QueueSpawner::default());
        let mut src = crate::metrics::Sources::fake(&fake);
        src.ticker = ticker.clone();
        src.spawner = spawner.clone();
        let (tx, rx) = async_channel::unbounded();
        let hub = crate::metrics::hub::MetricsHub::new(src, tx);
        MonitorHarness {
            fake,
            hub,
            spawner,
            settings: MemoryBackend::with_defaults(),
            writes: RefCell::new(Vec::new()),
            rx,
        }
    }

    pub fn ctx(&self) -> FeatureCtx<'_> {
        FeatureCtx {
            settings: &self.settings,
            writes: &self.writes,
        }
    }

    /// Applies staged writes like the runtime does after each call.
    pub fn commit(&mut self) {
        for w in self.writes.take() {
            self.settings
                .set(&w.schema, &w.key, w.value)
                .expect("valid write");
        }
    }

    /// Sets a key of a feature's schema (`monitor_cpu`) or of `monitor`.
    pub fn set(&mut self, schema_or_feature: &str, key: &str, value: SettingValue) {
        let schema = if schema_or_feature == "monitor" {
            ubikit_core::settings::MONITOR_SCHEMA.to_string()
        } else {
            schema_id(schema_or_feature)
        };
        self.settings
            .set(&schema, key, value)
            .expect("valid setting");
    }

    pub fn advance(&self, ms: u64) {
        self.fake.advance(Duration::from_millis(ms));
    }

    pub fn patch(&self, patch: Value) {
        self.fake.set(&patch).expect("valid fake patch");
    }

    /// `(feature, args)` of the internal messages sent so far.
    pub fn drain(&self) -> Vec<(&'static str, &'static str, Value)> {
        let mut out = Vec::new();
        while let Ok(Msg::Internal {
            feature,
            action,
            args,
        }) = self.rx.try_recv()
        {
            out.push((feature, action, args));
        }
        out
    }

    /// Details of the fake calls named `op`, taking every call.
    pub fn calls(&self, op: &str) -> Vec<Value> {
        self.fake
            .take_calls()
            .into_iter()
            .filter(|c| c.op == op)
            .map(|c| c.detail)
            .collect()
    }
}

#[allow(dead_code)]
/// A /proc/stat with one core and the given busy and idle ticks.
pub fn proc_stat(busy: u64, idle: u64) -> String {
    format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 {busy} 0 0 {idle} 0 0 0 0 0 0\n")
}

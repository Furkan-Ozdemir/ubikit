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

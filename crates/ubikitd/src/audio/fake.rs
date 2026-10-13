// SPDX-License-Identifier: GPL-3.0-or-later
//! In-memory sound server for tests and for D-Bus tests
//! (`UBIKIT_AUDIO_BACKEND=fake`). Models WirePlumber's "follow the default
//! unless moved explicitly" rule with a per-stream `pinned` flag.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use async_trait::async_trait;
use serde::Serialize;
use serde_json::{json, Value};

use super::{
    AudioBackend, AudioError, Change, Connection, Device, Direction, Snapshot, Stream, StreamId,
};

/// One write the features made.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Call {
    pub op: String,
    pub id: String,
    pub value: Value,
}

type Listener = Rc<dyn Fn(Change)>;

struct FakeState {
    snap: Snapshot,
    pinned: BTreeSet<StreamId>,
    calls: Vec<Call>,
    fail: BTreeMap<String, u32>,
    connected: bool,
    connection: Connection,
}

pub struct FakeBackend {
    state: RefCell<FakeState>,
    listener: RefCell<Option<Listener>>,
}

fn dir_name(dir: Direction) -> &'static str {
    match dir {
        Direction::Output => "output",
        Direction::Input => "input",
    }
}

impl FakeBackend {
    pub fn new(snap: Snapshot) -> Rc<FakeBackend> {
        Rc::new(FakeBackend {
            state: RefCell::new(FakeState {
                snap,
                pinned: BTreeSet::new(),
                calls: Vec::new(),
                fail: BTreeMap::new(),
                connected: false,
                connection: Connection::Connected,
            }),
            listener: RefCell::new(None),
        })
    }

    fn notify(&self, c: Change) {
        let listener = self.listener.borrow().clone();
        if let Some(l) = listener {
            l(c);
        }
    }

    fn record(&self, op: &str, id: &str, value: Value) {
        self.state.borrow_mut().calls.push(Call {
            op: op.into(),
            id: id.into(),
            value,
        });
    }

    /// Connection and injected-failure checks shared by every write.
    fn check(&self, op: &str) -> Result<(), AudioError> {
        let mut s = self.state.borrow_mut();
        if !s.connected || s.connection == Connection::Reconnecting {
            return Err(AudioError::NotConnected);
        }
        if let Some(n) = s.fail.get_mut(op) {
            if *n > 0 {
                *n -= 1;
                return Err(AudioError::Rejected(op.to_string()));
            }
        }
        Ok(())
    }

    fn apply_default(&self, dir: Direction, id: &str) {
        let mut guard = self.state.borrow_mut();
        let s = &mut *guard;
        match dir {
            Direction::Output => {
                s.snap.default_sink = Some(id.to_string());
                for st in s
                    .snap
                    .streams
                    .iter_mut()
                    .filter(|st| !s.pinned.contains(&st.id))
                {
                    st.sink = Some(id.to_string());
                }
            }
            Direction::Input => s.snap.default_source = Some(id.to_string()),
        }
    }

    // ---- test API -------------------------------------------------------

    pub fn add_sink(&self, d: Device) {
        {
            let mut s = self.state.borrow_mut();
            s.snap.sinks.retain(|x| x.id != d.id);
            s.snap.sinks.push(d);
        }
        self.notify(Change {
            sinks: true,
            ..Change::default()
        });
    }

    pub fn remove_sink(&self, id: &str) {
        {
            let mut guard = self.state.borrow_mut();
            let s = &mut *guard;
            s.snap.sinks.retain(|x| x.id != id);
            if s.snap.default_sink.as_deref() == Some(id) {
                s.snap.default_sink = s.snap.sinks.first().map(|d| d.id.clone());
            }
            let fallback = s.snap.default_sink.clone();
            for st in s
                .snap
                .streams
                .iter_mut()
                .filter(|st| st.sink.as_deref() == Some(id))
            {
                st.sink = fallback.clone();
            }
        }
        self.notify(Change {
            sinks: true,
            streams: true,
            defaults: true,
            ..Change::default()
        });
    }

    pub fn add_source(&self, d: Device) {
        {
            let mut s = self.state.borrow_mut();
            s.snap.sources.retain(|x| x.id != d.id);
            s.snap.sources.push(d);
        }
        self.notify(Change {
            sources: true,
            ..Change::default()
        });
    }

    pub fn remove_source(&self, id: &str) {
        {
            let mut s = self.state.borrow_mut();
            s.snap.sources.retain(|x| x.id != id);
            if s.snap.default_source.as_deref() == Some(id) {
                s.snap.default_source = s.snap.sources.first().map(|d| d.id.clone());
            }
        }
        self.notify(Change {
            sources: true,
            defaults: true,
            ..Change::default()
        });
    }

    pub fn add_stream(&self, mut st: Stream) {
        {
            let mut s = self.state.borrow_mut();
            if st.sink.is_none() {
                st.sink = s.snap.default_sink.clone();
            }
            s.snap.streams.retain(|x| x.id != st.id);
            s.snap.streams.push(st);
        }
        self.notify(Change {
            streams: true,
            ..Change::default()
        });
    }

    pub fn remove_stream(&self, id: StreamId) {
        {
            let mut s = self.state.borrow_mut();
            s.snap.streams.retain(|x| x.id != id);
            s.pinned.remove(&id);
        }
        self.notify(Change {
            streams: true,
            ..Change::default()
        });
    }

    pub fn set_default_external(&self, dir: Direction, id: &str) {
        self.apply_default(dir, id);
        self.notify(Change {
            defaults: true,
            streams: true,
            ..Change::default()
        });
    }

    pub fn set_gain_external(&self, id: StreamId, gain: f64) {
        if let Some(st) = self
            .state
            .borrow_mut()
            .snap
            .streams
            .iter_mut()
            .find(|s| s.id == id)
        {
            st.gain = gain;
        }
        self.notify(Change {
            streams: true,
            ..Change::default()
        });
    }

    pub fn set_level_external(&self, dir: Direction, id: &str, level: f64) {
        if let Some(d) = self.device_mut(dir, id, |d| d.level = level) {
            self.notify(d);
        }
    }

    /// `kind`: "stream" (id is the stream index), "output" or "input".
    pub fn set_mute_external(&self, kind: &str, id: &str, muted: bool) {
        match kind {
            "stream" => {
                let index: StreamId = id.parse().unwrap_or(u32::MAX);
                if let Some(st) = self
                    .state
                    .borrow_mut()
                    .snap
                    .streams
                    .iter_mut()
                    .find(|s| s.id == index)
                {
                    st.muted = muted;
                }
                self.notify(Change {
                    streams: true,
                    ..Change::default()
                });
            }
            "input" | "output" => {
                let dir = if kind == "input" {
                    Direction::Input
                } else {
                    Direction::Output
                };
                if let Some(c) = self.device_mut(dir, id, |d| d.muted = muted) {
                    self.notify(c);
                }
            }
            _ => {}
        }
    }

    pub fn set_corked(&self, id: StreamId, corked: bool) {
        if let Some(st) = self
            .state
            .borrow_mut()
            .snap
            .streams
            .iter_mut()
            .find(|s| s.id == id)
        {
            st.corked = corked;
        }
        self.notify(Change {
            streams: true,
            ..Change::default()
        });
    }

    pub fn drop_connection(&self) {
        self.state.borrow_mut().connection = Connection::Reconnecting;
        self.notify(Change {
            connection: true,
            ..Change::default()
        });
    }

    pub fn restore_connection(&self) {
        self.state.borrow_mut().connection = Connection::Connected;
        self.notify(Change::ALL);
    }

    pub fn fail_next(&self, op: &str, times: u32) {
        self.state.borrow_mut().fail.insert(op.to_string(), times);
    }

    pub fn take_calls(&self) -> Vec<Call> {
        std::mem::take(&mut self.state.borrow_mut().calls)
    }

    pub fn snapshot_json(&self) -> Value {
        serde_json::to_value(&self.state.borrow().snap).expect("snapshot serializes")
    }

    fn device_mut(&self, dir: Direction, id: &str, f: impl FnOnce(&mut Device)) -> Option<Change> {
        let mut s = self.state.borrow_mut();
        let list = match dir {
            Direction::Output => &mut s.snap.sinks,
            Direction::Input => &mut s.snap.sources,
        };
        let d = list.iter_mut().find(|d| d.id == id)?;
        f(d);
        Some(match dir {
            Direction::Output => Change {
                sinks: true,
                ..Change::default()
            },
            Direction::Input => Change {
                sources: true,
                ..Change::default()
            },
        })
    }

    /// Applies `Testing.Apply` operations (§8.5).
    pub fn apply_ops(&self, ops: &Value) -> Result<(), String> {
        let ops = ops.as_array().ok_or("ops must be a JSON array")?;
        for op in ops {
            let name = op["op"].as_str().ok_or("every op needs an \"op\" name")?;
            let str_id = || {
                op["id"]
                    .as_str()
                    .map(str::to_string)
                    .ok_or(format!("{name}: missing \"id\""))
            };
            let stream_id = || {
                op["id"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(format!("{name}: \"id\" must be a stream index"))
            };
            let dir = || match op["dir"].as_str() {
                Some("output") => Ok(Direction::Output),
                Some("input") => Ok(Direction::Input),
                _ => Err(format!("{name}: \"dir\" must be output or input")),
            };
            let flag = |k: &str| {
                op[k]
                    .as_bool()
                    .ok_or(format!("{name}: \"{k}\" must be a boolean"))
            };
            let number = |k: &str| {
                op[k]
                    .as_f64()
                    .ok_or(format!("{name}: \"{k}\" must be a number"))
            };
            match name {
                "add_sink" => self.add_sink(
                    serde_json::from_value(op["device"].clone()).map_err(|e| e.to_string())?,
                ),
                "remove_sink" => self.remove_sink(&str_id()?),
                "add_source" => self.add_source(
                    serde_json::from_value(op["device"].clone()).map_err(|e| e.to_string())?,
                ),
                "remove_source" => self.remove_source(&str_id()?),
                "add_stream" => self.add_stream(
                    serde_json::from_value(op["stream"].clone()).map_err(|e| e.to_string())?,
                ),
                "remove_stream" => self.remove_stream(stream_id()?),
                "set_default" => self.set_default_external(dir()?, &str_id()?),
                "set_gain" => self.set_gain_external(stream_id()?, number("gain")?),
                "set_level" => self.set_level_external(dir()?, &str_id()?, number("level")?),
                "set_mute" => {
                    let kind = op["dir"].as_str().unwrap_or("stream");
                    let id = match kind {
                        "stream" => stream_id()?.to_string(),
                        _ => str_id()?,
                    };
                    self.set_mute_external(kind, &id, flag("muted")?);
                }
                "set_corked" => self.set_corked(stream_id()?, flag("corked")?),
                "disconnect" => self.drop_connection(),
                "reconnect" => self.restore_connection(),
                "fail" => {
                    let method = op["method"].as_str().ok_or("fail: missing \"method\"")?;
                    let times = op["times"].as_u64().unwrap_or(1).min(u64::from(u32::MAX)) as u32;
                    self.fail_next(method, times);
                }
                other => return Err(format!("unknown op {other:?}")),
            }
        }
        Ok(())
    }
}

#[async_trait(?Send)]
impl AudioBackend for FakeBackend {
    async fn connect(&self) -> Result<(), AudioError> {
        {
            let mut s = self.state.borrow_mut();
            if let Some(n) = s.fail.get_mut("connect") {
                if *n > 0 {
                    *n -= 1;
                    return Err(AudioError::Io("connection refused".into()));
                }
            }
            s.connected = true;
            s.connection = Connection::Connected;
        }
        self.record("connect", "", Value::Null);
        Ok(())
    }

    fn disconnect(&self) {
        self.state.borrow_mut().connected = false;
        self.record("disconnect", "", Value::Null);
    }

    fn connection(&self) -> Connection {
        self.state.borrow().connection
    }

    fn snapshot(&self) -> Snapshot {
        let s = self.state.borrow();
        // Like the real backend, nothing to show while the server is away.
        if s.connected && s.connection == Connection::Connected {
            s.snap.clone()
        } else {
            Default::default()
        }
    }

    fn set_listener(&self, on_change: Box<dyn Fn(Change)>) {
        *self.listener.borrow_mut() = Some(Rc::from(on_change));
    }

    async fn set_stream_gain(&self, id: StreamId, gain: f64) -> Result<(), AudioError> {
        self.check("set_stream_gain")?;
        {
            let mut s = self.state.borrow_mut();
            let st = s
                .snap
                .streams
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or(AudioError::NoSuchEntity(id.to_string()))?;
            st.gain = gain;
        }
        self.record("set_stream_gain", &id.to_string(), json!(gain));
        self.notify(Change {
            streams: true,
            ..Change::default()
        });
        Ok(())
    }

    async fn set_stream_mute(&self, id: StreamId, muted: bool) -> Result<(), AudioError> {
        self.check("set_stream_mute")?;
        {
            let mut s = self.state.borrow_mut();
            let st = s
                .snap
                .streams
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or(AudioError::NoSuchEntity(id.to_string()))?;
            st.muted = muted;
        }
        self.record("set_stream_mute", &id.to_string(), json!(muted));
        self.notify(Change {
            streams: true,
            ..Change::default()
        });
        Ok(())
    }

    async fn move_stream(&self, id: StreamId, sink: &str) -> Result<(), AudioError> {
        self.check("move_stream")?;
        {
            let mut guard = self.state.borrow_mut();
            let s = &mut *guard;
            if s.snap.sink(sink).is_none() {
                return Err(AudioError::NoSuchEntity(sink.to_string()));
            }
            let st = s
                .snap
                .streams
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or(AudioError::NoSuchEntity(id.to_string()))?;
            st.sink = Some(sink.to_string());
            s.pinned.insert(id);
        }
        self.record("move_stream", &id.to_string(), json!(sink));
        self.notify(Change {
            streams: true,
            ..Change::default()
        });
        Ok(())
    }

    async fn clear_stream_target(&self, id: StreamId) -> Result<(), AudioError> {
        self.check("clear_stream_target")?;
        {
            let mut guard = self.state.borrow_mut();
            let s = &mut *guard;
            s.pinned.remove(&id);
            let default = s.snap.default_sink.clone();
            let st = s
                .snap
                .streams
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or(AudioError::NoSuchEntity(id.to_string()))?;
            // Like WirePlumber re-evaluating the stream once its target is gone.
            st.sink = default;
        }
        self.record("clear_stream_target", &id.to_string(), Value::Null);
        self.notify(Change {
            streams: true,
            ..Change::default()
        });
        Ok(())
    }

    async fn set_default(&self, dir: Direction, id: &str) -> Result<(), AudioError> {
        self.check("set_default")?;
        let exists = self
            .state
            .borrow()
            .snap
            .devices(dir)
            .iter()
            .any(|d| d.id == id);
        if !exists {
            return Err(AudioError::NoSuchEntity(id.to_string()));
        }
        self.apply_default(dir, id);
        self.record("set_default", id, json!(dir_name(dir)));
        self.notify(Change {
            defaults: true,
            streams: true,
            ..Change::default()
        });
        Ok(())
    }

    async fn set_level(&self, dir: Direction, id: &str, level: f64) -> Result<(), AudioError> {
        self.check("set_level")?;
        let change = self
            .device_mut(dir, id, |d| d.level = level)
            .ok_or(AudioError::NoSuchEntity(id.to_string()))?;
        self.record(
            "set_level",
            id,
            json!({ "dir": dir_name(dir), "level": level }),
        );
        self.notify(change);
        Ok(())
    }

    async fn set_mute(&self, dir: Direction, id: &str, muted: bool) -> Result<(), AudioError> {
        self.check("set_mute")?;
        let change = self
            .device_mut(dir, id, |d| d.muted = muted)
            .ok_or(AudioError::NoSuchEntity(id.to_string()))?;
        self.record(
            "set_mute",
            id,
            json!({ "dir": dir_name(dir), "muted": muted }),
        );
        self.notify(change);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{sink, stream};
    use futures_executor::block_on;
    use std::cell::RefCell;

    fn two_sinks() -> Rc<FakeBackend> {
        let fake = FakeBackend::new(Snapshot {
            sinks: vec![sink("a", "A"), sink("b", "B")],
            default_sink: Some("a".into()),
            ..Default::default()
        });
        block_on(fake.connect()).unwrap();
        fake.add_stream(stream(1, "app1", "a"));
        fake.add_stream(stream(2, "app2", "a"));
        fake.take_calls();
        fake
    }

    fn sink_of(f: &FakeBackend, id: StreamId) -> Option<String> {
        f.snapshot()
            .streams
            .into_iter()
            .find(|s| s.id == id)
            .and_then(|s| s.sink)
    }

    #[test]
    fn default_changes_move_only_unpinned_streams() {
        let f = two_sinks();
        block_on(f.move_stream(1, "a")).unwrap(); // pinned to a
        f.set_default_external(Direction::Output, "b");
        assert_eq!(sink_of(&f, 1).as_deref(), Some("a"));
        assert_eq!(sink_of(&f, 2).as_deref(), Some("b"));
        block_on(f.clear_stream_target(1)).unwrap();
        assert_eq!(sink_of(&f, 1).as_deref(), Some("b"));
        f.set_default_external(Direction::Output, "a");
        assert_eq!(sink_of(&f, 1).as_deref(), Some("a"));
    }

    #[test]
    fn removing_a_sink_moves_its_streams_to_the_default() {
        let f = two_sinks();
        block_on(f.move_stream(1, "b")).unwrap();
        f.remove_sink("b");
        assert_eq!(sink_of(&f, 1).as_deref(), Some("a"));
        f.remove_sink("a");
        assert_eq!(f.snapshot().default_sink, None);
    }

    #[test]
    fn writes_are_logged_echoed_and_can_fail() {
        let f = two_sinks();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        f.set_listener(Box::new(move |c| s.borrow_mut().push(c)));
        block_on(f.set_stream_gain(1, 0.5)).unwrap();
        assert_eq!(
            f.take_calls(),
            vec![Call {
                op: "set_stream_gain".into(),
                id: "1".into(),
                value: json!(0.5)
            }]
        );
        assert!(seen.borrow()[0].streams);
        f.fail_next("set_default", 1);
        assert!(matches!(
            block_on(f.set_default(Direction::Output, "b")),
            Err(AudioError::Rejected(_))
        ));
        block_on(f.set_default(Direction::Output, "b")).unwrap();
        assert_eq!(
            block_on(f.set_stream_gain(99, 1.0)),
            Err(AudioError::NoSuchEntity("99".into()))
        );
    }

    #[test]
    fn a_dropped_connection_rejects_writes_until_restored() {
        let f = two_sinks();
        f.drop_connection();
        assert_eq!(f.connection(), Connection::Reconnecting);
        assert_eq!(
            block_on(f.set_stream_mute(1, true)),
            Err(AudioError::NotConnected)
        );
        f.restore_connection();
        assert_eq!(f.connection(), Connection::Connected);
        block_on(f.set_stream_mute(1, true)).unwrap();
    }

    #[test]
    fn ops_from_json() {
        let f = two_sinks();
        f.apply_ops(&json!([
            {"op": "add_sink", "device": {"id": "c", "description": "C"}},
            {"op": "set_default", "dir": "output", "id": "c"},
            {"op": "add_stream", "stream": {"id": 9, "props": {"application.id": "x"}}},
            {"op": "set_gain", "id": 9, "gain": 0.25},
            {"op": "set_corked", "id": 9, "corked": true},
            {"op": "add_source", "device": {"id": "m", "description": "Mic"}},
            {"op": "set_mute", "dir": "input", "id": "m", "muted": true},
            {"op": "fail", "method": "set_default", "times": 1}
        ]))
        .unwrap();
        let snap = f.snapshot();
        assert_eq!(snap.default_sink.as_deref(), Some("c"));
        let s9 = snap.streams.iter().find(|s| s.id == 9).unwrap();
        assert_eq!(
            (s9.gain, s9.corked, s9.sink.as_deref()),
            (0.25, true, Some("c"))
        );
        assert!(snap.source("m").unwrap().muted);
        assert!(block_on(f.set_default(Direction::Output, "a")).is_err());
        assert!(f.apply_ops(&json!([{"op": "dance"}])).is_err());
        assert!(f.take_calls().iter().all(|c| c.op != "add_sink"));
    }
}

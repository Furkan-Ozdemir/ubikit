// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared fixtures for the sound, monitor and app management feature tests.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::Value;
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError, SettingWrite};
use ubikit_core::settings::{MemoryBackend, SettingValue, SettingsBackend};

use super::app_index::AppIndex;
use super::blocking::InlineBlocking;
use super::shared::{MgmtDeps, SharedFacts};
use super::timer::{ManualTimer, Scheduler};
use crate::app::Msg;
use crate::audio::fake::FakeBackend;
use crate::audio::hub::AudioHub;
use crate::audio::{Change, Device, Snapshot, Stream, StreamId};
use crate::desktop::fake::FakeDesktop;
use crate::desktop::{Desktop, RecordingPost};
use crate::metrics::fake::{signal_sink, FakeSnapshot, FakeSystem};
use crate::metrics::hub::MetricsHub;
use crate::metrics::{ManualTicker, QueueSpawner, Sources};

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

/// A /proc/stat with one core and the given busy and idle ticks.
pub fn proc_stat(busy: u64, idle: u64) -> String {
    format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 {busy} 0 0 {idle} 0 0 0 0 0 0\n")
}

/// The pid `MgmtHarness` gives as the service's own (`MgmtDeps.own_pid`).
pub const MGMT_OWN_PID: u32 = 4000;
/// The uid `MgmtHarness` gives as the user's own (`MgmtDeps.own_uid`).
pub const MGMT_OWN_UID: u32 = 1000;

/// How many rounds `deliver` runs before it calls the posts a loop.
const DELIVER_ROUNDS: usize = 1000;

/// Numbers the harness directories of one test process.
static MGMT_DIRS: AtomicU64 = AtomicU64::new(0);

/// An app management test bench: the fake desktop, the fake system sources
/// behind a hub on manual timers, a queue spawner, inline blocking jobs, a
/// recording post, settings, and a temporary `home/` and `state/` (removed
/// when the harness drops). Features get their ports from `deps()` and
/// their post from `post`.
pub struct MgmtHarness {
    pub desk: Rc<FakeDesktop>,
    pub desktop: Rc<Desktop>,
    pub system: Rc<FakeSystem>,
    pub hub: Rc<MetricsHub>,
    /// The hub's ticker (sampling timers); `advance` does not run it.
    pub ticker: Rc<ManualTicker>,
    pub spawner: Rc<QueueSpawner>,
    pub blocking: Rc<InlineBlocking>,
    pub facts: Rc<SharedFacts>,
    pub post: Rc<RecordingPost>,
    pub settings: MemoryBackend,
    pub writes: RefCell<Vec<SettingWrite>>,
    pub root: PathBuf,
    pub home: PathBuf,
    pub state_dir: PathBuf,
    pub own_pid: u32,
    pub own_uid: u32,
    /// The app index over the fake desktop's `desk_apps`, on the fake
    /// system's clock (`advance` ages its cache).
    pub apps: Rc<AppIndex>,
    /// Keeps the hub's channel open; its messages are the hub's own.
    pub rx: async_channel::Receiver<Msg>,
}

impl Default for MgmtHarness {
    fn default() -> Self {
        MgmtHarness::new()
    }
}

impl MgmtHarness {
    pub fn new() -> MgmtHarness {
        let desk = FakeDesktop::new();
        let desktop = Rc::new(Desktop::fake(&desk));
        let system = FakeSystem::new(FakeSnapshot::default());
        desk.set_signal_sink(signal_sink(&system));
        let ticker = Rc::new(ManualTicker::default());
        let spawner = Rc::new(QueueSpawner::default());
        let mut src = Sources::fake(&system);
        src.ticker = ticker.clone();
        src.spawner = spawner.clone();
        let (tx, rx) = async_channel::unbounded();
        let hub = MetricsHub::new(src, tx);
        let n = MGMT_DIRS.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ubk-mgmt-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, state_dir) = (root.join("home"), root.join("state"));
        for dir in [&home, &state_dir] {
            std::fs::create_dir_all(dir).expect("harness directory");
        }
        let apps = AppIndex::new(desktop.apps_source.clone(), system.clone(), home.clone());
        MgmtHarness {
            desk,
            desktop,
            system,
            hub,
            ticker,
            spawner,
            blocking: Rc::new(InlineBlocking),
            facts: Rc::new(SharedFacts::default()),
            post: Rc::new(RecordingPost::default()),
            settings: MemoryBackend::with_defaults(),
            writes: RefCell::new(Vec::new()),
            root,
            home,
            state_dir,
            own_pid: MGMT_OWN_PID,
            own_uid: MGMT_OWN_UID,
            apps,
            rx,
        }
    }

    /// The ports a feature under test is built with.
    pub fn deps(&self) -> MgmtDeps {
        MgmtDeps {
            desktop: self.desktop.clone(),
            hub: self.hub.clone(),
            facts: self.facts.clone(),
            blocking: self.blocking.clone(),
            spawner: self.spawner.clone(),
            home: self.home.clone(),
            state_dir: Some(self.state_dir.clone()),
            own_pid: self.own_pid,
            own_uid: self.own_uid,
            apps: self.apps.clone(),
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

    /// Runs the queued futures, then invokes every posted `_` action on
    /// `feature` in the order it was posted (committing the writes of each),
    /// and again for what those posted, until nothing is left. Returns each
    /// action with its result.
    pub fn deliver(
        &mut self,
        feature: &mut dyn Feature,
    ) -> Vec<(&'static str, Result<Value, InvokeError>)> {
        let mut out = Vec::new();
        for _ in 0..DELIVER_ROUNDS {
            self.spawner.run();
            let posts = self.post.take();
            if posts.is_empty() {
                return out;
            }
            for (action, args) in posts {
                let result = futures_executor::block_on(feature.invoke(&self.ctx(), action, args));
                self.commit();
                out.push((action, result));
            }
        }
        panic!("internal actions were still posting after {DELIVER_ROUNDS} rounds");
    }

    /// Moves the fake desktop's wall and monotonic clocks (firing its due
    /// timers) and the fake system's clock by `ms`.
    pub fn advance(&self, ms: u64) {
        self.desk.advance_ms(ms);
        self.system.advance(Duration::from_millis(ms));
    }
}

impl Drop for MgmtHarness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{Post, WallClock};
    use async_trait::async_trait;
    use serde_json::{json, Map};

    /// Echoes `_` actions; `_twice` posts `_echo` once more.
    struct Echo {
        post: Rc<dyn Post>,
        seen: Vec<String>,
    }

    #[async_trait(?Send)]
    impl Feature for Echo {
        fn id(&self) -> &'static str {
            "echo"
        }

        async fn start(&mut self, _ctx: &FeatureCtx<'_>) -> Result<(), String> {
            Ok(())
        }

        async fn stop(&mut self) {}

        async fn invoke(
            &mut self,
            _ctx: &FeatureCtx<'_>,
            action: &str,
            args: Value,
        ) -> Result<Value, InvokeError> {
            self.seen.push(action.to_string());
            if action == "_twice" {
                self.post.post("_echo", json!({"from": "_twice"}));
            }
            Ok(args)
        }

        fn state(&self) -> Map<String, Value> {
            Map::new()
        }
    }

    #[test]
    fn mgmt_harness_delivers_posts_in_order_and_cleans_up() {
        let mut h = MgmtHarness::new();
        let root = h.root.clone();
        assert!(h.home.is_dir() && h.state_dir.is_dir());
        let deps = h.deps();
        assert!(Rc::ptr_eq(&deps.desktop, &h.desktop));
        assert!(Rc::ptr_eq(&deps.hub, &h.hub));
        deps.facts.bump_packages();
        assert_eq!(h.facts.packages_changed(), 1, "the facts are shared");
        let job = crate::features::blocking::blocking(&*deps.blocking, || 6 * 7);
        let answer = Rc::new(std::cell::Cell::new(0));
        let a = answer.clone();
        deps.spawner
            .spawn(Box::pin(async move { a.set(job.await) }));
        h.spawner.run();
        assert_eq!(answer.get(), 42, "jobs run inline, futures on the queue");
        assert!(h.ticker.pending_once().is_empty() && h.rx.try_recv().is_err());
        assert_eq!(deps.home, h.home);
        assert_eq!(deps.state_dir.as_deref(), Some(h.state_dir.as_path()));
        assert_eq!((deps.own_pid, deps.own_uid), (MGMT_OWN_PID, MGMT_OWN_UID));
        let mut echo = Echo {
            post: h.post.clone(),
            seen: Vec::new(),
        };
        h.post.post("_one", json!(1));
        h.post.post("_twice", json!(2));
        let out = h.deliver(&mut echo);
        assert_eq!(echo.seen, vec!["_one", "_twice", "_echo"]);
        assert_eq!(out[2].0, "_echo");
        assert_eq!(out[2].1.as_ref().unwrap(), &json!({"from": "_twice"}));
        assert!(h.deliver(&mut echo).is_empty());
        let wall = WallClock::now(&*h.desk);
        h.advance(1500);
        assert_eq!(WallClock::now(&*h.desk), wall + 1.5);
        let other = MgmtHarness::new();
        assert_ne!(other.root, root, "every harness has its own directories");
        drop(h);
        assert!(!root.exists(), "the directories go with the harness");
    }

    #[test]
    fn mgmt_harness_drops_killed_fake_processes() {
        use crate::desktop::{Delivery, Sig};
        use crate::metrics::{ProcWant, SystemSource};
        let h = MgmtHarness::new();
        h.system
            .apply_mgmt(
                &json!({"op": "desk_procs", "rows": [{"pid": 7, "start": 70, "uid": MGMT_OWN_UID}]}),
                Some(&h.desk),
            )
            .unwrap();
        let id = ubikit_core::procs_kill::Identity { pid: 7, start: 70 };
        assert_eq!(h.desktop.signals.send(id, Sig::Kill), Delivery::Sent);
        assert!(h.system.processes(ProcWant::default()).is_empty());
    }

    #[test]
    fn mgmt_harness_shares_one_app_index_on_the_fake_clock() {
        use super::super::app_index::CACHE_MS;
        let h = MgmtHarness::new();
        let (a, b) = (h.deps(), h.deps());
        assert!(Rc::ptr_eq(&a.apps, &b.apps), "every feature sees one index");
        let entry = |name: &str| {
            json!({"id": format!("{name}.desktop"), "path": format!("/usr/share/applications/{name}.desktop"),
                   "keys": {"name": name, "no_display": false, "hidden": false}, "owner": null})
        };
        h.desk
            .apply(&json!({"op": "desk_apps", "entries": [entry("one")]}))
            .unwrap();
        let first = futures_executor::block_on(a.apps.apps());
        assert_eq!(first[0].name, "one");
        h.desk
            .apply(&json!({"op": "desk_apps", "entries": [entry("two")]}))
            .unwrap();
        h.advance(CACHE_MS);
        let again = futures_executor::block_on(b.apps.apps());
        assert_eq!(again[0].name, "two", "advance ages the cache");
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! PulseAudio-protocol backend (talks to pipewire-pulse) running inside the
//! daemon's GLib main loop (§7.2.2).
//!
//! Rules that keep this sound:
//! - A context and the main loop it was created on live in one `Conn`,
//!   whose `Drop` detaches the callbacks, disconnects the context and frees
//!   it before the main loop. Operations hold an `Rc<Conn>` until they
//!   return, so a lost connection can never be freed under them.
//! - libpulse asserts on requests against a context that is not READY, so
//!   every request first checks the context's real state (`conn()`).
//! - libpulse calls the context state callback synchronously inside
//!   `connect()`/`disconnect()`, so that callback only schedules an idle
//!   check and never borrows the context.
//! - Callbacks of operations pending when a context dies are never called,
//!   so every operation waits on "result | abort | 3 s timeout"; every
//!   connection attempt has a 5 s timeout.
//! - Every callback captures `Weak<RefCell<Inner>>` plus the context
//!   generation it belongs to, and ignores itself once that changed.
//! - Server replies (full-sync lists and event lookups alike) go into the
//!   cache inside their callbacks, in the order the server sent them, so a
//!   sync never overwrites an event that arrived meanwhile.
//! - No `RefCell` borrow is held across an `.await` or while calling the
//!   listener.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::rc::{Rc, Weak};
use std::time::Duration;

use async_trait::async_trait;
use futures_channel::oneshot;
use futures_util::future::{select, Either};
use gettextrs::gettext;
use libpulse_binding as pulse;
use libpulse_glib_binding::Mainloop;
use pulse::callbacks::ListResult;
use pulse::context::introspect::{CardInfo, ServerInfo, SinkInfo, SinkInputInfo, SourceInfo};
use pulse::context::subscribe::{Facility, InterestMaskSet, Operation as SubOp};
use pulse::context::{Context, FlagSet, State};
use pulse::def::{DevicePortType, PortAvailable, SinkState, SourceState};
use pulse::proplist::{properties, Proplist};
use pulse::volume::{ChannelVolumes, Volume, VolumeLinear};

use super::{
    AudioBackend, AudioError, Availability, Change, Connection, Device, Direction, Port, PortType,
    Snapshot, Stream, StreamId,
};

const OP_TIMEOUT: Duration = Duration::from_secs(3);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Reconnect delays in seconds; the last one repeats.
const BACKOFF: [u64; 6] = [1, 2, 4, 8, 16, 30];

// ---- pure conversions -----------------------------------------------------

/// Linear amplitude (1.0 = 100%) → PA volume (`pa_sw_volume_from_linear`).
/// Callers clamp; a value that is not a finite number is refused.
pub fn gain_to_volume(gain: f64) -> Result<Volume, AudioError> {
    if !gain.is_finite() {
        return Err(AudioError::Rejected(format!("gain {gain}")));
    }
    Ok(Volume::from(VolumeLinear(gain.clamp(0.0, 2.0))))
}

pub fn volume_to_gain(v: Volume) -> f64 {
    VolumeLinear::from(v).0
}

/// Cubic level (GNOME's slider scale, 1.0 = 100%) → PA volume.
/// A value that is not a finite number is refused.
pub fn level_to_volume(level: f64) -> Result<Volume, AudioError> {
    if !level.is_finite() {
        return Err(AudioError::Rejected(format!("level {level}")));
    }
    Ok(Volume(
        (level.clamp(0.0, 1.0) * f64::from(Volume::NORMAL.0)).round() as u32,
    ))
}

pub fn volume_to_level(v: Volume) -> f64 {
    f64::from(v.0) / f64::from(Volume::NORMAL.0)
}

/// Scales all channels so the loudest becomes `target` (keeps the balance);
/// when every channel is silent they all become `target`.
pub fn scaled(cv: &ChannelVolumes, target: Volume) -> ChannelVolumes {
    let mut out = *cv;
    if out.max().0 == 0 {
        let channels = out.len().max(1);
        out.set(channels, target);
    } else {
        out.scale(target);
    }
    out
}

pub fn port_type(t: DevicePortType) -> PortType {
    match t {
        DevicePortType::Unknown => PortType::Unknown,
        DevicePortType::Speaker => PortType::Speaker,
        DevicePortType::Headphones => PortType::Headphones,
        DevicePortType::Headset => PortType::Headset,
        DevicePortType::HDMI => PortType::Hdmi,
        DevicePortType::SPDIF => PortType::Spdif,
        DevicePortType::USB => PortType::Usb,
        DevicePortType::Bluetooth => PortType::Bluetooth,
        DevicePortType::Mic => PortType::Mic,
        DevicePortType::Line => PortType::Line,
        _ => PortType::Other,
    }
}

pub fn availability(a: PortAvailable) -> Availability {
    match a {
        PortAvailable::Yes => Availability::Yes,
        PortAvailable::No => Availability::No,
        _ => Availability::Unknown,
    }
}

fn props_of(p: &Proplist) -> BTreeMap<String, String> {
    p.iter()
        .filter_map(|k| p.get_str(&k).map(|v| (k, v)))
        .collect()
}

fn text(s: &Option<std::borrow::Cow<'_, str>>) -> String {
    s.as_deref().unwrap_or_default().to_string()
}

// ---- cache ------------------------------------------------------------------

const NOTHING: Change = Change {
    streams: false,
    sinks: false,
    sources: false,
    defaults: false,
    connection: false,
    policy: false,
};
const STREAMS: Change = Change {
    streams: true,
    ..NOTHING
};
/// Stream rows name their sink, so sink changes touch streams too.
const SINKS: Change = Change {
    sinks: true,
    streams: true,
    ..NOTHING
};
const SOURCES: Change = Change {
    sources: true,
    ..NOTHING
};
const CARDS: Change = Change {
    sinks: true,
    sources: true,
    ..NOTHING
};
const DEFAULTS: Change = Change {
    defaults: true,
    ..NOTHING
};

fn device_change(dir: Direction) -> Change {
    match dir {
        Direction::Output => SINKS,
        Direction::Input => SOURCES,
    }
}

struct RawDevice {
    card: Option<u32>,
    volume: ChannelVolumes,
    device: Device,
}

struct RawStream {
    sink_index: u32,
    volume: ChannelVolumes,
    stream: Stream,
}

#[derive(Default)]
struct Cache {
    default_sink: Option<String>,
    default_source: Option<String>,
    cards: BTreeMap<u32, BTreeMap<String, String>>,
    sinks: BTreeMap<u32, RawDevice>,
    sources: BTreeMap<u32, RawDevice>,
    streams: BTreeMap<u32, RawStream>,
}

macro_rules! port_of {
    ($p:expr) => {
        Port {
            name: text(&$p.name),
            description: text(&$p.description),
            port_type: port_type($p.r#type),
            available: availability($p.available),
        }
    };
}

fn sink_from(i: &SinkInfo) -> RawDevice {
    RawDevice {
        card: i.card,
        volume: i.volume,
        device: Device {
            id: text(&i.name),
            description: text(&i.description),
            props: props_of(&i.proplist),
            card_props: None,
            active_port: i.active_port.as_ref().map(|p| port_of!(p)),
            ports: i.ports.iter().map(|p| port_of!(p)).collect(),
            level: volume_to_level(i.volume.max()),
            muted: i.mute,
            running: i.state == SinkState::Running,
        },
    }
}

/// `None` for monitor sources: they are never listed.
fn source_from(i: &SourceInfo) -> Option<RawDevice> {
    if i.monitor_of_sink.is_some() {
        return None;
    }
    Some(RawDevice {
        card: i.card,
        volume: i.volume,
        device: Device {
            id: text(&i.name),
            description: text(&i.description),
            props: props_of(&i.proplist),
            card_props: None,
            active_port: i.active_port.as_ref().map(|p| port_of!(p)),
            ports: i.ports.iter().map(|p| port_of!(p)).collect(),
            level: volume_to_level(i.volume.max()),
            muted: i.mute,
            running: i.state == SourceState::Running,
        },
    })
}

fn stream_from(i: &SinkInputInfo) -> RawStream {
    RawStream {
        sink_index: i.sink,
        volume: i.volume,
        stream: Stream {
            id: i.index,
            props: props_of(&i.proplist),
            sink: None,
            gain: volume_to_gain(i.volume.max()),
            muted: i.mute,
            corked: i.corked,
        },
    }
}

/// Every mutation returns what changed (`None`: nothing did).
impl Cache {
    fn snapshot(&self) -> Snapshot {
        let with_card = |raw: &RawDevice| {
            let mut d = raw.device.clone();
            d.card_props = raw.card.and_then(|c| self.cards.get(&c).cloned());
            d
        };
        Snapshot {
            sinks: self.sinks.values().map(with_card).collect(),
            sources: self.sources.values().map(with_card).collect(),
            streams: self
                .streams
                .values()
                .map(|raw| {
                    let mut s = raw.stream.clone();
                    s.sink = self.sinks.get(&raw.sink_index).map(|d| d.device.id.clone());
                    s
                })
                .collect(),
            default_sink: self.default_sink.clone(),
            default_source: self.default_source.clone(),
        }
    }

    fn devices(&mut self, dir: Direction) -> &mut BTreeMap<u32, RawDevice> {
        match dir {
            Direction::Output => &mut self.sinks,
            Direction::Input => &mut self.sources,
        }
    }

    fn device(&mut self, dir: Direction, id: &str) -> Option<&mut RawDevice> {
        self.devices(dir).values_mut().find(|d| d.device.id == id)
    }

    /// Writes only go to things the server told us about: libpulse panics on
    /// an invalid index and on names with an interior NUL.
    fn check_stream(&self, id: StreamId) -> Result<(), AudioError> {
        if self.streams.contains_key(&id) {
            Ok(())
        } else {
            Err(AudioError::NoSuchEntity(id.to_string()))
        }
    }

    fn check_device(&self, dir: Direction, id: &str) -> Result<(), AudioError> {
        let devices = match dir {
            Direction::Output => &self.sinks,
            Direction::Input => &self.sources,
        };
        if devices.values().any(|d| d.device.id == id) {
            Ok(())
        } else {
            Err(AudioError::NoSuchEntity(id.to_string()))
        }
    }

    fn device_volume(&mut self, dir: Direction, id: &str) -> Option<ChannelVolumes> {
        self.device(dir, id).map(|d| d.volume)
    }

    // -- server replies --

    fn set_defaults(&mut self, sink: Option<String>, source: Option<String>) -> Option<Change> {
        if self.default_sink == sink && self.default_source == source {
            return None;
        }
        self.default_sink = sink;
        self.default_source = source;
        Some(DEFAULTS)
    }

    fn put_stream(&mut self, index: u32, raw: RawStream) -> Option<Change> {
        self.streams.insert(index, raw);
        Some(STREAMS)
    }

    fn put_device(&mut self, dir: Direction, index: u32, raw: RawDevice) -> Option<Change> {
        self.devices(dir).insert(index, raw);
        Some(device_change(dir))
    }

    fn put_card(&mut self, index: u32, props: BTreeMap<String, String>) -> Option<Change> {
        self.cards.insert(index, props);
        Some(CARDS)
    }

    /// A `Removed` event; monitor sources were never cached, so their
    /// removal changes nothing.
    fn removed(&mut self, facility: Facility, index: u32) -> Option<Change> {
        match facility {
            Facility::SinkInput => self.streams.remove(&index).map(|_| STREAMS),
            Facility::Sink => self.sinks.remove(&index).map(|_| SINKS),
            Facility::Source => self.sources.remove(&index).map(|_| SOURCES),
            Facility::Card => self.cards.remove(&index).map(|_| CARDS),
            _ => None,
        }
    }

    // -- our own successful writes (the server's event confirms them) --

    fn set_stream_volume(&mut self, id: StreamId, volume: ChannelVolumes) -> Option<Change> {
        let s = self.streams.get_mut(&id)?;
        s.volume = volume;
        s.stream.gain = volume_to_gain(volume.max());
        Some(STREAMS)
    }

    fn set_stream_mute(&mut self, id: StreamId, muted: bool) -> Option<Change> {
        self.streams.get_mut(&id)?.stream.muted = muted;
        Some(STREAMS)
    }

    fn move_stream(&mut self, id: StreamId, sink: &str) -> Option<Change> {
        let index = self
            .sinks
            .iter()
            .find(|(_, d)| d.device.id == sink)
            .map(|(index, _)| *index)?;
        self.streams.get_mut(&id)?.sink_index = index;
        Some(STREAMS)
    }

    fn set_default(&mut self, dir: Direction, id: &str) -> Option<Change> {
        let slot = match dir {
            Direction::Output => &mut self.default_sink,
            Direction::Input => &mut self.default_source,
        };
        if slot.as_deref() == Some(id) {
            return None;
        }
        *slot = Some(id.to_string());
        Some(DEFAULTS)
    }

    fn set_device_volume(
        &mut self,
        dir: Direction,
        id: &str,
        volume: ChannelVolumes,
    ) -> Option<Change> {
        let d = self.device(dir, id)?;
        d.volume = volume;
        d.device.level = volume_to_level(volume.max());
        Some(device_change(dir))
    }

    fn set_device_mute(&mut self, dir: Direction, id: &str, muted: bool) -> Option<Change> {
        self.device(dir, id)?.device.muted = muted;
        Some(device_change(dir))
    }
}

// ---- connection -------------------------------------------------------------

/// One libpulse connection: a context and the main loop it was created on.
/// Owning both makes the teardown order structural (see `Drop`).
struct Conn {
    /// `Some` until `Drop`.
    context: Option<RefCell<Context>>,
    /// `Some` until `Drop`; freed after the context.
    mainloop: Option<Mainloop>,
    generation: u64,
}

impl Conn {
    fn ctx(&self) -> &RefCell<Context> {
        self.context
            .as_ref()
            .expect("the context lives until Conn drops")
    }

    fn state(&self) -> State {
        self.ctx().borrow().get_state()
    }

    /// Detaches our callbacks and disconnects (which cancels every pending
    /// operation without calling it). Idempotent; the memory stays alive
    /// until the last `Rc<Conn>` goes.
    fn shutdown(&self) {
        if let Ok(mut ctx) = self.ctx().try_borrow_mut() {
            ctx.set_state_callback(None);
            ctx.set_subscribe_callback(None);
            ctx.disconnect();
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        if let Some(context) = self.context.take() {
            let mut context = context.into_inner();
            context.set_state_callback(None);
            context.set_subscribe_callback(None);
            context.disconnect();
            // The context must go before the main loop it runs on.
            drop(context);
        }
        drop(self.mainloop.take());
    }
}

// ---- backend ----------------------------------------------------------------

struct Inner {
    conn: Option<Rc<Conn>>,
    /// Bumped for every new context and on every loss; stale callbacks
    /// compare against it and do nothing.
    generation: u64,
    /// The generation whose Ready state was already handled.
    ready_generation: u64,
    /// The generation whose initial full sync finished. Writes and listener
    /// notifications wait for it.
    synced_generation: u64,
    cache: Cache,
    connection: Connection,
    /// The hub wants a connection (between connect() and disconnect()).
    wanted: bool,
    /// The first `connect()` is still in progress (no retry loop for it).
    connecting: bool,
    /// Every `connect()` call waiting for that first connection.
    waiters: Vec<oneshot::Sender<Result<(), AudioError>>>,
    attempt: usize,
    listener: Option<Rc<dyn Fn(Change)>>,
    aborts: Vec<oneshot::Sender<()>>,
    /// `pw-metadata` is missing or failed once: streams are moved to the
    /// default output instead, without trying again this session.
    metadata_unavailable: bool,
    /// `None`: the default server.
    server: Option<String>,
}

pub struct PulseBackend {
    inner: Rc<RefCell<Inner>>,
}

type Shared = Rc<RefCell<Inner>>;

/// Tells the listener from an idle source, never from inside a libpulse
/// callback or a backend call: a listener that disconnects (or drops) the
/// backend would free the context under the callback it runs in. A change
/// that is still queued when the connection generation moves on is dropped.
fn notify(inner: &Shared, change: Change) {
    let generation = inner.borrow().generation;
    let weak = Rc::downgrade(inner);
    glib::idle_add_local_once(move || {
        let Some(inner) = weak.upgrade() else { return };
        let listener = {
            let i = inner.borrow();
            if i.generation != generation {
                return;
            }
            i.listener.clone()
        };
        if let Some(l) = listener {
            l(change);
        }
    });
}

/// Runs `update` on the cache if `generation` is still current. The
/// listener hears about the change only once that generation's initial
/// sync has finished: before that `connect()` has not resolved yet, or a
/// `Change::ALL` follows the resync.
fn apply(inner: &Shared, generation: u64, update: impl FnOnce(&mut Cache) -> Option<Change>) {
    let change = {
        let mut i = inner.borrow_mut();
        if i.generation != generation {
            return;
        }
        let change = update(&mut i.cache);
        change.filter(|_| i.synced_generation == generation)
    };
    if let Some(change) = change {
        notify(inner, change);
    }
}

/// The context of `generation` (or, for `None`, of the current synced
/// connection), provided it is READY: libpulse panics on requests against
/// any other state.
fn ready_conn(inner: &Shared, generation: Option<u64>) -> Result<Rc<Conn>, AudioError> {
    let conn = {
        let i = inner.borrow();
        let current = match generation {
            Some(g) => i.generation == g,
            None => i.synced_generation == i.generation,
        };
        match (&i.conn, current) {
            (Some(conn), true) => conn.clone(),
            _ => return Err(AudioError::NotConnected),
        }
    };
    if conn.state() != State::Ready {
        return Err(AudioError::NotConnected);
    }
    Ok(conn)
}

fn success_cb(
    tx: oneshot::Sender<Result<(), AudioError>>,
    what: String,
) -> impl FnMut(bool) + 'static {
    let mut tx = Some(tx);
    move |ok| {
        if let Some(tx) = tx.take() {
            let _ = tx.send(if ok {
                Ok(())
            } else {
                Err(AudioError::Rejected(what.clone()))
            });
        }
    }
}

/// Collects one list of the full sync and stores it into the cache inside
/// the End callback, i.e. in server order relative to events.
struct ListInto<R> {
    inner: Weak<RefCell<Inner>>,
    generation: u64,
    acc: BTreeMap<u32, R>,
    tx: Option<oneshot::Sender<Result<(), AudioError>>>,
    store: fn(&mut Cache, BTreeMap<u32, R>),
    /// `None`: an error ends the list with what arrived so far.
    error: Option<fn() -> String>,
}

impl<R> ListInto<R> {
    fn new(
        inner: &Shared,
        generation: u64,
        tx: oneshot::Sender<Result<(), AudioError>>,
        store: fn(&mut Cache, BTreeMap<u32, R>),
        error: Option<fn() -> String>,
    ) -> ListInto<R> {
        ListInto {
            inner: Rc::downgrade(inner),
            generation,
            acc: BTreeMap::new(),
            tx: Some(tx),
            store,
            error,
        }
    }

    fn item(&mut self, entry: Option<(u32, R)>) {
        if let Some((index, raw)) = entry {
            self.acc.insert(index, raw);
        }
    }

    fn end(&mut self) {
        let list = std::mem::take(&mut self.acc);
        let store = self.store;
        if let Some(inner) = self.inner.upgrade() {
            apply(&inner, self.generation, |c| {
                store(c, list);
                None
            });
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Ok(()));
        }
    }

    fn error(&mut self) {
        match self.error {
            None => self.end(),
            Some(what) => {
                if let Some(tx) = self.tx.take() {
                    let _ = tx.send(Err(AudioError::Io(what())));
                }
            }
        }
    }
}

impl Default for PulseBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PulseBackend {
    pub fn new() -> PulseBackend {
        PulseBackend::with_server(None)
    }

    fn with_server(server: Option<String>) -> PulseBackend {
        PulseBackend {
            inner: Rc::new(RefCell::new(Inner {
                conn: None,
                generation: 0,
                ready_generation: 0,
                synced_generation: 0,
                cache: Cache::default(),
                connection: Connection::Connected,
                wanted: false,
                connecting: false,
                waiters: Vec::new(),
                attempt: 0,
                listener: None,
                aborts: Vec::new(),
                metadata_unavailable: false,
                server,
            })),
        }
    }

    /// The live connection for a write.
    fn conn(&self) -> Result<Rc<Conn>, AudioError> {
        ready_conn(&self.inner, None)
    }

    /// Applies our own successful write to the cache at once (the server's
    /// event follows and stays the source of truth) and notifies.
    fn commit(&self, conn: &Conn, update: impl FnOnce(&mut Cache) -> Option<Change>) {
        apply(&self.inner, conn.generation, update);
    }

    /// Starts a new generation's context. Failures (now or within
    /// `CONNECT_TIMEOUT`) go through `on_lost`.
    fn start_context(inner: &Shared) {
        let generation = {
            let mut i = inner.borrow_mut();
            i.generation += 1;
            i.generation
        };
        if let Err(e) = PulseBackend::try_start(inner, generation) {
            PulseBackend::on_lost(inner, generation, e);
            return;
        }
        let weak = Rc::downgrade(inner);
        glib::timeout_add_local_once(CONNECT_TIMEOUT, move || {
            let Some(inner) = weak.upgrade() else { return };
            let stuck = {
                let i = inner.borrow();
                i.generation == generation && i.synced_generation != generation
            };
            if stuck {
                tracing::warn!("the sound server did not answer in time");
                PulseBackend::on_lost(&inner, generation, AudioError::Timeout);
            }
        });
    }

    fn try_start(inner: &Shared, generation: u64) -> Result<(), AudioError> {
        let failed = |what: String| AudioError::Io(what);
        let mut main_context = glib::MainContext::default();
        let mainloop = Mainloop::new(Some(&mut main_context))
            .ok_or_else(|| failed(gettext("Cannot create the PulseAudio main loop")))?;
        let mut props = Proplist::new()
            .ok_or_else(|| failed(gettext("Cannot create the PulseAudio property list")))?;
        let _ = props.set_str(properties::APPLICATION_ID, "io.github.furkan.Ubikit");
        let _ = props.set_str(properties::APPLICATION_NAME, "Ubikit");
        let context = Context::new_with_proplist(&mainloop, "Ubikit", &props)
            .ok_or_else(|| failed(gettext("Cannot create the PulseAudio context")))?;
        let conn = Rc::new(Conn {
            context: Some(RefCell::new(context)),
            mainloop: Some(mainloop),
            generation,
        });
        let weak = Rc::downgrade(inner);
        conn.ctx()
            .borrow_mut()
            .set_state_callback(Some(Box::new(move || {
                // Runs synchronously inside connect()/disconnect(): defer.
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(inner) = weak.upgrade() {
                        PulseBackend::check_state(&inner, generation);
                    }
                });
            })));
        let server = {
            let mut i = inner.borrow_mut();
            i.conn = Some(conn.clone());
            i.server.clone()
        };
        let connected =
            conn.ctx()
                .borrow_mut()
                .connect(server.as_deref(), FlagSet::NOAUTOSPAWN, None);
        connected.map_err(|e| AudioError::Io(format!("{e}")))
    }

    fn check_state(inner: &Shared, generation: u64) {
        let conn = {
            let i = inner.borrow();
            if i.generation != generation {
                return;
            }
            i.conn.clone()
        };
        let Some(conn) = conn else { return };
        match conn.state() {
            State::Ready => {
                {
                    let mut i = inner.borrow_mut();
                    if i.ready_generation == generation {
                        return;
                    }
                    i.ready_generation = generation;
                }
                let inner = inner.clone();
                glib::spawn_future_local(async move {
                    PulseBackend::on_ready(&inner, generation).await;
                });
            }
            State::Failed | State::Terminated => {
                PulseBackend::on_lost(inner, generation, AudioError::NotConnected);
            }
            _ => {}
        }
    }

    async fn on_ready(inner: &Shared, generation: u64) {
        let this = PulseBackend {
            inner: inner.clone(),
        };
        // Subscribe first (and wait for the server's ack) so no change falls
        // between the full sync and the subscription.
        let synced = match this.subscribe(generation).await {
            Ok(()) => this.sync_all(generation).await,
            Err(e) => Err(e),
        };
        if inner.borrow().generation != generation {
            return;
        }
        if let Err(e) = synced {
            tracing::warn!("cannot read the sound server state: {e}");
            PulseBackend::on_lost(inner, generation, e);
            return;
        }
        let (waiters, first) = {
            let mut i = inner.borrow_mut();
            i.synced_generation = generation;
            i.connection = Connection::Connected;
            i.attempt = 0;
            let first = std::mem::replace(&mut i.connecting, false);
            (std::mem::take(&mut i.waiters), first)
        };
        for tx in waiters {
            let _ = tx.send(Ok(()));
        }
        if !first {
            tracing::info!("reconnected to the sound server");
            notify(inner, Change::ALL);
        }
    }

    fn on_lost(inner: &Shared, generation: u64, error: AudioError) {
        let (conn, aborts, first, waiters, wanted, attempt, retry_generation) = {
            let mut i = inner.borrow_mut();
            if i.generation != generation {
                return;
            }
            i.generation += 1;
            i.cache = Cache::default();
            let first = std::mem::replace(&mut i.connecting, false);
            if first {
                // The first connect failed: report it, no retry loop (§12).
                i.wanted = false;
            } else {
                i.connection = Connection::Reconnecting;
            }
            (
                i.conn.take(),
                std::mem::take(&mut i.aborts),
                first,
                std::mem::take(&mut i.waiters),
                i.wanted,
                i.attempt,
                i.generation,
            )
        };
        // Operations still holding the Conn keep its memory alive; this
        // cancels them on the libpulse side, the aborts wake them up.
        if let Some(conn) = conn {
            conn.shutdown();
        }
        for abort in aborts {
            let _ = abort.send(());
        }
        if first {
            for tx in waiters {
                let _ = tx.send(Err(error.clone()));
            }
            return;
        }
        if !wanted {
            return;
        }
        tracing::warn!("lost the sound server connection ({error}); reconnecting");
        notify(
            inner,
            Change {
                connection: true,
                ..Change::default()
            },
        );
        let delay = BACKOFF[attempt.min(BACKOFF.len() - 1)];
        inner.borrow_mut().attempt = attempt + 1;
        let weak = Rc::downgrade(inner);
        glib::timeout_add_local_once(Duration::from_secs(delay), move || {
            let Some(inner) = weak.upgrade() else { return };
            let retry = {
                let i = inner.borrow();
                i.wanted && i.conn.is_none() && i.generation == retry_generation
            };
            if retry {
                PulseBackend::start_context(&inner);
            }
        });
    }

    /// Waits for an operation's result, the context dying, or 3 s.
    async fn wait<T>(&self, rx: oneshot::Receiver<Result<T, AudioError>>) -> Result<T, AudioError> {
        let (abort_tx, abort_rx) = oneshot::channel::<()>();
        {
            let mut i = self.inner.borrow_mut();
            i.aborts.retain(|a| !a.is_canceled());
            i.aborts.push(abort_tx);
        }
        match select(rx, select(abort_rx, glib::timeout_future(OP_TIMEOUT))).await {
            Either::Left((Ok(result), _)) => result,
            Either::Left((Err(_), _)) | Either::Right((Either::Left(_), _)) => {
                Err(AudioError::NotConnected)
            }
            Either::Right((Either::Right(_), _)) => Err(AudioError::Timeout),
        }
    }

    /// Reads the whole server state. Each reply is stored by its callback
    /// (see `ListInto`); this only sequences them and collects errors.
    async fn sync_all(&self, generation: u64) -> Result<(), AudioError> {
        let conn = ready_conn(&self.inner, Some(generation))?;
        let (tx, rx) = oneshot::channel();
        let mut tx = Some(tx);
        let weak = Rc::downgrade(&self.inner);
        let _op = conn
            .ctx()
            .borrow()
            .introspect()
            .get_server_info(move |i: &ServerInfo| {
                let sink = i.default_sink_name.as_deref().map(str::to_string);
                let source = i.default_source_name.as_deref().map(str::to_string);
                if let Some(inner) = weak.upgrade() {
                    apply(&inner, generation, |c| c.set_defaults(sink, source));
                }
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Ok(()));
                }
            });
        self.wait(rx).await?;

        let conn = ready_conn(&self.inner, Some(generation))?;
        let (tx, rx) = oneshot::channel();
        let mut list = ListInto::new(&self.inner, generation, tx, |c, l| c.cards = l, None);
        let _op =
            conn.ctx()
                .borrow()
                .introspect()
                .get_card_info_list(move |r: ListResult<&CardInfo>| match r {
                    ListResult::Item(c) => list.item(Some((c.index, props_of(&c.proplist)))),
                    ListResult::End => list.end(),
                    ListResult::Error => list.error(),
                });
        self.wait(rx).await?;

        let conn = ready_conn(&self.inner, Some(generation))?;
        let (tx, rx) = oneshot::channel();
        let mut list = ListInto::new(
            &self.inner,
            generation,
            tx,
            |c, l| c.sinks = l,
            Some(|| gettext("Cannot list the outputs")),
        );
        let _op =
            conn.ctx()
                .borrow()
                .introspect()
                .get_sink_info_list(move |r: ListResult<&SinkInfo>| match r {
                    ListResult::Item(i) => list.item(Some((i.index, sink_from(i)))),
                    ListResult::End => list.end(),
                    ListResult::Error => list.error(),
                });
        self.wait(rx).await?;

        let conn = ready_conn(&self.inner, Some(generation))?;
        let (tx, rx) = oneshot::channel();
        let mut list = ListInto::new(
            &self.inner,
            generation,
            tx,
            |c, l| c.sources = l,
            Some(|| gettext("Cannot list the microphones")),
        );
        let _op = conn.ctx().borrow().introspect().get_source_info_list(
            move |r: ListResult<&SourceInfo>| match r {
                ListResult::Item(i) => list.item(source_from(i).map(|raw| (i.index, raw))),
                ListResult::End => list.end(),
                ListResult::Error => list.error(),
            },
        );
        self.wait(rx).await?;

        let conn = ready_conn(&self.inner, Some(generation))?;
        let (tx, rx) = oneshot::channel();
        let mut list = ListInto::new(
            &self.inner,
            generation,
            tx,
            |c, l| c.streams = l,
            Some(|| gettext("Cannot list the app streams")),
        );
        let _op = conn.ctx().borrow().introspect().get_sink_input_info_list(
            move |r: ListResult<&SinkInputInfo>| match r {
                ListResult::Item(i) => list.item(Some((i.index, stream_from(i)))),
                ListResult::End => list.end(),
                ListResult::Error => list.error(),
            },
        );
        self.wait(rx).await
    }

    async fn subscribe(&self, generation: u64) -> Result<(), AudioError> {
        let conn = ready_conn(&self.inner, Some(generation))?;
        let weak = Rc::downgrade(&self.inner);
        conn.ctx()
            .borrow_mut()
            .set_subscribe_callback(Some(Box::new(
                move |facility: Option<Facility>, op: Option<SubOp>, index: u32| {
                    let Some(inner) = weak.upgrade() else { return };
                    if let (Some(facility), Some(op)) = (facility, op) {
                        PulseBackend::on_event(&inner, generation, facility, op, index);
                    }
                },
            )));
        let mask = InterestMaskSet::SINK
            | InterestMaskSet::SOURCE
            | InterestMaskSet::SINK_INPUT
            | InterestMaskSet::SERVER
            | InterestMaskSet::CARD;
        let (tx, rx) = oneshot::channel();
        let _op = conn
            .ctx()
            .borrow_mut()
            .subscribe(mask, success_cb(tx, gettext("event subscription")));
        self.wait(rx).await
    }

    fn on_event(inner: &Shared, generation: u64, facility: Facility, op: SubOp, index: u32) {
        if op == SubOp::Removed {
            apply(inner, generation, |c| c.removed(facility, index));
            return;
        }
        let Ok(conn) = ready_conn(inner, Some(generation)) else {
            return;
        };
        let introspect = conn.ctx().borrow().introspect();
        let weak = Rc::downgrade(inner);
        match facility {
            Facility::SinkInput => {
                let _op =
                    introspect.get_sink_input_info(index, move |r: ListResult<&SinkInputInfo>| {
                        if let (ListResult::Item(i), Some(inner)) = (r, weak.upgrade()) {
                            let raw = stream_from(i);
                            apply(&inner, generation, |c| c.put_stream(index, raw));
                        }
                    });
            }
            Facility::Sink => {
                let _op =
                    introspect.get_sink_info_by_index(index, move |r: ListResult<&SinkInfo>| {
                        if let (ListResult::Item(i), Some(inner)) = (r, weak.upgrade()) {
                            let raw = sink_from(i);
                            apply(&inner, generation, |c| {
                                c.put_device(Direction::Output, index, raw)
                            });
                        }
                    });
            }
            Facility::Source => {
                let _op = introspect.get_source_info_by_index(
                    index,
                    move |r: ListResult<&SourceInfo>| {
                        if let (ListResult::Item(i), Some(inner)) = (r, weak.upgrade()) {
                            if let Some(raw) = source_from(i) {
                                apply(&inner, generation, |c| {
                                    c.put_device(Direction::Input, index, raw)
                                });
                            }
                        }
                    },
                );
            }
            Facility::Card => {
                let _op =
                    introspect.get_card_info_by_index(index, move |r: ListResult<&CardInfo>| {
                        if let (ListResult::Item(i), Some(inner)) = (r, weak.upgrade()) {
                            let props = props_of(&i.proplist);
                            apply(&inner, generation, |c| c.put_card(index, props));
                        }
                    });
            }
            Facility::Server => {
                let _op = introspect.get_server_info(move |i: &ServerInfo| {
                    let sink = i.default_sink_name.as_deref().map(str::to_string);
                    let source = i.default_source_name.as_deref().map(str::to_string);
                    if let Some(inner) = weak.upgrade() {
                        apply(&inner, generation, |c| c.set_defaults(sink, source));
                    }
                });
            }
            _ => {}
        }
    }

    fn stream_volume(&self, id: StreamId) -> Result<ChannelVolumes, AudioError> {
        self.inner
            .borrow()
            .cache
            .streams
            .get(&id)
            .map(|s| s.volume)
            .ok_or_else(|| AudioError::NoSuchEntity(id.to_string()))
    }

    fn default_sink(&self) -> Option<String> {
        self.inner.borrow().cache.default_sink.clone()
    }
}

/// Runs `pw-metadata` with a 3 s bound; `false` if it is missing, fails or
/// hangs.
async fn pw_metadata(args: &[&str]) -> bool {
    let argv: Vec<&OsStr> = std::iter::once("pw-metadata")
        .chain(args.iter().copied())
        .map(OsStr::new)
        .collect();
    let flags = gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE;
    let Ok(process) = gio::Subprocess::newv(&argv, flags) else {
        return false;
    };
    match select(
        process.wait_check_future(),
        glib::timeout_future(OP_TIMEOUT),
    )
    .await
    {
        Either::Left((result, _)) => result.is_ok(),
        Either::Right(_) => {
            process.force_exit();
            false
        }
    }
}

#[async_trait(?Send)]
impl AudioBackend for PulseBackend {
    /// Concurrent calls share the connection in progress; once connected
    /// (or reconnecting after a loss) it returns at once.
    async fn connect(&self) -> Result<(), AudioError> {
        let (tx, rx) = oneshot::channel();
        let start = {
            let mut i = self.inner.borrow_mut();
            if i.wanted && !i.connecting {
                return Ok(());
            }
            i.waiters.push(tx);
            let start = !i.connecting;
            if start {
                i.wanted = true;
                i.connecting = true;
                i.attempt = 0;
            }
            start
        };
        if start {
            PulseBackend::start_context(&self.inner);
        }
        rx.await.unwrap_or(Err(AudioError::NotConnected))
    }

    fn disconnect(&self) {
        let (conn, aborts) = {
            let mut i = self.inner.borrow_mut();
            i.wanted = false;
            i.connecting = false;
            // Dropping the senders fails pending connect() calls.
            i.waiters.clear();
            i.generation += 1;
            i.cache = Cache::default();
            i.connection = Connection::Connected;
            (i.conn.take(), std::mem::take(&mut i.aborts))
        };
        if let Some(conn) = conn {
            conn.shutdown();
        }
        for abort in aborts {
            let _ = abort.send(());
        }
    }

    fn connection(&self) -> Connection {
        self.inner.borrow().connection
    }

    fn snapshot(&self) -> Snapshot {
        let i = self.inner.borrow();
        // Nothing to show before the first sync of this connection finished
        // or after it was lost.
        if i.synced_generation != i.generation {
            return Default::default();
        }
        i.cache.snapshot()
    }

    fn set_listener(&self, on_change: Box<dyn Fn(Change)>) {
        self.inner.borrow_mut().listener = Some(Rc::from(on_change));
    }

    async fn set_stream_gain(&self, id: StreamId, gain: f64) -> Result<(), AudioError> {
        let conn = self.conn()?;
        let volume = scaled(&self.stream_volume(id)?, gain_to_volume(gain)?);
        tracing::debug!("stream {id}: gain {gain:.3}");
        let (tx, rx) = oneshot::channel();
        let _op = conn.ctx().borrow().introspect().set_sink_input_volume(
            id,
            &volume,
            Some(Box::new(success_cb(tx, format!("stream {id}")))),
        );
        self.wait(rx).await?;
        self.commit(&conn, |c| c.set_stream_volume(id, volume));
        Ok(())
    }

    async fn set_stream_mute(&self, id: StreamId, muted: bool) -> Result<(), AudioError> {
        let conn = self.conn()?;
        self.inner.borrow().cache.check_stream(id)?;
        tracing::debug!("stream {id}: mute {muted}");
        let (tx, rx) = oneshot::channel();
        let _op = conn.ctx().borrow().introspect().set_sink_input_mute(
            id,
            muted,
            Some(Box::new(success_cb(tx, format!("stream {id}")))),
        );
        self.wait(rx).await?;
        self.commit(&conn, |c| c.set_stream_mute(id, muted));
        Ok(())
    }

    async fn move_stream(&self, id: StreamId, sink: &str) -> Result<(), AudioError> {
        let conn = self.conn()?;
        {
            let i = self.inner.borrow();
            i.cache.check_stream(id)?;
            i.cache.check_device(Direction::Output, sink)?;
        }
        tracing::debug!("stream {id}: move to {sink}");
        let (tx, rx) = oneshot::channel();
        let _op = conn.ctx().borrow().introspect().move_sink_input_by_name(
            id,
            sink,
            Some(Box::new(success_cb(tx, sink.to_string()))),
        );
        self.wait(rx).await?;
        self.commit(&conn, |c| c.move_stream(id, sink));
        Ok(())
    }

    async fn clear_stream_target(&self, id: StreamId) -> Result<(), AudioError> {
        self.conn()?;
        // Metadata is keyed by the node's global id. pipewire-pulse indexes
        // are object serials (they differ), so use the stream's `object.id`;
        // only a plain number is passed on to pw-metadata.
        let (node, skip) = {
            let i = self.inner.borrow();
            let stream = i
                .cache
                .streams
                .get(&id)
                .ok_or_else(|| AudioError::NoSuchEntity(id.to_string()))?;
            let node = stream
                .stream
                .props
                .get("object.id")
                .and_then(|raw| parse_node_id(raw));
            (node, i.metadata_unavailable)
        };
        if let (Some(node), false) = (node, skip) {
            let node = node.to_string();
            let mut ok = true;
            for key in ["target.object", "target.node"] {
                ok &= pw_metadata(&["-n", "default", "-d", node.as_str(), key]).await;
            }
            if ok {
                tracing::debug!("stream {id}: target cleared");
                return Ok(());
            }
            // Missing or failing: every later call goes straight to the fallback.
            self.inner.borrow_mut().metadata_unavailable = true;
            tracing::warn!(
                "pw-metadata is missing or failed; moving streams to the default output instead"
            );
        }
        let default = self.default_sink().ok_or(AudioError::NotConnected)?;
        self.move_stream(id, &default).await
    }

    async fn set_default(&self, dir: Direction, id: &str) -> Result<(), AudioError> {
        let conn = self.conn()?;
        self.inner.borrow().cache.check_device(dir, id)?;
        tracing::debug!("default {dir:?}: {id}");
        let (tx, rx) = oneshot::channel();
        let callback = success_cb(tx, id.to_string());
        let _op = match dir {
            Direction::Output => conn.ctx().borrow_mut().set_default_sink(id, callback),
            Direction::Input => conn.ctx().borrow_mut().set_default_source(id, callback),
        };
        self.wait(rx).await?;
        self.commit(&conn, |c| c.set_default(dir, id));
        Ok(())
    }

    async fn set_level(&self, dir: Direction, id: &str, level: f64) -> Result<(), AudioError> {
        let conn = self.conn()?;
        let current = self
            .inner
            .borrow_mut()
            .cache
            .device_volume(dir, id)
            .ok_or_else(|| AudioError::NoSuchEntity(id.to_string()))?;
        let volume = scaled(&current, level_to_volume(level)?);
        tracing::debug!("{dir:?} {id}: level {level:.3}");
        let (tx, rx) = oneshot::channel();
        let callback = Some(Box::new(success_cb(tx, id.to_string())) as Box<dyn FnMut(bool)>);
        let mut introspect = conn.ctx().borrow().introspect();
        let _op = match dir {
            Direction::Output => introspect.set_sink_volume_by_name(id, &volume, callback),
            Direction::Input => introspect.set_source_volume_by_name(id, &volume, callback),
        };
        self.wait(rx).await?;
        self.commit(&conn, |c| c.set_device_volume(dir, id, volume));
        Ok(())
    }

    async fn set_mute(&self, dir: Direction, id: &str, muted: bool) -> Result<(), AudioError> {
        let conn = self.conn()?;
        self.inner.borrow().cache.check_device(dir, id)?;
        tracing::debug!("{dir:?} {id}: mute {muted}");
        let (tx, rx) = oneshot::channel();
        let callback = Some(Box::new(success_cb(tx, id.to_string())) as Box<dyn FnMut(bool)>);
        let mut introspect = conn.ctx().borrow().introspect();
        let _op = match dir {
            Direction::Output => introspect.set_sink_mute_by_name(id, muted, callback),
            Direction::Input => introspect.set_source_mute_by_name(id, muted, callback),
        };
        self.wait(rx).await?;
        self.commit(&conn, |c| c.set_device_mute(dir, id, muted));
        Ok(())
    }
}

/// The PipeWire node id out of a stream's `object.id` property.
fn parse_node_id(raw: &str) -> Option<u32> {
    raw.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn node_ids_must_be_plain_numbers() {
        assert_eq!(parse_node_id("42"), Some(42));
        assert_eq!(parse_node_id(" 7 "), Some(7));
        assert_eq!(parse_node_id("-1"), None);
        assert_eq!(parse_node_id("--help"), None);
        assert_eq!(parse_node_id("4 2"), None);
        assert_eq!(parse_node_id(""), None);
    }

    /// Tests that run the default GLib main context take turns.
    static MAIN_CONTEXT: Mutex<()> = Mutex::new(());

    fn gv(gain: f64) -> Volume {
        gain_to_volume(gain).unwrap()
    }

    fn lv(level: f64) -> Volume {
        level_to_volume(level).unwrap()
    }

    /// Runs what the backend queued on the main loop.
    fn drain() {
        let context = glib::MainContext::default();
        while context.iteration(false) {}
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn linear_gain_maps_to_the_cubic_pa_volume() {
        assert!(near(volume_to_level(gv(0.5)), 0.79));
        assert!(near(volume_to_level(gv(1.5)), 1.14));
        assert!(near(volume_to_level(gv(2.0)), 1.26));
        assert_eq!(gv(1.0), Volume::NORMAL);
        assert_eq!(gv(0.0), Volume::MUTED);
        assert!(near(volume_to_gain(gv(0.5)), 0.5));
        assert_eq!(gv(5.0), gv(2.0));
    }

    #[test]
    fn levels_are_plain_fractions_of_norm() {
        assert_eq!(lv(1.0), Volume::NORMAL);
        assert_eq!(lv(0.25), Volume(Volume::NORMAL.0 / 4));
        assert_eq!(volume_to_level(Volume::NORMAL), 1.0);
        assert_eq!(lv(1.7), Volume::NORMAL);
    }

    #[test]
    fn values_that_are_not_numbers_are_refused() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(gain_to_volume(bad), Err(AudioError::Rejected(_))));
            assert!(matches!(level_to_volume(bad), Err(AudioError::Rejected(_))));
        }
    }

    #[test]
    fn scaling_keeps_the_balance() {
        let mut cv = ChannelVolumes::default();
        cv.set(2, Volume::NORMAL);
        cv.get_mut()[1] = Volume(Volume::NORMAL.0 / 2);
        let out = scaled(&cv, Volume(Volume::NORMAL.0 / 2));
        assert_eq!(out.get()[0], Volume(Volume::NORMAL.0 / 2));
        assert_eq!(out.get()[1], Volume(Volume::NORMAL.0 / 4));
        let mut silent = ChannelVolumes::default();
        silent.set(2, Volume::MUTED);
        let out = scaled(&silent, Volume::NORMAL);
        assert_eq!(out.get(), &[Volume::NORMAL, Volume::NORMAL]);
    }

    #[test]
    fn port_types_and_availability_are_mirrored() {
        assert_eq!(port_type(DevicePortType::Headphones), PortType::Headphones);
        assert_eq!(port_type(DevicePortType::HDMI), PortType::Hdmi);
        assert_eq!(port_type(DevicePortType::Car), PortType::Other);
        assert_eq!(availability(PortAvailable::No), Availability::No);
        assert_eq!(availability(PortAvailable::Unknown), Availability::Unknown);
    }

    // ---- cache and state logic (no server) ----

    fn volume(level: f64) -> ChannelVolumes {
        let mut cv = ChannelVolumes::default();
        cv.set(2, lv(level));
        cv
    }

    fn raw_device(id: &str) -> RawDevice {
        RawDevice {
            card: None,
            volume: volume(1.0),
            device: serde_json::from_value(serde_json::json!({ "id": id })).unwrap(),
        }
    }

    fn raw_stream(id: StreamId, sink_index: u32) -> RawStream {
        RawStream {
            sink_index,
            volume: volume(1.0),
            stream: serde_json::from_value(serde_json::json!({ "id": id })).unwrap(),
        }
    }

    /// Two sinks (1 = "a", 2 = "b"), one source (5 = "mic"), stream 7 on a.
    fn cache() -> Cache {
        let mut c = Cache::default();
        c.sinks.insert(1, raw_device("a"));
        c.sinks.insert(2, raw_device("b"));
        c.sources.insert(5, raw_device("mic"));
        c.streams.insert(7, raw_stream(7, 1));
        c.default_sink = Some("a".into());
        c
    }

    /// A backend whose generation 3 is current; `synced` says whether its
    /// initial sync finished. The returned list records notifications.
    fn backend(synced: bool) -> (PulseBackend, Rc<RefCell<Vec<Change>>>) {
        let b = PulseBackend::new();
        {
            let mut i = b.inner.borrow_mut();
            i.generation = 3;
            i.synced_generation = if synced { 3 } else { 0 };
            i.cache = cache();
        }
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        b.set_listener(Box::new(move |c| log.borrow_mut().push(c)));
        (b, seen)
    }

    #[test]
    fn own_writes_update_the_snapshot_at_once() {
        let mut c = cache();
        let half = scaled(&volume(1.0), gv(0.5));
        assert_eq!(c.set_stream_volume(7, half), Some(STREAMS));
        assert_eq!(c.set_stream_mute(7, true), Some(STREAMS));
        assert_eq!(c.move_stream(7, "b"), Some(STREAMS));
        assert_eq!(c.set_default(Direction::Output, "b"), Some(DEFAULTS));
        assert_eq!(c.set_default(Direction::Output, "b"), None);
        assert_eq!(c.set_default(Direction::Input, "mic"), Some(DEFAULTS));
        assert_eq!(
            c.set_device_volume(Direction::Input, "mic", volume(0.4)),
            Some(SOURCES)
        );
        assert_eq!(c.set_device_mute(Direction::Output, "a", true), Some(SINKS));
        let snap = c.snapshot();
        let st = &snap.streams[0];
        assert!(near(st.gain, 0.5) && st.muted);
        assert_eq!(st.sink.as_deref(), Some("b"));
        assert_eq!(snap.default_sink.as_deref(), Some("b"));
        assert_eq!(snap.default_source.as_deref(), Some("mic"));
        assert!(near(snap.source("mic").unwrap().level, 0.4));
        assert!(snap.sink("a").unwrap().muted);
        // Unknown targets change nothing.
        assert_eq!(c.set_stream_mute(99, true), None);
        assert_eq!(c.move_stream(7, "nope"), None);
        assert_eq!(c.set_device_mute(Direction::Input, "nope", true), None);
        // The stored volume is what the next scaling starts from.
        assert_eq!(c.device_volume(Direction::Input, "mic"), Some(volume(0.4)));
    }

    #[test]
    fn mute_then_unmute_plans_from_the_fresh_value() {
        let _turn = MAIN_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (b, seen) = backend(true);
        let conn_generation = 3;
        apply(&b.inner, conn_generation, |c| {
            c.set_device_mute(Direction::Input, "mic", true)
        });
        assert!(b.snapshot().source("mic").unwrap().muted);
        apply(&b.inner, conn_generation, |c| {
            c.set_device_mute(Direction::Input, "mic", false)
        });
        assert!(!b.snapshot().source("mic").unwrap().muted);
        assert!(
            seen.borrow().is_empty(),
            "announced from the main loop only"
        );
        drain();
        assert_eq!(*seen.borrow(), vec![SOURCES, SOURCES]);
    }

    #[test]
    fn stale_generations_and_unsynced_changes_are_not_announced() {
        let _turn = MAIN_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (b, seen) = backend(false);
        // During the initial sync the cache follows events, silently.
        apply(&b.inner, 3, |c| c.removed(Facility::SinkInput, 7));
        assert!(b.inner.borrow().cache.streams.is_empty());
        assert!(b.snapshot().streams.is_empty());
        drain();
        assert!(seen.borrow().is_empty());
        // A callback of an older context changes nothing.
        apply(&b.inner, 2, |c| c.put_stream(8, raw_stream(8, 1)));
        assert!(b.inner.borrow().cache.streams.is_empty());
        b.inner.borrow_mut().synced_generation = 3;
        apply(&b.inner, 3, |c| c.put_stream(8, raw_stream(8, 2)));
        drain();
        assert_eq!(*seen.borrow(), vec![STREAMS]);
    }

    #[test]
    fn a_queued_announcement_dies_with_its_connection() {
        let _turn = MAIN_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (b, seen) = backend(true);
        apply(&b.inner, 3, |c| c.removed(Facility::SinkInput, 7));
        b.disconnect(); // the generation moves on before the idle source runs
        drain();
        assert!(seen.borrow().is_empty());
        assert!(b.snapshot().streams.is_empty(), "nothing before a sync");
    }

    #[test]
    fn removing_an_unknown_object_is_silent() {
        let _turn = MAIN_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (b, seen) = backend(true);
        // e.g. a monitor source, which is never cached.
        apply(&b.inner, 3, |c| c.removed(Facility::Source, 42));
        apply(&b.inner, 3, |c| c.removed(Facility::Source, 5));
        drain();
        assert_eq!(*seen.borrow(), vec![SOURCES]);
        assert!(b.snapshot().sources.is_empty());
    }

    #[test]
    fn a_sync_list_is_stored_in_its_end_callback() {
        let (b, _) = backend(false);
        let (tx, mut rx) = oneshot::channel();
        let mut list = ListInto::new(&b.inner, 3, tx, |c, l| c.streams = l, Some(|| "x".into()));
        list.item(Some((7, raw_stream(7, 1))));
        list.item(Some((8, raw_stream(8, 1))));
        list.end();
        assert_eq!(rx.try_recv(), Ok(Some(Ok(()))));
        assert_eq!(b.inner.borrow().cache.streams.len(), 2);
        // A removal that arrives after the list reply sticks: nothing
        // replaces the cache later.
        apply(&b.inner, 3, |c| c.removed(Facility::SinkInput, 8));
        assert_eq!(b.inner.borrow().cache.streams.len(), 1);
        // A list of a stale generation is dropped.
        let (tx, _rx) = oneshot::channel();
        let mut stale = ListInto::new(&b.inner, 2, tx, |c, l| c.streams = l, Some(|| "x".into()));
        stale.end();
        assert_eq!(b.inner.borrow().cache.streams.len(), 1);
    }

    #[test]
    fn list_errors_fail_or_end_the_sync() {
        let (b, _) = backend(false);
        let (tx, mut rx) = oneshot::channel();
        let mut strict = ListInto::new(
            &b.inner,
            3,
            tx,
            |c, l| c.sinks = l,
            Some(|| "no sinks".into()),
        );
        strict.error();
        assert_eq!(
            rx.try_recv(),
            Ok(Some(Err(AudioError::Io("no sinks".into()))))
        );
        assert_eq!(b.inner.borrow().cache.sinks.len(), 2, "the cache stays");
        let (tx, mut rx) = oneshot::channel();
        let mut lenient = ListInto::new(&b.inner, 3, tx, |c, l| c.cards = l, None);
        lenient.item(Some((4, BTreeMap::new())));
        lenient.error();
        assert_eq!(rx.try_recv(), Ok(Some(Ok(()))));
        assert_eq!(b.inner.borrow().cache.cards.len(), 1);
    }

    #[test]
    fn writes_only_go_to_things_in_the_cache() {
        let c = cache();
        assert_eq!(c.check_stream(7), Ok(()));
        assert_eq!(
            c.check_stream(u32::MAX),
            Err(AudioError::NoSuchEntity(u32::MAX.to_string()))
        );
        assert_eq!(c.check_device(Direction::Output, "a"), Ok(()));
        assert_eq!(c.check_device(Direction::Input, "mic"), Ok(()));
        assert!(
            c.check_device(Direction::Output, "mic").is_err(),
            "wrong direction"
        );
        assert!(c.check_device(Direction::Output, "").is_err());
        assert!(c.check_device(Direction::Output, "a\0b").is_err());
    }

    #[test]
    fn writes_need_a_synced_ready_connection() {
        futures_executor::block_on(async {
            let b = PulseBackend::new();
            assert_eq!(
                b.set_mute(Direction::Input, "mic", true).await,
                Err(AudioError::NotConnected)
            );
            assert_eq!(
                b.set_stream_gain(1, 0.5).await,
                Err(AudioError::NotConnected)
            );
            assert_eq!(
                b.set_default(Direction::Output, "a").await,
                Err(AudioError::NotConnected)
            );
            assert_eq!(
                b.clear_stream_target(1).await,
                Err(AudioError::NotConnected)
            );
        });
    }

    /// Against a server that does not exist: every waiting `connect()` gets
    /// the error, requests in between are refused (not a libpulse panic),
    /// and the backend can be dropped while an operation still holds the
    /// connection.
    #[test]
    fn a_failed_connect_fails_every_caller_without_panicking() {
        let _turn = MAIN_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let main_context = glib::MainContext::default();
        main_context.block_on(async {
            let b = PulseBackend::with_server(Some("unix:/nonexistent/ubikit-test".into()));
            let probe = async {
                // Runs after both connect() calls started.
                let generation = b.inner.borrow().generation;
                assert!(ready_conn(&b.inner, Some(generation)).is_err());
                b.set_mute(Direction::Input, "mic", true).await
            };
            let (first, second, write) =
                futures_util::future::join3(b.connect(), b.connect(), probe).await;
            assert!(first.is_err(), "{first:?}");
            assert_eq!(first, second);
            assert_eq!(write, Err(AudioError::NotConnected));
            assert!(b.inner.borrow().conn.is_none());
            assert_eq!(b.connection(), Connection::Connected);
            assert!(!b.inner.borrow().wanted);

            // An operation's Conn outliving the backend frees the context
            // before its main loop when it finally goes.
            PulseBackend::start_context(&b.inner);
            let held = b.inner.borrow().conn.clone();
            drop(b);
            drop(held);
        });
    }
}

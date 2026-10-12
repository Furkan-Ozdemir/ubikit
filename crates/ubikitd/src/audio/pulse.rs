// SPDX-License-Identifier: GPL-3.0-or-later
//! PulseAudio-protocol backend (talks to pipewire-pulse) running inside the
//! daemon's GLib main loop (§7.2.2).
//!
//! Rules that keep this sound:
//! - libpulse calls the context state callback synchronously inside
//!   `connect()`/`disconnect()`, so that callback only schedules an idle
//!   check and never borrows the context.
//! - Callbacks of operations pending when a context dies are never called,
//!   so every operation waits on "result | abort | 3 s timeout".
//! - Every callback captures `Weak<RefCell<Inner>>` plus the context
//!   generation it belongs to, and ignores itself once that changed.
//! - No `RefCell` borrow is held across an `.await` or while calling the
//!   listener.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use futures_channel::oneshot;
use futures_util::future::{select, Either};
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
pub fn gain_to_volume(gain: f64) -> Volume {
    Volume::from(VolumeLinear(gain.clamp(0.0, 2.0)))
}

pub fn volume_to_gain(v: Volume) -> f64 {
    VolumeLinear::from(v).0
}

/// Cubic level (GNOME's slider scale, 1.0 = 100%) → PA volume.
pub fn level_to_volume(level: f64) -> Volume {
    Volume((level.clamp(0.0, 1.0) * f64::from(Volume::NORMAL.0)).round() as u32)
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

    fn device_volume(&self, dir: Direction, id: &str) -> Option<ChannelVolumes> {
        let map = match dir {
            Direction::Output => &self.sinks,
            Direction::Input => &self.sources,
        };
        map.values().find(|d| d.device.id == id).map(|d| d.volume)
    }
}

// ---- backend ----------------------------------------------------------------

struct Inner {
    // Field order matters: fields drop top to bottom and a context must go
    // before the main loop it was created on.
    context: Option<Rc<RefCell<Context>>>,
    mainloop: Option<Mainloop>,
    /// Bumped for every new context and on every loss; stale callbacks
    /// compare against it and do nothing.
    generation: u64,
    /// The generation whose Ready state was already handled.
    ready_generation: u64,
    cache: Cache,
    connection: Connection,
    /// The hub wants a connection (between connect() and disconnect()).
    wanted: bool,
    attempt: usize,
    listener: Option<Rc<dyn Fn(Change)>>,
    aborts: Vec<oneshot::Sender<()>>,
    /// Completes the first `connect()` call.
    ready: Option<oneshot::Sender<Result<(), AudioError>>>,
    warned_metadata: bool,
}

pub struct PulseBackend {
    inner: Rc<RefCell<Inner>>,
}

type Shared = Rc<RefCell<Inner>>;

fn notify(inner: &Shared, change: Change) {
    let listener = inner.borrow().listener.clone();
    if let Some(l) = listener {
        l(change);
    }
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

impl Default for PulseBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PulseBackend {
    pub fn new() -> PulseBackend {
        PulseBackend {
            inner: Rc::new(RefCell::new(Inner {
                context: None,
                mainloop: None,
                generation: 0,
                ready_generation: 0,
                cache: Cache::default(),
                connection: Connection::Connected,
                wanted: false,
                attempt: 0,
                listener: None,
                aborts: Vec::new(),
                ready: None,
                warned_metadata: false,
            })),
        }
    }

    fn context(&self) -> Result<Rc<RefCell<Context>>, AudioError> {
        let i = self.inner.borrow();
        match (&i.context, i.connection) {
            (Some(ctx), Connection::Connected) => Ok(ctx.clone()),
            _ => Err(AudioError::NotConnected),
        }
    }

    /// Creates a context for a new generation and starts connecting.
    fn start_context(inner: &Shared) -> Result<(), AudioError> {
        let failed = |what: &str| AudioError::Io(format!("cannot create the PulseAudio {what}"));
        let mut main_context = glib::MainContext::default();
        let mainloop = Mainloop::new(Some(&mut main_context)).ok_or_else(|| failed("main loop"))?;
        let mut props = Proplist::new().ok_or_else(|| failed("property list"))?;
        let _ = props.set_str(properties::APPLICATION_ID, "io.github.furkan.Ubikit");
        let _ = props.set_str(properties::APPLICATION_NAME, "Ubikit");
        let context = Context::new_with_proplist(&mainloop, "Ubikit", &props)
            .ok_or_else(|| failed("context"))?;
        let context = Rc::new(RefCell::new(context));
        let generation = {
            let mut i = inner.borrow_mut();
            i.generation += 1;
            i.generation
        };
        let weak = Rc::downgrade(inner);
        context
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
        {
            let mut i = inner.borrow_mut();
            i.mainloop = Some(mainloop);
            i.context = Some(context.clone());
        }
        let connected = context
            .borrow_mut()
            .connect(None, FlagSet::NOAUTOSPAWN, None);
        connected.map_err(|e| AudioError::Io(format!("{e}")))
    }

    fn check_state(inner: &Shared, generation: u64) {
        let context = {
            let i = inner.borrow();
            if i.generation != generation {
                return;
            }
            i.context.clone()
        };
        let Some(context) = context else { return };
        let state = context.borrow().get_state();
        match state {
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
            State::Failed | State::Terminated => PulseBackend::on_lost(inner, generation),
            _ => {}
        }
    }

    async fn on_ready(inner: &Shared, generation: u64) {
        let this = PulseBackend {
            inner: inner.clone(),
        };
        // Reads go through `context()`, which needs Connected.
        inner.borrow_mut().connection = Connection::Connected;
        // Subscribe first (and wait for the server's ack) so no change falls
        // between the full sync and the subscription.
        let synced = match this.subscribe(generation).await {
            Ok(()) => this.sync_all().await,
            Err(e) => Err(e),
        };
        if inner.borrow().generation != generation {
            return;
        }
        if let Err(e) = synced {
            tracing::warn!("cannot read the sound server state: {e}");
            PulseBackend::on_lost(inner, generation);
            return;
        }
        let ready = {
            let mut i = inner.borrow_mut();
            i.attempt = 0;
            i.ready.take()
        };
        match ready {
            Some(tx) => {
                let _ = tx.send(Ok(()));
            }
            None => {
                tracing::info!("reconnected to the sound server");
                notify(inner, Change::ALL);
            }
        }
    }

    fn on_lost(inner: &Shared, generation: u64) {
        let (context, mainloop, ready, aborts, wanted, attempt) = {
            let mut i = inner.borrow_mut();
            if i.generation != generation {
                return;
            }
            i.generation += 1;
            i.cache = Cache::default();
            i.connection = Connection::Reconnecting;
            (
                i.context.take(),
                i.mainloop.take(),
                i.ready.take(),
                std::mem::take(&mut i.aborts),
                i.wanted,
                i.attempt,
            )
        };
        // The context must go before its main loop.
        drop(context);
        drop(mainloop);
        for abort in aborts {
            let _ = abort.send(());
        }
        if let Some(tx) = ready {
            // The first connect failed: report it, no retry loop (§12).
            inner.borrow_mut().wanted = false;
            let _ = tx.send(Err(AudioError::NotConnected));
            return;
        }
        if !wanted {
            return;
        }
        tracing::warn!("lost the sound server connection; reconnecting");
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
                i.wanted && i.context.is_none()
            };
            if !retry {
                return;
            }
            if let Err(e) = PulseBackend::start_context(&inner) {
                tracing::warn!("cannot reconnect: {e}");
                let generation = inner.borrow().generation;
                PulseBackend::on_lost(&inner, generation);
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

    async fn sync_all(&self) -> Result<(), AudioError> {
        let ctx = self.context()?;
        let introspect = ctx.borrow().introspect();

        let (tx, rx) = oneshot::channel();
        let mut tx = Some(tx);
        let _op = introspect.get_server_info(move |i: &ServerInfo| {
            if let Some(tx) = tx.take() {
                let _ = tx.send(Ok((
                    i.default_sink_name.as_deref().map(str::to_string),
                    i.default_source_name.as_deref().map(str::to_string),
                )));
            }
        });
        let (default_sink, default_source) = self.wait(rx).await?;

        let (tx, rx) = oneshot::channel();
        let (mut tx, mut acc) = (Some(tx), Vec::new());
        let _op = introspect.get_card_info_list(move |r: ListResult<&CardInfo>| match r {
            ListResult::Item(c) => acc.push((c.index, props_of(&c.proplist))),
            ListResult::End | ListResult::Error => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Ok(std::mem::take(&mut acc)));
                }
            }
        });
        let cards = self.wait(rx).await?;

        let (tx, rx) = oneshot::channel();
        let (mut tx, mut acc) = (Some(tx), Vec::new());
        let _op = introspect.get_sink_info_list(move |r: ListResult<&SinkInfo>| match r {
            ListResult::Item(i) => acc.push((i.index, sink_from(i))),
            ListResult::End => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Ok(std::mem::take(&mut acc)));
                }
            }
            ListResult::Error => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Err(AudioError::Io("cannot list outputs".into())));
                }
            }
        });
        let sinks = self.wait(rx).await?;

        let (tx, rx) = oneshot::channel();
        let (mut tx, mut acc) = (Some(tx), Vec::new());
        let _op = introspect.get_source_info_list(move |r: ListResult<&SourceInfo>| match r {
            ListResult::Item(i) => {
                if let Some(raw) = source_from(i) {
                    acc.push((i.index, raw));
                }
            }
            ListResult::End => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Ok(std::mem::take(&mut acc)));
                }
            }
            ListResult::Error => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Err(AudioError::Io("cannot list microphones".into())));
                }
            }
        });
        let sources = self.wait(rx).await?;

        let (tx, rx) = oneshot::channel();
        let (mut tx, mut acc) = (Some(tx), Vec::new());
        let _op =
            introspect.get_sink_input_info_list(move |r: ListResult<&SinkInputInfo>| match r {
                ListResult::Item(i) => acc.push((i.index, stream_from(i))),
                ListResult::End => {
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(Ok(std::mem::take(&mut acc)));
                    }
                }
                ListResult::Error => {
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(Err(AudioError::Io("cannot list streams".into())));
                    }
                }
            });
        let streams = self.wait(rx).await?;

        let mut i = self.inner.borrow_mut();
        i.cache = Cache {
            default_sink,
            default_source,
            cards: cards.into_iter().collect(),
            sinks: sinks.into_iter().collect(),
            sources: sources.into_iter().collect(),
            streams: streams.into_iter().collect(),
        };
        Ok(())
    }

    async fn subscribe(&self, generation: u64) -> Result<(), AudioError> {
        let ctx = self.context()?;
        let weak = Rc::downgrade(&self.inner);
        ctx.borrow_mut().set_subscribe_callback(Some(Box::new(
            move |facility: Option<Facility>, op: Option<SubOp>, index: u32| {
                let Some(inner) = weak.upgrade() else { return };
                if inner.borrow().generation != generation {
                    return;
                }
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
        let _op = ctx
            .borrow_mut()
            .subscribe(mask, success_cb(tx, "event subscription".into()));
        self.wait(rx).await
    }

    fn on_event(inner: &Shared, generation: u64, facility: Facility, op: SubOp, index: u32) {
        let removed = op == SubOp::Removed;
        let Some(ctx) = inner.borrow().context.clone() else {
            return;
        };
        let introspect = ctx.borrow().introspect();
        let weak = Rc::downgrade(inner);
        // Applies `update` to the cache if this generation is still current,
        // then tells the listener.
        let apply = move |change: Change, update: Box<dyn FnOnce(&mut Cache)>| {
            let Some(inner) = weak.upgrade() else { return };
            {
                let mut i = inner.borrow_mut();
                if i.generation != generation {
                    return;
                }
                update(&mut i.cache);
            }
            notify(&inner, change);
        };
        let streams = Change {
            streams: true,
            ..Change::default()
        };
        let sinks = Change {
            sinks: true,
            streams: true,
            ..Change::default()
        };
        let sources = Change {
            sources: true,
            ..Change::default()
        };
        let cards = Change {
            sinks: true,
            sources: true,
            ..Change::default()
        };
        let defaults = Change {
            defaults: true,
            ..Change::default()
        };
        match facility {
            Facility::SinkInput if removed => apply(
                streams,
                Box::new(move |c| {
                    c.streams.remove(&index);
                }),
            ),
            Facility::SinkInput => {
                let _op =
                    introspect.get_sink_input_info(index, move |r: ListResult<&SinkInputInfo>| {
                        if let ListResult::Item(i) = r {
                            let raw = stream_from(i);
                            apply(
                                streams,
                                Box::new(move |c| {
                                    c.streams.insert(index, raw);
                                }),
                            );
                        }
                    });
            }
            Facility::Sink if removed => apply(
                sinks,
                Box::new(move |c| {
                    c.sinks.remove(&index);
                }),
            ),
            Facility::Sink => {
                let _op =
                    introspect.get_sink_info_by_index(index, move |r: ListResult<&SinkInfo>| {
                        if let ListResult::Item(i) = r {
                            let raw = sink_from(i);
                            apply(
                                sinks,
                                Box::new(move |c| {
                                    c.sinks.insert(index, raw);
                                }),
                            );
                        }
                    });
            }
            Facility::Source if removed => apply(
                sources,
                Box::new(move |c| {
                    c.sources.remove(&index);
                }),
            ),
            Facility::Source => {
                let _op = introspect.get_source_info_by_index(
                    index,
                    move |r: ListResult<&SourceInfo>| {
                        if let ListResult::Item(i) = r {
                            if let Some(raw) = source_from(i) {
                                apply(
                                    sources,
                                    Box::new(move |c| {
                                        c.sources.insert(index, raw);
                                    }),
                                );
                            }
                        }
                    },
                );
            }
            Facility::Card if removed => apply(
                cards,
                Box::new(move |c| {
                    c.cards.remove(&index);
                }),
            ),
            Facility::Card => {
                let _op =
                    introspect.get_card_info_by_index(index, move |r: ListResult<&CardInfo>| {
                        if let ListResult::Item(i) = r {
                            let props = props_of(&i.proplist);
                            apply(
                                cards,
                                Box::new(move |c| {
                                    c.cards.insert(index, props);
                                }),
                            );
                        }
                    });
            }
            Facility::Server => {
                let _op = introspect.get_server_info(move |i: &ServerInfo| {
                    let sink = i.default_sink_name.as_deref().map(str::to_string);
                    let source = i.default_source_name.as_deref().map(str::to_string);
                    apply(
                        defaults,
                        Box::new(move |c| {
                            c.default_sink = sink;
                            c.default_source = source;
                        }),
                    );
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

#[async_trait(?Send)]
impl AudioBackend for PulseBackend {
    async fn connect(&self) -> Result<(), AudioError> {
        if self.inner.borrow().context.is_some() {
            return Ok(());
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut i = self.inner.borrow_mut();
            i.wanted = true;
            i.attempt = 0;
            i.ready = Some(tx);
        }
        if let Err(e) = PulseBackend::start_context(&self.inner) {
            self.disconnect();
            return Err(e);
        }
        let result = match select(rx, glib::timeout_future(CONNECT_TIMEOUT)).await {
            Either::Left((Ok(result), _)) => result,
            Either::Left((Err(_), _)) => Err(AudioError::NotConnected),
            Either::Right(_) => Err(AudioError::Timeout),
        };
        if result.is_err() {
            self.disconnect();
        }
        result
    }

    fn disconnect(&self) {
        let (context, mainloop, aborts) = {
            let mut i = self.inner.borrow_mut();
            i.wanted = false;
            i.ready = None;
            i.generation += 1;
            i.cache = Cache::default();
            i.connection = Connection::Connected;
            (
                i.context.take(),
                i.mainloop.take(),
                std::mem::take(&mut i.aborts),
            )
        };
        if let Some(context) = context {
            context.borrow_mut().disconnect();
            drop(context);
        }
        drop(mainloop);
        for abort in aborts {
            let _ = abort.send(());
        }
    }

    fn connection(&self) -> Connection {
        self.inner.borrow().connection
    }

    fn snapshot(&self) -> Snapshot {
        self.inner.borrow().cache.snapshot()
    }

    fn set_listener(&self, on_change: Box<dyn Fn(Change)>) {
        self.inner.borrow_mut().listener = Some(Rc::from(on_change));
    }

    async fn set_stream_gain(&self, id: StreamId, gain: f64) -> Result<(), AudioError> {
        let ctx = self.context()?;
        let volume = scaled(&self.stream_volume(id)?, gain_to_volume(gain));
        tracing::debug!("stream {id}: gain {gain:.3}");
        let (tx, rx) = oneshot::channel();
        let _op = ctx.borrow().introspect().set_sink_input_volume(
            id,
            &volume,
            Some(Box::new(success_cb(tx, format!("stream {id}")))),
        );
        self.wait(rx).await
    }

    async fn set_stream_mute(&self, id: StreamId, muted: bool) -> Result<(), AudioError> {
        let ctx = self.context()?;
        tracing::debug!("stream {id}: mute {muted}");
        let (tx, rx) = oneshot::channel();
        let _op = ctx.borrow().introspect().set_sink_input_mute(
            id,
            muted,
            Some(Box::new(success_cb(tx, format!("stream {id}")))),
        );
        self.wait(rx).await
    }

    async fn move_stream(&self, id: StreamId, sink: &str) -> Result<(), AudioError> {
        let ctx = self.context()?;
        tracing::debug!("stream {id}: move to {sink}");
        let (tx, rx) = oneshot::channel();
        let _op = ctx.borrow().introspect().move_sink_input_by_name(
            id,
            sink,
            Some(Box::new(success_cb(tx, sink.to_string()))),
        );
        self.wait(rx).await
    }

    async fn clear_stream_target(&self, id: StreamId) -> Result<(), AudioError> {
        self.context()?;
        // Metadata is keyed by the node's global id. pipewire-pulse indexes
        // are object serials (they differ), so use the stream's `object.id`.
        let node = self
            .inner
            .borrow()
            .cache
            .streams
            .get(&id)
            .and_then(|s| s.stream.props.get("object.id").cloned())
            .ok_or_else(|| AudioError::NoSuchEntity(id.to_string()))?;
        let mut ok = true;
        for key in ["target.object", "target.node"] {
            let argv = ["pw-metadata", "-n", "default", "-d", node.as_str(), key].map(OsStr::new);
            let flags = gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE;
            ok &= match gio::Subprocess::newv(&argv, flags) {
                Ok(process) => process.wait_check_future().await.is_ok(),
                Err(_) => false,
            };
        }
        if ok {
            tracing::debug!("stream {id}: target cleared");
            return Ok(());
        }
        let first = !std::mem::replace(&mut self.inner.borrow_mut().warned_metadata, true);
        if first {
            tracing::warn!(
                "pw-metadata is missing or failed; moving streams to the default output instead"
            );
        }
        let default = self.default_sink().ok_or(AudioError::NotConnected)?;
        self.move_stream(id, &default).await
    }

    async fn set_default(&self, dir: Direction, id: &str) -> Result<(), AudioError> {
        let ctx = self.context()?;
        tracing::debug!("default {dir:?}: {id}");
        let (tx, rx) = oneshot::channel();
        let callback = success_cb(tx, id.to_string());
        let _op = match dir {
            Direction::Output => ctx.borrow_mut().set_default_sink(id, callback),
            Direction::Input => ctx.borrow_mut().set_default_source(id, callback),
        };
        self.wait(rx).await
    }

    async fn set_level(&self, dir: Direction, id: &str, level: f64) -> Result<(), AudioError> {
        let ctx = self.context()?;
        let current = self
            .inner
            .borrow()
            .cache
            .device_volume(dir, id)
            .ok_or_else(|| AudioError::NoSuchEntity(id.to_string()))?;
        let volume = scaled(&current, level_to_volume(level));
        tracing::debug!("{dir:?} {id}: level {level:.3}");
        let (tx, rx) = oneshot::channel();
        let callback = Some(Box::new(success_cb(tx, id.to_string())) as Box<dyn FnMut(bool)>);
        let mut introspect = ctx.borrow().introspect();
        let _op = match dir {
            Direction::Output => introspect.set_sink_volume_by_name(id, &volume, callback),
            Direction::Input => introspect.set_source_volume_by_name(id, &volume, callback),
        };
        self.wait(rx).await
    }

    async fn set_mute(&self, dir: Direction, id: &str, muted: bool) -> Result<(), AudioError> {
        let ctx = self.context()?;
        tracing::debug!("{dir:?} {id}: mute {muted}");
        let (tx, rx) = oneshot::channel();
        let callback = Some(Box::new(success_cb(tx, id.to_string())) as Box<dyn FnMut(bool)>);
        let mut introspect = ctx.borrow().introspect();
        let _op = match dir {
            Direction::Output => introspect.set_sink_mute_by_name(id, muted, callback),
            Direction::Input => introspect.set_source_mute_by_name(id, muted, callback),
        };
        self.wait(rx).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn linear_gain_maps_to_the_cubic_pa_volume() {
        assert!(near(volume_to_level(gain_to_volume(0.5)), 0.79));
        assert!(near(volume_to_level(gain_to_volume(1.5)), 1.14));
        assert!(near(volume_to_level(gain_to_volume(2.0)), 1.26));
        assert_eq!(gain_to_volume(1.0), Volume::NORMAL);
        assert_eq!(gain_to_volume(0.0), Volume::MUTED);
        assert!(near(volume_to_gain(gain_to_volume(0.5)), 0.5));
        assert_eq!(gain_to_volume(5.0), gain_to_volume(2.0));
    }

    #[test]
    fn levels_are_plain_fractions_of_norm() {
        assert_eq!(level_to_volume(1.0), Volume::NORMAL);
        assert_eq!(level_to_volume(0.25), Volume(Volume::NORMAL.0 / 4));
        assert_eq!(volume_to_level(Volume::NORMAL), 1.0);
        assert_eq!(level_to_volume(1.7), Volume::NORMAL);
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
}

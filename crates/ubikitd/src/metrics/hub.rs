// SPDX-License-Identifier: GPL-3.0-or-later
//! The one sampler shared by the seven monitor features (spec §6.4, D25).
//! Leases and alert needs give a plan (§4.1); a GLib timer runs only while
//! the plan needs something; each tick reads the due kinds, applies the
//! carry and smoothing rules, pushes graph history and tells every feature
//! with fresh data through `_metrics`. Slow reads (UPower connect, helper,
//! SMART) are spawned and report back through the same message.

use std::cell::{Ref, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::monitor::access::{Access, Capability, HelperState, HelperStatus, Reason};
use ubikit_core::monitor::alerts::Cooldown;
use ubikit_core::monitor::cpu::{parse_proc_stat, topology_groups, CoreGroup, CoreMeter, CpuMeter};
use ubikit_core::monitor::disk::{
    build_volumes, merge_smart, parse_diskstats, parse_mountinfo, BlockInfo, DiskCounters, IoMeter,
    SmartView, VolumeNames, VolumeView,
};
use ubikit_core::monitor::gpu::{
    display_name, primary_gpu, usage_source, FdinfoMeter, GpuInfo, GpuView, UsageSource,
};
use ubikit_core::monitor::history::{HistorySet, Series};
use ubikit_core::monitor::memory::{
    memory_view, parse_meminfo, parse_psi, pressure_level, MemoryView,
};
use ubikit_core::monitor::network::{addresses, parse_net_dev, physical_counters, RateMeter};
use ubikit_core::monitor::plan::{DueTracker, PlanInput, SamplingPlan, GPU_DEFER};
use ubikit_core::monitor::power::{
    adapter_view, battery_view, health_is_plausible, peripherals, system_watts, PowerDomains,
    PowerOrigin, KIND_BATTERY,
};
use ubikit_core::monitor::prefs::MonitorPrefs;
use ubikit_core::monitor::procs::{
    energy, group, memory_values, reconcile, AppGroup, AppItem, AppKey, ProcSample, ProcessMeter,
    APP_LIMIT, CPU_MIN_PERCENT, GPU_MIN_PERCENT,
};
use ubikit_core::monitor::smooth::{
    Carry, GpuSmoother, TemperatureCache, CPU_CARRY_MISSES, MEMORY_CARRY,
};
use ubikit_core::monitor::thermal::{cpu_temperature, gpu_temperature, HwmonReading};
use ubikit_core::monitor::usb::connected_devices;
use ubikit_core::monitor::{round1, Client, Family, Kind, Mono, Need, Needs, Sampling};

use super::leases::{LeaseTable, PutOutcome};
use super::{
    AppsReading, DiskIo, ProcWant, Readings, SourceError, Sources, SystemSource, TickHandle,
};
use crate::app::Msg;

/// UPower and UDisks connections stay this long after the plan stops
/// needing them, so open/close bursts do not reconnect.
pub const RELEASE_DELAY: Duration = Duration::from_secs(60);
pub const UPOWER_RETRY: Duration = Duration::from_secs(30);
const SLOW_TICK: Duration = Duration::from_millis(15);
const WARN_EVERY: Duration = Duration::from_secs(3600);

type Fresh = BTreeMap<Family, BTreeSet<Kind>>;
type Pushes = Vec<(Series, f64)>;

struct Meters {
    cpu: CpuMeter,
    cpu_carry: Carry<f64>,
    cores: CoreMeter,
    cpu_temp: TemperatureCache,
    gpu_temp: TemperatureCache,
    gpu: GpuSmoother,
    fdinfo: FdinfoMeter,
    /// Per-GPU raw usage and temperature of the last read.
    gpu_usage: BTreeMap<String, Option<f64>>,
    gpu_temps: BTreeMap<String, Option<f64>>,
    /// GPU app groups of this tick, for energy apps.
    gpu_groups: Vec<AppGroup>,
    memory: Carry<MemoryView>,
    net: RateMeter,
    io: IoMeter,
    procs: ProcessMeter,
    health_logged: bool,
}

impl Meters {
    fn new() -> Self {
        Meters {
            cpu: CpuMeter::default(),
            cpu_carry: Carry::new(CPU_CARRY_MISSES, None),
            cores: CoreMeter::default(),
            cpu_temp: TemperatureCache::new(true),
            gpu_temp: TemperatureCache::new(true),
            gpu: GpuSmoother::new(),
            fdinfo: FdinfoMeter::default(),
            gpu_usage: BTreeMap::new(),
            gpu_temps: BTreeMap::new(),
            gpu_groups: Vec::new(),
            memory: Carry::new(MEMORY_CARRY.0, Some(MEMORY_CARRY.1)),
            net: RateMeter::default(),
            io: IoMeter::default(),
            procs: ProcessMeter::default(),
            health_logged: false,
        }
    }

    fn reset(&mut self, f: Family) {
        let fresh = Meters::new();
        match f {
            Family::Cpu => {
                self.cpu = fresh.cpu;
                self.cpu_carry = fresh.cpu_carry;
                self.cores = fresh.cores;
                self.cpu_temp = fresh.cpu_temp;
                self.procs = fresh.procs;
            }
            Family::Gpu => {
                self.gpu = fresh.gpu;
                self.gpu_temp = fresh.gpu_temp;
                self.fdinfo = fresh.fdinfo;
                self.gpu_usage.clear();
                self.gpu_temps.clear();
                self.gpu_groups.clear();
            }
            Family::Memory => self.memory = fresh.memory,
            Family::Network => self.net = fresh.net,
            Family::Disk => self.io = fresh.io,
            Family::Power | Family::Usb => {}
        }
    }
}

struct HubState {
    running: BTreeSet<Family>,
    leases: LeaseTable,
    alerts: BTreeMap<Family, Needs>,
    prefs: MonitorPrefs,
    plan: SamplingPlan,
    due: DueTracker,
    history: HistorySet,
    meters: Meters,
    timer: Option<TickHandle>,
    expiry: Option<TickHandle>,
    defer: Option<TickHandle>,
    release: Option<TickHandle>,
    gpu_defer_until: Option<Mono>,
    nvidia_on: bool,
    /// The `-lms` period nvidia-smi runs with while on.
    nvidia_interval_ms: u32,
    upower_busy: bool,
    upower_retry_at: Option<Mono>,
    helper_busy: bool,
    smart_busy: bool,
}

impl HubState {
    fn new() -> Self {
        let prefs = MonitorPrefs::default();
        HubState {
            running: BTreeSet::new(),
            leases: LeaseTable::default(),
            alerts: BTreeMap::new(),
            // The empty plan of the default interval, so attaching a feature
            // is not a plan change.
            plan: SamplingPlan {
                interval: prefs.interval,
                ..Default::default()
            },
            prefs,
            due: DueTracker::default(),
            history: HistorySet::default(),
            meters: Meters::new(),
            timer: None,
            expiry: None,
            defer: None,
            release: None,
            gpu_defer_until: None,
            nvidia_on: false,
            nvidia_interval_ms: 0,
            upower_busy: false,
            upower_retry_at: None,
            helper_busy: false,
            smart_busy: false,
        }
    }
}

pub struct MetricsHub {
    me: Weak<MetricsHub>,
    src: Sources,
    tx: async_channel::Sender<Msg>,
    st: RefCell<HubState>,
    readings: RefCell<Readings>,
    cooldown: RefCell<Cooldown>,
    warned: RefCell<BTreeMap<String, Mono>>,
    names: RefCell<BTreeMap<String, Option<String>>>,
}

/// The mounted volumes as the disk monitor lists them; `None` when
/// mountinfo cannot be read. Also used by quick_toggles (Phase 6 §8.2).
pub fn current_volumes(sys: &dyn SystemSource) -> Option<Vec<VolumeView>> {
    let text = sys.mountinfo().ok()?;
    let blocks: BTreeMap<String, BlockInfo> = sys
        .block_devices()
        .into_iter()
        .map(|b| (b.name.clone(), b))
        .collect();
    let (root, home) = (gettext("System"), gettext("Home"));
    let stat = |m: &str| sys.statvfs(m).ok();
    Some(build_volumes(
        &parse_mountinfo(&text),
        &blocks,
        &stat,
        &VolumeNames {
            root: &root,
            home: &home,
        },
    ))
}

fn mark(fresh: &mut Fresh, f: Family, k: Kind) {
    fresh.entry(f).or_default().insert(k);
}

/// Core usage in group order (performance cores first on hybrid CPUs).
fn order_cores(groups: &[CoreGroup], usage: Option<Vec<Option<f64>>>) -> Vec<Option<f64>> {
    groups
        .iter()
        .flat_map(|g| g.cores.iter())
        .map(|i| usage.as_ref().and_then(|u| u.get(*i).copied().flatten()))
        .collect()
}

fn max_opt(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

/// Reads that several kinds of one tick share, done on first use (§13):
/// the process scan, with what every apps list due on this tick needs, and
/// hwmon (CPU and GPU temperature).
struct TickReads {
    want: ProcWant,
    samples: Option<Vec<ProcSample>>,
    hwmons: Option<Vec<HwmonReading>>,
}

impl TickReads {
    fn new(want: ProcWant) -> TickReads {
        TickReads {
            want,
            samples: None,
            hwmons: None,
        }
    }

    fn samples(&mut self, sys: &dyn SystemSource) -> &[ProcSample] {
        let want = self.want;
        self.samples.get_or_insert_with(|| sys.processes(want))
    }

    fn hwmons(&mut self, sys: &dyn SystemSource) -> &[HwmonReading] {
        self.hwmons.get_or_insert_with(|| sys.hwmons())
    }
}

fn apps(items: Option<Vec<AppItem>>) -> AppsReading {
    match items {
        None => AppsReading {
            measuring: true,
            items: Vec::new(),
        },
        Some(items) => AppsReading {
            measuring: false,
            items,
        },
    }
}

impl MetricsHub {
    pub fn new(src: Sources, tx: async_channel::Sender<Msg>) -> Rc<MetricsHub> {
        let hub = Rc::new_cyclic(|me| MetricsHub {
            me: me.clone(),
            src,
            tx,
            st: RefCell::new(HubState::new()),
            readings: RefCell::new(Readings::default()),
            cooldown: RefCell::new(Cooldown::default()),
            warned: RefCell::new(BTreeMap::new()),
            names: RefCell::new(BTreeMap::new()),
        });
        let weak = hub.me.clone();
        hub.src.power.set_listener(Box::new(move || {
            if let Some(hub) = weak.upgrade() {
                hub.power_changed();
            }
        }));
        hub
    }

    pub fn sources(&self) -> &Sources {
        &self.src
    }

    pub fn now(&self) -> Mono {
        self.src.clock.now()
    }

    pub fn spawn(&self, fut: impl Future<Output = ()> + 'static) {
        self.src.spawner.spawn(Box::pin(fut));
    }

    /// The feature started. Reads nothing: sampling starts with a lease or
    /// an alert.
    pub fn attach(&self, f: Family) {
        let inserted = self.st.borrow_mut().running.insert(f);
        if inserted && matches!(f, Family::Power | Family::Disk) {
            self.precheck();
            self.refresh_access();
        }
        self.tick_now();
    }

    /// The feature stopped: its leases, alert needs, history and readings go.
    /// A pending grant ends too: the dialog's answer can no longer arrive.
    pub fn detach(&self, f: Family) {
        {
            let mut st = self.st.borrow_mut();
            st.running.remove(&f);
            st.leases.remove_family(f);
            st.alerts.remove(&f);
            st.history.clear(f);
            st.meters.reset(f);
        }
        self.reset_readings(f);
        self.readings
            .borrow_mut()
            .access
            .pending
            .retain(|c| c.family() != f);
        self.tick_now();
    }

    pub fn watch(&self, f: Family, c: Client, needs: Needs) {
        let now = self.now();
        let outcome = self.st.borrow_mut().leases.put(f, c, needs, now);
        if outcome == PutOutcome::New && matches!(c, Client::Panel | Client::Detail) {
            self.defer_gpu(now);
        }
        if outcome == PutOutcome::Refreshed {
            self.arm_expiry(now);
        } else {
            self.tick_now();
        }
    }

    pub fn unwatch(&self, f: Family, c: Client) {
        if self.st.borrow_mut().leases.remove(f, c) {
            self.tick_now();
        }
    }

    pub fn set_alert_needs(&self, f: Family, needs: Needs) {
        let changed = {
            let mut st = self.st.borrow_mut();
            if needs.is_empty() {
                st.alerts.remove(&f).is_some()
            } else {
                st.alerts.insert(f, needs.clone()) != Some(needs)
            }
        };
        if changed {
            self.tick_now();
        }
    }

    /// Ignored when equal (every feature passes the same preferences).
    pub fn set_prefs(&self, p: MonitorPrefs) {
        let changed = {
            let mut st = self.st.borrow_mut();
            let changed = st.prefs != p;
            st.prefs = p;
            changed
        };
        if changed {
            self.tick_now();
        }
    }

    pub fn prefs(&self) -> MonitorPrefs {
        self.st.borrow().prefs.clone()
    }

    pub fn readings(&self) -> Ref<'_, Readings> {
        self.readings.borrow()
    }

    pub fn seq(&self, f: Family) -> u64 {
        self.st.borrow().history.seq(f)
    }

    pub fn point(&self, f: Family) -> Value {
        self.st.borrow().history.point_json(f)
    }

    /// `history` action result (§7).
    pub fn history_json(&self, f: Family) -> Value {
        let st = self.st.borrow();
        json!({
            "seq": st.history.seq(f),
            "interval": st.prefs.interval,
            "series": st.history.series_json(f),
        })
    }

    pub fn sampling(&self, f: Family) -> Sampling {
        self.st.borrow().plan.sampling_of(f)
    }

    /// Some client shows this family; without one the state is frozen (D8).
    pub fn ui_active(&self, f: Family) -> bool {
        self.st.borrow().leases.has_ui(f)
    }

    pub fn has_need(&self, f: Family, need: Need) -> bool {
        self.st.borrow().leases.has_need(f, need)
    }

    #[cfg(test)]
    pub fn plan(&self) -> SamplingPlan {
        self.st.borrow().plan.clone()
    }

    /// An apps list is planned, so the process table is in use: whoever
    /// else reads processes leaves releasing it to the hub (Phase 8 §8.2).
    pub(crate) fn plans_processes(&self) -> bool {
        let st = self.st.borrow();
        let p = &st.plan;
        p.has(Kind::ProcsCpu) || p.has(Kind::ProcsMem) || p.has(Kind::ProcsGpu)
    }

    pub fn access(&self, cap: Capability) -> Access {
        self.readings.borrow().access.access(cap)
    }

    pub fn helper_state(&self) -> HelperState {
        self.readings.borrow().access.helper.state
    }

    pub fn cooldown(&self) -> &RefCell<Cooldown> {
        &self.cooldown
    }

    /// Logs a source problem at most once an hour per key.
    pub fn warn_rarely(&self, key: &str, text: &str) {
        let now = self.now();
        let mut warned = self.warned.borrow_mut();
        let due = warned
            .get(key)
            .is_none_or(|at| now.saturating_sub(*at) >= WARN_EVERY);
        if due {
            warned.insert(key.to_string(), now);
            tracing::warn!("{text}");
        }
    }

    /// A grant dialog for `cap` is open.
    pub fn access_pending(&self, cap: Capability) -> bool {
        self.readings.borrow().access.pending.contains(&cap)
    }

    pub fn set_access_pending(&self, cap: Capability, pending: bool) {
        {
            let mut r = self.readings.borrow_mut();
            if pending {
                r.access.pending.insert(cap);
            } else {
                r.access.pending.remove(&cap);
            }
        }
        self.deliver_plan(&[cap.family()]);
    }

    /// Asks the helper for its status again (after a grant or an install).
    pub fn refresh_access(&self) {
        let helper = self.src.helper.clone();
        let weak = self.me.clone();
        self.spawn(async move {
            let status = helper.status().await;
            if let Some(hub) = weak.upgrade() {
                hub.set_helper_status(status);
            }
        });
    }

    pub fn set_helper_status(&self, status: HelperStatus) {
        self.readings.borrow_mut().access.helper = status;
        self.tick_now();
        self.deliver_plan(&[Family::Power, Family::Disk]);
    }

    /// The helper said NotAuthorized: the grant was removed elsewhere.
    fn lose_grant(&self, cap: Capability) {
        if let Some(c) = self.readings.borrow_mut().access.helper.caps.get_mut(&cap) {
            c.granted = false;
        }
        self.tick_now();
        self.deliver_plan(&[cap.family()]);
    }

    fn precheck(&self) {
        let sys = &self.src.system;
        let mut r = self.readings.borrow_mut();
        r.access.precheck.insert(
            Capability::SystemPower,
            if sys.rapl_present() {
                Ok(())
            } else {
                Err(Reason::Hardware)
            },
        );
        r.access.precheck.insert(
            Capability::DiskHealth,
            if sys.smartctl_present() {
                Ok(())
            } else {
                Err(Reason::MissingTool)
            },
        );
    }

    fn reset_readings(&self, f: Family) {
        let mut r = self.readings.borrow_mut();
        match f {
            Family::Cpu => r.cpu = Default::default(),
            Family::Gpu => r.gpu = Default::default(),
            Family::Memory => r.memory = Default::default(),
            Family::Network => r.network = Default::default(),
            Family::Disk => r.disk = Default::default(),
            Family::Power => r.power = Default::default(),
            Family::Usb => r.usb = Default::default(),
        }
    }

    fn defer_gpu(&self, now: Mono) {
        let weak = self.me.clone();
        let handle = self.src.ticker.once(
            GPU_DEFER,
            Box::new(move || {
                if let Some(hub) = weak.upgrade() {
                    hub.tick_now();
                }
            }),
        );
        let mut st = self.st.borrow_mut();
        st.gpu_defer_until = Some(now + GPU_DEFER);
        st.defer = Some(handle);
    }

    /// Sends an internal action to a feature (results of its own tasks).
    pub fn post(&self, feature: &'static str, action: &'static str, args: Value) {
        let _ = self.tx.try_send(Msg::Internal {
            feature,
            action,
            args,
        });
    }

    /// Reads one kind now if it is planned (after an eject, for example).
    pub fn read_now(&self, k: Kind) {
        self.st.borrow_mut().due.forget(k);
        self.tick_now();
    }

    /// A tick now: after a plan change, for `sys_tick`, and from timers.
    pub fn tick_now(&self) {
        self.tick(false);
    }

    fn on_timer(&self) {
        self.tick(true);
    }

    fn tick(&self, advance: bool) {
        let started = std::time::Instant::now();
        let now = self.now();
        if advance {
            let mut st = self.st.borrow_mut();
            let wake = st.plan.wake_ticks;
            st.due.advance(wake);
        }
        let plan_changed = self.replan(now);
        let (due, plan) = {
            let mut st = self.st.borrow_mut();
            let mut due = st.due.due(&st.plan, now);
            match st.gpu_defer_until {
                Some(until) if now < until => {
                    due.retain(|k| !matches!(k, Kind::Gpu | Kind::ProcsGpu))
                }
                Some(_) => st.gpu_defer_until = None,
                None => {}
            }
            for k in &due {
                let stride = st.plan.strides[k];
                st.due.mark(*k, stride, now);
            }
            (due, st.plan.clone())
        };
        let fresh = self.read(&due, &plan, now);
        let took = started.elapsed();
        if took > SLOW_TICK {
            tracing::debug!("slow monitor tick: {took:?} for {due:?}");
        }
        self.deliver(&fresh, plan_changed);
    }

    fn deliver(&self, fresh: &Fresh, plan_changed: bool) {
        let running = self.st.borrow().running.clone();
        for f in running {
            let kinds = fresh.get(&f);
            if kinds.is_none() && !plan_changed {
                continue;
            }
            let list: Vec<&str> = kinds.into_iter().flatten().map(|k| k.as_str()).collect();
            let _ = self.tx.try_send(Msg::Internal {
                feature: f.feature_id(),
                action: "_metrics",
                args: json!({ "fresh": list, "plan": plan_changed }),
            });
        }
    }

    /// Access or pending state changed: these features re-read their state.
    fn deliver_plan(&self, families: &[Family]) {
        let running = self.st.borrow().running.clone();
        for f in families.iter().filter(|f| running.contains(f)) {
            let _ = self.tx.try_send(Msg::Internal {
                feature: f.feature_id(),
                action: "_metrics",
                args: json!({ "fresh": [], "plan": true }),
            });
        }
    }

    fn replan(&self, now: Mono) -> bool {
        let granted = self
            .readings
            .borrow()
            .access
            .granted(Capability::SystemPower);
        let (changed, dropped) = {
            let mut st = self.st.borrow_mut();
            st.leases.expire(now);
            let leases = st.leases.leases();
            let plan = SamplingPlan::compute(&PlanInput {
                running: &st.running,
                leases: &leases,
                alerts: &st.alerts,
                interval: st.prefs.interval,
                power_granted: granted,
            });
            if plan == st.plan {
                (false, Vec::new())
            } else {
                let dropped: Vec<Kind> = st
                    .plan
                    .strides
                    .keys()
                    .filter(|k| !plan.has(**k))
                    .copied()
                    .collect();
                for k in &dropped {
                    st.due.forget(*k);
                }
                let period_changed = plan.period() != st.plan.period();
                st.plan = plan;
                if period_changed {
                    st.timer = st.plan.period().map(|p| {
                        let weak = self.me.clone();
                        self.src.ticker.every(
                            p,
                            Box::new(move || {
                                if let Some(hub) = weak.upgrade() {
                                    hub.on_timer();
                                }
                            }),
                        )
                    });
                }
                (true, dropped)
            }
        };
        if changed {
            self.clear_dropped(&dropped);
            self.manage_connections();
        }
        self.arm_expiry(now);
        changed
    }

    fn arm_expiry(&self, now: Mono) {
        let next = self.st.borrow().leases.next_expiry();
        let handle = next.map(|at| {
            let weak = self.me.clone();
            self.src.ticker.once(
                at.saturating_sub(now) + Duration::from_millis(10),
                Box::new(move || {
                    if let Some(hub) = weak.upgrade() {
                        hub.tick_now();
                    }
                }),
            )
        });
        self.st.borrow_mut().expiry = handle;
    }

    /// Values of kinds that left the plan disappear from the states.
    fn clear_dropped(&self, dropped: &[Kind]) {
        let mut r = self.readings.borrow_mut();
        let mut st = self.st.borrow_mut();
        for k in dropped {
            match k {
                Kind::Cpu => st.meters.cpu_carry.clear(),
                // The smoother's carry has no age limit: a new session must
                // start raw, not from the previous session's value (§4.2).
                Kind::Gpu => {
                    st.meters.gpu = GpuSmoother::new();
                    st.meters.gpu_usage.clear();
                    r.gpu.usage = None;
                }
                Kind::Cores => {
                    r.cpu.cores = None;
                    st.meters.cores.reset();
                }
                Kind::ProcsCpu => {
                    r.cpu.apps = None;
                    r.power.energy_apps = None;
                    st.meters.procs.reset();
                }
                Kind::ProcsGpu => {
                    r.gpu.apps = None;
                    st.meters.gpu_groups.clear();
                }
                Kind::ProcsMem => r.memory.apps = None,
                Kind::Addresses => r.network.addresses = None,
                Kind::Peripherals => r.power.peripherals = None,
                Kind::Usb => r.usb.devices = None,
                Kind::Smart => {
                    r.disk.smart.clear();
                    r.disk.smart_checked.clear();
                }
                Kind::SystemPower => {
                    r.power.domains = None;
                    let (w, origin) = system_watts(None, &r.power.battery);
                    r.power.system_watts = w;
                    r.power.system_source = origin;
                }
                _ => {}
            }
        }
    }

    /// nvidia-smi runs only while GPU kinds are planned, restarted with the
    /// new `-lms` period when the interval changes (§4.7); the process table
    /// goes as soon as no apps list is planned; UPower, UDisks and the
    /// helper's connection are released 60 s after the plan stops needing
    /// them.
    fn manage_connections(&self) {
        let (gpu_on, interval, need_power, need_disks, need_helper, need_procs) = {
            let st = self.st.borrow();
            let p = &st.plan;
            (
                p.has(Kind::Gpu) || p.has(Kind::GpuTemp),
                p.interval,
                p.has(Kind::Power) || p.has(Kind::Peripherals) || p.has(Kind::SystemPower),
                p.has(Kind::Smart),
                p.has(Kind::SystemPower) || p.has(Kind::Smart),
                p.has(Kind::ProcsCpu) || p.has(Kind::ProcsMem) || p.has(Kind::ProcsGpu),
            )
        };
        if !need_procs {
            self.src.system.release_processes();
        }
        let interval_ms = interval * 1000;
        let set_nvidia = {
            let mut st = self.st.borrow_mut();
            let toggle =
                st.nvidia_on != gpu_on && (st.nvidia_on || self.src.system.nvidia_available());
            let retime = st.nvidia_on && gpu_on && st.nvidia_interval_ms != interval_ms;
            if toggle {
                st.nvidia_on = gpu_on;
            }
            if toggle || retime {
                st.nvidia_interval_ms = interval_ms;
            }
            toggle || retime
        };
        if set_nvidia {
            self.src.system.set_nvidia_active(gpu_on, interval_ms);
        }
        let release = if need_power && need_disks && need_helper {
            None
        } else {
            let weak = self.me.clone();
            Some(self.src.ticker.once(
                RELEASE_DELAY,
                Box::new(move || {
                    if let Some(hub) = weak.upgrade() {
                        hub.release_connections();
                    }
                }),
            ))
        };
        self.st.borrow_mut().release = release;
    }

    fn release_connections(&self) {
        let (power, disks, helper) = {
            let st = self.st.borrow();
            let p = &st.plan;
            (
                p.has(Kind::Power) || p.has(Kind::Peripherals) || p.has(Kind::SystemPower),
                p.has(Kind::Smart),
                p.has(Kind::SystemPower) || p.has(Kind::Smart),
            )
        };
        if !power && self.src.power.connected() {
            self.src.power.disconnect();
            self.readings.borrow_mut().power.upower = false;
        }
        if !disks {
            self.src.disks.release();
        }
        if !helper {
            self.src.helper.release();
        }
    }

    fn read(&self, due: &[Kind], plan: &SamplingPlan, now: Mono) -> Fresh {
        let has = |k: Kind| due.contains(&k);
        let mut fresh = Fresh::new();
        let mut pushes = Pushes::new();
        {
            let mut st = self.st.borrow_mut();
            let mut r = self.readings.borrow_mut();
            let (st, r) = (&mut *st, &mut *r);
            let mut reads = TickReads::new(ProcWant {
                cpu: has(Kind::ProcsCpu),
                memory: has(Kind::ProcsMem),
            });
            let reads = &mut reads;
            self.read_cpu(st, r, &has, plan, now, &mut fresh, &mut pushes, reads);
            self.read_gpu(st, r, &has, plan, now, &mut fresh, &mut pushes, reads);
            self.read_memory(st, r, &has, now, &mut fresh, &mut pushes);
            self.read_processes(st, r, &has, plan, now, &mut fresh, reads);
            self.read_network(st, r, &has, now, &mut fresh, &mut pushes);
            self.read_disks(st, r, &has, now, &mut fresh, &mut pushes);
            if has(Kind::Usb) {
                r.usb.devices = Some(connected_devices(&self.src.system.usb_devices()));
                mark(&mut fresh, Family::Usb, Kind::Usb);
            }
            if (has(Kind::Power) || has(Kind::Peripherals)) && self.src.power.connected() {
                let (battery, periph) = (has(Kind::Power), has(Kind::Peripherals));
                self.power_now(st, r, now, battery, periph, &mut pushes);
                if battery {
                    mark(&mut fresh, Family::Power, Kind::Power);
                }
                if periph {
                    mark(&mut fresh, Family::Power, Kind::Peripherals);
                }
            }
            st.history.push(&pushes);
        }
        let wants_power = has(Kind::Power) || has(Kind::Peripherals) || has(Kind::SystemPower);
        if wants_power && !self.src.power.connected() {
            self.connect_upower(now);
        }
        if has(Kind::SystemPower) {
            self.read_helper_power();
        }
        if has(Kind::Smart) {
            self.read_smart();
        }
        fresh
    }

    #[allow(clippy::too_many_arguments)]
    fn read_cpu(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        plan: &SamplingPlan,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
        reads: &mut TickReads,
    ) {
        let sys = &self.src.system;
        if has(Kind::Cpu) || has(Kind::Cores) {
            let times = sys.proc_stat().ok().and_then(|t| parse_proc_stat(&t));
            if has(Kind::Cpu) {
                r.cpu.uptime = sys.uptime();
                match &times {
                    Some(t) => {
                        match st.meters.cpu.update(t.total, now) {
                            Some(u) => {
                                st.meters.cpu_carry.fresh(u, now);
                                r.cpu.usage = Some(u);
                                r.cpu.usage_at = Some(now);
                                pushes.push((Series::Cpu, u));
                            }
                            None => {
                                st.meters.cpu_carry.clear();
                                r.cpu.usage = None;
                                r.cpu.usage_at = None;
                            }
                        }
                        mark(fresh, Family::Cpu, Kind::Cpu);
                    }
                    None => {
                        r.cpu.usage = st.meters.cpu_carry.miss(now);
                        r.cpu.usage_at = st.meters.cpu_carry.read_at();
                    }
                }
            }
            if let (true, Some(t)) = (has(Kind::Cores), times) {
                let (core_list, atom_list) = sys.cpu_topology();
                let groups =
                    topology_groups(t.cores.len(), core_list.as_deref(), atom_list.as_deref());
                let usage = st.meters.cores.update(t.cores, now);
                r.cpu.cores = Some(order_cores(&groups, usage));
                r.cpu.groups = groups;
                mark(fresh, Family::Cpu, Kind::Cores);
            }
        }
        if has(Kind::CpuTemp) {
            // ACPI thermal zones are slow to read (ms each); they are only
            // the fallback when no CPU hwmon answers.
            let hwmons = reads.hwmons(sys.as_ref());
            let raw = cpu_temperature(hwmons, &[])
                .or_else(|| cpu_temperature(hwmons, &sys.thermal_zones()));
            let stride = plan.strides.get(&Kind::CpuTemp).copied().unwrap_or(1) * plan.interval;
            let v = st.meters.cpu_temp.update(raw, now, stride);
            r.cpu.temperature = v.map(|x| x.0);
            r.cpu.temperature_at = v.map(|x| x.1);
            mark(fresh, Family::Cpu, Kind::CpuTemp);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn read_gpu(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        plan: &SamplingPlan,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
        reads: &mut TickReads,
    ) {
        if !(has(Kind::Gpu) || has(Kind::GpuTemp) || has(Kind::ProcsGpu)) {
            return;
        }
        let sys = &self.src.system;
        let gpus: Vec<GpuInfo> = sys.gpus();
        let nv_ok = sys.nvidia_available();
        let nvidia = if gpus.iter().any(|g| g.driver == "nvidia") {
            sys.nvidia()
        } else {
            Vec::new()
        };
        let source = |g: &GpuInfo| usage_source(&g.driver, nv_ok);
        if has(Kind::Gpu) || has(Kind::ProcsGpu) {
            let fdinfo = if gpus.iter().any(|g| source(g) == Some(UsageSource::Fdinfo)) {
                let stale =
                    Duration::from_secs(30).max(Duration::from_secs(4 * u64::from(plan.interval)));
                st.meters.fdinfo.update(&sys.drm_clients(), now, stale)
            } else {
                None
            };
            for g in &gpus {
                let u = match source(g) {
                    Some(UsageSource::Amdgpu) => g.amd_busy.map(|b| (b / 100.0).clamp(0.0, 1.0)),
                    Some(UsageSource::NvidiaSmi) => {
                        nvidia.iter().find(|n| n.pci == g.pci).and_then(|n| n.usage)
                    }
                    Some(UsageSource::Fdinfo) => fdinfo
                        .as_ref()
                        .map(|u| u.per_gpu.get(&g.pci).copied().unwrap_or(0.0)),
                    None => None,
                };
                st.meters.gpu_usage.insert(g.pci.clone(), u);
            }
            if has(Kind::ProcsGpu) {
                let groups = fdinfo.as_ref().map(|u| {
                    let samples = reads.samples(sys.as_ref());
                    let overall = r.gpu.usage.map_or(f64::MAX, |g| g * 100.0);
                    reconcile(
                        group(&u.per_pid, samples, GPU_MIN_PERCENT),
                        overall,
                        APP_LIMIT,
                    )
                });
                st.meters.gpu_groups = groups.clone().unwrap_or_default();
                r.gpu.apps = Some(apps(groups.as_deref().map(|g| self.items(g, false))));
                mark(fresh, Family::Gpu, Kind::ProcsGpu);
            }
        }
        let primary = primary_gpu(&gpus, |g| source(g).is_some());
        if has(Kind::Gpu) {
            let raw =
                primary.and_then(|i| st.meters.gpu_usage.get(&gpus[i].pci).copied().flatten());
            r.gpu.usage = st.meters.gpu.push(raw, now);
            if let (Some(_), Some(u)) = (raw, r.gpu.usage) {
                pushes.push((Series::Gpu, u));
            }
            mark(fresh, Family::Gpu, Kind::Gpu);
        }
        if has(Kind::GpuTemp) {
            let hwmons = reads.hwmons(sys.as_ref());
            let mut hottest = None;
            for g in &gpus {
                let t = if g.asleep {
                    None
                } else {
                    hwmons
                        .iter()
                        .filter(|h| h.device.as_deref() == Some(g.pci.as_str()))
                        .map(gpu_temperature)
                        .fold(None, max_opt)
                        .or_else(|| {
                            nvidia
                                .iter()
                                .find(|n| n.pci == g.pci)
                                .and_then(|n| n.temperature)
                        })
                };
                hottest = max_opt(hottest, t);
                st.meters.gpu_temps.insert(g.pci.clone(), t);
            }
            let stride = plan.strides.get(&Kind::GpuTemp).copied().unwrap_or(1) * plan.interval;
            let v = st.meters.gpu_temp.update(hottest, now, stride);
            r.gpu.temperature = v.map(|x| x.0);
            r.gpu.temperature_at = v.map(|x| x.1);
            mark(fresh, Family::Gpu, Kind::GpuTemp);
        }
        r.gpu.gpus = gpus
            .iter()
            .enumerate()
            .map(|(i, g)| GpuView {
                id: g.pci.clone(),
                name: display_name(g),
                driver: g.driver.clone(),
                primary: Some(i) == primary,
                usage: st.meters.gpu_usage.get(&g.pci).copied().flatten(),
                usage_source: source(g),
                temperature: st.meters.gpu_temps.get(&g.pci).copied().flatten(),
                asleep: g.asleep,
            })
            .collect();
        r.gpu.no_usage_subject = gpus
            .iter()
            .find(|g| source(g).is_none())
            .map(|g| g.pci.clone());
    }

    fn read_memory(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
    ) {
        if !has(Kind::Memory) {
            return;
        }
        let sys = &self.src.system;
        match sys.meminfo().ok().and_then(|t| parse_meminfo(&t)) {
            Some(m) => {
                let view = memory_view(&m, sys.zram_compressed(), sys.zswap_enabled());
                let psi = sys.psi_memory().and_then(|t| parse_psi(&t));
                if let Some(level) = pressure_level(psi.as_ref(), Some(&m)) {
                    r.memory.pressure = Some(level);
                }
                if view.total > 0 {
                    pushes.push((Series::Memory, view.used as f64 / view.total as f64));
                    pushes.push((Series::MemoryApp, view.app as f64 / view.total as f64));
                }
                st.meters.memory.fresh(view.clone(), now);
                r.memory.view = Some(view);
                r.memory.read_at = Some(now);
                mark(fresh, Family::Memory, Kind::Memory);
            }
            None => r.memory.view = st.meters.memory.miss(now),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn read_processes(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        plan: &SamplingPlan,
        now: Mono,
        fresh: &mut Fresh,
        reads: &mut TickReads,
    ) {
        let sys = &self.src.system;
        if has(Kind::ProcsCpu) {
            let samples = reads.samples(sys.as_ref());
            let per_pid =
                st.meters
                    .procs
                    .update(samples, now, sys.clk_tck(), sys.ncpu(), plan.interval);
            let groups: Option<Vec<AppGroup>> = per_pid.map(|v| {
                let overall = r.cpu.usage.map_or(f64::MAX, |u| u * 100.0);
                reconcile(group(&v, samples, CPU_MIN_PERCENT), overall, APP_LIMIT)
            });
            r.cpu.apps = Some(apps(groups.as_deref().map(|g| self.items(g, false))));
            mark(fresh, Family::Cpu, Kind::ProcsCpu);
            if st.leases.has_need(Family::Power, Need::EnergyApps) {
                // CPU share + GPU share of the same tick (§4.14).
                let gpu: &[AppGroup] = if st.running.contains(&Family::Gpu) {
                    &st.meters.gpu_groups
                } else {
                    &[]
                };
                let energy_items = groups
                    .as_deref()
                    .map(|c| self.items(&energy(c, gpu), false));
                r.power.energy_apps = Some(apps(energy_items));
                mark(fresh, Family::Power, Kind::ProcsCpu);
            } else {
                r.power.energy_apps = None;
            }
        }
        if has(Kind::ProcsMem) {
            let samples = reads.samples(sys.as_ref());
            let overall = r.memory.view.as_ref().map_or(f64::MAX, |m| m.used as f64);
            let groups = reconcile(
                group(&memory_values(samples), samples, 1.0),
                overall,
                APP_LIMIT,
            );
            r.memory.apps = Some(apps(Some(self.items(&groups, true))));
            mark(fresh, Family::Memory, Kind::ProcsMem);
        }
    }

    fn read_network(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
    ) {
        if !(has(Kind::Network) || has(Kind::Addresses)) {
            return;
        }
        let sys = &self.src.system;
        let ifaces = sys.interfaces();
        if has(Kind::Network) {
            let counters = sys
                .net_dev()
                .ok()
                .map(|t| physical_counters(&parse_net_dev(&t), &ifaces));
            let rates = st.meters.net.update(counters.as_ref(), now);
            r.network.down = rates.map(|x| x.0);
            r.network.up = rates.map(|x| x.1);
            r.network.session_down = st.meters.net.session_down;
            r.network.session_up = st.meters.net.session_up;
            if let Some((down, up)) = rates {
                pushes.push((Series::NetDown, down));
                pushes.push((Series::NetUp, up));
            }
            mark(fresh, Family::Network, Kind::Network);
        }
        if has(Kind::Addresses) {
            r.network.addresses = Some(addresses(&ifaces));
            mark(fresh, Family::Network, Kind::Addresses);
        }
    }

    fn read_disks(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
    ) {
        let sys = &self.src.system;
        let need_volumes = has(Kind::DiskUsage)
            || ((has(Kind::DiskIo) || has(Kind::Smart)) && r.disk.volumes.is_empty());
        if need_volumes {
            if let Some(volumes) = current_volumes(&**sys) {
                r.disk.volumes = volumes;
                r.disk.usage_at = Some(now);
                mark(fresh, Family::Disk, Kind::DiskUsage);
            }
        }
        if has(Kind::DiskIo) {
            let disks: BTreeSet<String> = r
                .disk
                .volumes
                .iter()
                .flat_map(|v| v.disks.iter().cloned())
                .collect();
            if let Ok(text) = sys.diskstats() {
                let ours: BTreeMap<String, DiskCounters> = parse_diskstats(&text)
                    .into_iter()
                    .filter(|(n, _)| disks.contains(n))
                    .collect();
                let rates = st.meters.io.update(&ours, now);
                r.disk.per_disk = ours
                    .keys()
                    .map(|d| {
                        let rate = rates.as_ref().and_then(|m| m.get(d));
                        let s = st.meters.io.session.get(d).copied().unwrap_or_default();
                        let io = DiskIo {
                            read: rate.map(|x| x.read),
                            write: rate.map(|x| x.write),
                            session_read: s.read,
                            session_written: s.written,
                        };
                        (d.clone(), io)
                    })
                    .collect();
                r.disk.read = rates.as_ref().map(|m| m.values().map(|x| x.read).sum());
                r.disk.write = rates.as_ref().map(|m| m.values().map(|x| x.write).sum());
                if let (Some(read), Some(write)) = (r.disk.read, r.disk.write) {
                    pushes.push((Series::DiskRead, read));
                    pushes.push((Series::DiskWrite, write));
                }
                mark(fresh, Family::Disk, Kind::DiskIo);
            }
        }
    }

    /// Battery, adapter and peripherals from UPower's cache.
    fn power_now(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        now: Mono,
        battery: bool,
        periph: bool,
        pushes: &mut Pushes,
    ) {
        let mut view = self.src.power.snapshot();
        view.ucsi = self.src.system.ucsi_supplies();
        r.power.upower = true;
        r.power.upower_error = false;
        if battery {
            let b = battery_view(&view);
            if b.present && !st.meters.health_logged {
                let first = view
                    .devices
                    .iter()
                    .find(|d| d.kind == KIND_BATTERY && d.power_supply);
                if let Some(d) = first.filter(|d| !health_is_plausible(d.capacity)) {
                    tracing::info!(
                        "battery health {:.1} % is implausible; hiding it",
                        d.capacity
                    );
                    st.meters.health_logged = true;
                }
            }
            if let Some(c) = b.charge {
                pushes.push((Series::Battery, c));
            }
            r.power.battery_temperature_at = b.temperature.map(|_| now);
            r.power.adapter = adapter_view(&view);
            r.power.battery = b;
            let (w, origin) = system_watts(r.power.domains.as_ref(), &r.power.battery);
            if origin == Some(PowerOrigin::Battery) {
                if let Some(w) = w {
                    pushes.push((Series::Power, w));
                }
                r.power.system_at = Some(now);
            }
            r.power.system_watts = w;
            r.power.system_source = origin;
            r.power.read_at = Some(now);
        }
        if periph {
            r.power.peripherals = Some(peripherals(&view));
        }
    }

    /// UPower sent a signal: read power kinds now (plug, unplug, estimate).
    fn power_changed(&self) {
        let (battery, periph) = {
            let st = self.st.borrow();
            (st.plan.has(Kind::Power), st.plan.has(Kind::Peripherals))
        };
        if !(battery || periph) || !self.src.power.connected() {
            return;
        }
        let now = self.now();
        let mut fresh = Fresh::new();
        {
            let mut st = self.st.borrow_mut();
            let mut r = self.readings.borrow_mut();
            let mut pushes = Pushes::new();
            self.power_now(&mut st, &mut r, now, battery, periph, &mut pushes);
            st.history.push(&pushes);
        }
        if battery {
            mark(&mut fresh, Family::Power, Kind::Power);
        }
        if periph {
            mark(&mut fresh, Family::Power, Kind::Peripherals);
        }
        self.deliver(&fresh, false);
    }

    fn connect_upower(&self, now: Mono) {
        {
            let mut st = self.st.borrow_mut();
            if st.upower_busy || st.upower_retry_at.is_some_and(|t| now < t) {
                return;
            }
            st.upower_busy = true;
        }
        let power = self.src.power.clone();
        let weak = self.me.clone();
        self.spawn(async move {
            let result = power.connect().await;
            if let Some(hub) = weak.upgrade() {
                hub.upower_connected(result);
            }
        });
    }

    fn upower_connected(&self, result: Result<(), SourceError>) {
        let now = self.now();
        {
            let mut st = self.st.borrow_mut();
            st.upower_busy = false;
            st.upower_retry_at = result.is_err().then_some(now + UPOWER_RETRY);
        }
        match result {
            Ok(()) => self.power_changed(),
            Err(e) => {
                self.warn_rarely("upower", &format!("UPower is not available: {e}"));
                let mut r = self.readings.borrow_mut();
                r.power.upower = false;
                r.power.upower_error = true;
                drop(r);
                let mut fresh = Fresh::new();
                mark(&mut fresh, Family::Power, Kind::Power);
                self.deliver(&fresh, false);
            }
        }
    }

    fn read_helper_power(&self) {
        if !self
            .readings
            .borrow()
            .access
            .granted(Capability::SystemPower)
        {
            return;
        }
        {
            let mut st = self.st.borrow_mut();
            if st.helper_busy {
                return;
            }
            st.helper_busy = true;
        }
        let helper = self.src.helper.clone();
        let weak = self.me.clone();
        self.spawn(async move {
            let result = helper.read_power().await;
            if let Some(hub) = weak.upgrade() {
                hub.helper_power(result);
            }
        });
    }

    fn helper_power(&self, result: Result<PowerDomains, SourceError>) {
        self.st.borrow_mut().helper_busy = false;
        match result {
            Ok(domains) => {
                let now = self.now();
                let w = {
                    let mut r = self.readings.borrow_mut();
                    let (w, origin) = system_watts(Some(&domains), &r.power.battery);
                    r.power.domains = Some(domains);
                    r.power.system_watts = w;
                    r.power.system_source = origin;
                    r.power.system_at = Some(now);
                    w
                };
                if let Some(w) = w {
                    self.st.borrow_mut().history.push(&[(Series::Power, w)]);
                }
                let mut fresh = Fresh::new();
                mark(&mut fresh, Family::Power, Kind::SystemPower);
                self.deliver(&fresh, false);
            }
            Err(SourceError::NotAuthorized) => self.lose_grant(Capability::SystemPower),
            Err(e) => self.warn_rarely("helper_power", &format!("cannot read system power: {e}")),
        }
    }

    fn read_smart(&self) {
        let (disks, granted) = {
            let mut st = self.st.borrow_mut();
            if st.smart_busy {
                return;
            }
            st.smart_busy = true;
            let r = self.readings.borrow();
            let disks: BTreeSet<String> = r
                .disk
                .volumes
                .iter()
                .flat_map(|v| v.disks.iter().cloned())
                .collect();
            (disks, r.access.granted(Capability::DiskHealth))
        };
        let (service, helper, weak) = (
            self.src.disks.clone(),
            self.src.helper.clone(),
            self.me.clone(),
        );
        self.spawn(async move {
            let mut out: BTreeMap<String, Option<SmartView>> = BTreeMap::new();
            let mut lost = false;
            for disk in disks {
                let base = service.smart(&disk).await.ok().flatten();
                let extra = if granted && !lost {
                    match helper.read_disk_health(&disk).await {
                        Ok(s) => Some(s),
                        Err(SourceError::NotAuthorized) => {
                            lost = true;
                            None
                        }
                        Err(_) => None,
                    }
                } else {
                    None
                };
                out.insert(disk, merge_smart(base, extra));
            }
            if let Some(hub) = weak.upgrade() {
                hub.smart_done(out, lost);
            }
        });
    }

    fn smart_done(&self, out: BTreeMap<String, Option<SmartView>>, lost: bool) {
        self.st.borrow_mut().smart_busy = false;
        {
            let mut r = self.readings.borrow_mut();
            r.disk.smart_checked = out.keys().cloned().collect();
            r.disk.smart = out.into_iter().filter_map(|(d, s)| Some((d, s?))).collect();
        }
        if lost {
            self.lose_grant(Capability::DiskHealth);
        }
        let mut fresh = Fresh::new();
        mark(&mut fresh, Family::Disk, Kind::Smart);
        self.deliver(&fresh, false);
    }

    /// App rows with display names; CPU/GPU values to 0.1, bytes whole.
    fn items(&self, groups: &[AppGroup], whole: bool) -> Vec<AppItem> {
        groups
            .iter()
            .map(|g| AppItem {
                key: g.key.key(),
                app_id: g.key.app_id().map(str::to_string),
                name: self.app_name(&g.key, &g.comm),
                value: if whole {
                    g.value.round()
                } else {
                    round1(g.value)
                },
            })
            .collect()
    }

    /// The display name of an app key: the desktop file's name of an app
    /// (cached per id), the process name otherwise. `kill_process` names its
    /// rows the same way (Phase 8 §8.2).
    pub(crate) fn app_name(&self, key: &AppKey, comm: &str) -> String {
        match key {
            AppKey::Kernel => gettext("Kernel"),
            AppKey::Exe(c) => c.clone(),
            AppKey::App(id) => {
                let cached = self.names.borrow().get(id).cloned();
                let name = cached.unwrap_or_else(|| {
                    use gio::prelude::AppInfoExt;
                    // gio 0.22 keeps DesktopAppInfo in gio-unix; AppInfo::all()
                    // gives the same names without a new crate. Cached per id.
                    let desktop = format!("{id}.desktop");
                    let n = gio::AppInfo::all()
                        .into_iter()
                        .find(|a| a.id().as_deref() == Some(desktop.as_str()))
                        .map(|a| a.name().to_string());
                    self.names.borrow_mut().insert(id.clone(), n.clone());
                    n
                });
                name.unwrap_or_else(|| comm.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::fake::{FakeSnapshot, FakeSystem};
    use crate::metrics::{ManualTicker, QueueSpawner};
    use serde_json::json;

    struct T {
        fake: Rc<FakeSystem>,
        hub: Rc<MetricsHub>,
        ticker: Rc<ManualTicker>,
        spawner: Rc<QueueSpawner>,
        rx: async_channel::Receiver<Msg>,
    }

    fn setup(patch: Value) -> T {
        let fake = FakeSystem::new(FakeSnapshot::default());
        fake.set(&patch).unwrap();
        let ticker = Rc::new(ManualTicker::default());
        let spawner = Rc::new(QueueSpawner::default());
        let mut src = Sources::fake(&fake);
        src.ticker = ticker.clone();
        src.spawner = spawner.clone();
        let (tx, rx) = async_channel::unbounded();
        let hub = MetricsHub::new(src, tx);
        T {
            fake,
            hub,
            ticker,
            spawner,
            rx,
        }
    }

    impl T {
        /// `(feature, fresh kinds, plan)` of every `_metrics` sent so far.
        fn drain(&self) -> Vec<(&'static str, Vec<String>, bool)> {
            let mut out = Vec::new();
            while let Ok(Msg::Internal {
                feature,
                action,
                args,
            }) = self.rx.try_recv()
            {
                assert_eq!(action, "_metrics");
                let fresh = args["fresh"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|k| k.as_str().unwrap().to_string())
                    .collect();
                out.push((feature, fresh, args["plan"].as_bool().unwrap()));
            }
            out
        }

        fn advance(&self, ms: u64) {
            self.fake.advance(Duration::from_millis(ms));
        }
    }

    fn stat(busy: u64, idle: u64) -> String {
        format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 {busy} 0 0 {idle} 0 0 0 0 0 0\n")
    }

    fn needs(n: &[Need]) -> Needs {
        n.iter().copied().collect()
    }

    #[test]
    fn nothing_is_read_or_scheduled_without_consumers() {
        let t = setup(json!({}));
        for f in Family::ALL {
            t.hub.attach(f);
        }
        t.hub.tick_now();
        assert!(t.hub.plan().is_empty());
        assert_eq!(t.ticker.live_every.get(), 0);
        assert!(t.drain().is_empty());
        let ops: Vec<String> = t.fake.take_calls().into_iter().map(|c| c.op).collect();
        assert!(ops.is_empty(), "{ops:?}");
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Idle);
    }

    #[test]
    fn a_panel_lease_reads_at_once_then_on_its_stride() {
        let t = setup(json!({"proc_stat": stat(100, 100), "uptime": 5122.84}));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Usage]));
        assert_eq!(t.drain(), [("monitor_cpu", vec!["cpu".to_string()], true)]);
        assert_eq!(t.hub.readings().cpu.usage, None); // baseline
        assert_eq!(t.hub.readings().cpu.uptime, Some(5122.84));
        assert_eq!(*t.ticker.periods.borrow(), [Duration::from_secs(2)]);
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Foreground);
        // Nothing is due yet.
        t.hub.tick_now();
        assert!(t.drain().is_empty());
        t.fake.set(&json!({"proc_stat": stat(150, 150)})).unwrap();
        t.advance(2000);
        t.hub.tick_now();
        assert_eq!(t.drain(), [("monitor_cpu", vec!["cpu".to_string()], false)]);
        assert_eq!(t.hub.readings().cpu.usage, Some(0.5));
        assert_eq!(t.hub.seq(Family::Cpu), 1);
        assert_eq!(t.hub.point(Family::Cpu), json!({"cpu": 0.5}));
        let h = t.hub.history_json(Family::Cpu);
        assert_eq!(
            h,
            json!({"seq": 1, "interval": 2, "series": {"cpu": [0.5]}})
        );
    }

    #[test]
    fn leases_expire_and_sampling_stops() {
        let t = setup(json!({"proc_stat": stat(1, 1)}));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Topbar, needs(&[Need::Usage]));
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Background);
        assert!(!t.hub.plan().foreground);
        t.advance(61_000);
        t.hub.tick_now();
        assert!(t.hub.plan().is_empty());
        assert_eq!(t.ticker.live_every.get(), 0);
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Idle);
        assert!(!t.hub.ui_active(Family::Cpu));
    }

    #[test]
    fn unwatch_stops_at_once() {
        let t = setup(json!({"proc_stat": stat(1, 1)}));
        t.hub.attach(Family::Cpu);
        t.hub.watch(
            Family::Cpu,
            Client::Panel,
            needs(&[Need::Usage, Need::Cores]),
        );
        assert!(t.hub.readings().cpu.cores.is_some());
        t.hub.unwatch(Family::Cpu, Client::Panel);
        assert!(t.hub.plan().is_empty());
        assert!(t.hub.readings().cpu.cores.is_none());
    }

    #[test]
    fn the_gpu_waits_900_ms_after_the_panel_opens() {
        let t = setup(json!({
            "gpus": [{"pci": "0000:00:02.0", "card": "card1", "driver": "i915", "boot_vga": true}],
            "drm_clients": [{"pid": 10, "pdev": "0000:00:02.0", "client_id": 19, "engines": {"render": 0}}]
        }));
        t.hub.attach(Family::Gpu);
        t.hub
            .watch(Family::Gpu, Client::Panel, needs(&[Need::Usage]));
        assert_eq!(t.drain(), [("monitor_gpu", vec![], true)]);
        assert!(t.ticker.pending_once().contains(&GPU_DEFER));
        t.advance(900);
        t.hub.tick_now();
        assert_eq!(t.drain(), [("monitor_gpu", vec!["gpu".to_string()], false)]);
        let gpus = t.hub.readings().gpu.gpus.clone();
        assert_eq!(gpus.len(), 1);
        assert!(gpus[0].primary);
        assert_eq!(gpus[0].usage_source, Some(UsageSource::Fdinfo));
    }

    #[test]
    fn detach_forgets_leases_history_and_readings() {
        let t = setup(json!({"proc_stat": stat(100, 100)}));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Usage]));
        t.fake.set(&json!({"proc_stat": stat(200, 100)})).unwrap();
        t.advance(2000);
        t.hub.tick_now();
        assert_eq!(t.hub.seq(Family::Cpu), 1);
        t.hub.detach(Family::Cpu);
        assert!(!t.hub.ui_active(Family::Cpu));
        assert!(t.hub.plan().is_empty());
        assert_eq!(t.hub.readings().cpu.usage, None);
        assert_eq!(
            t.hub.history_json(Family::Cpu)["series"],
            json!({"cpu": []})
        );
    }

    #[test]
    fn alerts_alone_sample_in_the_background_without_a_ui() {
        let t = setup(json!({"proc_stat": stat(1, 1)}));
        t.hub.attach(Family::Cpu);
        t.hub.set_alert_needs(Family::Cpu, needs(&[Need::Usage]));
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Background);
        assert!(!t.hub.ui_active(Family::Cpu));
        assert_eq!(*t.ticker.periods.borrow(), [Duration::from_secs(2)]);
        t.hub.set_alert_needs(Family::Cpu, Needs::new());
        assert!(t.hub.plan().is_empty());
    }

    #[test]
    fn an_interval_change_replans() {
        let t = setup(json!({"proc_stat": stat(1, 1)}));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Usage]));
        let mut p = t.hub.prefs();
        p.interval = 5;
        t.hub.set_prefs(p);
        assert_eq!(
            t.ticker.periods.borrow().last(),
            Some(&Duration::from_secs(5))
        );
    }

    #[test]
    fn upower_connects_on_demand_and_its_signals_read_at_once() {
        let battery = json!({"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2,
            "power_supply": true, "is_present": true, "state": 1, "percentage": 23.0});
        let t = setup(json!({"upower": {"available": true, "devices": [
            {"kind": 1, "power_supply": true, "online": true}, battery]}}));
        t.hub.attach(Family::Power);
        t.spawner.run(); // helper status
        t.hub
            .watch(Family::Power, Client::Panel, needs(&[Need::Battery]));
        assert!(!t.hub.readings().power.upower);
        t.spawner.run(); // UPower connect, then an immediate power read
        assert!(t.hub.readings().power.upower);
        assert_eq!(t.hub.readings().power.battery.charge, Some(0.23));
        t.drain();
        t.fake
            .set(&json!({"upower": {"devices": [{"kind": 1, "power_supply": true, "online": true},
                {"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2, "power_supply": true,
                 "is_present": true, "state": 1, "percentage": 24.0}]}}))
            .unwrap();
        assert_eq!(t.hub.readings().power.battery.charge, Some(0.24));
        assert_eq!(
            t.drain(),
            [("monitor_power", vec!["power".to_string()], false)]
        );
    }

    #[test]
    fn system_power_comes_from_the_helper_once_granted() {
        let t = setup(json!({
            "rapl_present": true,
            "helper": {"installed": true, "caps": {"system_power": {"supported": true, "granted": true}}},
            "helper_power": {"psys": 18.4},
            "upower": {"available": true, "devices": [{"kind": 1, "power_supply": true, "online": true}]}
        }));
        t.hub.attach(Family::Power);
        t.spawner.run();
        assert_eq!(
            t.hub.access(Capability::SystemPower).state,
            ubikit_core::monitor::access::AccessState::Granted
        );
        t.hub
            .watch(Family::Power, Client::Panel, needs(&[Need::Power]));
        assert!(t.hub.plan().has(Kind::SystemPower));
        t.spawner.run();
        assert_eq!(t.hub.readings().power.system_watts, Some(18.4));
        assert_eq!(
            t.hub.readings().power.system_source,
            Some(PowerOrigin::Psys)
        );
        // Revoked elsewhere: the next read is refused and the kind leaves the plan.
        t.fake.apply_op(&json!({"op": "helper", "state": {"caps": {"system_power": {"supported": true, "granted": false}}}})).unwrap();
        t.advance(2000);
        t.hub.tick_now();
        t.spawner.run();
        assert_eq!(
            t.hub.access(Capability::SystemPower).state,
            ubikit_core::monitor::access::AccessState::NeedsPermission
        );
        assert!(!t.hub.plan().has(Kind::SystemPower));
        assert_eq!(t.hub.readings().power.system_watts, None);
    }

    #[test]
    fn a_failed_helper_read_does_not_block_the_next_one() {
        // A helper call that times out fails like this one; the busy flag
        // must clear so the next tick asks again.
        let t = setup(json!({
            "rapl_present": true,
            "helper": {"installed": true, "caps": {"system_power": {"supported": true, "granted": true}}},
            "upower": {"available": true, "devices": [{"kind": 1, "power_supply": true, "online": true}]}
        }));
        t.hub.attach(Family::Power);
        t.spawner.run();
        t.hub
            .watch(Family::Power, Client::Panel, needs(&[Need::Power]));
        t.spawner.run();
        let reads = |t: &T| {
            t.fake
                .take_calls()
                .iter()
                .filter(|c| c.op == "helper_read_power")
                .count()
        };
        assert_eq!(reads(&t), 1);
        assert_eq!(t.hub.readings().power.system_watts, None);
        t.advance(2000);
        t.hub.tick_now();
        t.spawner.run();
        assert_eq!(reads(&t), 1);
    }

    #[test]
    fn the_helper_connection_is_released_when_no_reading_needs_it() {
        let t = setup(json!({
            "rapl_present": true,
            "helper": {"installed": true, "caps": {"system_power": {"supported": true, "granted": true}}},
            "helper_power": {"psys": 18.4},
            "upower": {"available": true, "devices": [{"kind": 1, "power_supply": true, "online": true}]}
        }));
        t.hub.attach(Family::Power);
        t.spawner.run();
        t.hub
            .watch(Family::Power, Client::Panel, needs(&[Need::Power]));
        t.spawner.run();
        assert_eq!(t.hub.readings().power.system_watts, Some(18.4));
        t.hub.unwatch(Family::Power, Client::Panel);
        t.fake.take_calls();
        t.ticker.fire_once(RELEASE_DELAY);
        let ops: Vec<String> = t.fake.take_calls().into_iter().map(|c| c.op).collect();
        assert!(ops.contains(&"helper_release".to_string()), "{ops:?}");
        assert!(ops.contains(&"upower_disconnect".to_string()), "{ops:?}");
    }

    #[test]
    fn one_process_scan_serves_every_apps_list_of_a_tick() {
        let t = setup(json!({"proc_stat": stat(100, 100)}));
        t.hub.attach(Family::Cpu);
        t.hub.attach(Family::Memory);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Apps]));
        t.hub
            .watch(Family::Memory, Client::Panel, needs(&[Need::Apps]));
        t.fake.take_scans();
        t.fake.take_releases();
        // CPU apps every 2 s, memory apps every 8 s: both are due here.
        t.advance(8000);
        t.hub.tick_now();
        let both = ProcWant {
            cpu: true,
            memory: true,
        };
        assert_eq!(t.fake.take_scans(), [both]);
        t.advance(2000);
        t.hub.tick_now();
        let cpu = ProcWant {
            cpu: true,
            memory: false,
        };
        assert_eq!(t.fake.take_scans(), [cpu]);
        // The process table goes when the last apps list does.
        t.hub.unwatch(Family::Cpu, Client::Panel);
        assert_eq!(t.fake.take_releases(), 0);
        t.hub.unwatch(Family::Memory, Client::Panel);
        assert_eq!(t.fake.take_releases(), 1);
    }

    #[test]
    fn thermal_zones_are_read_only_without_a_cpu_hwmon() {
        let t = setup(json!({
            "hwmons": [{"name": "coretemp", "temps": [{"label": "Core 0", "celsius": 54.0}]}],
            "thermal_zones": [["x86_pkg_temp", 60.0]]
        }));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Temperature]));
        assert_eq!(t.hub.readings().cpu.temperature, Some(54.0));
        let ops: Vec<String> = t.fake.take_calls().into_iter().map(|c| c.op).collect();
        assert!(!ops.contains(&"thermal_zones".to_string()), "{ops:?}");

        let t = setup(json!({"thermal_zones": [["acpitz", 40.0], ["x86_pkg_temp", 60.0]]}));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Temperature]));
        assert_eq!(t.hub.readings().cpu.temperature, Some(60.0));
    }

    #[test]
    fn cpu_and_gpu_temperature_share_one_hwmon_read() {
        let t = setup(json!({
            "hwmons": [{"name": "coretemp", "temps": [{"label": "Core 0", "celsius": 54.0}]}]
        }));
        t.hub.attach(Family::Cpu);
        t.hub.attach(Family::Gpu);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Temperature]));
        t.hub
            .watch(Family::Gpu, Client::Panel, needs(&[Need::Temperature]));
        t.fake.take_calls();
        t.advance(2000);
        t.hub.tick_now();
        let ops: Vec<String> = t.fake.take_calls().into_iter().map(|c| c.op).collect();
        assert_eq!(ops.iter().filter(|o| *o == "hwmons").count(), 1, "{ops:?}");
        assert_eq!(t.hub.readings().cpu.temperature, Some(54.0));
    }

    #[test]
    fn helper_free_prechecks_decide_availability() {
        let t = setup(json!({"rapl_present": false, "smartctl_present": true}));
        t.hub.attach(Family::Power);
        t.hub.attach(Family::Disk);
        t.spawner.run();
        use ubikit_core::monitor::access::AccessState;
        assert_eq!(
            t.hub.access(Capability::SystemPower).state,
            AccessState::Unavailable
        );
        assert_eq!(
            t.hub.access(Capability::DiskHealth).state,
            AccessState::NeedsPermission
        );
        t.hub.set_access_pending(Capability::DiskHealth, true);
        assert_eq!(
            t.hub.access(Capability::DiskHealth).state,
            AccessState::Pending
        );
        // Stopped while the dialog was open: the answer will never arrive.
        t.hub.detach(Family::Disk);
        t.hub.attach(Family::Disk);
        assert_eq!(
            t.hub.access(Capability::DiskHealth).state,
            AccessState::NeedsPermission
        );
    }

    fn amd(busy: f64) -> Value {
        json!({"gpus": [{"pci": "0000:03:00.0", "card": "card0", "driver": "amdgpu",
            "boot_vga": true, "amd_busy": busy}]})
    }

    #[test]
    fn the_gpu_smoother_starts_over_after_a_plan_gap() {
        let t = setup(amd(80.0));
        t.hub.attach(Family::Gpu);
        t.hub
            .watch(Family::Gpu, Client::Panel, needs(&[Need::Usage]));
        t.advance(900);
        t.hub.tick_now();
        assert_eq!(t.hub.readings().gpu.usage, Some(0.8));
        t.hub.unwatch(Family::Gpu, Client::Panel);
        assert_eq!(t.hub.readings().gpu.usage, None);
        t.advance(60_000);
        t.fake.set(&amd(10.0)).unwrap();
        t.hub
            .watch(Family::Gpu, Client::Panel, needs(&[Need::Usage]));
        t.advance(900);
        t.hub.tick_now();
        // The first sample of a new session is raw (§4.2), not smoothed
        // against the previous session's 80 %.
        assert_eq!(t.hub.readings().gpu.usage, Some(0.1));
    }

    #[test]
    fn nvidia_smi_follows_the_sampling_interval() {
        let t = setup(
            json!({"nvidia_available": true, "gpus": [{"pci": "0000:01:00.0",
            "card": "card1", "driver": "nvidia", "boot_vga": true}]}),
        );
        let nvidia = |t: &T| -> Vec<Value> {
            t.fake
                .take_calls()
                .into_iter()
                .filter(|c| c.op == "nvidia")
                .map(|c| c.detail)
                .collect()
        };
        t.hub.attach(Family::Gpu);
        let set_interval = |i: u32| {
            let mut p = t.hub.prefs();
            p.interval = i;
            t.hub.set_prefs(p);
        };
        // Off: an interval change starts nothing.
        set_interval(5);
        assert!(nvidia(&t).is_empty());
        t.hub
            .watch(Family::Gpu, Client::Panel, needs(&[Need::Usage]));
        assert_eq!(nvidia(&t), [json!({"on": true, "interval_ms": 5000})]);
        set_interval(1);
        assert_eq!(nvidia(&t), [json!({"on": true, "interval_ms": 1000})]);
        t.hub.unwatch(Family::Gpu, Client::Panel);
        assert_eq!(nvidia(&t), [json!({"on": false, "interval_ms": 1000})]);
    }
}

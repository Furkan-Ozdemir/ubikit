// SPDX-License-Identifier: GPL-3.0-or-later
//! Where system readings come from (spec §6.3) and what the hub keeps of
//! them. Everything runs on the main thread; slow work is async and never
//! awaited by the runtime.

pub mod fake;
pub mod helper;
pub mod http;
pub mod hub;
pub mod leases;
pub mod notify;
pub mod nvidia;
pub mod procfs;
pub mod speed;
pub mod sysbus;
pub mod udisks;
pub mod upower;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ubikit_core::monitor::access::{access_for, Access, Capability, HelperStatus, Reason};
use ubikit_core::monitor::cpu::CoreGroup;
use ubikit_core::monitor::disk::{BlockInfo, FsStat, SmartView, VolumeView};
use ubikit_core::monitor::gpu::{DrmClientSample, GpuInfo, GpuView, NvidiaReading};
use ubikit_core::monitor::http::HttpError;
use ubikit_core::monitor::memory::{MemoryView, Pressure};
use ubikit_core::monitor::network::{Address, IfaceInfo};
use ubikit_core::monitor::power::{
    AdapterView, BatteryView, Peripheral, PowerDomains, PowerOrigin, PowerView, UcsiReading,
};
use ubikit_core::monitor::procs::{AppItem, ProcSample};
use ubikit_core::monitor::thermal::HwmonReading;
use ubikit_core::monitor::usb::{UsbDevice, UsbView};
use ubikit_core::monitor::Mono;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SourceError {
    #[error("not found")]
    NotFound,
    #[error("permission denied")]
    Denied,
    #[error("not authorized")]
    NotAuthorized,
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("{0}")]
    Failed(String),
}

impl From<std::io::Error> for SourceError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::NotFound => SourceError::NotFound,
            std::io::ErrorKind::PermissionDenied => SourceError::Denied,
            _ => SourceError::Failed(e.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum GrantError {
    #[error("the administrator helper is not installed")]
    Missing,
    #[error("authorization was denied")]
    Denied,
    #[error("authorization was cancelled")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}

/// CLOCK_MONOTONIC plus a sleep that the fake clock can skip.
pub trait Clock {
    fn now(&self) -> Mono;
    fn sleep(&self, d: Duration) -> LocalBoxFuture<'static, ()>;
}

pub struct MonotonicClock {
    origin: Instant,
}

impl MonotonicClock {
    pub fn new() -> Self {
        MonotonicClock {
            origin: Instant::now(),
        }
    }
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for MonotonicClock {
    fn now(&self) -> Mono {
        self.origin.elapsed()
    }

    fn sleep(&self, d: Duration) -> LocalBoxFuture<'static, ()> {
        Box::pin(glib::timeout_future(d))
    }
}

/// What a process scan must read besides pid, ppid, uid, comm and cgroup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcWant {
    /// utime + stime from `stat`.
    pub cpu: bool,
    /// RSS for all, PSS for the user's own top 30 by RSS.
    pub memory: bool,
}

/// One of the user's own processes holding a socket (`/proc/<pid>/fd/*` →
/// `socket:[inode]`; Phase 8 §7.2).
#[cfg_attr(not(test), allow(dead_code))] // used by Task 12
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocketOwner {
    pub inode: u64,
    pub pid: u32,
    pub start: u64,
    pub comm: String,
}

/// Fast synchronous procfs/sysfs reads (spec §6.3). Text methods return the
/// raw file so the core parsers are the only parsers.
pub trait SystemSource {
    fn proc_stat(&self) -> Result<String, SourceError>;
    fn uptime(&self) -> Option<f64>;
    fn meminfo(&self) -> Result<String, SourceError>;
    fn psi_memory(&self) -> Option<String>;
    /// Sum of zram `compr_data_size`, bytes.
    fn zram_compressed(&self) -> Option<u64>;
    fn zswap_enabled(&self) -> bool;
    /// Hwmon readings; a runtime-suspended GPU is marked `asleep` unread.
    fn hwmons(&self) -> Vec<HwmonReading>;
    /// `(type, °C)` of /sys/class/thermal/thermal_zone*.
    fn thermal_zones(&self) -> Vec<(String, f64)>;
    /// `/sys/devices/cpu_core/cpus` and `cpu_atom/cpus`.
    fn cpu_topology(&self) -> (Option<String>, Option<String>);
    fn gpus(&self) -> Vec<GpuInfo>;
    fn nvidia(&self) -> Vec<NvidiaReading>;
    fn nvidia_available(&self) -> bool;
    /// Starts or stops the nvidia-smi stream (no-op without the tool).
    fn set_nvidia_active(&self, on: bool, interval_ms: u32);
    /// fdinfo of the user's own DRM clients.
    fn drm_clients(&self) -> Vec<DrmClientSample>;
    fn net_dev(&self) -> Result<String, SourceError>;
    fn interfaces(&self) -> Vec<IfaceInfo>;
    fn mountinfo(&self) -> Result<String, SourceError>;
    fn statvfs(&self, mount: &str) -> Result<FsStat, SourceError>;
    fn block_devices(&self) -> Vec<BlockInfo>;
    fn diskstats(&self) -> Result<String, SourceError>;
    fn processes(&self, want: ProcWant) -> Vec<ProcSample>;
    /// No apps list is planned: whatever `processes` keeps between scans
    /// (held files, per-process identity) can go.
    fn release_processes(&self) {}
    fn usb_devices(&self) -> Vec<UsbView>;
    fn ucsi_supplies(&self) -> Vec<UcsiReading>;
    /// A `psys` or `package-*` powercap zone exists (names are world-readable).
    fn rapl_present(&self) -> bool;
    fn smartctl_present(&self) -> bool;
    fn ncpu(&self) -> usize;
    fn clk_tck(&self) -> u64;
    /// The raw `/proc/net/{tcp,tcp6,udp,udp6}` table (Phase 8 §7.2).
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn proc_net(&self, proto: ubikit_core::sockets::Proto) -> Result<String, SourceError>;
    /// Every `socket:[N]` fd of the processes whose uid is ours, one entry
    /// per (inode, pid); other users' fds are never read.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn own_socket_inodes(&self) -> Vec<SocketOwner>;
    /// `/proc/<pid>/exe` of one of the user's own processes (else `None`).
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn exe_path(&self, pid: u32) -> Option<PathBuf>;
    /// `argv[0]` of one of the user's own processes (else `None`).
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn cmdline_first(&self, pid: u32) -> Option<String>;
}

/// UPower (system bus), cached and kept current by its signals.
#[async_trait(?Send)]
pub trait PowerSource {
    async fn connect(&self) -> Result<(), SourceError>;
    fn disconnect(&self);
    fn connected(&self) -> bool;
    /// Devices and the display device; `ucsi` stays empty here.
    fn snapshot(&self) -> PowerView;
    /// Called after a device property changed or a device came or went.
    fn set_listener(&self, on_change: Box<dyn Fn()>);
}

/// UDisks2 (system bus).
#[async_trait(?Send)]
pub trait DiskService {
    /// SMART of a whole disk (`sdb`, `nvme0n1`); `Ok(None)` when it has none.
    async fn smart(&self, disk: &str) -> Result<Option<SmartView>, SourceError>;
    /// Unmounts every file system of the drive behind `device`
    /// (`/dev/sdc1`), then `Drive.Eject`, falling back to `PowerOff`.
    async fn eject(&self, device: &str) -> Result<(), SourceError>;
    /// Drops the system bus connection until the next call.
    fn release(&self);
}

/// The privileged helper (§9).
#[async_trait(?Send)]
pub trait PrivilegedSource {
    async fn status(&self) -> HelperStatus;
    /// Interactive polkit check, at most 120 s.
    async fn grant(&self, cap: Capability) -> Result<(), GrantError>;
    async fn revoke(&self, cap: Capability) -> Result<(), SourceError>;
    async fn read_power(&self) -> Result<PowerDomains, SourceError>;
    async fn read_disk_health(&self, disk: &str) -> Result<SmartView, SourceError>;
    /// Drops the system bus connection kept for reads; the next call opens one.
    fn release(&self);
}

/// One TLS connection of the speed test.
#[async_trait(?Send)]
pub trait HttpConn {
    async fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError>;
    /// 0 = the peer closed the connection.
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError>;
    /// Bytes still in the kernel send queue (TIOCOUTQ).
    fn unsent(&self) -> u64;
    async fn close(&mut self);
}

#[async_trait(?Send)]
pub trait SpeedTransport {
    async fn connect(&self, host: &str, port: u16) -> Result<Box<dyn HttpConn>, HttpError>;
}

#[async_trait(?Send)]
pub trait Notifier {
    async fn notify(&self, title: &str, body: &str) -> Result<(), String>;
}

/// Cancels its timer when dropped.
pub struct TickHandle(Option<Box<dyn FnOnce()>>);

impl TickHandle {
    pub fn none() -> TickHandle {
        TickHandle(None)
    }

    pub fn new(cancel: impl FnOnce() + 'static) -> TickHandle {
        TickHandle(Some(Box::new(cancel)))
    }
}

impl Drop for TickHandle {
    fn drop(&mut self) {
        if let Some(cancel) = self.0.take() {
            cancel();
        }
    }
}

/// The hub's timers. `every` uses whole seconds (D27: the kernel batches
/// wake-ups of `timeout_add_seconds`).
pub trait Ticker {
    fn every(&self, period: Duration, f: Box<dyn Fn()>) -> TickHandle;
    fn once(&self, after: Duration, f: Box<dyn FnOnce()>) -> TickHandle;
}

pub struct GlibTicker;

impl Ticker for GlibTicker {
    fn every(&self, period: Duration, f: Box<dyn Fn()>) -> TickHandle {
        let secs = period.as_secs().clamp(1, u64::from(u32::MAX)) as u32;
        let id = glib::timeout_add_seconds_local(secs, move || {
            f();
            glib::ControlFlow::Continue
        });
        TickHandle::new(move || id.remove())
    }

    fn once(&self, after: Duration, f: Box<dyn FnOnce()>) -> TickHandle {
        let fired = Rc::new(std::cell::Cell::new(false));
        let mark = fired.clone();
        let id = glib::timeout_add_local_once(after, move || {
            mark.set(true);
            f();
        });
        TickHandle::new(move || {
            if !fired.get() {
                id.remove();
            }
        })
    }
}

/// Fake mode (D39): no timers at all; tests tick with `sys_tick`.
pub struct NullTicker;

impl Ticker for NullTicker {
    fn every(&self, _period: Duration, _f: Box<dyn Fn()>) -> TickHandle {
        TickHandle::none()
    }

    fn once(&self, _after: Duration, _f: Box<dyn FnOnce()>) -> TickHandle {
        TickHandle::none()
    }
}

#[cfg(test)]
type PendingOnce = Vec<(Duration, Box<dyn FnOnce()>)>;

/// Records timers so unit tests can inspect and fire them.
#[cfg(test)]
#[derive(Default)]
pub struct ManualTicker {
    pub periods: std::cell::RefCell<Vec<Duration>>,
    pub live_every: Rc<std::cell::Cell<usize>>,
    once: std::cell::RefCell<PendingOnce>,
}

#[cfg(test)]
impl ManualTicker {
    pub fn pending_once(&self) -> Vec<Duration> {
        self.once.borrow().iter().map(|(d, _)| *d).collect()
    }

    /// Runs (and forgets) every pending one-shot timer set for `after`.
    pub fn fire_once(&self, after: Duration) {
        let due: PendingOnce = {
            let mut once = self.once.borrow_mut();
            let (due, rest) = once.drain(..).partition(|(d, _)| *d == after);
            *once = rest;
            due
        };
        for (_, f) in due {
            f();
        }
    }
}

#[cfg(test)]
impl Ticker for ManualTicker {
    fn every(&self, period: Duration, _f: Box<dyn Fn()>) -> TickHandle {
        self.periods.borrow_mut().push(period);
        self.live_every.set(self.live_every.get() + 1);
        let live = self.live_every.clone();
        TickHandle::new(move || live.set(live.get() - 1))
    }

    fn once(&self, after: Duration, f: Box<dyn FnOnce()>) -> TickHandle {
        self.once.borrow_mut().push((after, f));
        TickHandle::none()
    }
}

/// Runs async work (UPower connect, helper calls, SMART, speed test,
/// eject) without the runtime awaiting it (D26).
pub trait Spawner {
    fn spawn(&self, fut: LocalBoxFuture<'static, ()>);
}

pub struct GlibSpawner;

impl Spawner for GlibSpawner {
    fn spawn(&self, fut: LocalBoxFuture<'static, ()>) {
        glib::spawn_future_local(fut);
    }
}

/// Queues futures; unit tests run them with `run()` (fakes never pend).
#[cfg(test)]
#[derive(Default)]
pub struct QueueSpawner {
    queue: std::cell::RefCell<std::collections::VecDeque<LocalBoxFuture<'static, ()>>>,
}

#[cfg(test)]
impl QueueSpawner {
    /// Runs queued futures, including ones they queue, until none is left.
    pub fn run(&self) {
        loop {
            let next = self.queue.borrow_mut().pop_front();
            match next {
                Some(fut) => futures_executor::block_on(fut),
                None => break,
            }
        }
    }
}

#[cfg(test)]
impl Spawner for QueueSpawner {
    fn spawn(&self, fut: LocalBoxFuture<'static, ()>) {
        self.queue.borrow_mut().push_back(fut);
    }
}

/// Every source the hub and the features use.
#[derive(Clone)]
pub struct Sources {
    pub clock: Rc<dyn Clock>,
    pub system: Rc<dyn SystemSource>,
    pub power: Rc<dyn PowerSource>,
    pub disks: Rc<dyn DiskService>,
    pub helper: Rc<dyn PrivilegedSource>,
    pub speed: Rc<dyn SpeedTransport>,
    pub notifier: Rc<dyn Notifier>,
    pub ticker: Rc<dyn Ticker>,
    pub spawner: Rc<dyn Spawner>,
}

/// An `apps` list (§7.1): `measuring` until the first difference exists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppsReading {
    pub measuring: bool,
    pub items: Vec<AppItem>,
}

impl AppsReading {
    pub fn to_json(&self) -> Value {
        json!({ "measuring": self.measuring, "items": self.items })
    }
}

#[derive(Clone, Debug, Default)]
pub struct CpuReadings {
    pub usage: Option<f64>,
    /// When `usage` was really read (alerts ignore carried values).
    pub usage_at: Option<Mono>,
    pub temperature: Option<f64>,
    pub temperature_at: Option<Mono>,
    pub uptime: Option<f64>,
    pub groups: Vec<CoreGroup>,
    /// Ordered group by group (performance cores first on hybrid CPUs).
    pub cores: Option<Vec<Option<f64>>>,
    pub apps: Option<AppsReading>,
}

#[derive(Clone, Debug, Default)]
pub struct GpuReadings {
    /// Primary GPU, smoothed.
    pub usage: Option<f64>,
    /// Hottest awake GPU.
    pub temperature: Option<f64>,
    pub temperature_at: Option<Mono>,
    pub gpus: Vec<GpuView>,
    pub apps: Option<AppsReading>,
    /// PCI address of a GPU whose driver reports no usage (nouveau).
    pub no_usage_subject: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct MemoryReadings {
    pub view: Option<MemoryView>,
    pub pressure: Option<Pressure>,
    pub read_at: Option<Mono>,
    pub apps: Option<AppsReading>,
}

#[derive(Clone, Debug, Default)]
pub struct NetworkReadings {
    /// B/s; `None` = "Measuring…".
    pub down: Option<f64>,
    pub up: Option<f64>,
    pub session_down: u64,
    pub session_up: u64,
    pub addresses: Option<Vec<Address>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiskIo {
    pub read: Option<f64>,
    pub write: Option<f64>,
    pub session_read: u64,
    pub session_written: u64,
}

#[derive(Clone, Debug, Default)]
pub struct DiskReadings {
    pub volumes: Vec<VolumeView>,
    pub usage_at: Option<Mono>,
    /// Sum over the unique physical disks of the listed volumes.
    pub read: Option<f64>,
    pub write: Option<f64>,
    /// Physical disk → activity.
    pub per_disk: BTreeMap<String, DiskIo>,
    /// Physical disk → merged SMART summary.
    pub smart: BTreeMap<String, SmartView>,
    /// Disks whose SMART was asked at least once (absent = "unavailable").
    pub smart_checked: BTreeSet<String>,
}

impl DiskReadings {
    /// A volume's activity: the sum of its physical disks.
    pub fn volume_io(&self, v: &VolumeView) -> DiskIo {
        fn add(a: Option<f64>, b: Option<f64>) -> Option<f64> {
            match (a, b) {
                (None, None) => None,
                _ => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
            }
        }
        let mut io = DiskIo::default();
        for x in v.disks.iter().filter_map(|d| self.per_disk.get(d)) {
            io.read = add(io.read, x.read);
            io.write = add(io.write, x.write);
            io.session_read += x.session_read;
            io.session_written += x.session_written;
        }
        io
    }

    /// SMART of the volume's first physical disk.
    pub fn volume_smart(&self, v: &VolumeView) -> Option<&SmartView> {
        v.disks.first().and_then(|d| self.smart.get(d))
    }
}

#[derive(Clone, Debug, Default)]
pub struct PowerReadings {
    /// UPower answered.
    pub upower: bool,
    /// The last connection attempt failed (`"upower": "unavailable"`).
    pub upower_error: bool,
    pub battery: BatteryView,
    pub battery_temperature_at: Option<Mono>,
    pub adapter: AdapterView,
    pub system_watts: Option<f64>,
    pub system_source: Option<PowerOrigin>,
    pub system_at: Option<Mono>,
    /// The helper's last power domains (kept between its reads).
    pub domains: Option<PowerDomains>,
    pub peripherals: Option<Vec<Peripheral>>,
    pub energy_apps: Option<AppsReading>,
    pub read_at: Option<Mono>,
}

#[derive(Clone, Debug, Default)]
pub struct UsbReadings {
    pub devices: Option<Vec<UsbDevice>>,
}

/// Helper status, open dialogs and the helper-free pre-checks.
#[derive(Clone, Debug, Default)]
pub struct AccessView {
    pub helper: HelperStatus,
    pub pending: BTreeSet<Capability>,
    pub precheck: BTreeMap<Capability, Result<(), Reason>>,
}

impl AccessView {
    pub fn access(&self, cap: Capability) -> Access {
        let precheck = self.precheck.get(&cap).cloned().unwrap_or(Ok(()));
        access_for(cap, &self.helper, precheck, self.pending.contains(&cap))
    }

    pub fn granted(&self, cap: Capability) -> bool {
        self.helper
            .caps
            .get(&cap)
            .is_some_and(|c| c.supported && c.granted)
            && self.helper.state == ubikit_core::monitor::access::HelperState::Installed
    }
}

/// The last fresh or carried value of everything the hub reads.
#[derive(Clone, Debug, Default)]
pub struct Readings {
    pub cpu: CpuReadings,
    pub gpu: GpuReadings,
    pub memory: MemoryReadings,
    pub network: NetworkReadings,
    pub disk: DiskReadings,
    pub power: PowerReadings,
    pub usb: UsbReadings,
    pub access: AccessView,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ubikit_core::monitor::access::{CapStatus, HelperState};

    #[test]
    fn granted_needs_an_installed_helper_and_the_capability() {
        let mut a = AccessView::default();
        assert!(!a.granted(Capability::SystemPower));
        a.helper.state = HelperState::Installed;
        a.helper.caps.insert(
            Capability::SystemPower,
            CapStatus {
                supported: true,
                granted: true,
                reason: None,
            },
        );
        assert!(a.granted(Capability::SystemPower));
        a.pending.insert(Capability::SystemPower);
        assert_eq!(
            a.access(Capability::SystemPower).state,
            ubikit_core::monitor::access::AccessState::Pending
        );
    }

    #[test]
    fn volume_io_sums_its_disks() {
        let mut d = DiskReadings::default();
        d.per_disk.insert(
            "sda".into(),
            DiskIo {
                read: Some(10.0),
                write: Some(1.0),
                session_read: 5,
                session_written: 6,
            },
        );
        d.per_disk.insert(
            "sdb".into(),
            DiskIo {
                read: Some(2.0),
                write: None,
                session_read: 1,
                session_written: 1,
            },
        );
        let v = VolumeView {
            id: "/dev/md0".into(),
            name: "Data".into(),
            mount: "/data".into(),
            fs: None,
            internal: true,
            ejectable: false,
            total: 1,
            used: 0,
            available: 1,
            disks: vec!["sda".into(), "sdb".into()],
            uuid: None,
        };
        let io = d.volume_io(&v);
        assert_eq!(
            (io.read, io.write, io.session_read),
            (Some(12.0), Some(1.0), 6)
        );
    }
}

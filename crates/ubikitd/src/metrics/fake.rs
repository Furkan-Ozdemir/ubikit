// SPDX-License-Identifier: GPL-3.0-or-later
//! Every system source as one JSON-driven fake (spec §7.9, D39), with a
//! manual monotonic clock. Text fields hold real file formats so the real
//! parsers run in tests too. Selected with UBIKIT_SYSTEM_SOURCE=fake.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ubikit_core::monitor::access::{
    CapStatus, Capability, HelperState, HelperStatus, HELPER_VERSION,
};
use ubikit_core::monitor::disk::{BlockInfo, FsStat, SmartView};
use ubikit_core::monitor::gpu::{DrmClientSample, GpuInfo, NvidiaReading};
use ubikit_core::monitor::http::HttpError;
use ubikit_core::monitor::network::IfaceInfo;
use ubikit_core::monitor::power::{PowerDomains, PowerView, UcsiReading, UpDevice};
use ubikit_core::monitor::procs::ProcSample;
use ubikit_core::monitor::thermal::HwmonReading;
use ubikit_core::monitor::usb::UsbView;
use ubikit_core::monitor::Mono;
use ubikit_core::sockets::Proto;

use super::{
    Clock, DiskService, GlibSpawner, GrantError, HttpConn, Notifier, NullTicker, PowerSource,
    PrivilegedSource, ProcWant, SocketOwner, SourceError, Sources, SpeedTransport, SystemSource,
};
use crate::desktop::fake::FakeDesktop;
use crate::desktop::Sig;

/// Testing ops this fake handles; `sys_tick` is handled by the app (it
/// needs the hub).
pub const SYSTEM_OPS: &[&str] = &[
    "sys_set",
    "sys_advance",
    "speed_script",
    "notify_fail",
    "helper",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeUpower {
    pub available: bool,
    pub devices: Vec<UpDevice>,
    pub display: Option<UpDevice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeUdisks {
    pub available: bool,
    /// Whole disk → SMART.
    pub smart: BTreeMap<String, SmartView>,
    /// Device → error text Eject returns.
    pub eject_fail: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeHelper {
    pub installed: bool,
    pub version: u32,
    pub caps: BTreeMap<String, CapStatus>,
    /// `ok`, `denied` or `cancelled`.
    pub grant_result: String,
}

impl Default for FakeHelper {
    fn default() -> Self {
        FakeHelper {
            installed: false,
            version: HELPER_VERSION,
            caps: BTreeMap::new(),
            grant_result: "ok".into(),
        }
    }
}

/// Missing text = the file does not exist / cannot be read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeSnapshot {
    pub proc_stat: Option<String>,
    pub uptime: Option<f64>,
    pub meminfo: Option<String>,
    pub psi_memory: Option<String>,
    pub zram: Option<u64>,
    pub zswap_enabled: bool,
    pub hwmons: Vec<HwmonReading>,
    pub thermal_zones: Vec<(String, f64)>,
    pub cpu_core_list: Option<String>,
    pub cpu_atom_list: Option<String>,
    pub gpus: Vec<GpuInfo>,
    pub drm_clients: Vec<DrmClientSample>,
    pub nvidia: Vec<NvidiaReading>,
    pub nvidia_available: bool,
    pub net_dev: Option<String>,
    pub interfaces: Vec<IfaceInfo>,
    pub mountinfo: Option<String>,
    pub statvfs: BTreeMap<String, FsStat>,
    pub block_devices: Vec<BlockInfo>,
    pub diskstats: Option<String>,
    pub processes: Vec<ProcSample>,
    pub usb: Vec<UsbView>,
    pub ucsi: Vec<UcsiReading>,
    pub upower: FakeUpower,
    pub udisks: FakeUdisks,
    pub helper: FakeHelper,
    pub helper_power: Option<PowerDomains>,
    pub helper_smart: BTreeMap<String, SmartView>,
    pub rapl_present: bool,
    pub smartctl_present: bool,
    pub ncpu: usize,
    pub clk_tck: u64,
    pub uid: u32,
    /// `/proc/net` tables and the user's own socket fds (`desk_sockets`).
    pub sockets: FakeSockets,
    /// `/proc/<pid>/exe` and `argv[0]` by pid (`desk_procs`).
    pub exe: BTreeMap<u32, String>,
    pub cmdline0: BTreeMap<u32, String>,
}

/// What `desk_sockets` sets (Phase 8 §15.8): the raw tables and
/// `inode → (pid, start, comm)` of the user's own sockets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeSockets {
    pub tcp: Option<String>,
    pub tcp6: Option<String>,
    pub udp: Option<String>,
    pub udp6: Option<String>,
    pub own: BTreeMap<u64, (u32, u64, String)>,
}

impl FakeSockets {
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn table(&self, proto: Proto) -> &Option<String> {
        match proto {
            Proto::Tcp => &self.tcp,
            Proto::Tcp6 => &self.tcp6,
            Proto::Udp => &self.udp,
            Proto::Udp6 => &self.udp6,
        }
    }
}

/// One `desk_procs` row.
#[derive(Deserialize)]
struct FakeProcRow {
    pid: u32,
    #[serde(default)]
    start: Option<u64>,
    #[serde(default)]
    ppid: u32,
    #[serde(default)]
    uid: u32,
    #[serde(default)]
    comm: String,
    #[serde(default)]
    cgroup: Option<String>,
    #[serde(default)]
    rss: Option<u64>,
    #[serde(default)]
    ticks: Option<u64>,
    /// `stat` field 3; `"Z"` makes a zombie.
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    exe: Option<String>,
    #[serde(default)]
    cmdline0: Option<String>,
}

impl Default for FakeSnapshot {
    fn default() -> Self {
        FakeSnapshot {
            proc_stat: None,
            uptime: None,
            meminfo: None,
            psi_memory: None,
            zram: None,
            zswap_enabled: false,
            hwmons: Vec::new(),
            thermal_zones: Vec::new(),
            cpu_core_list: None,
            cpu_atom_list: None,
            gpus: Vec::new(),
            drm_clients: Vec::new(),
            nvidia: Vec::new(),
            nvidia_available: false,
            net_dev: None,
            interfaces: Vec::new(),
            mountinfo: None,
            statvfs: BTreeMap::new(),
            block_devices: Vec::new(),
            diskstats: None,
            processes: Vec::new(),
            usb: Vec::new(),
            ucsi: Vec::new(),
            upower: FakeUpower::default(),
            udisks: FakeUdisks::default(),
            helper: FakeHelper::default(),
            helper_power: None,
            helper_smart: BTreeMap::new(),
            rapl_present: false,
            smartctl_present: false,
            ncpu: 12,
            clk_tck: 100,
            uid: 1000,
            sockets: FakeSockets::default(),
            exe: BTreeMap::new(),
            cmdline0: BTreeMap::new(),
        }
    }
}

/// One call the features or the hub made.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FakeCall {
    pub op: String,
    pub detail: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedStep {
    pub path: String,
    /// 0 = 200.
    pub status: u16,
    /// GET body length.
    pub bytes: u64,
    /// GET: time to the first byte when `bytes` is 0, else to deliver the
    /// whole body. POST: time to accept all `Content-Length` bytes.
    pub ms: u64,
    /// `timeout`, `tls`, `io`, `reset`: the response read fails.
    pub error: Option<String>,
}

/// RFC 7386 JSON merge patch.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = json!({});
    }
    let map = target.as_object_mut().expect("just made an object");
    for (k, v) in patch {
        if v.is_null() {
            map.remove(k);
        } else {
            merge_patch(map.entry(k.clone()).or_insert(Value::Null), v);
        }
    }
}

pub struct FakeSystem {
    me: Weak<FakeSystem>,
    snap: RefCell<FakeSnapshot>,
    now: Cell<Duration>,
    calls: RefCell<Vec<FakeCall>>,
    script: RefCell<VecDeque<SpeedStep>>,
    notify_fail: Cell<u32>,
    listener: RefCell<Option<Rc<dyn Fn()>>>,
    upower_connected: Cell<bool>,
    /// `processes` calls and `release_processes` calls, kept apart from
    /// `calls` (they happen on most ticks).
    scans: RefCell<Vec<ProcWant>>,
    releases: Cell<u32>,
}

impl FakeSystem {
    pub fn new(snap: FakeSnapshot) -> Rc<FakeSystem> {
        Rc::new_cyclic(|me| FakeSystem {
            me: me.clone(),
            snap: RefCell::new(snap),
            now: Cell::new(Duration::ZERO),
            calls: RefCell::new(Vec::new()),
            script: RefCell::new(VecDeque::new()),
            notify_fail: Cell::new(0),
            listener: RefCell::new(None),
            scans: RefCell::new(Vec::new()),
            releases: Cell::new(0),
            upower_connected: Cell::new(false),
        })
    }

    /// `UBIKIT_SYSTEM_FAKE_FIXTURE`; an invalid fixture logs and starts empty.
    pub fn from_json(text: &str) -> Rc<FakeSystem> {
        let snap = if text.trim().is_empty() {
            FakeSnapshot::default()
        } else {
            serde_json::from_str(text).unwrap_or_else(|e| {
                tracing::warn!("UBIKIT_SYSTEM_FAKE_FIXTURE is not a valid snapshot: {e}");
                FakeSnapshot::default()
            })
        };
        FakeSystem::new(snap)
    }

    fn call(&self, op: &str, detail: Value) {
        self.calls.borrow_mut().push(FakeCall {
            op: op.into(),
            detail,
        });
    }

    pub fn take_calls(&self) -> Vec<FakeCall> {
        std::mem::take(&mut *self.calls.borrow_mut())
    }

    /// The wants of the process scans since the last call.
    #[cfg(test)]
    pub fn take_scans(&self) -> Vec<ProcWant> {
        std::mem::take(&mut *self.scans.borrow_mut())
    }

    /// `release_processes` calls since the last call.
    #[cfg(test)]
    pub fn take_releases(&self) -> u32 {
        self.releases.replace(0)
    }

    pub fn snapshot_json(&self) -> Value {
        serde_json::to_value(&*self.snap.borrow()).expect("snapshot serializes")
    }

    pub fn advance(&self, d: Duration) {
        self.now.set(self.now.get() + d);
    }

    /// Applies a merge patch; the snapshot is unchanged when the result does
    /// not deserialize.
    pub fn set(&self, patch: &Value) -> Result<(), String> {
        let mut v = self.snapshot_json();
        merge_patch(&mut v, patch);
        let next: FakeSnapshot = serde_json::from_value(v).map_err(|e| format!("sys_set: {e}"))?;
        *self.snap.borrow_mut() = next;
        if patch.get("upower").is_some() {
            let listener = self.listener.borrow().clone();
            if let Some(l) = listener {
                l();
            }
        }
        Ok(())
    }

    pub fn apply_op(&self, op: &Value) -> Result<(), String> {
        let name = op["op"].as_str().ok_or("every op needs an \"op\" name")?;
        match name {
            "sys_set" => self.set(&op["patch"]),
            "sys_advance" => {
                let ms = op["ms"].as_u64().ok_or("sys_advance: missing \"ms\"")?;
                self.advance(Duration::from_millis(ms));
                Ok(())
            }
            "speed_script" => {
                let steps: Vec<SpeedStep> = serde_json::from_value(op["steps"].clone())
                    .map_err(|e| format!("speed_script: {e}"))?;
                self.script.borrow_mut().extend(steps);
                Ok(())
            }
            "notify_fail" => {
                let n = op["times"]
                    .as_u64()
                    .ok_or("notify_fail: missing \"times\"")?;
                self.notify_fail.set(n as u32);
                Ok(())
            }
            "helper" => {
                let mut patch = json!({});
                if let Some(state) = op.get("state") {
                    patch["helper"] = state.clone();
                }
                if let Some(result) = op.get("grant_result") {
                    patch["helper"]["grant_result"] = result.clone();
                }
                self.set(&patch)
            }
            other => Err(format!("unknown system op {other}")),
        }
    }

    /// `desk_procs` (replaces the processes, their exe and argv[0], and the
    /// fake desktop's signal table: every row's identity is alive, rows in
    /// state `Z` are zombies) and `desk_sockets` (replaces the socket
    /// tables) of Phase 8 §15.8.
    pub fn apply_mgmt(&self, op: &Value, desktop: Option<&FakeDesktop>) -> Result<(), String> {
        match op["op"].as_str().unwrap_or_default() {
            "desk_procs" => {
                let desktop = desktop.ok_or("desk_procs: the fake desktop is not enabled")?;
                let rows: Vec<FakeProcRow> = serde_json::from_value(op["rows"].clone())
                    .map_err(|e| format!("desk_procs: rows: {e}"))?;
                let list = |key: &str| -> Result<Vec<u32>, String> {
                    match op.get(key) {
                        None | Some(Value::Null) => Ok(Vec::new()),
                        Some(v) => serde_json::from_value(v.clone())
                            .map_err(|e| format!("desk_procs: {key}: {e}")),
                    }
                };
                let (term_ignored, eperm) = (list("term_ignored")?, list("eperm")?);
                let zombie = |r: &FakeProcRow| r.state.as_deref() == Some("Z");
                let alive: Vec<(u32, u64)> = rows
                    .iter()
                    .filter_map(|r| Some((r.pid, r.start?)))
                    .collect();
                let zombies: Vec<u32> = rows.iter().filter(|r| zombie(r)).map(|r| r.pid).collect();
                desktop.apply(&json!({"op": "desk_signals", "alive": alive,
                    "term_ignored": term_ignored, "eperm": eperm, "zombie": zombies}))?;
                let mut snap = self.snap.borrow_mut();
                snap.exe = rows
                    .iter()
                    .filter_map(|r| Some((r.pid, r.exe.clone()?)))
                    .collect();
                snap.cmdline0 = rows
                    .iter()
                    .filter_map(|r| Some((r.pid, r.cmdline0.clone()?)))
                    .collect();
                snap.processes = rows
                    .into_iter()
                    .map(|r| ProcSample {
                        zombie: zombie(&r),
                        pid: r.pid,
                        ppid: r.ppid,
                        uid: r.uid,
                        comm: r.comm,
                        ticks: r.ticks,
                        cgroup: r.cgroup,
                        rss: r.rss,
                        pss: None,
                        start: r.start,
                    })
                    .collect();
                Ok(())
            }
            "desk_sockets" => {
                let mut v = op.clone();
                if let Some(o) = v.as_object_mut() {
                    o.remove("op");
                }
                let sockets: FakeSockets =
                    serde_json::from_value(v).map_err(|e| format!("desk_sockets: {e}"))?;
                self.snap.borrow_mut().sockets = sockets;
                Ok(())
            }
            other => Err(format!("unknown app management op {other}")),
        }
    }

    /// A process a fake signal killed: it leaves the process list, and the
    /// sockets only it held close (their table rows go too).
    pub fn drop_process(&self, pid: u32) {
        let mut snap = self.snap.borrow_mut();
        snap.processes.retain(|p| p.pid != pid);
        snap.exe.remove(&pid);
        snap.cmdline0.remove(&pid);
        let sockets = &mut snap.sockets;
        let closed: Vec<String> = sockets
            .own
            .iter()
            .filter(|(_, (owner, _, _))| *owner == pid)
            .map(|(inode, _)| inode.to_string())
            .collect();
        sockets.own.retain(|_, (owner, _, _)| *owner != pid);
        if closed.is_empty() {
            return;
        }
        for table in [
            &mut sockets.tcp,
            &mut sockets.tcp6,
            &mut sockets.udp,
            &mut sockets.udp6,
        ]
        .into_iter()
        .flatten()
        {
            // sl local rem st tx:rx tr:when retrnsmt uid timeout inode ...
            *table = table
                .split_inclusive('\n')
                .filter(|line| {
                    line.split_whitespace()
                        .nth(9)
                        .is_none_or(|inode| !closed.iter().any(|c| c == inode))
                })
                .collect();
        }
    }

    #[cfg_attr(not(test), allow(dead_code))] // used by Task 12
    fn own_pid(&self, pid: u32) -> bool {
        let snap = self.snap.borrow();
        snap.processes
            .iter()
            .any(|p| p.pid == pid && p.uid == snap.uid)
    }

    fn text(&self, f: impl Fn(&FakeSnapshot) -> Option<String>) -> Result<String, SourceError> {
        f(&self.snap.borrow()).ok_or(SourceError::NotFound)
    }

    fn cap_granted(&self, cap: Capability) -> bool {
        let s = self.snap.borrow();
        s.helper.installed && s.helper.caps.get(cap.as_str()).is_some_and(|c| c.granted)
    }
}

impl Clock for FakeSystem {
    fn now(&self) -> Mono {
        self.now.get()
    }

    /// Advances the clock when polled, so a dropped sleep costs nothing.
    fn sleep(&self, d: Duration) -> LocalBoxFuture<'static, ()> {
        let me = self.me.clone();
        Box::pin(async move {
            if let Some(me) = me.upgrade() {
                me.advance(d);
            }
        })
    }
}

impl SystemSource for FakeSystem {
    fn proc_stat(&self) -> Result<String, SourceError> {
        self.text(|s| s.proc_stat.clone())
    }
    fn uptime(&self) -> Option<f64> {
        self.snap.borrow().uptime
    }
    fn meminfo(&self) -> Result<String, SourceError> {
        self.text(|s| s.meminfo.clone())
    }
    fn psi_memory(&self) -> Option<String> {
        self.snap.borrow().psi_memory.clone()
    }
    fn zram_compressed(&self) -> Option<u64> {
        self.snap.borrow().zram
    }
    fn zswap_enabled(&self) -> bool {
        self.snap.borrow().zswap_enabled
    }
    fn hwmons(&self) -> Vec<HwmonReading> {
        self.call("hwmons", Value::Null);
        self.snap.borrow().hwmons.clone()
    }
    fn thermal_zones(&self) -> Vec<(String, f64)> {
        self.call("thermal_zones", Value::Null);
        self.snap.borrow().thermal_zones.clone()
    }
    fn cpu_topology(&self) -> (Option<String>, Option<String>) {
        let s = self.snap.borrow();
        (s.cpu_core_list.clone(), s.cpu_atom_list.clone())
    }
    fn gpus(&self) -> Vec<GpuInfo> {
        self.snap.borrow().gpus.clone()
    }
    fn nvidia(&self) -> Vec<NvidiaReading> {
        self.snap.borrow().nvidia.clone()
    }
    fn nvidia_available(&self) -> bool {
        self.snap.borrow().nvidia_available
    }
    fn set_nvidia_active(&self, on: bool, interval_ms: u32) {
        self.call("nvidia", json!({"on": on, "interval_ms": interval_ms}));
    }
    fn drm_clients(&self) -> Vec<DrmClientSample> {
        self.snap.borrow().drm_clients.clone()
    }
    fn net_dev(&self) -> Result<String, SourceError> {
        self.text(|s| s.net_dev.clone())
    }
    fn interfaces(&self) -> Vec<IfaceInfo> {
        self.snap.borrow().interfaces.clone()
    }
    fn mountinfo(&self) -> Result<String, SourceError> {
        self.text(|s| s.mountinfo.clone())
    }
    fn statvfs(&self, mount: &str) -> Result<FsStat, SourceError> {
        self.snap
            .borrow()
            .statvfs
            .get(mount)
            .copied()
            .ok_or(SourceError::NotFound)
    }
    fn block_devices(&self) -> Vec<BlockInfo> {
        self.snap.borrow().block_devices.clone()
    }
    fn diskstats(&self) -> Result<String, SourceError> {
        self.text(|s| s.diskstats.clone())
    }
    fn processes(&self, want: ProcWant) -> Vec<ProcSample> {
        self.scans.borrow_mut().push(want);
        self.snap.borrow().processes.clone()
    }
    fn release_processes(&self) {
        self.releases.set(self.releases.get() + 1);
    }
    fn usb_devices(&self) -> Vec<UsbView> {
        self.snap.borrow().usb.clone()
    }
    fn ucsi_supplies(&self) -> Vec<UcsiReading> {
        self.snap.borrow().ucsi.clone()
    }
    fn rapl_present(&self) -> bool {
        self.snap.borrow().rapl_present
    }
    fn smartctl_present(&self) -> bool {
        self.snap.borrow().smartctl_present
    }
    fn ncpu(&self) -> usize {
        self.snap.borrow().ncpu
    }
    fn clk_tck(&self) -> u64 {
        self.snap.borrow().clk_tck
    }
    fn proc_net(&self, proto: Proto) -> Result<String, SourceError> {
        self.text(|s| s.sockets.table(proto).clone())
    }
    fn own_socket_inodes(&self) -> Vec<SocketOwner> {
        let snap = self.snap.borrow();
        snap.sockets
            .own
            .iter()
            .map(|(inode, (pid, start, comm))| SocketOwner {
                inode: *inode,
                pid: *pid,
                start: *start,
                comm: comm.clone(),
            })
            .collect()
    }
    fn exe_path(&self, pid: u32) -> Option<PathBuf> {
        if !self.own_pid(pid) {
            return None;
        }
        self.snap.borrow().exe.get(&pid).map(PathBuf::from)
    }
    fn cmdline_first(&self, pid: u32) -> Option<String> {
        if !self.own_pid(pid) {
            return None;
        }
        self.snap.borrow().cmdline0.get(&pid).cloned()
    }
}

/// The `FakeDesktop::set_signal_sink` hook: a process a fake signal killed
/// leaves the fake system (with the sockets only it held).
pub fn signal_sink(system: &Rc<FakeSystem>) -> Rc<dyn Fn(u32, Sig)> {
    let system = Rc::downgrade(system);
    Rc::new(move |pid, _sig| {
        if let Some(system) = system.upgrade() {
            system.drop_process(pid);
        }
    })
}

#[async_trait(?Send)]
impl PowerSource for FakeSystem {
    async fn connect(&self) -> Result<(), SourceError> {
        self.call("upower_connect", Value::Null);
        if !self.snap.borrow().upower.available {
            return Err(SourceError::Unavailable("UPower".into()));
        }
        self.upower_connected.set(true);
        Ok(())
    }

    fn disconnect(&self) {
        if self.upower_connected.replace(false) {
            self.call("upower_disconnect", Value::Null);
        }
    }

    fn connected(&self) -> bool {
        self.upower_connected.get()
    }

    fn snapshot(&self) -> PowerView {
        let s = self.snap.borrow();
        PowerView {
            devices: s.upower.devices.clone(),
            display: s.upower.display.clone(),
            ucsi: Vec::new(),
        }
    }

    fn set_listener(&self, on_change: Box<dyn Fn()>) {
        *self.listener.borrow_mut() = Some(Rc::from(on_change));
    }
}

#[async_trait(?Send)]
impl DiskService for FakeSystem {
    async fn smart(&self, disk: &str) -> Result<Option<SmartView>, SourceError> {
        self.call("smart", json!({"disk": disk}));
        let s = self.snap.borrow();
        if !s.udisks.available {
            return Err(SourceError::Unavailable("UDisks2".into()));
        }
        Ok(s.udisks.smart.get(disk).cloned())
    }

    async fn eject(&self, device: &str) -> Result<(), SourceError> {
        self.call("eject", json!({"device": device}));
        let mut s = self.snap.borrow_mut();
        if !s.udisks.available {
            return Err(SourceError::Unavailable("UDisks2".into()));
        }
        if let Some(msg) = s.udisks.eject_fail.get(device) {
            return Err(SourceError::Failed(msg.clone()));
        }
        if let Some(text) = &s.mountinfo {
            let kept: Vec<&str> = text
                .lines()
                .filter(|l| l.split(" - ").nth(1).and_then(|r| r.split(' ').nth(1)) != Some(device))
                .collect();
            s.mountinfo = Some(kept.iter().map(|l| format!("{l}\n")).collect());
        }
        Ok(())
    }

    fn release(&self) {
        self.call("udisks_release", Value::Null);
    }
}

#[async_trait(?Send)]
impl PrivilegedSource for FakeSystem {
    async fn status(&self) -> HelperStatus {
        let s = self.snap.borrow();
        if !s.helper.installed {
            return HelperStatus::default();
        }
        if s.helper.version != HELPER_VERSION {
            return HelperStatus {
                state: HelperState::Outdated,
                caps: BTreeMap::new(),
            };
        }
        let caps = s
            .helper
            .caps
            .iter()
            .filter_map(|(k, v)| Capability::parse(k).map(|c| (c, v.clone())))
            .collect();
        HelperStatus {
            state: HelperState::Installed,
            caps,
        }
    }

    async fn grant(&self, cap: Capability) -> Result<(), GrantError> {
        self.call("helper_grant", json!({"capability": cap.as_str()}));
        let mut s = self.snap.borrow_mut();
        if !s.helper.installed {
            return Err(GrantError::Missing);
        }
        match s.helper.grant_result.as_str() {
            "denied" => Err(GrantError::Denied),
            "cancelled" => Err(GrantError::Cancelled),
            _ => {
                s.helper
                    .caps
                    .entry(cap.as_str().to_string())
                    .or_insert(CapStatus {
                        supported: true,
                        granted: false,
                        reason: None,
                    })
                    .granted = true;
                Ok(())
            }
        }
    }

    async fn revoke(&self, cap: Capability) -> Result<(), SourceError> {
        self.call("helper_revoke", json!({"capability": cap.as_str()}));
        if let Some(c) = self.snap.borrow_mut().helper.caps.get_mut(cap.as_str()) {
            c.granted = false;
        }
        Ok(())
    }

    async fn read_power(&self) -> Result<PowerDomains, SourceError> {
        self.call("helper_read_power", Value::Null);
        if !self.cap_granted(Capability::SystemPower) {
            return Err(SourceError::NotAuthorized);
        }
        self.snap
            .borrow()
            .helper_power
            .clone()
            .ok_or(SourceError::Failed("no RAPL".into()))
    }

    async fn read_disk_health(&self, disk: &str) -> Result<SmartView, SourceError> {
        self.call("helper_read_disk_health", json!({"disk": disk}));
        if !self.cap_granted(Capability::DiskHealth) {
            return Err(SourceError::NotAuthorized);
        }
        self.snap
            .borrow()
            .helper_smart
            .get(disk)
            .cloned()
            .ok_or(SourceError::NotFound)
    }

    fn release(&self) {
        self.call("helper_release", Value::Null);
    }
}

#[async_trait(?Send)]
impl Notifier for FakeSystem {
    async fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        self.call("notify", json!({"title": title, "body": body}));
        let left = self.notify_fail.get();
        if left > 0 {
            self.notify_fail.set(left - 1);
            return Err("fake notification failure".into());
        }
        Ok(())
    }
}

/// A scripted response being delivered.
struct Response {
    head: Vec<u8>,
    head_sent: bool,
    first_byte_ms: u64,
    body_left: u64,
    body_total: u64,
    body_ms: u64,
    error: Option<HttpError>,
}

struct FakeConn {
    sys: Rc<FakeSystem>,
    response: Option<Response>,
    /// POST body still expected, and the step's timing.
    upload: Option<(u64, u64, u64)>,
}

fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

impl FakeConn {
    fn start_request(&mut self, head: &str) {
        let mut first = head.lines().next().unwrap_or_default().split(' ');
        let method = first.next().unwrap_or_default().to_string();
        let path = first.next().unwrap_or_default().to_string();
        self.sys
            .call("http", json!({"method": method, "path": path}));
        // An exhausted script fails the request, so a test can never spin.
        let step = self
            .sys
            .script
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| SpeedStep {
                error: Some("no scripted response".into()),
                ..Default::default()
            });
        let status = if step.status == 0 { 200 } else { step.status };
        let error = step.error.as_deref().map(|e| match e {
            "timeout" => HttpError::Timeout,
            "tls" => HttpError::Tls("fake".into()),
            other => HttpError::Io(other.to_string()),
        });
        if method == "POST" {
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            self.upload = Some((length, length, step.ms));
        }
        let body = if method == "POST" { 0 } else { step.bytes };
        self.response = Some(Response {
            head: format!(
                "HTTP/1.1 {status} {}\r\nContent-Length: {body}\r\n\r\n",
                status_text(status)
            )
            .into_bytes(),
            head_sent: false,
            first_byte_ms: if body == 0 && method != "POST" {
                step.ms
            } else {
                0
            },
            body_left: body,
            body_total: body,
            body_ms: step.ms,
            error,
        });
    }
}

#[async_trait(?Send)]
impl HttpConn for FakeConn {
    async fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        if let Some((left, total, ms)) = self.upload.as_mut() {
            let n = (data.len() as u64).min(*left);
            *left -= n;
            if *total > 0 {
                self.sys
                    .advance(Duration::from_nanos(*ms * 1_000_000 * n / *total));
            }
            if *left == 0 {
                self.upload = None;
            }
            return Ok(());
        }
        self.start_request(&String::from_utf8_lossy(data));
        Ok(())
    }

    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        let Some(r) = self.response.as_mut() else {
            return Ok(0);
        };
        if let Some(e) = r.error.take() {
            self.response = None;
            return Err(e);
        }
        if !r.head_sent {
            r.head_sent = true;
            self.sys.advance(Duration::from_millis(r.first_byte_ms));
            let n = r.head.len().min(buf.len());
            buf[..n].copy_from_slice(&r.head[..n]);
            return Ok(n);
        }
        if r.body_left == 0 {
            self.response = None;
            return Ok(0);
        }
        let n = (buf.len() as u64).min(r.body_left);
        buf[..n as usize].fill(0);
        r.body_left -= n;
        self.sys.advance(Duration::from_nanos(
            r.body_ms * 1_000_000 * n / r.body_total.max(1),
        ));
        Ok(n as usize)
    }

    fn unsent(&self) -> u64 {
        0
    }

    async fn close(&mut self) {
        self.response = None;
        self.upload = None;
    }
}

#[async_trait(?Send)]
impl SpeedTransport for FakeSystem {
    async fn connect(&self, host: &str, port: u16) -> Result<Box<dyn HttpConn>, HttpError> {
        self.call("connect", json!({"host": host, "port": port}));
        let sys = self.me.upgrade().ok_or(HttpError::Cancelled)?;
        Ok(Box::new(FakeConn {
            sys,
            response: None,
            upload: None,
        }))
    }
}

impl Sources {
    /// Every source backed by one fake, without timers.
    pub fn fake(f: &Rc<FakeSystem>) -> Sources {
        Sources {
            clock: f.clone(),
            system: f.clone(),
            power: f.clone(),
            disks: f.clone(),
            helper: f.clone(),
            speed: f.clone(),
            notifier: f.clone(),
            ticker: Rc::new(NullTicker),
            spawner: Rc::new(GlibSpawner),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_executor::block_on;
    use serde_json::json;

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 777 1 0000000000000000 100 0 0 10 0\n   1: 00000000:0277 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 555 1 0000000000000000 100 0 0 10 0\n";

    #[test]
    fn desk_procs_and_signal_sink_drop_killed_rows() {
        use crate::desktop::{Delivery, Signals};
        use ubikit_core::procs_kill::Identity;

        let f = FakeSystem::new(FakeSnapshot::default());
        let desk = FakeDesktop::new();
        desk.set_signal_sink(signal_sink(&f));
        let procs = json!({"op": "desk_procs", "rows": [
            {"pid": 4242, "start": 900, "ppid": 1, "uid": 1000, "comm": "python3",
             "cgroup": "/user.slice/app.slice/app-x.scope", "rss": 1024, "ticks": 5,
             "exe": "/usr/bin/python3.12", "cmdline0": "python3"},
            {"pid": 4343, "start": 901, "ppid": 1, "uid": 1000, "comm": "stubborn"},
            {"pid": 4444, "start": 902, "ppid": 4242, "uid": 1000, "comm": "defunct", "state": "Z"},
            {"pid": 500, "start": 10, "ppid": 1, "uid": 0, "comm": "cupsd", "exe": "/usr/sbin/cupsd"}],
            "term_ignored": [4343], "eperm": [500]});
        assert!(
            f.apply_mgmt(&procs, None).is_err(),
            "desk_procs needs the fake desktop"
        );
        f.apply_mgmt(&procs, Some(&desk)).unwrap();
        f.apply_mgmt(
            &json!({"op": "desk_sockets", "tcp": TCP, "own": {"777": [4242, 900, "python3"]}}),
            None,
        )
        .unwrap();
        let pids = |f: &FakeSystem| {
            f.processes(ProcWant::default())
                .iter()
                .map(|p| p.pid)
                .collect::<Vec<_>>()
        };
        assert_eq!(pids(&f), [4242, 4343, 4444, 500]);
        let p = f.processes(ProcWant::default());
        assert_eq!(
            (p[0].start, p[0].rss, p[0].ticks, p[0].zombie),
            (Some(900), Some(1024), Some(5), false)
        );
        assert!(p[0].cgroup.as_deref().unwrap().ends_with("app-x.scope"));
        assert!(p[2].zombie);
        assert_eq!(
            f.exe_path(4242).as_deref(),
            Some(std::path::Path::new("/usr/bin/python3.12"))
        );
        assert_eq!(f.cmdline_first(4242).as_deref(), Some("python3"));
        assert_eq!(f.exe_path(500), None, "only the user's own");
        assert_eq!(
            f.own_socket_inodes(),
            [SocketOwner {
                inode: 777,
                pid: 4242,
                start: 900,
                comm: "python3".into(),
            }]
        );
        assert_eq!(f.proc_net(Proto::Tcp).as_deref(), Ok(TCP));
        assert_eq!(f.proc_net(Proto::Udp), Err(SourceError::NotFound));

        let id = |pid, start| Identity { pid, start };
        assert_eq!(desk.send(id(4444, 902), Sig::Term), Delivery::Gone);
        assert_eq!(desk.send(id(500, 10), Sig::Kill), Delivery::NotOwned);
        assert_eq!(desk.send(id(4343, 9), Sig::Kill), Delivery::Gone);
        assert_eq!(desk.send(id(4343, 901), Sig::Term), Delivery::Sent);
        assert_eq!(pids(&f), [4242, 4343, 4444, 500], "TERM was ignored");
        assert_eq!(desk.send(id(4343, 901), Sig::Kill), Delivery::Sent);
        assert_eq!(pids(&f), [4242, 4444, 500]);
        // The killed process takes its fds, so its listening socket closes.
        assert_eq!(desk.send(id(4242, 900), Sig::Term), Delivery::Sent);
        assert_eq!(pids(&f), [4444, 500]);
        assert_eq!((f.exe_path(4242), f.cmdline_first(4242)), (None, None));
        assert!(f.own_socket_inodes().is_empty());
        let tcp = f.proc_net(Proto::Tcp).unwrap();
        assert!(!tcp.contains(" 777 ") && tcp.contains(" 555 "), "{tcp}");
        assert!(tcp.starts_with("  sl "));
    }

    #[test]
    fn merge_patch_follows_rfc_7386() {
        let mut v = json!({"a": {"b": 1, "c": 2}, "d": [1, 2]});
        merge_patch(&mut v, &json!({"a": {"b": null, "e": 3}, "d": [9]}));
        assert_eq!(v, json!({"a": {"c": 2, "e": 3}, "d": [9]}));
    }

    #[test]
    fn text_fields_feed_the_real_parsers() {
        let f = FakeSystem::new(FakeSnapshot::default());
        assert_eq!(f.proc_stat(), Err(SourceError::NotFound));
        f.apply_op(
            &json!({"op": "sys_set", "patch": {"proc_stat": "cpu 1 2 3 4 0 0 0 0\n", "ncpu": 4}}),
        )
        .unwrap();
        assert!(f.proc_stat().unwrap().starts_with("cpu 1"));
        assert_eq!(f.ncpu(), 4);
        assert_eq!(f.clk_tck(), 100);
        assert!(f
            .apply_op(&json!({"op": "sys_set", "patch": {"ncpu": "x"}}))
            .is_err());
        assert!(f.apply_op(&json!({"op": "nope"})).is_err());
    }

    #[test]
    fn the_clock_moves_only_when_told() {
        let f = FakeSystem::new(FakeSnapshot::default());
        assert_eq!(f.now(), Duration::ZERO);
        f.apply_op(&json!({"op": "sys_advance", "ms": 1500}))
            .unwrap();
        assert_eq!(f.now(), Duration::from_millis(1500));
        block_on(f.sleep(Duration::from_secs(2)));
        assert_eq!(f.now(), Duration::from_millis(3500));
    }

    #[test]
    fn upower_changes_call_the_listener() {
        let f = FakeSystem::new(FakeSnapshot::default());
        let hits = Rc::new(std::cell::Cell::new(0));
        let h = hits.clone();
        f.set_listener(Box::new(move || h.set(h.get() + 1)));
        f.apply_op(&json!({"op": "sys_set", "patch": {"meminfo": "MemTotal: 1 kB\n"}}))
            .unwrap();
        assert_eq!(hits.get(), 0);
        f.apply_op(&json!({"op": "sys_set", "patch": {"upower": {"available": true}}}))
            .unwrap();
        assert_eq!(hits.get(), 1);
        assert!(block_on(PowerSource::connect(&*f)).is_ok());
        assert_eq!(f.take_calls()[0].op, "upower_connect");
    }

    #[test]
    fn notifications_can_fail_on_demand() {
        let f = FakeSystem::new(FakeSnapshot::default());
        f.apply_op(&json!({"op": "notify_fail", "times": 1}))
            .unwrap();
        assert!(block_on(f.notify("T", "B")).is_err());
        assert!(block_on(f.notify("T2", "B2")).is_ok());
        let calls = f.take_calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].detail, json!({"title": "T2", "body": "B2"}));
    }

    #[test]
    fn the_helper_follows_its_script() {
        let f = FakeSystem::new(FakeSnapshot::default());
        assert_eq!(block_on(f.status()).state, HelperState::Missing);
        assert_eq!(
            block_on(f.grant(Capability::SystemPower)),
            Err(GrantError::Missing)
        );
        f.apply_op(&json!({"op": "helper", "state": {"installed": true,
            "caps": {"system_power": {"supported": true, "granted": false}}}, "grant_result": "denied"}))
            .unwrap();
        assert_eq!(
            block_on(f.grant(Capability::SystemPower)),
            Err(GrantError::Denied)
        );
        assert_eq!(block_on(f.read_power()), Err(SourceError::NotAuthorized));
        f.apply_op(&json!({"op": "helper", "grant_result": "ok"}))
            .unwrap();
        assert_eq!(block_on(f.grant(Capability::SystemPower)), Ok(()));
        f.apply_op(&json!({"op": "sys_set", "patch": {"helper_power": {"psys": 18.4}}}))
            .unwrap();
        assert_eq!(block_on(f.read_power()).unwrap().psys, Some(18.4));
        let s = block_on(f.status());
        assert_eq!(s.state, HelperState::Installed);
        assert!(s.caps[&Capability::SystemPower].granted);
        block_on(f.revoke(Capability::SystemPower)).unwrap();
        assert_eq!(block_on(f.read_power()), Err(SourceError::NotAuthorized));
    }

    #[test]
    fn eject_removes_the_mount_or_fails_as_told() {
        let f = FakeSystem::new(FakeSnapshot::default());
        f.apply_op(&json!({"op": "sys_set", "patch": {
            "mountinfo": "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n90 33 8:33 / /media/u/S rw - vfat /dev/sdc1 rw\n",
            "udisks": {"available": true, "eject_fail": {"/dev/sdd1": "Device is busy"}}}}))
            .unwrap();
        assert_eq!(block_on(f.eject("/dev/sdc1")), Ok(()));
        assert!(!f.mountinfo().unwrap().contains("/dev/sdc1"));
        assert_eq!(
            block_on(f.eject("/dev/sdd1")),
            Err(SourceError::Failed("Device is busy".into()))
        );
    }

    #[test]
    fn speed_script_serves_responses_and_moves_the_clock() {
        let f = FakeSystem::new(FakeSnapshot::default());
        f.apply_op(&json!({"op": "speed_script", "steps": [
            {"path": "/__down?bytes=0", "ms": 12},
            {"path": "/__down?bytes=90000000", "bytes": 1000, "ms": 100},
            {"path": "/__down?bytes=0", "error": "timeout"}
        ]}))
        .unwrap();
        block_on(async {
            let mut c = SpeedTransport::connect(&*f, "speed.cloudflare.com", 443)
                .await
                .unwrap();
            c.write_all(b"GET /__down?bytes=0 HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut buf = vec![0u8; 4096];
            let n = c.read(&mut buf).await.unwrap();
            assert!(String::from_utf8_lossy(&buf[..n])
                .starts_with("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n"));
            assert_eq!(f.now(), Duration::from_millis(12));
            c.write_all(b"GET /__down?bytes=90000000 HTTP/1.1\r\n\r\n")
                .await
                .unwrap();
            let mut total = 0;
            loop {
                let n = c.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                total += n;
            }
            assert_eq!(
                total,
                1000 + "HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n".len()
            );
            assert_eq!(f.now(), Duration::from_millis(112));
            c.write_all(b"GET /__down?bytes=0 HTTP/1.1\r\n\r\n")
                .await
                .unwrap();
            assert_eq!(c.read(&mut buf).await, Err(HttpError::Timeout));
        });
        let ops: Vec<_> = f.take_calls().into_iter().map(|c| c.op).collect();
        assert_eq!(ops, ["connect", "http", "http", "http"]);
    }
}

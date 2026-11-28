// SPDX-License-Identifier: GPL-3.0-or-later
//! The real `SystemSource`: /proc, /sys and /run/udev read under a root
//! directory ("/" in the daemon, a temporary tree in tests). Hwmon numbers
//! change between boots, so sensors are found by name; a runtime-suspended
//! GPU's hwmon files and `gpu_busy_percent` are never opened, nor is
//! nvidia-smi started for it (D14).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use ubikit_core::monitor::cpu::parse_uptime;
use ubikit_core::monitor::disk::{BlockInfo, FsStat};
use ubikit_core::monitor::gpu::{parse_fdinfo, DrmClientSample, GpuInfo, NvidiaReading};
use ubikit_core::monitor::network::{iface_kind, IfaceInfo};
use ubikit_core::monitor::power::UcsiReading;
use ubikit_core::monitor::procs::{
    memory_candidates, parse_cgroup, parse_pid_stat, parse_smaps_pss, parse_statm_rss, ProcSample,
};
use ubikit_core::monitor::thermal::{temps_used, HwmonReading, TempInput};
use ubikit_core::monitor::usb::UsbView;
use ubikit_core::sockets::{fd_target_inode, Proto};

use super::nvidia::{CardPower, NvidiaSmi};
use super::{ProcWant, SocketOwner, SourceError, SystemSource};

const FD_CACHE: Duration = Duration::from_secs(10);

/// Own processes' DRM fds (pid → fd numbers; other users' pids map to
/// none). A new pid's fds are listed when it appears, every pid's every
/// 10 s (§4.7).
#[derive(Default)]
struct FdCache {
    at: Option<Instant>,
    fds: BTreeMap<u32, Vec<String>>,
}

/// A process's uid and cgroup are read again this often (spread over 16 s
/// by pid so they do not all come due on one tick)...
const IDENTITY_TTL: Duration = Duration::from_secs(30);
/// ...and on every scan while the process is younger than this: GNOME
/// moves a launched app into its `app-*.scope` just after it starts.
const SETTLE_SECS: f64 = 10.0;

/// What a scan keeps of one process between ticks.
struct PidEntry {
    /// `stat` field 22; another value means another process with this pid.
    start: u64,
    /// `stat` held open: one pread per tick instead of open/read/close.
    stat: Option<fs::File>,
    uid: u32,
    cgroup: Option<String>,
    checked: Instant,
    settled: bool,
}

impl PidEntry {
    fn identity_due(&self, pid: u32, now: Instant) -> bool {
        let ttl = IDENTITY_TTL + Duration::from_secs(u64::from(pid % 16));
        !self.settled || now.duration_since(self.checked) >= ttl
    }
}

/// The process table of the apps lists (§4.14, §13), dropped when no apps
/// list is planned. At most `cap` stat files are held open.
struct PidTable {
    pids: HashMap<u32, PidEntry>,
    cap: usize,
    buf: Vec<u8>,
}

impl PidTable {
    fn new() -> PidTable {
        // Half of the soft open-file limit (1024 for user services), so the
        // rest of the daemon always has room.
        let mut lim = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: getrlimit only writes the struct it is given.
        let soft = if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) } == 0 {
            lim.rlim_cur
        } else {
            256
        };
        PidTable {
            pids: HashMap::new(),
            cap: usize::try_from(soft / 2).unwrap_or(512).min(1024),
            buf: Vec::with_capacity(1024),
        }
    }

    fn held(&self) -> usize {
        self.pids.values().filter(|e| e.stat.is_some()).count()
    }
}

/// The whole file at `file`'s offset 0 into `buf`. A procfs record comes in
/// one read; a short read ending in a newline is taken as the end.
fn read_whole(file: &fs::File, buf: &mut Vec<u8>) -> io::Result<()> {
    buf.clear();
    loop {
        if buf.len() == buf.capacity() {
            buf.reserve(1024);
        }
        let (len, cap) = (buf.len(), buf.capacity());
        buf.resize(cap, 0);
        match file.read_at(&mut buf[len..], len as u64) {
            Ok(n) => {
                buf.truncate(len + n);
                if n == 0 || (len + n < cap && buf.ends_with(b"\n")) {
                    return Ok(());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => buf.truncate(len),
            Err(e) => {
                buf.truncate(len);
                return Err(e);
            }
        }
    }
}

/// A DRM card and its PCI device directory.
struct Card {
    card: String,
    dev: PathBuf,
    pci: String,
    driver: String,
}

pub struct ProcSource {
    root: PathBuf,
    uid: u32,
    clk_tck: u64,
    page: u64,
    ncpu: usize,
    fds: RefCell<FdCache>,
    table: RefCell<PidTable>,
    nvidia: Rc<NvidiaSmi>,
}

fn sysconf(name: libc::c_int, fallback: u64) -> u64 {
    // SAFETY: sysconf only reads system configuration.
    let v = unsafe { libc::sysconf(name) };
    if v > 0 {
        v as u64
    } else {
        fallback
    }
}

fn trimmed(text: String) -> String {
    text.trim().to_string()
}

/// `0000:01:00.0`-shaped path component.
fn is_pci_address(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 12
        && b[4] == b':'
        && b[7] == b':'
        && b[10] == b'.'
        && s.chars()
            .enumerate()
            .all(|(i, c)| [4, 7, 10].contains(&i) || c.is_ascii_hexdigit())
}

impl ProcSource {
    pub fn new(root: impl Into<PathBuf>) -> ProcSource {
        let root = root.into();
        // SAFETY: getuid cannot fail.
        let uid = unsafe { libc::getuid() };
        ProcSource {
            root,
            uid,
            clk_tck: sysconf(libc::_SC_CLK_TCK, 100),
            page: sysconf(libc::_SC_PAGESIZE, 4096),
            ncpu: sysconf(libc::_SC_NPROCESSORS_ONLN, 1) as usize,
            fds: RefCell::new(FdCache::default()),
            table: RefCell::new(PidTable::new()),
            nvidia: NvidiaSmi::new(),
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel.trim_start_matches('/'))
    }

    fn read(&self, rel: &str) -> Result<String, SourceError> {
        Ok(fs::read_to_string(self.path(rel))?)
    }

    fn read_in(dir: &Path, name: &str) -> Option<String> {
        fs::read_to_string(dir.join(name)).ok().map(trimmed)
    }

    fn entries(&self, rel: &str) -> Vec<(String, PathBuf)> {
        let Ok(dir) = fs::read_dir(self.path(rel)) else {
            return Vec::new();
        };
        let mut out: Vec<(String, PathBuf)> = dir
            .filter_map(Result::ok)
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .collect();
        out.sort();
        out
    }

    /// The PCI address a sysfs `device` link points to, if any.
    fn pci_of(link: &Path) -> Option<String> {
        let target = fs::canonicalize(link).ok()?;
        target
            .components()
            .rev()
            .filter_map(|c| c.as_os_str().to_str())
            .find(|c| is_pci_address(c))
            .map(str::to_string)
    }

    fn udev_value(&self, file: &str, key: &str) -> Option<String> {
        let text = fs::read_to_string(self.path(&format!("run/udev/data/{file}"))).ok()?;
        let prefix = format!("E:{key}=");
        text.lines()
            .find_map(|l| l.strip_prefix(prefix.as_str()))
            .map(str::to_string)
    }

    /// The pids of /proc in name order (as `entries` sorts), so app groups
    /// keep their tie order.
    fn pid_numbers(&self) -> Vec<u32> {
        let Ok(dir) = fs::read_dir(self.path("proc")) else {
            return Vec::new();
        };
        let mut pids: Vec<u32> = dir
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect();
        pids.sort_by_cached_key(u32::to_string);
        pids
    }

    fn own(&self, proc_dir: &Path) -> bool {
        fs::metadata(proc_dir)
            .map(|m| m.uid() == self.uid)
            .unwrap_or(false)
    }

    fn dri_fds(&self, proc_dir: &Path) -> Vec<String> {
        let Ok(dir) = fs::read_dir(proc_dir.join("fd")) else {
            return Vec::new();
        };
        let mut fds: Vec<String> = dir
            .filter_map(Result::ok)
            .filter(|e| {
                fs::read_link(e.path()).is_ok_and(|t| {
                    let t = t.to_string_lossy();
                    t.starts_with("/dev/dri/card") || t.starts_with("/dev/dri/renderD")
                })
            })
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        fds.sort_by_key(|fd| fd.parse::<u32>().unwrap_or(u32::MAX));
        fds
    }

    /// `/sys/class/drm/card[0-9]+`, one per PCI device. Nothing read here
    /// wakes a runtime-suspended device.
    fn cards(&self) -> Vec<Card> {
        let mut seen = BTreeSet::new();
        self.entries("sys/class/drm")
            .into_iter()
            .filter(|(name, _)| {
                name.strip_prefix("card")
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            })
            .filter_map(|(card, dir)| {
                let dev = dir.join("device");
                let pci = Self::pci_of(&dev)?;
                if !seen.insert(pci.clone()) {
                    return None;
                }
                let driver = fs::read_link(dev.join("driver"))
                    .ok()
                    .and_then(|t| t.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .unwrap_or_default();
                Some(Card {
                    card,
                    dev,
                    pci,
                    driver,
                })
            })
            .collect()
    }

    /// The PCI device's `power/runtime_status` is `suspended`.
    fn suspended(dev: &Path) -> bool {
        Self::read_in(&dev.join("power"), "runtime_status").as_deref() == Some("suspended")
    }

    /// Power state of the cards bound to `nvidia`; `None` without one.
    fn nvidia_power(&self) -> Option<CardPower> {
        let cards: Vec<Card> = self
            .cards()
            .into_iter()
            .filter(|c| c.driver == "nvidia")
            .collect();
        (!cards.is_empty()).then(|| CardPower {
            suspended: cards.iter().any(|c| Self::suspended(&c.dev)),
            may_sleep: cards.iter().all(|c| {
                Self::read_in(&c.dev.join("power"), "control").as_deref() == Some("auto")
                    && Self::read_in(&c.dev, "boot_vga").as_deref() != Some("1")
            }),
        })
    }

    /// `ifaddrs`: IPv4 addresses and IFF_UP|IFF_RUNNING per interface. Under
    /// a test root the file `ubikit-test-ifaddrs` ("name up addr" lines)
    /// stands in for getifaddrs.
    fn ipv4(&self) -> BTreeMap<String, (bool, Vec<String>)> {
        let mut out: BTreeMap<String, (bool, Vec<String>)> = BTreeMap::new();
        if self.root != Path::new("/") {
            let text = fs::read_to_string(self.path("ubikit-test-ifaddrs")).unwrap_or_default();
            for line in text.lines() {
                let f: Vec<&str> = line.split_whitespace().collect();
                if let [name, up, addr] = f[..] {
                    let e = out.entry(name.to_string()).or_default();
                    e.0 = up == "1";
                    e.1.push(addr.to_string());
                }
            }
            return out;
        }
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs fills `list`; it is freed below with freeifaddrs.
        if unsafe { libc::getifaddrs(&mut list) } != 0 {
            return out;
        }
        let mut cur = list;
        while !cur.is_null() {
            // SAFETY: `cur` walks the list getifaddrs returned.
            let ifa = unsafe { &*cur };
            cur = ifa.ifa_next;
            if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
                continue;
            }
            // SAFETY: non-null name, NUL-terminated.
            let name = unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) }
                .to_string_lossy()
                .into_owned();
            let flags = ifa.ifa_flags;
            let up = flags & (libc::IFF_UP | libc::IFF_RUNNING) as u32
                == (libc::IFF_UP | libc::IFF_RUNNING) as u32;
            let e = out.entry(name).or_default();
            e.0 |= up;
            // SAFETY: ifa_addr is non-null; sa_family tells the real type.
            if i32::from(unsafe { (*ifa.ifa_addr).sa_family }) == libc::AF_INET {
                // SAFETY: AF_INET addresses are sockaddr_in.
                let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                e.1.push(ip.to_string());
            }
        }
        // SAFETY: frees the list from getifaddrs exactly once.
        unsafe { libc::freeifaddrs(list) };
        out
    }
}

impl SystemSource for ProcSource {
    fn proc_stat(&self) -> Result<String, SourceError> {
        self.read("proc/stat")
    }

    fn uptime(&self) -> Option<f64> {
        parse_uptime(&self.read("proc/uptime").ok()?)
    }

    fn meminfo(&self) -> Result<String, SourceError> {
        self.read("proc/meminfo")
    }

    fn psi_memory(&self) -> Option<String> {
        self.read("proc/pressure/memory").ok()
    }

    fn zram_compressed(&self) -> Option<u64> {
        let sizes: Vec<u64> = self
            .entries("sys/block")
            .into_iter()
            .filter(|(name, _)| name.starts_with("zram"))
            .filter_map(|(_, p)| {
                Self::read_in(&p, "mm_stat")?
                    .split_whitespace()
                    .nth(1)?
                    .parse()
                    .ok()
            })
            .collect();
        (!sizes.is_empty()).then(|| sizes.iter().sum())
    }

    fn zswap_enabled(&self) -> bool {
        self.read("sys/module/zswap/parameters/enabled")
            .is_ok_and(|v| v.trim() == "Y")
    }

    fn hwmons(&self) -> Vec<HwmonReading> {
        self.entries("sys/class/hwmon")
            .into_iter()
            .filter_map(|(_, dir)| {
                let name = Self::read_in(&dir, "name")?;
                let device = Self::pci_of(&dir.join("device"));
                let asleep = device.is_some()
                    && Self::read_in(&dir.join("device/power"), "runtime_status").as_deref()
                        == Some("suspended");
                let mut temps = Vec::new();
                if !asleep && temps_used(&name, device.as_deref()) {
                    let mut inputs: Vec<String> = fs::read_dir(&dir)
                        .ok()?
                        .filter_map(Result::ok)
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .filter(|n| n.starts_with("temp") && n.ends_with("_input"))
                        .collect();
                    inputs.sort();
                    for input in inputs {
                        let Some(milli) =
                            Self::read_in(&dir, &input).and_then(|v| v.parse::<f64>().ok())
                        else {
                            continue;
                        };
                        let label = Self::read_in(&dir, &input.replace("_input", "_label"));
                        temps.push(TempInput {
                            label,
                            celsius: milli / 1000.0,
                        });
                    }
                }
                Some(HwmonReading {
                    name,
                    device,
                    temps,
                    asleep,
                })
            })
            .collect()
    }

    fn thermal_zones(&self) -> Vec<(String, f64)> {
        self.entries("sys/class/thermal")
            .into_iter()
            .filter(|(name, _)| name.starts_with("thermal_zone"))
            .filter_map(|(_, dir)| {
                let ty = Self::read_in(&dir, "type")?;
                let milli: f64 = Self::read_in(&dir, "temp")?.parse().ok()?;
                Some((ty, milli / 1000.0))
            })
            .collect()
    }

    fn cpu_topology(&self) -> (Option<String>, Option<String>) {
        (
            self.read("sys/devices/cpu_core/cpus").ok().map(trimmed),
            self.read("sys/devices/cpu_atom/cpus").ok().map(trimmed),
        )
    }

    fn gpus(&self) -> Vec<GpuInfo> {
        self.cards()
            .into_iter()
            .map(|c| {
                let asleep = Self::suspended(&c.dev);
                GpuInfo {
                    name: self.udev_value(&format!("+pci:{}", c.pci), "ID_MODEL_FROM_DATABASE"),
                    boot_vga: Self::read_in(&c.dev, "boot_vga").as_deref() == Some("1"),
                    asleep,
                    // Reading it resumes a runtime-suspended amdgpu (D14).
                    amd_busy: if asleep {
                        None
                    } else {
                        Self::read_in(&c.dev, "gpu_busy_percent").and_then(|v| v.parse().ok())
                    },
                    pci: c.pci,
                    card: c.card,
                    driver: c.driver,
                }
            })
            .collect()
    }

    fn nvidia(&self) -> Vec<NvidiaReading> {
        self.nvidia.poll(self.nvidia_power());
        self.nvidia.readings()
    }

    /// Only a card bound to the proprietary driver has an nvidia-smi source.
    fn nvidia_available(&self) -> bool {
        self.nvidia.available() && self.nvidia_power().is_some()
    }

    fn set_nvidia_active(&self, on: bool, interval_ms: u32) {
        if on {
            self.nvidia.start(interval_ms, self.nvidia_power());
        } else {
            self.nvidia.stop();
        }
    }

    fn drm_clients(&self) -> Vec<DrmClientSample> {
        let proc_dir = self.path("proc");
        let pids = self.pid_numbers();
        let mut cache = self.fds.borrow_mut();
        if cache.at.is_none_or(|t| t.elapsed() >= FD_CACHE) {
            cache.fds.clear();
            cache.at = Some(Instant::now());
        } else {
            let live: HashSet<u32> = pids.iter().copied().collect();
            cache.fds.retain(|pid, _| live.contains(pid));
        }
        let mut out = Vec::new();
        for pid in pids {
            let dir = proc_dir.join(pid.to_string());
            let fds = cache.fds.entry(pid).or_insert_with(|| {
                if self.own(&dir) {
                    self.dri_fds(&dir)
                } else {
                    Vec::new()
                }
            });
            for fd in fds.iter() {
                if let Some(text) = Self::read_in(&dir.join("fdinfo"), fd) {
                    out.extend(parse_fdinfo(pid, &text));
                }
            }
        }
        out
    }

    fn net_dev(&self) -> Result<String, SourceError> {
        self.read("proc/net/dev")
    }

    fn interfaces(&self) -> Vec<IfaceInfo> {
        let addrs = self.ipv4();
        self.entries("sys/class/net")
            .into_iter()
            .map(|(name, dir)| {
                let devtype = Self::read_in(&dir, "uevent").and_then(|u| {
                    u.lines()
                        .find_map(|l| l.strip_prefix("DEVTYPE="))
                        .map(str::to_string)
                });
                let arphrd = Self::read_in(&dir, "type").and_then(|t| t.parse().ok());
                let (up_running, ipv4) = addrs.get(&name).cloned().unwrap_or_default();
                IfaceInfo {
                    physical: dir.join("device").exists(),
                    kind: iface_kind(dir.join("wireless").exists(), arphrd, devtype.as_deref()),
                    up_running,
                    ipv4,
                    name,
                }
            })
            .collect()
    }

    fn mountinfo(&self) -> Result<String, SourceError> {
        self.read("proc/self/mountinfo")
    }

    fn statvfs(&self, mount: &str) -> Result<FsStat, SourceError> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(self.path(mount).as_os_str().as_bytes())
            .map_err(|_| SourceError::NotFound)?;
        // SAFETY: zeroed statvfs is a valid out-parameter; the path is a
        // NUL-terminated C string.
        let mut sv: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: see above.
        if unsafe { libc::statvfs(path.as_ptr(), &mut sv) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(FsStat {
            blocks: sv.f_blocks,
            bfree: sv.f_bfree,
            bavail: sv.f_bavail,
            frsize: sv.f_frsize,
        })
    }

    fn block_devices(&self) -> Vec<BlockInfo> {
        self.entries("sys/class/block")
            .into_iter()
            .filter_map(|(name, link)| {
                let dir = fs::canonicalize(&link).ok()?;
                let dev = Self::read_in(&dir, "dev")?;
                let parent = dir
                    .join("partition")
                    .exists()
                    .then(|| {
                        dir.parent()?
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                    })
                    .flatten();
                let disk_dir = if parent.is_some() {
                    dir.parent()?.to_path_buf()
                } else {
                    dir.clone()
                };
                let mut slaves: Vec<String> = fs::read_dir(dir.join("slaves"))
                    .map(|d| {
                        d.filter_map(Result::ok)
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                slaves.sort();
                let udev = format!("b{dev}");
                let label = self
                    .udev_value(&udev, "ID_FS_LABEL_ENC")
                    .map(|l| unescape_udev(&l))
                    .or_else(|| self.udev_value(&udev, "ID_FS_LABEL"));
                Some(BlockInfo {
                    removable: Self::read_in(&disk_dir, "removable").as_deref() == Some("1"),
                    usb: dir.to_string_lossy().contains("/usb"),
                    dm_name: Self::read_in(&dir.join("dm"), "name"),
                    uuid: self.udev_value(&udev, "ID_FS_UUID"),
                    fs_type: self.udev_value(&udev, "ID_FS_TYPE"),
                    label,
                    parent,
                    slaves,
                    dev,
                    name,
                })
            })
            .collect()
    }

    fn diskstats(&self) -> Result<String, SourceError> {
        self.read("proc/diskstats")
    }

    fn processes(&self, want: ProcWant) -> Vec<ProcSample> {
        let now = Instant::now();
        let uptime = self.uptime();
        let proc_dir = self.path("proc");
        let listed = self.pid_numbers();
        let mut table = self.table.borrow_mut();
        // Exited processes leave the table and close their files.
        let live: HashSet<u32> = listed.iter().copied().collect();
        table.pids.retain(|pid, _| live.contains(pid));
        let mut held = table.held();
        let PidTable { pids, cap, buf } = &mut *table;
        let mut out: Vec<ProcSample> = Vec::with_capacity(listed.len());
        for pid in listed {
            let dir = || proc_dir.join(pid.to_string());
            let parse = |buf: &[u8]| std::str::from_utf8(buf).ok().and_then(parse_pid_stat);
            let old = pids.remove(&pid);
            if old.as_ref().is_some_and(|e| e.stat.is_some()) {
                held -= 1;
            }
            // The held file; when its process is gone (or the pid names
            // another one now) the path is opened again.
            let kept = old.as_ref().and_then(|e| {
                read_whole(e.stat.as_ref()?, buf).ok()?;
                parse(buf).filter(|s| s.start == e.start)
            });
            let (stat, opened) = match kept {
                Some(stat) => (stat, None),
                None => {
                    let Ok(file) = fs::File::open(dir().join("stat")) else {
                        continue;
                    };
                    let Some(stat) = read_whole(&file, buf).ok().and_then(|()| parse(buf)) else {
                        continue;
                    };
                    (stat, Some(file))
                }
            };
            let mut entry = match old {
                Some(e) if e.start == stat.start => e,
                _ => PidEntry {
                    start: stat.start,
                    stat: None,
                    uid: 0,
                    cgroup: None,
                    checked: now,
                    settled: false,
                },
            };
            if let Some(file) = opened {
                entry.stat = (entry.stat.is_some() || held < *cap).then_some(file);
            }
            if entry.identity_due(pid, now) {
                let Ok(meta) = fs::metadata(dir()) else {
                    continue;
                };
                entry.uid = meta.uid();
                entry.cgroup = Self::read_in(&dir(), "cgroup").and_then(|t| parse_cgroup(&t));
                entry.checked = now;
                entry.settled = uptime.is_some_and(|up| {
                    up - stat.start as f64 / self.clk_tck.max(1) as f64 >= SETTLE_SECS
                });
            }
            let rss = if want.memory {
                fs::File::open(dir().join("statm"))
                    .and_then(|f| read_whole(&f, buf))
                    .ok()
                    .and_then(|()| std::str::from_utf8(buf).ok())
                    .and_then(|t| parse_statm_rss(t, self.page))
            } else {
                None
            };
            out.push(ProcSample {
                pid,
                ppid: stat.ppid,
                uid: entry.uid,
                comm: stat.comm,
                ticks: want.cpu.then_some(stat.ticks),
                cgroup: entry.cgroup.clone(),
                rss,
                pss: None,
                start: (stat.start != 0).then_some(stat.start),
                zombie: stat.state == 'Z',
            });
            if entry.stat.is_some() {
                held += 1;
            }
            pids.insert(pid, entry);
        }
        if want.memory {
            let own: Vec<ProcSample> = out.iter().filter(|s| s.uid == self.uid).cloned().collect();
            for pid in memory_candidates(&own) {
                let pss = Self::read_in(&self.path(&format!("proc/{pid}")), "smaps_rollup")
                    .and_then(|t| parse_smaps_pss(&t));
                if let Some(s) = out.iter_mut().find(|s| s.pid == pid) {
                    s.pss = pss;
                }
            }
        }
        out
    }

    fn release_processes(&self) {
        self.table.borrow_mut().pids.clear();
    }

    fn usb_devices(&self) -> Vec<UsbView> {
        let hex16 = |v: Option<String>| {
            v.and_then(|v| u16::from_str_radix(&v, 16).ok())
                .unwrap_or(0)
        };
        self.entries("sys/bus/usb/devices")
            .into_iter()
            .filter(|(name, _)| !name.contains(':'))
            .map(|(sysname, dir)| UsbView {
                vendor: hex16(Self::read_in(&dir, "idVendor")),
                product: hex16(Self::read_in(&dir, "idProduct")),
                class: Self::read_in(&dir, "bDeviceClass")
                    .and_then(|v| u8::from_str_radix(&v, 16).ok())
                    .unwrap_or(0),
                serial: Self::read_in(&dir, "serial"),
                name: Self::read_in(&dir, "product"),
                manufacturer: Self::read_in(&dir, "manufacturer"),
                removable: Self::read_in(&dir, "removable"),
                connect_type: Self::read_in(&dir.join("port"), "connect_type"),
                busnum: Self::read_in(&dir, "busnum")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
                devpath: Self::read_in(&dir, "devpath").unwrap_or_default(),
                sysname,
            })
            .collect()
    }

    fn ucsi_supplies(&self) -> Vec<UcsiReading> {
        let micro = |dir: &Path, f: &str| {
            Self::read_in(dir, f)
                .and_then(|v| v.parse::<f64>().ok())
                .map(|v| v / 1e6)
        };
        self.entries("sys/class/power_supply")
            .into_iter()
            .filter(|(name, _)| name.starts_with("ucsi-source-psy-"))
            .map(|(name, dir)| UcsiReading {
                online: Self::read_in(&dir, "online").as_deref() == Some("1"),
                voltage_now: micro(&dir, "voltage_now"),
                current_now: micro(&dir, "current_now"),
                voltage_max: micro(&dir, "voltage_max"),
                current_max: micro(&dir, "current_max"),
                name,
            })
            .collect()
    }

    fn rapl_present(&self) -> bool {
        self.entries("sys/class/powercap").iter().any(|(_, dir)| {
            Self::read_in(dir, "name").is_some_and(|n| n == "psys" || n.starts_with("package-"))
        })
    }

    fn smartctl_present(&self) -> bool {
        self.path("usr/sbin/smartctl").exists()
    }

    fn ncpu(&self) -> usize {
        self.ncpu
    }

    fn clk_tck(&self) -> u64 {
        self.clk_tck
    }

    fn proc_net(&self, proto: Proto) -> Result<String, SourceError> {
        let name = match proto {
            Proto::Tcp => "tcp",
            Proto::Tcp6 => "tcp6",
            Proto::Udp => "udp",
            Proto::Udp6 => "udp6",
        };
        self.read(&format!("proc/net/{name}"))
    }

    fn own_socket_inodes(&self) -> Vec<SocketOwner> {
        let mut out = Vec::new();
        for pid in self.pid_numbers() {
            let dir = self.path(&format!("proc/{pid}"));
            // Someone else's fds are not ours to read (and cannot be).
            if !self.own(&dir) {
                continue;
            }
            let Some(stat) = Self::read_in(&dir, "stat").and_then(|t| parse_pid_stat(&t)) else {
                continue;
            };
            let Ok(fds) = fs::read_dir(dir.join("fd")) else {
                continue;
            };
            let inodes: BTreeSet<u64> = fds
                .filter_map(Result::ok)
                .filter_map(|e| fs::read_link(e.path()).ok())
                .filter_map(|t| fd_target_inode(&t.to_string_lossy()))
                .collect();
            out.extend(inodes.into_iter().map(|inode| SocketOwner {
                inode,
                pid,
                start: stat.start,
                comm: stat.comm.clone(),
            }));
        }
        out.sort_by_key(|o| (o.inode, o.pid));
        out
    }

    fn exe_path(&self, pid: u32) -> Option<PathBuf> {
        let dir = self.path(&format!("proc/{pid}"));
        if !self.own(&dir) {
            return None;
        }
        fs::read_link(dir.join("exe")).ok()
    }

    fn cmdline_first(&self, pid: u32) -> Option<String> {
        let dir = self.path(&format!("proc/{pid}"));
        if !self.own(&dir) {
            return None;
        }
        let bytes = fs::read(dir.join("cmdline")).ok()?;
        let first = bytes.split(|b| *b == 0).next()?;
        (!first.is_empty()).then(|| String::from_utf8_lossy(first).into_owned())
    }
}

/// udev `_ENC` values escape bytes as `\xNN`.
fn unescape_udev(s: &str) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 4 <= b.len() && b[i + 1] == b'x' {
            if let Ok(v) = u8::from_str_radix(&s[i + 2..i + 4], 16) {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A throwaway sysroot with files and relative symlinks.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Tree {
            let dir =
                std::env::temp_dir().join(format!("ubikit-sysroot-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Tree(dir)
        }

        fn file(&self, rel: &str, text: &str) -> &Self {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
            self
        }

        fn dir(&self, rel: &str) -> &Self {
            fs::create_dir_all(self.0.join(rel)).unwrap();
            self
        }

        /// `rel` → `target` (relative to the link's directory, like sysfs).
        fn link(&self, rel: &str, target: &str) -> &Self {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            symlink(target, p).unwrap();
            self
        }

        fn source(&self) -> ProcSource {
            ProcSource::new(&self.0)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn hwmon_by_name_and_sleeping_gpus_are_not_read() {
        let t = Tree::new("hwmon");
        t.file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/name",
            "coretemp\n",
        )
        .file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/temp1_input",
            "92000\n",
        )
        .file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/temp1_label",
            "Package id 0\n",
        )
        .file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/temp2_input",
            "91000\n",
        )
        .file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/temp2_label",
            "Core 0\n",
        )
        .link(
            "sys/class/hwmon/hwmon5",
            "../../devices/platform/coretemp.0/hwmon/hwmon5",
        )
        .file(
            "sys/devices/pci0000:00/0000:00:01.0/0000:01:00.0/hwmon/hwmon7/name",
            "nouveau\n",
        )
        .file(
            "sys/devices/pci0000:00/0000:00:01.0/0000:01:00.0/hwmon/hwmon7/temp1_input",
            "68000\n",
        )
        .file(
            "sys/devices/pci0000:00/0000:00:01.0/0000:01:00.0/power/runtime_status",
            "suspended\n",
        )
        .link(
            "sys/devices/pci0000:00/0000:00:01.0/0000:01:00.0/hwmon/hwmon7/device",
            "../..",
        )
        .link(
            "sys/class/hwmon/hwmon7",
            "../../devices/pci0000:00/0000:00:01.0/0000:01:00.0/hwmon/hwmon7",
        );
        // An ACPI zone's hwmon: no CPU driver, no PCI device. Nothing uses
        // its inputs, and ACPI reads take milliseconds.
        t.file(
            "sys/devices/virtual/thermal/thermal_zone0/hwmon1/name",
            "acpitz_0\n",
        )
        .file(
            "sys/devices/virtual/thermal/thermal_zone0/hwmon1/temp1_input",
            "25000\n",
        )
        .link(
            "sys/class/hwmon/hwmon1",
            "../../devices/virtual/thermal/thermal_zone0/hwmon1",
        );
        let h = t.source().hwmons();
        assert_eq!(h.len(), 3);
        let acpi = h.iter().find(|x| x.name == "acpitz_0").unwrap();
        assert!(acpi.temps.is_empty() && !acpi.asleep);
        let core = h.iter().find(|x| x.name == "coretemp").unwrap();
        assert_eq!(core.temps.len(), 2);
        assert_eq!(core.temps[1].label.as_deref(), Some("Core 0"));
        assert_eq!(core.temps[1].celsius, 91.0);
        let gpu = h.iter().find(|x| x.name == "nouveau").unwrap();
        assert_eq!(gpu.device.as_deref(), Some("0000:01:00.0"));
        assert!(gpu.asleep && gpu.temps.is_empty());
    }

    #[test]
    fn drm_cards_skip_connectors_and_read_udev_names() {
        let t = Tree::new("drm");
        let dev = "sys/devices/pci0000:00/0000:00:02.0";
        t.file(&format!("{dev}/boot_vga"), "1\n")
            .file(&format!("{dev}/power/runtime_status"), "active\n")
            .dir(&format!("{dev}/drivers_i915"))
            .link(&format!("{dev}/driver"), "drivers_i915")
            .dir(&format!("{dev}/drm/card1"))
            .link(&format!("{dev}/drm/card1/device"), "../..")
            .link(
                "sys/class/drm/card1",
                &format!("../../{}/drm/card1", dev.trim_start_matches("sys/")),
            )
            .dir("sys/class/drm/card1-eDP-1")
            .file(
                "run/udev/data/+pci:0000:00:02.0",
                "E:ID_MODEL_FROM_DATABASE=CoffeeLake-H GT2 [UHD Graphics 630]\n",
            );
        let g = t.source().gpus();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].pci, "0000:00:02.0");
        assert_eq!(g[0].driver, "drivers_i915");
        assert!(g[0].boot_vga && !g[0].asleep);
        assert_eq!(
            g[0].name.as_deref(),
            Some("CoffeeLake-H GT2 [UHD Graphics 630]")
        );
    }

    /// DRM card `card<n>` on PCI device `pci`, bound to `driver`.
    fn card(t: &Tree, n: u32, pci: &str, driver: &str, status: &str, boot_vga: bool) {
        let dev = format!("sys/devices/pci0000:00/0000:00:01.0/{pci}");
        t.file(
            &format!("{dev}/power/runtime_status"),
            &format!("{status}\n"),
        )
        .file(&format!("{dev}/power/control"), "auto\n")
        .file(
            &format!("{dev}/boot_vga"),
            if boot_vga { "1\n" } else { "0\n" },
        )
        .link(
            &format!("{dev}/driver"),
            &format!("../../../../bus/pci/drivers/{driver}"),
        )
        .dir(&format!("{dev}/drm/card{n}"))
        .link(&format!("{dev}/drm/card{n}/device"), "../..")
        .link(
            &format!("sys/class/drm/card{n}"),
            &format!("../../devices/pci0000:00/0000:00:01.0/{pci}/drm/card{n}"),
        );
    }

    #[test]
    fn a_sleeping_amdgpu_busy_percent_is_not_read() {
        let t = Tree::new("amdgpu");
        card(&t, 0, "0000:03:00.0", "amdgpu", "suspended", false);
        card(&t, 1, "0000:04:00.0", "amdgpu", "active", true);
        t.file(
            "sys/devices/pci0000:00/0000:00:01.0/0000:03:00.0/gpu_busy_percent",
            "42\n",
        )
        .file(
            "sys/devices/pci0000:00/0000:00:01.0/0000:04:00.0/gpu_busy_percent",
            "17\n",
        );
        let g: BTreeMap<String, GpuInfo> = t
            .source()
            .gpus()
            .into_iter()
            .map(|g| (g.pci.clone(), g))
            .collect();
        assert!(g["0000:03:00.0"].asleep);
        assert_eq!(g["0000:03:00.0"].amd_busy, None);
        assert!(!g["0000:04:00.0"].asleep);
        assert_eq!(g["0000:04:00.0"].amd_busy, Some(17.0));
    }

    /// The tree's source with nvidia-smi standing in as `/bin/true`.
    fn with_smi(t: &Tree) -> ProcSource {
        ProcSource {
            nvidia: NvidiaSmi::with_program(Some(PathBuf::from("/bin/true"))),
            ..t.source()
        }
    }

    #[test]
    fn nvidia_smi_needs_a_card_bound_to_nvidia() {
        let t = Tree::new("nouveau");
        card(&t, 0, "0000:01:00.0", "nouveau", "active", false);
        let s = with_smi(&t);
        assert_eq!(s.nvidia_power(), None);
        assert!(!s.nvidia_available());
        s.set_nvidia_active(true, 1000);
        assert!(!s.nvidia.running());
        s.set_nvidia_active(false, 1000);
    }

    #[test]
    fn a_sleeping_nvidia_card_is_not_woken_by_nvidia_smi() {
        let t = Tree::new("nvidia-rtd3");
        card(&t, 0, "0000:00:02.0", "i915", "active", true);
        card(&t, 1, "0000:01:00.0", "nvidia", "suspended", false);
        let s = with_smi(&t);
        assert_eq!(
            s.nvidia_power(),
            Some(CardPower {
                suspended: true,
                may_sleep: true
            })
        );
        assert!(s.nvidia_available());
        s.set_nvidia_active(true, 1000);
        assert!(!s.nvidia.running());
        assert!(s.nvidia().is_empty());
        assert!(!s.nvidia.running());
        s.set_nvidia_active(false, 1000);
    }

    #[test]
    fn the_boot_nvidia_card_is_never_expected_to_sleep() {
        let t = Tree::new("nvidia-desktop");
        card(&t, 0, "0000:01:00.0", "nvidia", "active", true);
        assert_eq!(
            with_smi(&t).nvidia_power(),
            Some(CardPower {
                suspended: false,
                may_sleep: false
            })
        );
    }

    #[test]
    fn usb_devices_and_ucsi_supplies() {
        let t = Tree::new("usb");
        t.file("sys/bus/usb/devices/1-2/idVendor", "046d\n")
            .file("sys/bus/usb/devices/1-2/idProduct", "c52b\n")
            .file("sys/bus/usb/devices/1-2/bDeviceClass", "00\n")
            .file("sys/bus/usb/devices/1-2/product", "USB Receiver\n")
            .file("sys/bus/usb/devices/1-2/manufacturer", "Logitech\n")
            .file("sys/bus/usb/devices/1-2/removable", "removable\n")
            .file("sys/bus/usb/devices/1-2/port/connect_type", "hotplug\n")
            .file("sys/bus/usb/devices/1-2/busnum", "1\n")
            .file("sys/bus/usb/devices/1-2/devpath", "2\n")
            .file("sys/bus/usb/devices/1-2:1.0/bInterfaceClass", "03\n")
            .file(
                "sys/class/power_supply/ucsi-source-psy-USBC000:001/online",
                "0\n",
            )
            .file(
                "sys/class/power_supply/ucsi-source-psy-USBC000:001/voltage_now",
                "5000000\n",
            )
            .file(
                "sys/class/power_supply/ucsi-source-psy-USBC000:001/current_max",
                "0\n",
            );
        let s = t.source();
        let usb = s.usb_devices();
        assert_eq!(usb.len(), 1);
        assert_eq!(
            (usb[0].vendor, usb[0].product, usb[0].devpath.as_str()),
            (0x046d, 0xc52b, "2")
        );
        assert_eq!(usb[0].connect_type.as_deref(), Some("hotplug"));
        let ucsi = s.ucsi_supplies();
        assert_eq!(ucsi[0].voltage_now, Some(5.0));
        assert!(!ucsi[0].online);
    }

    #[test]
    fn block_devices_follow_partitions_mappers_and_udev() {
        let t = Tree::new("block");
        let disk = "sys/devices/pci0000:00/0000:00:17.0/ata2/host1/block/sdb";
        t.file(&format!("{disk}/dev"), "8:16\n")
            .file(&format!("{disk}/removable"), "0\n")
            .dir(&format!("{disk}/slaves"))
            .file(&format!("{disk}/sdb2/dev"), "8:18\n")
            .file(&format!("{disk}/sdb2/partition"), "2\n")
            .link(
                "sys/class/block/sdb",
                &format!("../../{}", disk.trim_start_matches("sys/")),
            )
            .link(
                "sys/class/block/sdb2",
                &format!("../../{}/sdb2", disk.trim_start_matches("sys/")),
            )
            .file("sys/devices/virtual/block/dm-0/dev", "253:0\n")
            .file("sys/devices/virtual/block/dm-0/dm/name", "luks-root\n")
            .dir("sys/devices/virtual/block/dm-0/slaves/sdb2")
            .link("sys/class/block/dm-0", "../../devices/virtual/block/dm-0")
            .file(
                "run/udev/data/b8:18",
                "E:ID_FS_UUID=1234\nE:ID_FS_TYPE=ext4\nE:ID_FS_LABEL_ENC=My\\x20Disk\n",
            );
        let b: BTreeMap<String, BlockInfo> = t
            .source()
            .block_devices()
            .into_iter()
            .map(|x| (x.name.clone(), x))
            .collect();
        assert_eq!(b["sdb2"].parent.as_deref(), Some("sdb"));
        assert_eq!(b["sdb2"].label.as_deref(), Some("My Disk"));
        assert_eq!(b["sdb2"].fs_type.as_deref(), Some("ext4"));
        assert_eq!(b["dm-0"].slaves, ["sdb2"]);
        assert_eq!(b["dm-0"].dm_name.as_deref(), Some("luks-root"));
        assert!(!b["sdb"].removable && !b["sdb"].usb);
    }

    fn stat_line(pid: u32, ticks: u64, start: u64) -> String {
        format!("{pid} (app) S 1 {pid} {pid} 0 -1 0 0 0 0 0 {ticks} 0 0 0 20 0 1 0 {start} 0 0\n")
    }

    fn cgroup_line(app: &str) -> String {
        format!(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-{app}-7.scope\n"
        )
    }

    fn cpu_scan(s: &ProcSource) -> BTreeMap<u32, (Option<u64>, String)> {
        s.processes(ProcWant {
            cpu: true,
            memory: false,
        })
        .into_iter()
        .map(|p| (p.pid, (p.ticks, p.cgroup.unwrap_or_default())))
        .collect()
    }

    #[test]
    fn a_settled_identity_is_kept_until_the_pid_is_reused() {
        let t = Tree::new("pidreuse");
        // Up 1000 s; the process started 1 s after boot, so it is settled.
        t.file("proc/uptime", "1000.00 9000.00\n")
            .file("proc/50/stat", &stat_line(50, 10, 100))
            .file("proc/50/cgroup", &cgroup_line("copyq"));
        let s = t.source();
        assert!(cpu_scan(&s)[&50].1.ends_with("copyq-7.scope"));
        // The held stat file is read again on every scan.
        t.file("proc/50/stat", &stat_line(50, 25, 100))
            .file("proc/50/cgroup", &cgroup_line("other"));
        let scan = cpu_scan(&s);
        assert_eq!(scan[&50].0, Some(25));
        assert!(scan[&50].1.ends_with("copyq-7.scope"), "{scan:?}");
        // Same pid, another start: a new process, its identity is read again.
        t.file("proc/50/stat", &stat_line(50, 3, 90_000));
        let scan = cpu_scan(&s);
        assert_eq!(scan[&50].0, Some(3));
        assert!(scan[&50].1.ends_with("other-7.scope"), "{scan:?}");
        // An unreaped child reports state Z: listed as a zombie (Review Focus 1).
        t.file(
            "proc/50/stat",
            &stat_line(50, 3, 90_000).replacen(" S ", " Z ", 1),
        );
        let p = s.processes(ProcWant {
            cpu: true,
            memory: false,
        });
        assert_eq!((p[0].start, p[0].zombie), (Some(90_000), true));
    }

    #[test]
    fn a_young_process_reads_its_identity_on_every_scan() {
        let t = Tree::new("young");
        // Started 1 s after boot, 5 s ago: GNOME may still move it into its
        // app scope.
        t.file("proc/uptime", "6.00 1.00\n")
            .file("proc/60/stat", &stat_line(60, 1, 100))
            .file(
                "proc/60/cgroup",
                "0::/user.slice/user-1000.slice/session.slice/org.gnome.Shell@wayland.service\n",
            );
        let s = t.source();
        assert!(cpu_scan(&s)[&60]
            .1
            .ends_with("org.gnome.Shell@wayland.service"));
        t.file("proc/60/cgroup", &cgroup_line("copyq"));
        assert!(cpu_scan(&s)[&60].1.ends_with("copyq-7.scope"));
        // Without an uptime the age is unknown: read every time as well.
        let t = Tree::new("noage");
        t.file("proc/61/stat", &stat_line(61, 1, 100))
            .file("proc/61/cgroup", &cgroup_line("a"));
        let s = t.source();
        assert!(cpu_scan(&s)[&61].1.ends_with("a-7.scope"));
        t.file("proc/61/cgroup", &cgroup_line("b"));
        assert!(cpu_scan(&s)[&61].1.ends_with("b-7.scope"));
    }

    #[test]
    fn exited_pids_are_evicted_and_their_files_closed() {
        let t = Tree::new("evict");
        t.file("proc/uptime", "1000.00 9000.00\n");
        for pid in [70, 71, 72] {
            t.file(&format!("proc/{pid}/stat"), &stat_line(pid, 1, 100))
                .file(&format!("proc/{pid}/cgroup"), &cgroup_line("a"));
        }
        let s = t.source();
        s.table.borrow_mut().cap = 2;
        assert_eq!(cpu_scan(&s).len(), 3);
        assert_eq!(
            (s.table.borrow().pids.len(), s.table.borrow().held()),
            (3, 2)
        );
        fs::remove_dir_all(t.0.join("proc/70")).unwrap();
        // The one over the cap is read by path; it gets 70's place.
        t.file("proc/72/stat", &stat_line(72, 9, 100));
        let scan = cpu_scan(&s);
        assert_eq!(scan.keys().copied().collect::<Vec<_>>(), [71, 72]);
        assert_eq!(scan[&72].0, Some(9));
        assert_eq!(
            (s.table.borrow().pids.len(), s.table.borrow().held()),
            (2, 2)
        );
        // A pid that exits between the listing and the read is skipped.
        t.dir("proc/73");
        assert_eq!(cpu_scan(&s).keys().copied().collect::<Vec<_>>(), [71, 72]);
        assert_eq!(s.table.borrow().pids.len(), 2);
        s.release_processes();
        assert_eq!(
            (s.table.borrow().pids.len(), s.table.borrow().held()),
            (0, 0)
        );
    }

    fn drm_fd(t: &Tree, pid: u32, fd: u32, client: u32) {
        t.link(&format!("proc/{pid}/fd/{fd}"), "/dev/dri/renderD128")
            .file(
                &format!("proc/{pid}/fdinfo/{fd}"),
                &format!("drm-driver:\ti915\ndrm-pdev:\t0000:00:02.0\ndrm-client-id:\t{client}\ndrm-engine-render:\t100 ns\n"),
            );
    }

    fn clients(s: &ProcSource) -> Vec<(u32, u64)> {
        s.drm_clients()
            .iter()
            .map(|c| (c.pid, c.client_id))
            .collect()
    }

    #[test]
    fn a_new_pid_alone_has_its_drm_fds_listed() {
        let t = Tree::new("drmfds");
        drm_fd(&t, 100, 3, 1);
        t.link("proc/100/fd/4", "/dev/null");
        let s = t.source();
        assert_eq!(clients(&s), [(100, 1)]);
        // A new pid is listed at once; the fds a known pid opens later wait
        // for the 10 s rescan (§4.7).
        drm_fd(&t, 101, 5, 2);
        drm_fd(&t, 100, 6, 3);
        assert_eq!(clients(&s), [(100, 1), (101, 2)]);
        s.fds.borrow_mut().at = Instant::now().checked_sub(FD_CACHE);
        assert_eq!(clients(&s), [(100, 1), (100, 3), (101, 2)]);
        // Exited pids leave the cache.
        fs::remove_dir_all(t.0.join("proc/101")).unwrap();
        assert_eq!(clients(&s), [(100, 1), (100, 3)]);
        assert_eq!(
            s.fds.borrow().fds.keys().copied().collect::<Vec<_>>(),
            [100]
        );
    }

    #[test]
    fn processes_parse_stat_cgroup_and_memory() {
        let t = Tree::new("procs");
        t.file("proc/4242/stat", "4242 (yes) R 4100 4242 4100 0 -1 0 0 0 0 0 1200 34 0 0 20 0 1 0 1 0 0\n")
            .file("proc/4242/cgroup", "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-org.gnome.Terminal.slice/vte-spawn-a.scope\n")
            .file("proc/4242/statm", "100 50 0 0 0 0 0\n")
            .file("proc/4242/smaps_rollup", "Rss: 200 kB\nPss:   150 kB\n")
            .file("proc/self/mountinfo", "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n");
        let s = t.source();
        let p = s.processes(ProcWant {
            cpu: true,
            memory: true,
        });
        assert_eq!(p.len(), 1);
        assert_eq!(
            (p[0].pid, p[0].ppid, p[0].comm.as_str(), p[0].ticks),
            (4242, 4100, "yes", Some(1234))
        );
        assert!(p[0]
            .cgroup
            .as_deref()
            .unwrap()
            .ends_with("vte-spawn-a.scope"));
        assert_eq!(p[0].rss, Some(50 * s.page));
        assert_eq!((p[0].start, p[0].zombie), (Some(1), false));
        // Our own file, so PSS is read.
        assert_eq!(p[0].pss, Some(150 * 1024));
        assert!(s.mountinfo().unwrap().contains("/dev/sdb2"));
        assert_eq!(s.statvfs("/").map(|v| v.frsize > 0), Ok(true));
        assert_eq!(s.diskstats(), Err(SourceError::NotFound));
    }

    #[test]
    fn interfaces_prechecks_and_counters() {
        let t = Tree::new("net");
        t.file("sys/class/net/wlp0s20f3/type", "1\n")
            .file(
                "sys/class/net/wlp0s20f3/uevent",
                "DEVTYPE=wlan\nINTERFACE=wlp0s20f3\n",
            )
            .dir("sys/class/net/wlp0s20f3/wireless")
            .dir("sys/class/net/wlp0s20f3/device")
            .file("sys/class/net/lo/type", "772\n")
            .file(
                "ubikit-test-ifaddrs",
                "wlp0s20f3 1 192.168.0.19\nlo 1 127.0.0.1\n",
            )
            .file("sys/class/powercap/intel-rapl:1/name", "psys\n")
            .file(
                "proc/pressure/memory",
                "some avg10=0.00 avg60=0.00 avg300=0.02 total=1\n",
            )
            .file("sys/module/zswap/parameters/enabled", "N\n");
        let s = t.source();
        let i = s.interfaces();
        let wifi = i.iter().find(|x| x.name == "wlp0s20f3").unwrap();
        assert!(wifi.physical && wifi.up_running);
        assert_eq!(wifi.kind, ubikit_core::monitor::network::IfaceKind::Wifi);
        assert_eq!(wifi.ipv4, ["192.168.0.19"]);
        assert!(!i.iter().find(|x| x.name == "lo").unwrap().physical);
        assert!(s.rapl_present());
        assert!(!s.smartctl_present());
        assert!(!s.zswap_enabled());
        assert_eq!(s.zram_compressed(), None);
        assert!(s.psi_memory().is_some());
    }

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 777 1 0000000000000000 100 0 0 10 0\n";

    #[test]
    fn proc_net_returns_the_raw_table() {
        let t = Tree::new("procnet");
        t.file("proc/net/tcp", TCP).file("proc/net/udp6", "udp6\n");
        let s = t.source();
        assert_eq!(s.proc_net(Proto::Tcp).as_deref(), Ok(TCP));
        assert_eq!(s.proc_net(Proto::Udp6).as_deref(), Ok("udp6\n"));
        assert_eq!(s.proc_net(Proto::Tcp6), Err(SourceError::NotFound));
        assert_eq!(s.proc_net(Proto::Udp), Err(SourceError::NotFound));
    }

    #[test]
    fn own_socket_inodes_maps_fd_links() {
        let t = Tree::new("ownsockets");
        t.file("proc/4242/stat", &stat_line(4242, 0, 9000))
            .link("proc/4242/fd/3", "socket:[777]")
            .link("proc/4242/fd/4", "pipe:[1]")
            .link("proc/4242/fd/5", "socket:[777]")
            .link("proc/4242/fd/6", "/dev/null")
            // No stat: no identity, so its sockets are not claimed.
            .link("proc/4343/fd/3", "socket:[888]");
        let mut s = t.source();
        assert_eq!(
            s.own_socket_inodes(),
            [SocketOwner {
                inode: 777,
                pid: 4242,
                start: 9000,
                comm: "app".into(),
            }]
        );
        // The same tree seen as another user: every pid is someone else's,
        // and their fds are not read.
        s.uid ^= 1;
        assert!(s.own_socket_inodes().is_empty());
    }

    #[test]
    fn exe_and_cmdline_only_for_own() {
        let t = Tree::new("execmd");
        t.file("proc/4242/stat", &stat_line(4242, 0, 9000))
            .link("proc/4242/exe", "/usr/bin/python3.12")
            .file("proc/4242/cmdline", "python3\0-m\0http.server\0")
            .file("proc/4343/stat", &stat_line(4343, 0, 9000))
            .file("proc/4343/cmdline", "");
        let mut s = t.source();
        assert_eq!(s.exe_path(4242), Some(PathBuf::from("/usr/bin/python3.12")));
        assert_eq!(s.cmdline_first(4242).as_deref(), Some("python3"));
        // A kernel thread or a zombie has an empty cmdline and no exe.
        assert_eq!((s.exe_path(4343), s.cmdline_first(4343)), (None, None));
        assert_eq!((s.exe_path(9), s.cmdline_first(9)), (None, None));
        s.uid ^= 1;
        assert_eq!((s.exe_path(4242), s.cmdline_first(4242)), (None, None));
    }
}

#[cfg(test)]
mod live_smoke {
    //! `cargo test -p ubikitd --release live_sources -- --ignored --nocapture`
    //! prints what the real sources read on this machine (read-only).
    use super::*;
    use ubikit_core::monitor::disk::{build_volumes, parse_mountinfo, VolumeNames};
    use ubikit_core::monitor::thermal::cpu_temperature;
    use ubikit_core::monitor::usb::connected_devices;

    #[test]
    #[ignore]
    fn live_sources() {
        let s = ProcSource::new("/");
        println!(
            "cpu temp {:?}",
            cpu_temperature(&s.hwmons(), &s.thermal_zones())
        );
        for h in s.hwmons() {
            println!(
                "hwmon {} {:?} asleep={} n={}",
                h.name,
                h.device,
                h.asleep,
                h.temps.len()
            );
        }
        for g in s.gpus() {
            println!("gpu {:?}", g);
        }
        println!("drm clients {}", s.drm_clients().len());
        for i in s.interfaces() {
            println!(
                "if {} phys={} kind={:?} up={} {:?}",
                i.name, i.physical, i.kind, i.up_running, i.ipv4
            );
        }
        let blocks: BTreeMap<String, BlockInfo> = s
            .block_devices()
            .into_iter()
            .map(|b| (b.name.clone(), b))
            .collect();
        let stat = |m: &str| s.statvfs(m).ok();
        for v in build_volumes(
            &parse_mountinfo(&s.mountinfo().unwrap()),
            &blocks,
            &stat,
            &VolumeNames {
                root: "System",
                home: "Home",
            },
        ) {
            println!(
                "vol {} {} {} {:?} int={} total={} avail={} disks={:?}",
                v.id, v.name, v.mount, v.fs, v.internal, v.total, v.available, v.disks
            );
        }
        println!("usb {:?}", connected_devices(&s.usb_devices()));
        println!("ucsi {:?}", s.ucsi_supplies());
        println!(
            "rapl {} smartctl {}",
            s.rapl_present(),
            s.smartctl_present()
        );
        let t = std::time::Instant::now();
        let p = s.processes(ProcWant {
            cpu: true,
            memory: false,
        });
        println!("procs {} in {:?}", p.len(), t.elapsed());
        let t = std::time::Instant::now();
        let p = s.processes(ProcWant {
            cpu: false,
            memory: true,
        });
        println!(
            "procs mem {} pss {} in {:?}",
            p.len(),
            p.iter().filter(|x| x.pss.is_some()).count(),
            t.elapsed()
        );
    }
}

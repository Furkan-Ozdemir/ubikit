// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-process CPU and memory, grouped into apps by their systemd unit
//! (§4.14, D19, D20).

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

pub const MEMORY_CANDIDATES: usize = 30;
pub const APP_LIMIT: usize = 15;
pub const CPU_MIN_PERCENT: f64 = 0.01;
pub const GPU_MIN_PERCENT: f64 = 0.05;
pub const ENERGY_MIN: f64 = 2.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcSample {
    pub pid: u32,
    pub ppid: u32,
    pub uid: u32,
    pub comm: String,
    /// utime + stime, clock ticks.
    pub ticks: Option<u64>,
    /// The `0::` line of /proc/<pid>/cgroup.
    pub cgroup: Option<String>,
    /// Bytes.
    pub rss: Option<u64>,
    /// Bytes, own processes among the top memory candidates only.
    pub pss: Option<u64>,
    /// `stat` field 22 (clock ticks after boot); `None` when unreadable.
    /// With the pid it is the process identity (§3.3).
    #[serde(default)]
    pub start: Option<u64>,
    /// State `Z`: exited, not yet reaped by its parent.
    #[serde(default)]
    pub zombie: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PidStat {
    pub comm: String,
    /// Field 3: `R`, `S`, `D`, `Z`, ...
    pub state: char,
    pub ppid: u32,
    pub ticks: u64,
    /// Field 22, clock ticks after boot: with the pid it names one process
    /// (a reused pid has a different start). 0 when missing.
    pub start: u64,
}

/// comm sits between the first `(` and the *last* `)`; field N (1-based)
/// is `rest[N - 3]` after it.
pub fn parse_pid_stat(text: &str) -> Option<PidStat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_string();
    let rest: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    let field = |n: usize| rest.get(n - 3).and_then(|v| v.parse::<u64>().ok());
    let state = rest.first()?.chars().next()?;
    Some(PidStat {
        comm,
        state,
        ppid: field(4)? as u32,
        ticks: field(14)? + field(15)?,
        start: field(22).unwrap_or(0),
    })
}

pub fn parse_cgroup(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("0::"))
        .map(str::to_string)
}

/// `statm` second field (resident pages) × page size.
pub fn parse_statm_rss(text: &str, page: u64) -> Option<u64> {
    text.split_whitespace()
        .nth(1)?
        .parse::<u64>()
        .ok()
        .map(|p| p * page)
}

/// `Pss:` of smaps_rollup, kB → bytes.
pub fn parse_smaps_pss(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("Pss:"))?;
    line.split_whitespace()
        .nth(1)?
        .parse::<u64>()
        .ok()
        .map(|k| k * 1024)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AppKey {
    App(String),
    Kernel,
    Exe(String),
}

impl AppKey {
    /// `app:<id>`, `kernel`, `exe:<comm>`.
    pub fn key(&self) -> String {
        match self {
            AppKey::App(id) => format!("app:{id}"),
            AppKey::Kernel => "kernel".into(),
            AppKey::Exe(comm) => format!("exe:{comm}"),
        }
    }

    pub fn app_id(&self) -> Option<&str> {
        match self {
            AppKey::App(id) => Some(id),
            _ => None,
        }
    }
}

fn unescape_unit(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("\\x") {
        out.push_str(&rest[..i]);
        let hex = rest.get(i + 2..i + 4);
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) => {
                out.push(b as char);
                rest = &rest[i + 4..];
            }
            None => {
                out.push_str("\\x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn is_uuid_tail(parts: &[&str]) -> bool {
    let lens = [8, 4, 4, 4, 12];
    parts.len() == 5
        && parts
            .iter()
            .zip(lens)
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// `app-[launcher-]<AppId>-<random>.scope`, `app-[launcher-]<AppId>@<random>.service`,
/// `app-[launcher-]<AppId>.slice`.
fn app_unit(component: &str) -> Option<String> {
    let body = component.strip_prefix("app-")?;
    let (body, drop_random) = if let Some(b) = body.strip_suffix(".scope") {
        (b, true)
    } else if let Some(b) = body.strip_suffix(".service") {
        (b.split('@').next().unwrap_or(b), false)
    } else {
        (body.strip_suffix(".slice")?, false)
    };
    let mut parts: Vec<&str> = body.split('-').collect();
    if drop_random && parts.len() > 1 {
        parts.pop();
    }
    let id = match parts.len() {
        0 => return None,
        1 => parts[0].to_string(),
        _ => parts[1..].join("-"),
    };
    let id = unescape_unit(&id);
    (!id.is_empty()).then_some(id)
}

/// `snap.<snap>.<app>[-<uuid>].scope|service` → `<snap>_<app>`.
fn snap_unit(component: &str) -> Option<String> {
    let body = component.strip_prefix("snap.")?;
    let body = body
        .strip_suffix(".scope")
        .or_else(|| body.strip_suffix(".service"))?;
    let (snap, app) = body.split_once('.')?;
    let parts: Vec<&str> = app.split('-').collect();
    let app = if parts.len() > 5 && is_uuid_tail(&parts[parts.len() - 5..]) {
        parts[..parts.len() - 5].join("-")
    } else {
        app.to_string()
    };
    Some(format!("{}_{}", unescape_unit(snap), unescape_unit(&app)))
}

/// The deepest app unit of the cgroup path; kernel threads; else the
/// process name. Commands run in a terminal group under the terminal.
pub fn app_of(cgroup: Option<&str>, comm: &str, pid: u32, ppid: u32) -> AppKey {
    if let Some(path) = cgroup {
        for component in path.rsplit('/') {
            if let Some(id) = app_unit(component).or_else(|| snap_unit(component)) {
                return AppKey::App(id);
            }
        }
    }
    if pid == 2 || ppid == 2 {
        return AppKey::Kernel;
    }
    AppKey::Exe(comm.to_string())
}

/// CPU share of the whole machine per pid. The first sample, or one older
/// than max(30 s, 4 × interval), only sets a new baseline ("Measuring…").
#[derive(Clone, Debug, Default)]
pub struct ProcessMeter {
    prev: Option<(BTreeMap<u32, u64>, Mono)>,
}

impl ProcessMeter {
    pub fn update(
        &mut self,
        samples: &[ProcSample],
        now: Mono,
        clk_tck: u64,
        ncpu: usize,
        interval: u32,
    ) -> Option<BTreeMap<u32, f64>> {
        let cur: BTreeMap<u32, u64> = samples
            .iter()
            .filter_map(|s| Some((s.pid, s.ticks?)))
            .collect();
        let (prev, at) = self.prev.replace((cur.clone(), now))?;
        let dt = now.saturating_sub(at);
        let stale = Duration::from_secs(30).max(Duration::from_secs(4 * u64::from(interval)));
        if dt.is_zero() || dt > stale || clk_tck == 0 || ncpu == 0 {
            return None;
        }
        let denom = dt.as_secs_f64() * clk_tck as f64 * ncpu as f64;
        Some(
            cur.iter()
                .filter_map(|(pid, t)| {
                    let p = prev.get(pid)?;
                    let pct = t.saturating_sub(*p) as f64 / denom * 100.0;
                    (pct >= CPU_MIN_PERCENT).then_some((*pid, pct))
                })
                .collect(),
        )
    }

    pub fn reset(&mut self) {
        self.prev = None;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppGroup {
    pub key: AppKey,
    pub value: f64,
    /// comm of the group's largest process (fallback name).
    pub comm: String,
}

/// Sums per app; values under `min` are dropped after grouping.
pub fn group(values: &BTreeMap<u32, f64>, samples: &[ProcSample], min: f64) -> Vec<AppGroup> {
    let mut groups: BTreeMap<AppKey, (f64, f64, String)> = BTreeMap::new();
    for s in samples {
        let Some(v) = values.get(&s.pid) else {
            continue;
        };
        let key = app_of(s.cgroup.as_deref(), &s.comm, s.pid, s.ppid);
        let slot = groups.entry(key).or_insert((0.0, f64::MIN, String::new()));
        slot.0 += v;
        if *v > slot.1 {
            slot.1 = *v;
            slot.2 = s.comm.clone();
        }
    }
    groups
        .into_iter()
        .filter(|(_, (v, _, _))| *v >= min)
        .map(|(key, (value, _, comm))| AppGroup { key, value, comm })
        .collect()
}

/// Sorted descending; when the sum exceeds `overall` every row is scaled
/// by `overall / sum` (never up); the first `limit` rows.
pub fn reconcile(mut groups: Vec<AppGroup>, overall: f64, limit: usize) -> Vec<AppGroup> {
    groups.sort_by(|a, b| b.value.total_cmp(&a.value).then_with(|| a.key.cmp(&b.key)));
    let sum: f64 = groups.iter().map(|g| g.value).sum();
    if sum > 0.0 && overall.is_finite() && sum > overall {
        let scale = (overall.max(0.0) / sum).min(1.0);
        for g in &mut groups {
            g.value *= scale;
        }
    }
    groups.truncate(limit);
    groups
}

/// Top 30 pids by RSS (the PSS candidates).
pub fn memory_candidates(samples: &[ProcSample]) -> Vec<u32> {
    let mut by_rss: Vec<(u64, u32)> = samples
        .iter()
        .filter_map(|s| Some((s.rss?, s.pid)))
        .collect();
    by_rss.sort_by(|a, b| b.cmp(a));
    by_rss
        .into_iter()
        .take(MEMORY_CANDIDATES)
        .map(|(_, pid)| pid)
        .collect()
}

/// PSS where known, else RSS, per pid (bytes).
pub fn memory_values(samples: &[ProcSample]) -> BTreeMap<u32, f64> {
    samples
        .iter()
        .filter_map(|s| Some((s.pid, s.pss.or(s.rss)? as f64)))
        .filter(|(_, v)| *v > 0.0)
        .collect()
}

/// CPU share + GPU share per app, at least 2, capped at 100, top 15.
pub fn energy(cpu: &[AppGroup], gpu: &[AppGroup]) -> Vec<AppGroup> {
    let mut sum: BTreeMap<AppKey, AppGroup> = BTreeMap::new();
    for g in cpu.iter().chain(gpu) {
        sum.entry(g.key.clone())
            .and_modify(|s| s.value += g.value)
            .or_insert_with(|| g.clone());
    }
    let mut out: Vec<AppGroup> = sum
        .into_values()
        .filter(|g| g.value >= ENERGY_MIN)
        .map(|mut g| {
            g.value = g.value.min(100.0);
            g
        })
        .collect();
    out.sort_by(|a, b| b.value.total_cmp(&a.value).then_with(|| a.key.cmp(&b.key)));
    out.truncate(APP_LIMIT);
    out
}

/// One row of an `apps` list (§7.1).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AppItem {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    pub name: String,
    pub value: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(pid: u32, cgroup: &str, comm: &str, ticks: u64) -> ProcSample {
        ProcSample {
            pid,
            ppid: 1,
            uid: 1000,
            comm: comm.into(),
            ticks: Some(ticks),
            cgroup: Some(cgroup.into()),
            ..Default::default()
        }
    }

    const BASE: &str = "/user.slice/user-1000.slice/user@1000.service/app.slice/";

    #[test]
    fn stat_with_odd_comm() {
        let s = parse_pid_stat(
            "123 (a) b (c)) S 77 123 123 0 -1 4194304 1 0 0 0 34133 30300 0 0 20 0 1 0 1 0 0",
        )
        .unwrap();
        assert_eq!(
            (s.comm.as_str(), s.ppid, s.ticks, s.start),
            ("a) b (c)", 77, 34133 + 30300, 1)
        );
        // Older stat lines without field 22 still parse.
        assert_eq!(
            parse_pid_stat("9 (x) S 1 9 9 0 -1 0 0 0 0 0 5 6").map(|s| (s.ticks, s.start)),
            Some((11, 0))
        );
        assert!(parse_pid_stat("garbage").is_none());
        assert_eq!(
            parse_cgroup("0::/init.scope\n").as_deref(),
            Some("/init.scope")
        );
        assert_eq!(
            parse_statm_rss("1295299 51609 29235 2 0 100543 0", 4096),
            Some(51609 * 4096)
        );
        assert_eq!(
            parse_smaps_pss("Rss:  1 kB\nPss:                 748 kB\n"),
            Some(748 * 1024)
        );
    }

    #[test]
    fn pid_stat_reads_the_state() {
        // Review Focus 1: an exited process its parent has not reaped yet.
        let s = parse_pid_stat(
            "4242 (sleep) Z 1 4242 4100 0 -1 4227084 0 0 0 0 0 0 0 0 20 0 1 0 5000 0 0",
        )
        .unwrap();
        assert_eq!((s.state, s.ppid, s.start), ('Z', 1, 5000));
        assert_eq!(
            parse_pid_stat("9 (x) S 1 9 9 0 -1 0 0 0 0 0 5 6").map(|s| s.state),
            Some('S')
        );
        assert!(parse_pid_stat("9 (x)").is_none());
    }

    #[test]
    fn apps_come_from_the_deepest_unit() {
        let k = |cg: &str| app_of(Some(&format!("{BASE}{cg}")), "x", 100, 1);
        assert_eq!(k("app-gnome-copyq-2904.scope"), AppKey::App("copyq".into()));
        assert_eq!(
            k("app-com.anthropic.Claude-3196.scope"),
            AppKey::App("com.anthropic.Claude".into())
        );
        assert_eq!(
            k("app-gnome-org.gnome.Evolution\\x2dalarm\\x2dnotify-2442.scope"),
            AppKey::App("org.gnome.Evolution-alarm-notify".into())
        );
        assert_eq!(
            k("app-org.gnome.Terminal.slice/vte-spawn-1b2c3d4e-0000-1111-2222-333344445555.scope"),
            AppKey::App("org.gnome.Terminal".into())
        );
        assert_eq!(
            k("app-gnome-org.gnome.Nautilus@a1b2.service"),
            AppKey::App("org.gnome.Nautilus".into())
        );
        assert_eq!(
            k("snap.firefox.firefox-1b2c3d4e-0000-1111-2222-333344445555.scope"),
            AppKey::App("firefox_firefox".into())
        );
        assert_eq!(
            k("snap.snapd-desktop-integration.snapd-desktop-integration.service"),
            AppKey::App("snapd-desktop-integration_snapd-desktop-integration".into())
        );
        let shell = "/user.slice/user-1000.slice/user@1000.service/session.slice/org.gnome.Shell@wayland.service";
        assert_eq!(
            app_of(Some(shell), "gnome-shell", 2210, 1),
            AppKey::Exe("gnome-shell".into())
        );
        assert_eq!(app_of(Some("/"), "kworker/0:1", 3, 2), AppKey::Kernel);
        assert_eq!(AppKey::App("a".into()).key(), "app:a");
        assert_eq!(AppKey::Kernel.key(), "kernel");
    }

    #[test]
    fn cpu_share_is_of_the_whole_machine() {
        let mut m = ProcessMeter::default();
        let s = |t: u64| Duration::from_secs(t);
        assert_eq!(
            m.update(
                &[sample(10, "/", "a", 0), sample(11, "/", "b", 0)],
                s(0),
                100,
                12,
                2
            ),
            None
        );
        let out = m
            .update(
                &[sample(10, "/", "a", 1200), sample(11, "/", "b", 0)],
                s(2),
                100,
                12,
                2,
            )
            .unwrap();
        assert!((out[&10] - 50.0).abs() < 1e-9); // 1200 ticks / (2 s × 100 × 12) × 100
        assert!(!out.contains_key(&11)); // under 0.01 %
        assert_eq!(
            m.update(&[sample(10, "/", "a", 1300)], s(40), 100, 12, 2),
            None
        ); // stale
    }

    #[test]
    fn grouping_and_scaling() {
        let samples = vec![
            sample(
                1,
                &format!("{BASE}app-org.gnome.Terminal.slice/vte-spawn-x.scope"),
                "yes",
                0,
            ),
            sample(
                2,
                &format!("{BASE}app-org.gnome.Terminal.slice/vte-spawn-y.scope"),
                "yes",
                0,
            ),
            sample(3, &format!("{BASE}app-gnome-copyq-1.scope"), "copyq", 0),
        ];
        let values = BTreeMap::from([(1, 40.0), (2, 38.0), (3, 0.001)]);
        let groups = group(&values, &samples, CPU_MIN_PERCENT);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].key, AppKey::App("org.gnome.Terminal".into()));
        assert_eq!(groups[0].comm, "yes");
        let scaled = reconcile(groups.clone(), 60.0, APP_LIMIT);
        assert!((scaled[0].value - 60.0).abs() < 1e-9);
        let same = reconcile(groups, 90.0, APP_LIMIT);
        assert!((same[0].value - 78.0).abs() < 1e-9); // never scaled up
    }

    #[test]
    fn memory_candidates_and_values() {
        let mut v: Vec<ProcSample> = (0..40)
            .map(|i| ProcSample {
                pid: i,
                rss: Some(u64::from(i) * 1000),
                ..Default::default()
            })
            .collect();
        v[39].pss = Some(10);
        let c = memory_candidates(&v);
        assert_eq!(c.len(), 30);
        assert_eq!(c[0], 39);
        let m = memory_values(&v);
        assert_eq!(m[&39], 10.0);
        assert_eq!(m[&38], 38000.0);
        assert!(!m.contains_key(&0));
    }

    #[test]
    fn energy_adds_cpu_and_gpu_and_filters() {
        let g = |id: &str, v: f64| AppGroup {
            key: AppKey::App(id.into()),
            value: v,
            comm: id.into(),
        };
        let out = energy(
            &[g("a", 1.5), g("b", 95.0), g("c", 1.0)],
            &[g("a", 1.0), g("b", 20.0)],
        );
        let got: Vec<_> = out.iter().map(|x| (x.key.key(), x.value)).collect();
        assert_eq!(
            got,
            [("app:b".to_string(), 100.0), ("app:a".to_string(), 2.5)]
        );
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The demand-driven sampling plan (§4.1): which kinds to read, how often,
//! and when the timer must wake. Rules mirror Vorssaint's plan tests.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use super::{Family, Kind, Lease, Mono, Need, Needs, Sampling};

/// The tick that opens the panel skips GPU kinds; this one-shot reads them.
pub const GPU_DEFER: Duration = Duration::from_millis(900);

pub struct PlanInput<'a> {
    pub running: &'a BTreeSet<Family>,
    pub leases: &'a [Lease],
    /// Needs of the alerts that are switched on, per family (rule 8).
    pub alerts: &'a BTreeMap<Family, Needs>,
    /// Seconds per tick, 1, 2 or 5.
    pub interval: u32,
    /// The `system_power` capability is granted (rule 6).
    pub power_granted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SamplingPlan {
    pub interval: u32,
    /// A panel, detail or settings lease exists (rule 3).
    pub foreground: bool,
    /// Kind → read every `stride` ticks.
    pub strides: BTreeMap<Kind, u32>,
    /// Timer period in ticks (gcd of the strides); 0 = no timer.
    pub wake_ticks: u32,
    pub sampling: BTreeMap<Family, Sampling>,
}

/// Kinds one need reads (§6.5 table).
pub fn kinds_for(f: Family, need: Need, gpu_running: bool, power_granted: bool) -> Vec<Kind> {
    use Family as F;
    use Kind as K;
    match (f, need) {
        (F::Cpu, Need::Usage | Need::Uptime) => vec![K::Cpu],
        (F::Cpu, Need::Temperature) => vec![K::CpuTemp],
        (F::Cpu, Need::Cores) => vec![K::Cores],
        (F::Cpu, Need::Apps) => vec![K::ProcsCpu],
        (F::Gpu, Need::Usage) => vec![K::Gpu],
        (F::Gpu, Need::Temperature) => vec![K::GpuTemp],
        (F::Gpu, Need::Apps) => vec![K::ProcsGpu],
        (F::Memory, Need::Usage) => vec![K::Memory],
        (F::Memory, Need::Apps) => vec![K::ProcsMem],
        (F::Network, Need::Rates) => vec![K::Network],
        (F::Network, Need::Addresses) => vec![K::Addresses],
        (F::Disk, Need::Usage) => vec![K::DiskUsage],
        (F::Disk, Need::Activity) => vec![K::DiskIo],
        (F::Disk, Need::Smart) => vec![K::Smart],
        (F::Power, Need::Battery) => vec![K::Power],
        (F::Power, Need::Power) if power_granted => vec![K::Power, K::SystemPower],
        (F::Power, Need::Power) => vec![K::Power],
        (F::Power, Need::Peripherals) => vec![K::Peripherals],
        (F::Power, Need::EnergyApps) if gpu_running => vec![K::ProcsCpu, K::ProcsGpu],
        (F::Power, Need::EnergyApps) => vec![K::ProcsCpu],
        (F::Usb, Need::Devices) => vec![K::Usb],
        _ => Vec::new(),
    }
}

/// Kinds without a background target: cores, addresses, process tables,
/// SMART (rules 4, 5, 7).
fn foreground_only(k: Kind) -> bool {
    k.targets().1.is_none()
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

fn raise(map: &mut BTreeMap<Family, Sampling>, f: Family, s: Sampling) {
    let slot = map.entry(f).or_insert(Sampling::Idle);
    if s == Sampling::Foreground || *slot == Sampling::Idle {
        *slot = s;
    }
}

impl SamplingPlan {
    pub fn compute(input: &PlanInput<'_>) -> SamplingPlan {
        let interval = input.interval.max(1);
        let live = |f: &Family| input.running.contains(f);
        let foreground = input
            .leases
            .iter()
            .any(|l| l.client.is_foreground() && live(&l.family));
        let gpu_running = input.running.contains(&Family::Gpu);
        let mut targets: BTreeMap<Kind, u32> = BTreeMap::new();
        let mut sampling = BTreeMap::new();
        let mut want =
            |k: Kind, fg_request: bool, f: Family, sampling: &mut BTreeMap<Family, Sampling>| {
                if foreground_only(k) && !fg_request {
                    return;
                }
                let (fg, bg) = k.targets();
                let secs = if foreground {
                    fg
                } else {
                    match bg {
                        Some(bg) => bg,
                        None => return,
                    }
                };
                targets
                    .entry(k)
                    .and_modify(|t| *t = (*t).min(secs))
                    .or_insert(secs);
                raise(
                    sampling,
                    f,
                    if fg_request {
                        Sampling::Foreground
                    } else {
                        Sampling::Background
                    },
                );
            };
        for lease in input.leases.iter().filter(|l| live(&l.family)) {
            for need in &lease.needs {
                for k in kinds_for(lease.family, *need, gpu_running, input.power_granted) {
                    want(k, lease.client.is_foreground(), lease.family, &mut sampling);
                }
            }
        }
        for (family, needs) in input.alerts.iter().filter(|(f, _)| live(f)) {
            for need in needs {
                for k in kinds_for(*family, *need, gpu_running, input.power_granted) {
                    want(k, false, *family, &mut sampling);
                }
            }
        }
        let strides: BTreeMap<Kind, u32> = targets
            .into_iter()
            .map(|(k, secs)| (k, secs.div_ceil(interval).max(1)))
            .collect();
        let wake_ticks = strides.values().fold(0, |acc, s| gcd(acc, *s));
        SamplingPlan {
            interval,
            foreground,
            strides,
            wake_ticks,
            sampling,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.strides.is_empty()
    }

    pub fn period(&self) -> Option<Duration> {
        (self.wake_ticks > 0)
            .then(|| Duration::from_secs(u64::from(self.wake_ticks * self.interval)))
    }

    pub fn sampling_of(&self, f: Family) -> Sampling {
        self.sampling.get(&f).copied().unwrap_or_default()
    }

    pub fn has(&self, k: Kind) -> bool {
        self.strides.contains_key(&k)
    }
}

/// Which planned kinds are due: never read, the tick counter reached the
/// kind's next tick, or the last read is at least one stride old (so an
/// immediate re-plan tick does not wait for the counter).
#[derive(Clone, Debug, Default)]
pub struct DueTracker {
    tick: u64,
    next: BTreeMap<Kind, u64>,
    last: BTreeMap<Kind, Mono>,
}

impl DueTracker {
    pub fn advance(&mut self, ticks: u32) {
        self.tick += u64::from(ticks);
    }

    pub fn due(&self, plan: &SamplingPlan, now: Mono) -> Vec<Kind> {
        plan.strides
            .iter()
            .filter(|(k, stride)| match self.last.get(k) {
                None => true,
                Some(at) => {
                    let age = now.saturating_sub(*at);
                    self.tick >= self.next.get(k).copied().unwrap_or(0)
                        || age >= Duration::from_secs(u64::from(**stride * plan.interval))
                }
            })
            .map(|(k, _)| *k)
            .collect()
    }

    pub fn mark(&mut self, k: Kind, stride: u32, now: Mono) {
        self.next.insert(k, self.tick + u64::from(stride));
        self.last.insert(k, now);
    }

    pub fn forget(&mut self, k: Kind) {
        self.next.remove(&k);
        self.last.remove(&k);
    }

    pub fn last_read(&self, k: Kind) -> Option<Mono> {
        self.last.get(&k).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::{Client, Lease, Need};

    fn lease(family: Family, client: Client, needs: &[Need]) -> Lease {
        Lease {
            family,
            client,
            needs: needs.iter().copied().collect(),
        }
    }

    fn all() -> BTreeSet<Family> {
        Family::ALL.into_iter().collect()
    }

    fn plan(
        running: &BTreeSet<Family>,
        leases: &[Lease],
        alerts: &BTreeMap<Family, Needs>,
        i: u32,
        granted: bool,
    ) -> SamplingPlan {
        SamplingPlan::compute(&PlanInput {
            running,
            leases,
            alerts,
            interval: i,
            power_granted: granted,
        })
    }

    fn none() -> BTreeMap<Family, Needs> {
        BTreeMap::new()
    }

    #[test]
    fn nothing_is_read_without_a_consumer() {
        let p = plan(&all(), &[], &none(), 2, false);
        assert!(p.is_empty());
        assert_eq!(p.wake_ticks, 0);
        assert_eq!(p.period(), None);
        assert_eq!(p.sampling_of(Family::Cpu), Sampling::Idle);
    }

    #[test]
    fn usb_is_read_only_while_a_surface_shows_it() {
        let p = plan(
            &all(),
            &[lease(Family::Usb, Client::Panel, &[Need::Devices])],
            &none(),
            2,
            false,
        );
        assert_eq!(p.strides.get(&Kind::Usb), Some(&1));
        let p = plan(
            &all(),
            &[lease(Family::Usb, Client::Topbar, &[Need::Devices])],
            &none(),
            2,
            false,
        );
        assert_eq!(p.strides.get(&Kind::Usb), Some(&5));
        let p = plan(
            &all(),
            &[lease(Family::Cpu, Client::Panel, &[Need::Usage])],
            &none(),
            2,
            false,
        );
        assert!(!p.has(Kind::Usb));
    }

    #[test]
    fn cores_need_a_foreground_cpu_lease_asking_for_them() {
        let topbar = plan(
            &all(),
            &[lease(
                Family::Cpu,
                Client::Topbar,
                &[Need::Usage, Need::Cores],
            )],
            &none(),
            2,
            false,
        );
        assert!(topbar.has(Kind::Cpu) && !topbar.has(Kind::Cores));
        let panel = plan(
            &all(),
            &[lease(Family::Cpu, Client::Panel, &[Need::Usage])],
            &none(),
            2,
            false,
        );
        assert!(!panel.has(Kind::Cores));
        let cores = plan(
            &all(),
            &[lease(Family::Cpu, Client::Panel, &[Need::Cores])],
            &none(),
            2,
            false,
        );
        assert!(cores.has(Kind::Cores));
        let alerts = BTreeMap::from([(Family::Cpu, Needs::from([Need::Usage]))]);
        assert!(!plan(&all(), &[], &alerts, 2, false).has(Kind::Cores));
    }

    #[test]
    fn a_family_that_is_not_running_is_never_read() {
        let running = BTreeSet::from([Family::Memory]);
        let p = plan(
            &running,
            &[lease(
                Family::Cpu,
                Client::Settings,
                &[Need::Usage, Need::Temperature],
            )],
            &BTreeMap::from([(Family::Cpu, Needs::from([Need::Usage]))]),
            2,
            false,
        );
        assert!(p.is_empty());
        assert!(!p.foreground);
    }

    #[test]
    fn background_cadences_follow_the_table() {
        let leases = [
            lease(Family::Power, Client::Topbar, &[Need::Peripherals]),
            lease(Family::Cpu, Client::Topbar, &[Need::Temperature]),
            lease(Family::Disk, Client::Topbar, &[Need::Usage, Need::Activity]),
        ];
        let p = plan(&all(), &leases, &none(), 2, false);
        assert!(!p.foreground);
        assert_eq!(p.strides[&Kind::Peripherals], 30); // once a minute
        assert_eq!(p.strides[&Kind::CpuTemp], 8); // ceil(15 / 2)
        assert_eq!(p.strides[&Kind::DiskUsage], 5); // 10 s, below the 15 s disk gap
        assert_eq!(p.strides[&Kind::DiskIo], 5);
        assert_eq!(p.wake_ticks, 1); // gcd(30, 8, 5)
        let p = plan(&all(), &leases[..1], &none(), 2, false);
        assert_eq!(p.wake_ticks, 30);
        assert_eq!(p.period(), Some(Duration::from_secs(60)));
        let p = plan(
            &all(),
            &[leases[0].clone(), leases[2].clone()],
            &none(),
            2,
            false,
        );
        assert_eq!(p.wake_ticks, 5);
    }

    #[test]
    fn foreground_reads_every_tick() {
        let leases = [
            lease(Family::Cpu, Client::Panel, &[Need::Usage]),
            lease(Family::Disk, Client::Topbar, &[Need::Usage]),
            lease(Family::Power, Client::Topbar, &[Need::Peripherals]),
        ];
        let p = plan(&all(), &leases, &none(), 2, false);
        assert!(p.foreground);
        assert_eq!(p.strides[&Kind::Cpu], 1);
        assert_eq!(p.strides[&Kind::DiskUsage], 1);
        assert_eq!(p.strides[&Kind::Peripherals], 8); // ceil(15 / 2)
        assert_eq!(p.wake_ticks, 1);
        assert_eq!(p.period(), Some(Duration::from_secs(2)));
    }

    #[test]
    fn system_power_needs_the_capability() {
        let leases = [lease(Family::Power, Client::Topbar, &[Need::Power])];
        let p = plan(&all(), &leases, &none(), 2, false);
        assert!(p.has(Kind::Power) && !p.has(Kind::SystemPower));
        let p = plan(&all(), &leases, &none(), 2, true);
        assert_eq!(p.strides[&Kind::SystemPower], 1);
    }

    #[test]
    fn alerts_sample_at_the_background_cadence() {
        let alerts = BTreeMap::from([
            (Family::Cpu, Needs::from([Need::Temperature])),
            (Family::Disk, Needs::from([Need::Usage])),
        ]);
        let p = plan(&all(), &[], &alerts, 2, false);
        assert!(!p.foreground);
        assert_eq!(p.strides[&Kind::CpuTemp], 8);
        assert_eq!(p.strides[&Kind::DiskUsage], 5);
        assert_eq!(p.sampling_of(Family::Cpu), Sampling::Background);
        assert_eq!(p.sampling_of(Family::Memory), Sampling::Idle);
    }

    #[test]
    fn energy_apps_read_gpu_processes_only_when_the_gpu_monitor_runs() {
        let leases = [lease(Family::Power, Client::Panel, &[Need::EnergyApps])];
        let p = plan(&all(), &leases, &none(), 1, false);
        assert!(p.has(Kind::ProcsCpu) && p.has(Kind::ProcsGpu));
        let running: BTreeSet<_> = all().into_iter().filter(|f| *f != Family::Gpu).collect();
        let p = plan(&running, &leases, &none(), 1, false);
        assert!(p.has(Kind::ProcsCpu) && !p.has(Kind::ProcsGpu));
        let topbar = [lease(Family::Power, Client::Topbar, &[Need::EnergyApps])];
        assert!(plan(&all(), &topbar, &none(), 1, false).is_empty());
    }

    #[test]
    fn sampling_is_reported_per_family() {
        let leases = [
            lease(Family::Cpu, Client::Panel, &[Need::Usage]),
            lease(Family::Memory, Client::Topbar, &[Need::Usage]),
        ];
        let p = plan(&all(), &leases, &none(), 5, false);
        assert_eq!(p.sampling_of(Family::Cpu), Sampling::Foreground);
        assert_eq!(p.sampling_of(Family::Memory), Sampling::Background);
        assert_eq!(p.sampling_of(Family::Gpu), Sampling::Idle);
        assert_eq!(p.strides[&Kind::Memory], 1);
        assert_eq!(p.strides[&Kind::Cpu], 1);
    }

    #[test]
    fn process_memory_reads_every_eight_seconds() {
        let leases = [lease(
            Family::Memory,
            Client::Panel,
            &[Need::Usage, Need::Apps],
        )];
        assert_eq!(
            plan(&all(), &leases, &none(), 2, false).strides[&Kind::ProcsMem],
            4
        );
        assert_eq!(
            plan(&all(), &leases, &none(), 5, false).strides[&Kind::ProcsMem],
            2
        );
    }

    #[test]
    fn due_tracker_uses_ticks_and_age() {
        let leases = [lease(Family::Usb, Client::Topbar, &[Need::Devices])];
        let p = plan(&all(), &leases, &none(), 2, false); // usb stride 5
        let mut d = DueTracker::default();
        let t = |s: u64| Duration::from_secs(s);
        assert_eq!(d.due(&p, t(0)), vec![Kind::Usb]); // never read
        d.mark(Kind::Usb, 5, t(0));
        d.advance(1);
        assert!(d.due(&p, t(2)).is_empty());
        d.advance(4);
        assert_eq!(d.due(&p, t(10)), vec![Kind::Usb]);
        d.mark(Kind::Usb, 5, t(10));
        // An immediate re-plan tick (no advance) waits unless the read is old.
        assert!(d.due(&p, t(15)).is_empty());
        assert_eq!(d.due(&p, t(20)), vec![Kind::Usb]);
        assert_eq!(d.last_read(Kind::Usb), Some(t(10)));
        d.forget(Kind::Usb);
        assert_eq!(d.due(&p, t(11)), vec![Kind::Usb]);
    }
}

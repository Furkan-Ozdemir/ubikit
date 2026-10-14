// SPDX-License-Identifier: GPL-3.0-or-later
//! Alert rules (§3.11, §4.15, R§5): a 12-second sustained gate over distinct
//! fresh readings, per-kind repeat limits, and the disk/battery conditions.

use std::collections::BTreeMap;
use std::time::Duration;

use super::Mono;

pub const SUSTAIN: Duration = Duration::from_secs(12);
pub const LOW_DISK_MIN_TOTAL: u64 = 10_000_000_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SustainedGate {
    held_since: Option<Mono>,
    last_read_at: Option<Mono>,
}

impl SustainedGate {
    /// Below the threshold, a missing reading or a missing time resets the
    /// window; the same `read_at` again (a carried value) is ignored.
    pub fn should_alert(
        &mut self,
        reading: Option<f64>,
        threshold: f64,
        read_at: Option<Mono>,
    ) -> bool {
        let (Some(v), Some(at)) = (reading, read_at) else {
            self.reset();
            return false;
        };
        if v.is_nan() || v < threshold {
            self.reset();
            return false;
        }
        if self.last_read_at == Some(at) {
            return false;
        }
        self.last_read_at = Some(at);
        let since = *self.held_since.get_or_insert(at);
        at.saturating_sub(since) >= SUSTAIN
    }

    pub fn reset(&mut self) {
        self.held_since = None;
        self.last_read_at = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlertKind {
    Cpu,
    CpuTemperature,
    Memory,
    Disk,
    Battery,
    BatteryTemperature,
}

impl AlertKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AlertKind::Cpu => "cpu",
            AlertKind::CpuTemperature => "cpu_temperature",
            AlertKind::Memory => "memory",
            AlertKind::Disk => "disk",
            AlertKind::Battery => "battery",
            AlertKind::BatteryTemperature => "battery_temperature",
        }
    }
}

/// Per-kind repeat limit. In memory only; recorded when a send is *tried*
/// (D28), so a failing notification service cannot loop.
#[derive(Clone, Debug, Default)]
pub struct Cooldown {
    last: BTreeMap<AlertKind, Mono>,
}

impl Cooldown {
    pub fn try_fire(&mut self, kind: AlertKind, now: Mono, minutes: u32) -> bool {
        let window = Duration::from_secs(u64::from(minutes) * 60);
        if let Some(at) = self.last.get(&kind) {
            if now.saturating_sub(*at) < window {
                return false;
            }
        }
        self.last.insert(kind, now);
        true
    }
}

/// The first volume of at least 10 GB, in display order, decides; returns
/// its name when its free share is below `threshold` percent.
pub fn low_disk(volumes: &[(String, u64, u64)], threshold: u32) -> Option<&str> {
    let (name, total, available) = volumes
        .iter()
        .find(|(_, total, _)| *total >= LOW_DISK_MIN_TOTAL)?;
    let free = *available as f64 / *total as f64 * 100.0;
    (free < f64::from(threshold)).then_some(name.as_str())
}

/// Has a battery, is not charging and is at or below the threshold.
pub fn low_battery(present: bool, charging: bool, charge: Option<f64>, threshold: u32) -> bool {
    present
        && !charging
        && charge.is_some_and(|c| c.is_finite() && (c * 100.0).round() <= f64::from(threshold))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: u64) -> Option<Mono> {
        Some(Duration::from_secs(s))
    }

    #[test]
    fn sustained_gate_matches_vorssaint() {
        let mut g = SustainedGate::default();
        assert!(!g.should_alert(Some(99.0), 90.0, t(100)));
        assert!(!g.should_alert(Some(99.0), 90.0, t(108)));
        assert!(g.should_alert(Some(99.0), 90.0, t(112)));
    }

    #[test]
    fn the_same_reading_never_alerts() {
        let mut g = SustainedGate::default();
        for _ in 0..60 {
            assert!(!g.should_alert(Some(99.0), 90.0, t(100)));
        }
    }

    #[test]
    fn cooling_resets_the_window() {
        let mut g = SustainedGate::default();
        g.should_alert(Some(99.0), 90.0, t(100));
        g.should_alert(Some(80.0), 90.0, t(108));
        assert!(!g.should_alert(Some(99.0), 90.0, t(112)));
        assert!(!g.should_alert(Some(99.0), 90.0, t(120)));
        assert!(g.should_alert(Some(99.0), 90.0, t(124)));
    }

    #[test]
    fn missing_reading_or_time_never_alerts() {
        let mut g = SustainedGate::default();
        g.should_alert(Some(99.0), 90.0, t(100));
        assert!(!g.should_alert(None, 90.0, t(120)));
        assert!(!g.should_alert(Some(99.0), 90.0, None));
        assert!(!g.should_alert(Some(f64::NAN), 90.0, t(130)));
    }

    #[test]
    fn cooldown_is_per_kind() {
        let mut c = Cooldown::default();
        let s = |x: u64| Duration::from_secs(x);
        assert!(c.try_fire(AlertKind::Cpu, s(0), 2));
        assert!(!c.try_fire(AlertKind::Cpu, s(60), 2));
        assert!(c.try_fire(AlertKind::Disk, s(60), 2));
        assert!(c.try_fire(AlertKind::Cpu, s(120), 2));
    }

    #[test]
    fn low_disk_checks_the_first_large_volume() {
        let vols = vec![
            ("Small".to_string(), 8_000_000_000, 1),
            ("System".to_string(), 250_000_000_000, 20_000_000_000),
            ("Data".to_string(), 1_000_000_000_000, 1),
        ];
        assert_eq!(low_disk(&vols, 10), Some("System")); // 8 % free
        assert_eq!(low_disk(&vols, 5), None); // only the first large one counts
    }

    #[test]
    fn low_battery_needs_a_discharging_battery() {
        assert!(low_battery(true, false, Some(0.15), 15));
        assert!(!low_battery(true, true, Some(0.05), 15));
        assert!(!low_battery(false, false, Some(0.05), 15));
        assert!(!low_battery(true, false, Some(0.16), 15));
        assert!(!low_battery(true, false, None, 15));
    }
}

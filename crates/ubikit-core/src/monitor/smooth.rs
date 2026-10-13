// SPDX-License-Identifier: GPL-3.0-or-later
//! Carry-over and smoothing of what the UI sees (§4.2, R§1.3).

use std::time::Duration;

use super::Mono;

pub const CPU_CARRY_MISSES: u32 = 3;
pub const MEMORY_CARRY: (u32, Duration) = (4, Duration::from_secs(12));
const TEMPERATURE_MISSES: u32 = 4;

/// Keeps the last good value through a few failed reads.
#[derive(Clone, Debug)]
pub struct Carry<T> {
    value: Option<T>,
    read_at: Option<Mono>,
    misses: u32,
    max_misses: u32,
    max_age: Option<Duration>,
}

impl<T: Clone> Carry<T> {
    pub fn new(max_misses: u32, max_age: Option<Duration>) -> Self {
        Carry {
            value: None,
            read_at: None,
            misses: 0,
            max_misses,
            max_age,
        }
    }

    pub fn fresh(&mut self, value: T, now: Mono) {
        self.value = Some(value);
        self.read_at = Some(now);
        self.misses = 0;
    }

    /// A failed read: the old value while within the limits, then `None`.
    pub fn miss(&mut self, now: Mono) -> Option<T> {
        self.misses += 1;
        let too_old = match (self.max_age, self.read_at) {
            (Some(max), Some(at)) => now.saturating_sub(at) > max,
            _ => false,
        };
        if self.misses > self.max_misses || too_old {
            self.clear();
        }
        self.value.clone()
    }

    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    /// When the carried value was really read (never the carry time).
    pub fn read_at(&self) -> Option<Mono> {
        self.read_at
    }

    pub fn clear(&mut self) {
        self.value = None;
        self.read_at = None;
        self.misses = 0;
    }
}

/// GPU usage: clamped to 0..1; rising at most +0.20 per sample, falling as
/// `prev × 0.35 + raw × 0.65`; the first sample is raw; 3 misses carried.
#[derive(Clone, Debug)]
pub struct GpuSmoother {
    carry: Carry<f64>,
}

impl Default for GpuSmoother {
    fn default() -> Self {
        GpuSmoother {
            carry: Carry::new(3, None),
        }
    }
}

impl GpuSmoother {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, raw: Option<f64>, now: Mono) -> Option<f64> {
        let Some(raw) = raw.filter(|r| r.is_finite()) else {
            return self.carry.miss(now);
        };
        let raw = raw.clamp(0.0, 1.0);
        let shown = match self.carry.value().copied() {
            None => raw,
            Some(prev) if raw > prev => raw.min(prev + 0.20),
            Some(prev) => prev * 0.35 + raw * 0.65,
        };
        self.carry.fresh(shown, now);
        Some(shown)
    }
}

/// Valid: above 1 and below 125 °C; CPU and GPU chips also at least 10 °C.
pub fn valid_temperature(c: f64, chip: bool) -> bool {
    c.is_finite() && c > 1.0 && c < 125.0 && (!chip || c >= 10.0)
}

/// Reuses the last valid reading for ≤ 4 misses and ≤ max(12 s, 2.2 ×
/// stride). The returned time is the real read time, so a carried value can
/// never age into a sustained alert.
#[derive(Clone, Debug)]
pub struct TemperatureCache {
    chip: bool,
    value: Option<(f64, Mono)>,
    misses: u32,
}

impl TemperatureCache {
    pub fn new(chip: bool) -> Self {
        TemperatureCache {
            chip,
            value: None,
            misses: 0,
        }
    }

    pub fn update(&mut self, raw: Option<f64>, now: Mono, stride_secs: u32) -> Option<(f64, Mono)> {
        if let Some(c) = raw.filter(|c| valid_temperature(*c, self.chip)) {
            self.value = Some((c, now));
            self.misses = 0;
            return self.value;
        }
        self.misses += 1;
        let max_age =
            Duration::from_secs(12).max(Duration::from_secs_f64(2.2 * f64::from(stride_secs)));
        match self.value {
            Some((_, at))
                if self.misses <= TEMPERATURE_MISSES && now.saturating_sub(at) <= max_age =>
            {
                self.value
            }
            _ => {
                self.value = None;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: f64) -> Mono {
        Duration::from_secs_f64(s)
    }

    #[test]
    fn carry_holds_three_misses_then_drops() {
        let mut c = Carry::new(CPU_CARRY_MISSES, None);
        c.fresh(0.5, t(0.0));
        assert_eq!(c.miss(t(1.0)), Some(0.5));
        assert_eq!(c.miss(t(2.0)), Some(0.5));
        assert_eq!(c.miss(t(3.0)), Some(0.5));
        assert_eq!(c.miss(t(4.0)), None);
        assert_eq!(c.read_at(), None);
    }

    #[test]
    fn memory_carry_also_stops_after_twelve_seconds() {
        let mut c = Carry::new(MEMORY_CARRY.0, Some(MEMORY_CARRY.1));
        c.fresh(1u64, t(0.0));
        assert_eq!(c.miss(t(12.0)), Some(1));
        assert_eq!(c.miss(t(12.5)), None);
    }

    #[test]
    fn gpu_smoothing_formula() {
        let mut g = GpuSmoother::new();
        assert_eq!(g.push(Some(0.5), t(0.0)), Some(0.5)); // first is raw
        assert_eq!(g.push(Some(1.0), t(1.0)), Some(0.7)); // +0.20 cap
        let falling = g.push(Some(0.1), t(2.0)).unwrap();
        assert!((falling - (0.7 * 0.35 + 0.1 * 0.65)).abs() < 1e-9);
        assert_eq!(g.push(Some(3.0), t(3.0)).map(|v| v <= 1.0), Some(true));
        let held = g.push(None, t(4.0));
        assert!(held.is_some());
        g.push(None, t(5.0));
        g.push(None, t(6.0));
        assert_eq!(g.push(None, t(7.0)), None);
    }

    #[test]
    fn temperature_validity() {
        assert!(valid_temperature(67.0, true));
        assert!(!valid_temperature(9.0, true));
        assert!(valid_temperature(9.0, false));
        assert!(!valid_temperature(125.0, false));
        assert!(!valid_temperature(1.0, false));
        assert!(!valid_temperature(f64::NAN, false));
    }

    #[test]
    fn temperature_cache_keeps_the_real_read_time() {
        let mut c = TemperatureCache::new(true);
        assert_eq!(c.update(Some(70.0), t(0.0), 1), Some((70.0, t(0.0))));
        assert_eq!(c.update(None, t(1.0), 1), Some((70.0, t(0.0))));
        assert_eq!(c.update(Some(500.0), t(2.0), 1), Some((70.0, t(0.0))));
        // 12 s minimum window even with a 1 s stride.
        assert_eq!(c.update(None, t(12.5), 1), None);
        // A 15 s background stride allows 33 s.
        let mut bg = TemperatureCache::new(true);
        bg.update(Some(60.0), t(0.0), 15);
        assert_eq!(bg.update(None, t(30.0), 15), Some((60.0, t(0.0))));
        bg.update(None, t(31.0), 15);
        bg.update(None, t(32.0), 15);
        bg.update(None, t(32.5), 15);
        assert_eq!(bg.update(None, t(32.9), 15), None); // fifth miss
    }
}

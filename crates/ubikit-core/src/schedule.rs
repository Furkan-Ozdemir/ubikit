// SPDX-License-Identifier: GPL-3.0-or-later
//! Schedule math for the one-shot timers of automatic cleanup and background
//! update checks (spec §3.6). Pure: the local time zone sits behind
//! [`LocalTime`], so the core needs no glib; the calendar arithmetic is here.

/// How often a scheduled job runs (`off` / `daily` / `weekly` in GSettings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frequency {
    Off,
    Daily,
    Weekly,
}

impl Frequency {
    /// The setting's value; anything unknown is `Off`.
    pub fn parse(s: &str) -> Frequency {
        match s {
            "daily" => Frequency::Daily,
            "weekly" => Frequency::Weekly,
            _ => Frequency::Off,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Frequency::Off => "off",
            Frequency::Daily => "daily",
            Frequency::Weekly => "weekly",
        }
    }
}

/// A local wall time to run at; `weekday` (ISO 1 = Monday … 7 = Sunday) only
/// matters for [`Frequency::Weekly`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub freq: Frequency,
    pub hour: u32,
    pub minute: u32,
    pub weekday: u32,
}

/// The local calendar fields of one instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalParts {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// ISO 1..=7 (Monday = 1).
    pub weekday: u32,
}

/// The local time zone (the daemon implements it with `glib::DateTime`).
pub trait LocalTime {
    fn parts(&self, utc: i64) -> LocalParts;
    /// UNIX time of a local wall time; `None` when it does not exist (spring-forward gap).
    fn to_utc(&self, year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Option<i64>;
}

/// Delay of a missed automatic cleanup (seconds).
pub const MISSED_CLEAN_S: u32 = 120;
/// Delay of a missed background update check (seconds).
pub const MISSED_CHECK_S: u32 = 180;
/// Deferral while the user is in a manual session (seconds).
pub const BUSY_DEFER_S: u32 = 600;
/// A surface opening re-checks when the last check is older than this (seconds).
pub const STALE_CHECK_S: i64 = 600;
pub const DAY_S: i64 = 86_400;
pub const WEEK_S: i64 = 604_800;

/// First matching local time strictly after `now`; a gap time moves to the first valid minute after it; None when Off.
pub fn next_run(now: i64, plan: &Plan, tz: &dyn LocalTime) -> Option<i64> {
    if plan.freq == Frequency::Off {
        return None;
    }
    let today = tz.parts(now);
    let first = days_from_civil(today.year, today.month, today.day);
    let start = plan.hour.saturating_mul(60).saturating_add(plan.minute);
    // Today through the same weekday next week.
    for days in first..=first + 7 {
        if plan.freq == Frequency::Weekly && iso_weekday(days) != plan.weekday {
            continue;
        }
        let (year, month, day) = civil_from_days(days);
        // A wall time in a gap moves to the first minute after it that exists;
        // in an overlap `to_utc` gives the earliest instant, so it runs once.
        for minute in start..24 * 60 {
            if let Some(at) = tz.to_utc(year, month, day, minute / 60, minute % 60) {
                if at > now {
                    return Some(at);
                }
                break;
            }
        }
    }
    None
}

/// The run armed for `target` was missed: target ≤ now and nothing ran at or after it. `target == None` (first enable) → false.
pub fn missed_run(target: Option<i64>, last_done: Option<i64>, now: i64) -> bool {
    match target {
        Some(target) => target <= now && last_done.is_none_or(|done| done < target),
        None => false,
    }
}

/// When the next update check is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// At this UNIX time.
    At(i64),
    /// This many seconds from now (a missed check).
    After(u32),
}

/// Update checks: None → At(now + every) (no catch-up); last + every ≤ now → After(MISSED_CHECK_S); else At(last + every).
pub fn interval_due(last_check: Option<i64>, now: i64, every: i64) -> Due {
    match last_check {
        None => Due::At(now.saturating_add(every)),
        Some(last) if last.saturating_add(every) <= now => Due::After(MISSED_CHECK_S),
        Some(last) => Due::At(last.saturating_add(every)),
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date of a day count since 1970-01-01.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year as i32, month, day)
}

/// ISO weekday (Monday = 1) of a day count since 1970-01-01 (a Thursday).
fn iso_weekday(days: i64) -> u32 {
    (days + 3).rem_euclid(7) as u32 + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zone with a fixed UTC offset (seconds east).
    struct Fixed(i64);

    fn parts_at(local: i64) -> LocalParts {
        let days = local.div_euclid(DAY_S);
        let secs = local.rem_euclid(DAY_S);
        let (year, month, day) = civil_from_days(days);
        LocalParts {
            year,
            month,
            day,
            hour: (secs / 3600) as u32,
            minute: (secs % 3600 / 60) as u32,
            weekday: iso_weekday(days),
        }
    }

    fn wall(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        days_from_civil(year, month, day) * DAY_S + i64::from(hour) * 3600 + i64::from(minute) * 60
    }

    impl LocalTime for Fixed {
        fn parts(&self, utc: i64) -> LocalParts {
            parts_at(utc + self.0)
        }
        fn to_utc(&self, year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Option<i64> {
            Some(wall(year, month, day, hour, minute) - self.0)
        }
    }

    /// UTC+2, summer UTC+3: last Sunday of March 03:00 → 04:00, last Sunday
    /// of October 04:00 → 03:00 (both at 01:00 UTC).
    struct Eu;

    impl Eu {
        fn last_sunday_0100_utc(year: i32, month: u32) -> i64 {
            let last = days_from_civil(year, month, 31);
            let sunday = last - i64::from(iso_weekday(last) % 7);
            sunday * DAY_S + 3600
        }
        fn offset(utc: i64) -> i64 {
            let year = parts_at(utc).year;
            let summer = Self::last_sunday_0100_utc(year, 3) <= utc
                && utc < Self::last_sunday_0100_utc(year, 10);
            if summer {
                3 * 3600
            } else {
                2 * 3600
            }
        }
    }

    impl LocalTime for Eu {
        fn parts(&self, utc: i64) -> LocalParts {
            parts_at(utc + Self::offset(utc))
        }
        fn to_utc(&self, year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Option<i64> {
            let local = wall(year, month, day, hour, minute);
            [3 * 3600, 2 * 3600]
                .into_iter()
                .map(|offset| local - offset)
                .filter(|&utc| utc + Self::offset(utc) == local)
                .min()
        }
    }

    fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        wall(year, month, day, hour, minute)
    }

    #[test]
    fn calendar_round_trips() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(iso_weekday(days_from_civil(2026, 11, 28)), 6);
        for days in [-1, 0, 59, 365, 11_016, 20_784, 20_819] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
        assert_eq!(Fixed(3 * 3600).parts(utc(2026, 11, 28, 5, 59)).weekday, 6);
    }

    #[test]
    fn frequency_parse_round_trips() {
        for f in [Frequency::Off, Frequency::Daily, Frequency::Weekly] {
            assert_eq!(Frequency::parse(f.as_str()), f);
        }
        assert_eq!(Frequency::parse("hourly"), Frequency::Off);
        assert_eq!(Frequency::parse(""), Frequency::Off);
    }

    #[test]
    fn daily_next_is_today_or_tomorrow() {
        let p = Plan {
            freq: Frequency::Daily,
            hour: 9,
            minute: 0,
            weekday: 1,
        };
        let tz = Fixed(3 * 3600);
        // 2026-11-28 08:59 +03 → same day 09:00; 09:00 exactly → next day
        assert_eq!(
            next_run(utc(2026, 11, 28, 5, 59), &p, &tz),
            Some(utc(2026, 11, 28, 6, 0))
        );
        assert_eq!(
            next_run(utc(2026, 11, 28, 6, 0), &p, &tz),
            Some(utc(2026, 11, 29, 6, 0))
        );
    }

    #[test]
    fn weekly_uses_iso_weekday() {
        // 2026-11-28 is a Saturday (ISO 6).
        let tz = Fixed(3 * 3600);
        let now = utc(2026, 11, 28, 5, 59);
        let plan = |weekday| Plan {
            freq: Frequency::Weekly,
            hour: 9,
            minute: 0,
            weekday,
        };
        assert_eq!(next_run(now, &plan(1), &tz), Some(utc(2026, 11, 30, 6, 0)));
        assert_eq!(next_run(now, &plan(7), &tz), Some(utc(2026, 11, 29, 6, 0)));
        assert_eq!(next_run(now, &plan(6), &tz), Some(utc(2026, 11, 28, 6, 0)));
        // Today's time has passed → the same weekday next week.
        assert_eq!(
            next_run(utc(2026, 11, 28, 6, 0), &plan(6), &tz),
            Some(utc(2026, 12, 5, 6, 0))
        );
    }

    #[test]
    fn off_never_runs() {
        assert_eq!(
            next_run(
                0,
                &Plan {
                    freq: Frequency::Off,
                    hour: 9,
                    minute: 0,
                    weekday: 1
                },
                &Fixed(0)
            ),
            None
        );
    }

    #[test]
    fn dst_gap_moves_forward_and_overlap_runs_once() {
        let p = Plan {
            freq: Frequency::Daily,
            hour: 3,
            minute: 30,
            weekday: 1,
        };
        // 2026-03-29 03:30 does not exist → 04:00 local (+03) = 01:00 UTC.
        assert_eq!(
            next_run(utc(2026, 3, 28, 10, 0), &p, &Eu),
            Some(utc(2026, 3, 29, 1, 0))
        );
        // Past the shifted run that day → the next day's 03:30 (+03).
        assert_eq!(
            next_run(utc(2026, 3, 29, 1, 0), &p, &Eu),
            Some(utc(2026, 3, 30, 0, 30))
        );
        // 2026-10-25 03:30 happens twice → the first one (+03) only.
        assert_eq!(
            next_run(utc(2026, 10, 24, 10, 0), &p, &Eu),
            Some(utc(2026, 10, 25, 0, 30))
        );
        assert_eq!(
            next_run(utc(2026, 10, 25, 0, 30), &p, &Eu),
            Some(utc(2026, 10, 26, 1, 30))
        );
        // Between the two 03:30s (03:15 +02 = 01:15 UTC) → not again that day.
        assert_eq!(
            next_run(utc(2026, 10, 25, 1, 15), &p, &Eu),
            Some(utc(2026, 10, 26, 1, 30))
        );
    }

    #[test]
    fn month_and_year_wrap() {
        let p = Plan {
            freq: Frequency::Daily,
            hour: 0,
            minute: 0,
            weekday: 1,
        };
        let tz = Fixed(3 * 3600);
        // 2026-12-31 23:59 +03 → 2027-01-01 00:00 +03.
        assert_eq!(
            next_run(utc(2026, 12, 31, 20, 59), &p, &tz),
            Some(utc(2026, 12, 31, 21, 0))
        );
        assert_eq!(tz.parts(utc(2026, 12, 31, 21, 0)).year, 2027);
        // Weekly across a month end: Monday after Saturday 2026-10-31.
        let monday = Plan {
            freq: Frequency::Weekly,
            hour: 9,
            minute: 0,
            weekday: 1,
        };
        assert_eq!(
            next_run(utc(2026, 10, 31, 12, 0), &monday, &tz),
            Some(utc(2026, 11, 2, 6, 0))
        );
    }

    #[test]
    fn missed_runs_and_first_enable() {
        assert!(!missed_run(None, None, 1000));
        assert!(missed_run(Some(900), Some(100), 1000));
        assert!(!missed_run(Some(900), Some(950), 1000));
        assert!(!missed_run(Some(1100), None, 1000));
    }

    #[test]
    fn interval_due_rules() {
        assert_eq!(interval_due(None, 1000, DAY_S), Due::At(1000 + DAY_S));
        assert_eq!(interval_due(Some(0), 2 * DAY_S, DAY_S), Due::After(180));
        assert_eq!(
            interval_due(Some(1000), 2000, WEEK_S),
            Due::At(1000 + WEEK_S)
        );
    }
}

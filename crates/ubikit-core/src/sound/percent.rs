// SPDX-License-Identifier: GPL-3.0-or-later
//! Percent text and value clamping (Vorssaint's mixer label rules, R§1.1).

/// Values closer than this to 1.0 count as 100% ("unity").
pub const UNITY_EPSILON: f64 = 0.005;

pub fn is_unity(v: f64) -> bool {
    (v - 1.0).abs() < UNITY_EPSILON
}

/// Whole percent shown to users.
pub fn percent_text(v: f64) -> u32 {
    (v * 100.0).round().max(0.0) as u32
}

/// Parses what a user typed into a percent label: surrounding spaces and a
/// trailing or leading `%` (Turkish writes "%58") are optional, `.` and `,` are decimal separators. Returns a
/// fraction (75 → 0.75) clamped to `[0, max_percent / 100]`, or `None` when
/// the text is not a finite number.
pub fn parse_percent(text: &str, max_percent: u32) -> Option<f64> {
    let t = text.trim();
    let t = t
        .strip_suffix('%')
        .or_else(|| t.strip_prefix('%'))
        .unwrap_or(t)
        .trim();
    if t.is_empty() {
        return None;
    }
    let n: f64 = t.replace(',', ".").parse().ok()?;
    if !n.is_finite() {
        return None;
    }
    // `+ 0.0` turns -0.0 into 0.0.
    Some((n / 100.0).clamp(0.0, f64::from(max_percent) / 100.0) + 0.0)
}

/// App gain: finite values clamped to [0, 2].
pub fn clamp_gain(v: f64) -> Option<f64> {
    v.is_finite().then(|| v.clamp(0.0, 2.0) + 0.0)
}

/// Device level: finite values clamped to [0, 1].
pub fn clamp_level(v: f64) -> Option<f64> {
    v.is_finite().then(|| v.clamp(0.0, 1.0) + 0.0)
}

/// Stored gains keep three decimals (0.1%).
pub fn round_gain(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_the_mixer_label() {
        assert_eq!(parse_percent("75", 200), Some(0.75));
        assert_eq!(parse_percent("75%", 200), Some(0.75));
        assert_eq!(parse_percent(" 75 % ", 200), Some(0.75));
        assert_eq!(parse_percent("%58", 100), Some(0.58));
        assert_eq!(parse_percent("% 58", 100), Some(0.58));
        assert_eq!(parse_percent(" %7,5 ", 100), Some(0.075));
        assert_eq!(parse_percent("58 %", 100), Some(0.58));
        assert_eq!(parse_percent("7,5", 200), Some(0.075));
        assert_eq!(parse_percent("7.5", 100), Some(0.075));
        assert_eq!(parse_percent("250", 200), Some(2.0));
        assert_eq!(parse_percent("250", 100), Some(1.0));
        assert_eq!(parse_percent("-5", 200), Some(0.0));
        for bad in ["", "%", "abc", "NaN", "inf", "-inf", "1e999", "5 5"] {
            assert_eq!(parse_percent(bad, 200), None, "{bad}");
        }
    }

    #[test]
    fn unity_is_what_rounds_to_100_percent() {
        assert!(is_unity(1.0));
        assert!(is_unity(1.004));
        assert!(is_unity(0.996));
        assert!(!is_unity(1.006));
        assert_eq!(percent_text(0.996), 100);
        assert_eq!(percent_text(1.505), 151);
    }

    #[test]
    fn clamping_drops_non_finite_values() {
        assert_eq!(clamp_gain(2.5), Some(2.0));
        assert_eq!(clamp_gain(-1.0), Some(0.0));
        assert_eq!(clamp_gain(f64::NAN), None);
        assert_eq!(clamp_level(1.2), Some(1.0));
        assert_eq!(clamp_level(f64::INFINITY), None);
        assert_eq!(round_gain(0.123456), 0.123);
    }

    #[test]
    fn negative_zero_is_normalised() {
        for v in [
            clamp_gain(-0.0).unwrap(),
            clamp_gain(-1.0).unwrap(),
            parse_percent("-0", 200).unwrap(),
            parse_percent("-5", 200).unwrap(),
        ] {
            assert!(v == 0.0 && v.is_sign_positive(), "{v:?}");
        }
        assert!(clamp_level(-0.0).unwrap().is_sign_positive());
    }
}

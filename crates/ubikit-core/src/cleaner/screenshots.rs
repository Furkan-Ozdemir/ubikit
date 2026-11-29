// SPDX-License-Identifier: GPL-3.0-or-later
//! The "Forgotten screenshots" group (Phase 8 spec §4.4, §12.2/10, D44): the
//! folder and file names gnome-shell 46 gives a screenshot (screenshot.js:
//! `<Pictures>/_('Screenshots')/_('Screenshot from %s')` with
//! `'%Y-%m-%d %H-%M-%S'`, then `''`, `-1`, `-2`, … and `.png`), in the
//! shell's message language plus the English msgids, and the age rule.
//! Pure: the caller reads gnome-shell's environ and `gnome-shell.mo`.
//! Shared vectors: tests/vectors/screenshot-names.json.

use std::path::PathBuf;

/// G4 result (§27): the screenshots group exists.
pub const SCREENSHOTS: bool = true;

/// The `screenshot-age-days` choices (0 = off).
pub const AGES: [u32; 6] = [0, 7, 14, 30, 60, 90];

const FOLDER_MSGID: &str = "Screenshots";
const NAME_MSGID: &str = "Screenshot from %s";
const CATALOG_DIRS: [&str; 2] = ["/usr/share/locale-langpack", "/usr/share/locale"];
const SECONDS_PER_DAY: i64 = 86_400;

/// The nearest of `AGES`; a tie goes to the smaller one.
pub fn round_age(days: u32) -> u32 {
    AGES.into_iter()
        .min_by_key(|&age| (age.abs_diff(days), age))
        .unwrap_or(0)
}

/// A locale name that can name a catalog directory and is not "C"/"POSIX".
fn usable_locale(locale: &str) -> bool {
    let base = locale.split(['.', '@']).next().unwrap_or("");
    !locale.is_empty()
        && !locale.starts_with('.')
        && locale
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.@-".contains(&b))
        && base != "C"
        && base != "POSIX"
}

/// LANGUAGE (":" list) → LC_ALL → LC_MESSAGES → LANG from a NUL-separated environ; "C"/"POSIX" dropped.
///
/// Deliberately wider than gettext's own choice (spec §4.4): gettext reads
/// only the first non-empty of LC_ALL, LC_MESSAGES and LANG, and ignores
/// LANGUAGE when that is "C"; here every one of them is a candidate. Each
/// extra (folder, prefix) pair still needs GNOME's exact name in that
/// language's folder, and it also finds screenshots taken before a language
/// change. Callers keep the whole list; do not narrow it.
pub fn shell_locales(environ: &[u8]) -> Vec<String> {
    // The first definition wins, as with getenv(3); a value that is not
    // UTF-8 is ignored.
    let value = |key: &str| -> &str {
        environ
            .split(|&b| b == 0)
            .find_map(|var| var.strip_prefix(key.as_bytes())?.strip_prefix(b"="))
            .and_then(|v| std::str::from_utf8(v).ok())
            .unwrap_or("")
    };
    let mut out: Vec<String> = Vec::new();
    let candidates =
        value("LANGUAGE")
            .split(':')
            .chain([value("LC_ALL"), value("LC_MESSAGES"), value("LANG")]);
    for locale in candidates {
        if usable_locale(locale) && !out.iter().any(|l| l == locale) {
            out.push(locale.to_owned());
        }
    }
    out
}

/// Where gnome-shell's catalog for `locale` may be, langpack first:
/// "tr_TR.UTF-8" → tr_TR, then tr (a `@modifier` variant before each).
pub fn mo_paths(locale: &str) -> Vec<PathBuf> {
    if !usable_locale(locale) {
        return Vec::new();
    }
    let (name, modifier) = match locale.split_once('@') {
        Some((name, modifier)) => (name, Some(modifier)),
        None => (locale, None),
    };
    let territory = name.split('.').next().unwrap_or(name);
    let language = territory.split('_').next().unwrap_or(territory);
    let mut dirs: Vec<String> = Vec::new();
    if let Some(modifier) = modifier.filter(|m| !m.is_empty()) {
        dirs.push(format!("{territory}@{modifier}"));
        dirs.push(format!("{language}@{modifier}"));
    }
    dirs.push(territory.to_owned());
    dirs.push(language.to_owned());
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for dir in &dirs {
        if dir.is_empty() || seen.contains(&dir.as_str()) {
            continue;
        }
        seen.push(dir);
        for root in CATALOG_DIRS {
            out.push(PathBuf::from(format!(
                "{root}/{dir}/LC_MESSAGES/gnome-shell.mo"
            )));
        }
    }
    out
}

/// One screenshots folder (a single name under the Pictures directory) and
/// the file name prefix before the timestamp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub folder: String,
    pub prefix: String,
}

/// English msgids always, plus each translation found (`lookup` = ubikit_core::mo::lookup over the .mo files); deduplicated.
///
/// Each entry is one catalog's `(lookup("Screenshots"), lookup("Screenshot
/// from %s"))`; a missing translation falls back to its msgid, as gettext
/// does. An entry whose name does not end in `%s`, or whose folder or prefix
/// cannot be a single file name (empty or whitespace-only after trimming,
/// `.`, `..`, a `/`), is skipped: its names cannot be told apart.
pub fn patterns(translated: &[(Option<String>, Option<String>)]) -> Vec<Pattern> {
    let one_name = |s: &str| !s.trim().is_empty() && s != "." && s != ".." && !s.contains('/');
    let mut out = vec![Pattern {
        folder: FOLDER_MSGID.to_owned(),
        prefix: NAME_MSGID.trim_end_matches("%s").to_owned(),
    }];
    for (folder, name) in translated {
        let folder = folder.as_deref().unwrap_or(FOLDER_MSGID);
        let name = name.as_deref().unwrap_or(NAME_MSGID);
        let Some(prefix) = name.strip_suffix("%s") else {
            continue;
        };
        if !one_name(folder) || !one_name(prefix) || prefix.contains('%') {
            continue;
        }
        let pattern = Pattern {
            folder: folder.to_owned(),
            prefix: prefix.to_owned(),
        };
        if !out.contains(&pattern) {
            out.push(pattern);
        }
    }
    out
}

/// "<prefix>YYYY-MM-DD HH-MM-SS[-N].png" exactly (N ≥ 1).
///
/// The timestamp must be a real calendar moment (1970–9999, the month's own
/// last day, leap years) and the bytes must equal the prefix: no case folding
/// and no Unicode normalisation, so a near miss never matches.
pub fn default_name(name: &str, prefix: &str) -> bool {
    if prefix.is_empty() || name.contains('/') {
        return false;
    }
    let Some(rest) = name
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_suffix(".png"))
    else {
        return false;
    };
    let rest = rest.as_bytes();
    let (Some(stamp), Some(suffix)) = (rest.get(..19), rest.get(19..)) else {
        return false;
    };
    // "YYYY-MM-DD HH-MM-SS": GLib's %Y %m %d %H %M %S, always ASCII digits.
    const SHAPE: &[u8; 19] = b"0000-00-00 00-00-00";
    let shaped = stamp.iter().zip(SHAPE).all(|(&b, &s)| {
        if s == b'0' {
            b.is_ascii_digit()
        } else {
            b == s
        }
    });
    if !shaped {
        return false;
    }
    let field = |at: usize| u32::from(stamp[at] - b'0') * 10 + u32::from(stamp[at + 1] - b'0');
    let year = field(0) * 100 + field(2);
    let month = field(5);
    let in_range = (1970..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&field(8))
        && field(11) <= 23
        && field(14) <= 59
        && field(17) <= 59;
    if !in_range {
        return false;
    }
    match suffix {
        [] => true,
        [b'-', first, digits @ ..] => {
            (b'1'..=b'9').contains(first) && digits.iter().all(u8::is_ascii_digit)
        }
        _ => false,
    }
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 31,
    }
}

/// max(atime, mtime) < now − age_days × 86 400.
pub fn old_enough(atime: i64, mtime: i64, now: i64, age_days: u32) -> bool {
    let cutoff = now.saturating_sub(i64::from(age_days) * SECONDS_PER_DAY);
    atime.max(mtime) < cutoff
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::path::Path;

    fn vectors() -> Value {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/screenshot-names.json"
        ));
        serde_json::from_str(text).unwrap()
    }

    fn environ(vars: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for var in vars {
            out.extend_from_slice(var.as_bytes());
            out.push(0);
        }
        out
    }

    fn english() -> Pattern {
        Pattern {
            folder: "Screenshots".into(),
            prefix: "Screenshot from ".into(),
        }
    }

    #[test]
    fn screenshot_name_vectors() {
        let v = vectors();
        for case in v["names"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let prefix = case["prefix"].as_str().unwrap();
            let expect = case["expect"].as_bool().unwrap();
            assert_eq!(default_name(name, prefix), expect, "{name:?} / {prefix:?}");
        }
        let text = |v: &Value| v.as_str().map(String::from);
        for case in v["patterns"].as_array().unwrap() {
            let translated: Vec<_> = case["translated"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| (text(&pair[0]), text(&pair[1])))
                .collect();
            let expect: Vec<_> = case["expect"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| Pattern {
                    folder: text(&pair[0]).unwrap(),
                    prefix: text(&pair[1]).unwrap(),
                })
                .collect();
            assert_eq!(patterns(&translated), expect, "{case}");
        }
        for case in v["ages"].as_array().unwrap() {
            let at = |k: &str| case[k].as_i64().unwrap();
            let age = case["age"].as_u64().unwrap() as u32;
            let expect = case["expect"].as_bool().unwrap();
            assert_eq!(
                old_enough(at("atime"), at("mtime"), at("now"), age),
                expect,
                "{case}"
            );
        }
    }

    #[test]
    fn every_suffix_is_a_default_name() {
        let base = "Screenshot from 2026-11-01 10-00-00";
        for suffix in ["", "-1", "-2", "-9", "-10", "-4294967296"] {
            let name = format!("{base}{suffix}.png");
            assert!(default_name(&name, "Screenshot from "), "{name}");
        }
        // A translated prefix with non-ASCII letters (byte slicing is safe).
        assert!(default_name(
            "Ekran görüntüsü 2026-11-01 10-00-00.png",
            "Ekran görüntüsü "
        ));
        assert!(!default_name(
            "Ekran görüntüsü 2026-11-01 10-00-00.png",
            "Ekran görüntüs"
        ));
    }

    #[test]
    fn old_enough_saturates() {
        assert!(!old_enough(i64::MAX, i64::MAX, i64::MIN, 90));
        assert!(old_enough(i64::MIN, i64::MIN, i64::MAX, 90));
        assert!(!old_enough(0, 0, i64::MIN, 0));
    }

    #[test]
    fn shell_locales_order() {
        let env = environ(&[
            "HOME=/home/x",
            "LANG=de_DE.UTF-8",
            "LANGUAGE=tr:en",
            "LC_MESSAGES=fr_FR.UTF-8",
            "LC_ALL=",
            "XLANGUAGE=xx",
        ]);
        assert_eq!(
            shell_locales(&env),
            ["tr", "en", "fr_FR.UTF-8", "de_DE.UTF-8"]
        );
        let env = environ(&[
            "LC_ALL=es_ES.UTF-8",
            "LANG=tr_TR.UTF-8",
            "LANGUAGE=tr_TR.UTF-8::C",
        ]);
        assert_eq!(shell_locales(&env), ["tr_TR.UTF-8", "es_ES.UTF-8"]);
    }

    #[test]
    fn shell_locales_drop_c_posix_and_junk() {
        let env = environ(&["LANG=C.UTF-8", "LC_MESSAGES=POSIX", "LANGUAGE=C:POSIX:"]);
        assert!(shell_locales(&env).is_empty());
        assert!(shell_locales(&[]).is_empty());
        assert!(shell_locales(b"LANG").is_empty());
        // Not UTF-8, a path, or a dot name: never a catalog directory.
        let env = environ(&["LANGUAGE=../x:a/b:.:..", "LANG=\u{0}"]);
        assert!(shell_locales(&env).is_empty());
        let mut raw = environ(&["LANGUAGE=tr"]);
        raw.extend_from_slice(b"LANG=\xff\xfe\0");
        assert_eq!(shell_locales(&raw), ["tr"]);
    }

    #[test]
    fn mo_paths_langpack_first() {
        let paths = mo_paths("tr_TR.UTF-8");
        let expect = [
            "/usr/share/locale-langpack/tr_TR/LC_MESSAGES/gnome-shell.mo",
            "/usr/share/locale/tr_TR/LC_MESSAGES/gnome-shell.mo",
            "/usr/share/locale-langpack/tr/LC_MESSAGES/gnome-shell.mo",
            "/usr/share/locale/tr/LC_MESSAGES/gnome-shell.mo",
        ];
        assert_eq!(paths, expect.map(PathBuf::from));
        let paths = mo_paths("sr_RS.UTF-8@latin");
        let names: Vec<_> = paths
            .iter()
            .filter(|p| p.starts_with("/usr/share/locale-langpack"))
            .map(|p| p.parent().unwrap().parent().unwrap().file_name().unwrap())
            .collect();
        assert_eq!(names, ["sr_RS@latin", "sr@latin", "sr_RS", "sr"]);
        assert_eq!(mo_paths("tr").len(), 2);
        assert!(mo_paths("").is_empty());
        assert!(mo_paths("../etc").is_empty());
        assert!(mo_paths("a/b").is_empty());
        assert!(mo_paths("C").is_empty());
        assert!(paths
            .iter()
            .all(|p| p.ends_with(Path::new("LC_MESSAGES/gnome-shell.mo"))));
    }

    #[test]
    fn patterns_always_include_english() {
        assert_eq!(patterns(&[]), [english()]);
        // No translation found → the msgids, once.
        assert_eq!(patterns(&[(None, None), (None, None)]), [english()]);
        let tr = Pattern {
            folder: "Ekran Görüntüleri".into(),
            prefix: "Ekran görüntüsü ".into(),
        };
        let found = patterns(&[
            (
                Some("Ekran Görüntüleri".into()),
                Some("Ekran görüntüsü %s".into()),
            ),
            (
                Some("Screenshots".into()),
                Some("Screenshot from %s".into()),
            ),
        ]);
        assert_eq!(found, [english(), tr]);
        // Half a translation: the other msgid stays English, as in gettext.
        assert_eq!(
            patterns(&[(None, Some("Bildschirmfoto vom %s".into()))]),
            [
                english(),
                Pattern {
                    folder: "Screenshots".into(),
                    prefix: "Bildschirmfoto vom ".into(),
                }
            ]
        );
    }

    #[test]
    fn patterns_skip_what_cannot_be_matched() {
        for (folder, name) in [
            (None, Some("%s skjermbilde")),
            (None, Some("Shot %s.")),
            (None, Some("%s")),
            (None, Some("a/b %s")),
            (Some("a/b"), None),
            (Some(""), None),
            (Some("."), None),
            (Some(".."), None),
        ] {
            let entry = (folder.map(String::from), name.map(String::from));
            assert_eq!(
                patterns(std::slice::from_ref(&entry)),
                [english()],
                "{entry:?}"
            );
        }
    }

    #[test]
    fn round_age_nearest() {
        assert_eq!(round_age(45), 30);
        assert_eq!(round_age(75), 60);
        assert_eq!(round_age(100), 90);
        assert_eq!(round_age(0), 0);
        assert_eq!(round_age(3), 0);
        assert_eq!(round_age(4), 7);
        assert_eq!(round_age(u32::MAX), 90);
        for age in AGES {
            assert_eq!(round_age(age), age);
        }
    }
}

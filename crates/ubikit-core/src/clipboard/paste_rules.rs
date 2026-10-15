// SPDX-License-Identifier: GPL-3.0-or-later
//! App keys and per-app plain-paste rules (§8.2).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{json, Value};

use crate::catalog::schema_id;
use crate::settings::{get_str, SettingsBackend, PP_APP_RULES};

/// The key an app is known by in rules and lists: a desktop id or WM class,
/// trimmed, without `.desktop`, lowercased (shared with the Shell's appKey).
pub fn app_key(id: &str) -> String {
    let trimmed = id.trim();
    let lower = trimmed.to_lowercase();
    let stem = lower.strip_suffix(".desktop").unwrap_or(&lower);
    stem.trim().to_string()
}

pub const MAX_USER_RULES: usize = 64;
const MAX_KEY_CHARS: usize = 256;
pub const PLAIN_PASTE: &str = "<Control><Shift>v";
pub const OFFICE_PLAIN_PASTE: &str = "<Control><Alt><Shift>v";

pub const BROWSER_KEYS: [&str; 11] = [
    "firefox",
    "firefox_firefox",
    "org.mozilla.firefox",
    "google-chrome",
    "chromium",
    "chromium_chromium",
    "chromium-browser",
    "brave-browser",
    "microsoft-edge",
    "vivaldi-stable",
    "opera",
];

/// Same list as the extension's `paste-model.js` TERMINAL_KEYS (spec §6.4).
pub const TERMINAL_KEYS: [&str; 11] = [
    "org.gnome.terminal",
    "org.gnome.console",
    "kgx",
    "org.gnome.ptyxis",
    "kitty",
    "alacritty",
    "org.wezfurlong.wezterm",
    "xterm",
    "com.gexperts.tilix",
    "terminator",
    "org.kde.konsole",
];

pub const OFFICE_KEYS: [&str; 4] = [
    "libreoffice-writer",
    "libreoffice-calc",
    "libreoffice-impress",
    "libreoffice-draw",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Send the app's own plain paste accelerator; the clipboard is untouched.
    Native(String),
    /// Temporary plain text on the clipboard, then restore.
    Generic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleSource {
    Builtin,
    User,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub app: String,
    pub mode: Mode,
    pub source: RuleSource,
}

pub fn builtin_rules() -> Vec<Rule> {
    let native = |app: &str, accel: &str| Rule {
        app: app.to_string(),
        mode: Mode::Native(accel.to_string()),
        source: RuleSource::Builtin,
    };
    BROWSER_KEYS
        .iter()
        .chain(TERMINAL_KEYS.iter())
        .map(|app| native(app, PLAIN_PASTE))
        .chain(
            OFFICE_KEYS
                .iter()
                .map(|app| native(app, OFFICE_PLAIN_PASTE)),
        )
        .collect()
}

fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// `^(<[A-Za-z0-9_]+>)+[A-Za-z0-9_]+$`
fn valid_accel(accel: &str) -> bool {
    let mut rest = accel;
    let mut mods = 0;
    while let Some(tail) = rest.strip_prefix('<') {
        let Some((name, after)) = tail.split_once('>') else {
            return false;
        };
        if name.is_empty() || !name.bytes().all(word) {
            return false;
        }
        mods += 1;
        rest = after;
    }
    mods > 0 && !rest.is_empty() && rest.bytes().all(word)
}

fn clean_key(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || t.chars().count() > MAX_KEY_CHARS || t.chars().any(char::is_control) {
        return None;
    }
    Some(app_key(t)).filter(|k| !k.is_empty())
}

fn parse_mode(value: &Value) -> Option<Mode> {
    match value.as_str()? {
        "generic" => Some(Mode::Generic),
        other => {
            let accel = other.strip_prefix("native:")?;
            valid_accel(accel).then(|| Mode::Native(accel.to_string()))
        }
    }
}

/// Valid user rules and the number of dropped entries; `None` when the text
/// is not a JSON object.
fn parse_counting(text: &str) -> Option<(Vec<Rule>, usize)> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
        return None;
    };
    let mut out: Vec<Rule> = Vec::new();
    let mut dropped = 0;
    for (key, value) in map {
        match (clean_key(&key), parse_mode(&value)) {
            (Some(app), Some(mode))
                if out.len() < MAX_USER_RULES && !out.iter().any(|r| r.app == app) =>
            {
                out.push(Rule {
                    app,
                    mode,
                    source: RuleSource::User,
                })
            }
            _ => dropped += 1,
        }
    }
    Some((out, dropped))
}

/// `{"<app_key>": "native:<accel>" | "generic"}`; invalid entries are dropped.
pub fn parse_user_rules(text: &str) -> Vec<Rule> {
    parse_counting(text).map(|(r, _)| r).unwrap_or_default()
}

static WARNED: AtomicBool = AtomicBool::new(false);

/// Built-in rules with the user's on top (spec §8.2). The key is never
/// rewritten; a bad value is warned about once.
pub fn read(b: &dyn SettingsBackend) -> Vec<Rule> {
    let text = get_str(b, &schema_id("paste_plain"), PP_APP_RULES).unwrap_or_else(|| "{}".into());
    let user = match parse_counting(&text) {
        Some((rules, 0)) => rules,
        Some((rules, dropped)) => {
            if !WARNED.swap(true, Ordering::Relaxed) {
                tracing::warn!("paste-plain app-rules: {dropped} invalid entries ignored");
            }
            rules
        }
        None => {
            if !WARNED.swap(true, Ordering::Relaxed) {
                tracing::warn!("paste-plain app-rules is not a JSON object; using none");
            }
            Vec::new()
        }
    };
    let mut rules: Vec<Rule> = builtin_rules()
        .into_iter()
        .filter(|b| !user.iter().any(|u| u.app == b.app))
        .collect();
    rules.extend(user);
    rules
}

/// `[{app, mode: "native"|"generic", accel, source: "builtin"|"user"}]` (state `rules`).
pub fn to_json(rules: &[Rule]) -> Value {
    Value::Array(
        rules
            .iter()
            .map(|r| {
                let (mode, accel) = match &r.mode {
                    Mode::Native(a) => ("native", Value::from(a.as_str())),
                    Mode::Generic => ("generic", Value::Null),
                };
                let source = match r.source {
                    RuleSource::Builtin => "builtin",
                    RuleSource::User => "user",
                };
                json!({"app": r.app, "mode": mode, "accel": accel, "source": source})
            })
            .collect(),
    )
}

/// The `app-rules` value for the settings app to store (keys sorted).
pub fn encode_user_rules(rules: &[(String, Mode)]) -> String {
    let map: BTreeMap<&str, String> = rules
        .iter()
        .map(|(app, mode)| {
            let value = match mode {
                Mode::Native(a) => format!("native:{a}"),
                Mode::Generic => "generic".to_string(),
            };
            (app.as_str(), value)
        })
        .collect();
    serde_json::to_string(&map).unwrap_or_else(|_| "{}".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::settings::{MemoryBackend, SettingValue, SettingsBackend, PP_APP_RULES};

    fn find<'a>(rules: &'a [Rule], app: &str) -> Option<&'a Rule> {
        rules.iter().find(|r| r.app == app)
    }

    #[test]
    fn app_keys_match_the_shared_vectors() {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/clipboard-app-keys.json"
        ));
        let cases: Value = serde_json::from_str(text).unwrap();
        for case in cases.as_array().unwrap() {
            assert_eq!(
                app_key(case["input"].as_str().unwrap()),
                case["expected"].as_str().unwrap(),
                "{case}"
            );
        }
    }

    #[test]
    fn builtin_rules_cover_browsers_terminals_and_libreoffice() {
        let rules = builtin_rules();
        assert_eq!(rules.len(), 11 + 11 + 4);
        assert!(rules.iter().all(|r| r.source == RuleSource::Builtin));
        assert_eq!(
            find(&rules, "firefox").unwrap().mode,
            Mode::Native("<Control><Shift>v".into())
        );
        assert_eq!(
            find(&rules, "org.gnome.ptyxis").unwrap().mode,
            Mode::Native("<Control><Shift>v".into())
        );
        assert_eq!(
            find(&rules, "libreoffice-writer").unwrap().mode,
            Mode::Native("<Control><Alt><Shift>v".into())
        );
        assert!(find(&rules, "org.gnome.texteditor").is_none());
    }

    #[test]
    fn user_rules_are_validated_and_capped() {
        let rules = parse_user_rules(
            r#"{"Org.Gnome.TextEditor.desktop": "generic", "firefox": "native:<Control><Alt>v",
                "bad1": "native:v", "bad2": "native:<Control>", "bad3": "paste", "bad4": 3,
                "": "generic", "a\u0007b": "generic"}"#,
        );
        // serde_json objects iterate in key order: "Org…" sorts before "firefox".
        assert_eq!(
            rules,
            vec![
                Rule {
                    app: "org.gnome.texteditor".into(),
                    mode: Mode::Generic,
                    source: RuleSource::User
                },
                Rule {
                    app: "firefox".into(),
                    mode: Mode::Native("<Control><Alt>v".into()),
                    source: RuleSource::User
                },
            ]
        );
        let long = format!(r#"{{"{}": "generic"}}"#, "a".repeat(257));
        assert!(parse_user_rules(&long).is_empty());
        let many: Vec<String> = (0..70)
            .map(|i| format!(r#""app{i:02}": "generic""#))
            .collect();
        assert_eq!(
            parse_user_rules(&format!("{{{}}}", many.join(","))).len(),
            64
        );
        assert!(parse_user_rules("not json").is_empty());
        assert!(parse_user_rules("[1, 2]").is_empty());
    }

    #[test]
    fn user_rules_override_builtins() {
        let mut b = MemoryBackend::with_defaults();
        b.set(
            &crate::catalog::schema_id("paste_plain"),
            PP_APP_RULES,
            SettingValue::Str(
                r#"{"firefox": "generic", "gedit": "native:<Control><Shift>v"}"#.into(),
            ),
        )
        .unwrap();
        let rules = read(&b);
        assert_eq!(rules.len(), 26 + 1);
        let firefox = find(&rules, "firefox").unwrap();
        assert_eq!(
            (&firefox.mode, firefox.source),
            (&Mode::Generic, RuleSource::User)
        );
        assert_eq!(find(&rules, "gedit").unwrap().source, RuleSource::User);
        assert_eq!(read(&MemoryBackend::with_defaults()).len(), 26);
    }

    #[test]
    fn json_shapes() {
        let rules = vec![
            Rule {
                app: "firefox".into(),
                mode: Mode::Native("<Control><Shift>v".into()),
                source: RuleSource::Builtin,
            },
            Rule {
                app: "org.gnome.texteditor".into(),
                mode: Mode::Generic,
                source: RuleSource::User,
            },
        ];
        assert_eq!(
            to_json(&rules),
            serde_json::json!([
                {"app": "firefox", "mode": "native", "accel": "<Control><Shift>v", "source": "builtin"},
                {"app": "org.gnome.texteditor", "mode": "generic", "accel": null, "source": "user"}
            ])
        );
        let encoded = encode_user_rules(&[
            ("gedit".into(), Mode::Native("<Control><Shift>v".into())),
            ("code".into(), Mode::Generic),
        ]);
        assert_eq!(
            encoded,
            r#"{"code":"generic","gedit":"native:<Control><Shift>v"}"#
        );
        assert_eq!(parse_user_rules(&encoded).len(), 2);
    }
}

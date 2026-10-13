// SPDX-License-Identifier: GPL-3.0-or-later
//! Parsing and cleaning of the JSON and list settings (§6.3). Invalid JSON
//! yields `None`; callers log a warning and treat it as empty without
//! rewriting the key.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::percent::{clamp_gain, is_unity, round_gain};
use super::AppKey;

pub const MAX_ID_LEN: usize = 512;
pub const MAX_ENTRIES: usize = 1024;

/// Trimmed id, or `None` when empty, longer than 512 characters or holding
/// a control character.
pub fn clean_id(raw: &str) -> Option<String> {
    let id = raw.trim();
    (!id.is_empty() && id.chars().count() <= MAX_ID_LEN && !id.chars().any(char::is_control))
        .then(|| id.to_string())
}

/// Cleaned ids without repeats, in order, at most `max`.
pub fn clean_id_list(raw: &[String], max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in raw.iter().filter_map(|r| clean_id(r)) {
        if out.len() == max {
            break;
        }
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn parse_object(text: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

/// `{key: gain}`: gains clamped to [0, 2] and rounded, unity and non-numbers dropped.
pub fn parse_app_volumes(text: &str) -> Option<BTreeMap<AppKey, f64>> {
    let mut out = BTreeMap::new();
    for (k, v) in parse_object(text)? {
        let (Some(key), Some(gain)) = (clean_id(&k), v.as_f64().and_then(clamp_gain)) else {
            continue;
        };
        let gain = round_gain(gain);
        if !is_unity(gain) {
            out.insert(key, gain);
        }
    }
    Some(out.into_iter().take(MAX_ENTRIES).collect())
}

/// `{id: id}` maps (app-outputs, device-names values are names but follow
/// the same id rules): both sides cleaned, other entries dropped.
pub fn parse_id_map(text: &str) -> Option<BTreeMap<String, String>> {
    let out: BTreeMap<String, String> = parse_object(text)?
        .into_iter()
        .filter_map(|(k, v)| Some((clean_id(&k)?, clean_id(v.as_str()?)?)))
        .collect();
    Some(out.into_iter().take(MAX_ENTRIES).collect())
}

/// `{key: name}`; a missing or blank name becomes the key.
pub fn parse_hidden_apps(text: &str) -> Option<BTreeMap<AppKey, String>> {
    let out: BTreeMap<AppKey, String> = parse_object(text)?
        .into_iter()
        .filter_map(|(k, v)| {
            let key = clean_id(&k)?;
            let name = v
                .as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| key.clone());
            Some((key, name))
        })
        .collect();
    Some(out.into_iter().take(MAX_ENTRIES).collect())
}

pub fn app_volumes_to_json(map: &BTreeMap<AppKey, f64>) -> String {
    let obj: Map<String, Value> = map
        .iter()
        .map(|(k, v)| (k.clone(), Value::from(round_gain(*v))))
        .collect();
    Value::Object(obj).to_string()
}

pub fn map_to_json(map: &BTreeMap<String, String>) -> String {
    serde_json::to_string(map).expect("string maps serialize")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_trimmed_and_validated() {
        assert_eq!(clean_id("  firefox "), Some("firefox".into()));
        assert_eq!(clean_id("   "), None);
        assert_eq!(clean_id(&"a".repeat(512)), Some("a".repeat(512)));
        assert_eq!(clean_id(&"a".repeat(513)), None);
        assert_eq!(clean_id("a\u{7}b"), None);
        assert_eq!(clean_id("a\nb"), None);
    }

    #[test]
    fn app_volumes_keep_only_valid_non_unity_gains() {
        let v = parse_app_volumes(
            r#"{"firefox":0.5,"mpv":1.0,"vlc":2.7,"neg":-1,"str":"x"," spot ":1.5,"":0.3,"near":0.997}"#,
        )
        .unwrap();
        assert_eq!(
            v,
            BTreeMap::from([
                ("firefox".to_string(), 0.5),
                ("neg".to_string(), 0.0),
                ("spot".to_string(), 1.5),
                ("vlc".to_string(), 2.0),
            ])
        );
        assert_eq!(parse_app_volumes("nope"), None);
        assert_eq!(parse_app_volumes("[1]"), None);
        assert_eq!(parse_app_volumes("{}"), Some(BTreeMap::new()));
    }

    #[test]
    fn app_volumes_round_trip_rounded() {
        let v = BTreeMap::from([("a".to_string(), 0.5), ("b".to_string(), 1.23456)]);
        let text = app_volumes_to_json(&v);
        assert_eq!(text, r#"{"a":0.5,"b":1.235}"#);
        assert_eq!(parse_app_volumes(&text).unwrap()["b"], 1.235);
    }

    #[test]
    fn id_maps_keep_only_valid_pairs() {
        let m =
            parse_id_map(r#"{"firefox":"alsa_output.x","bad":"", "n":3,"x\u0001":"s"}"#).unwrap();
        assert_eq!(
            m,
            BTreeMap::from([("firefox".to_string(), "alsa_output.x".to_string())])
        );
        assert_eq!(map_to_json(&m), r#"{"firefox":"alsa_output.x"}"#);
    }

    #[test]
    fn hidden_apps_fall_back_to_the_key_as_name() {
        let m = parse_hidden_apps(r#"{"spotify":"Spotify","mpv":"  ","x":5}"#).unwrap();
        assert_eq!(
            m,
            BTreeMap::from([
                ("mpv".to_string(), "mpv".to_string()),
                ("spotify".to_string(), "Spotify".to_string()),
                ("x".to_string(), "x".to_string()),
            ])
        );
    }

    #[test]
    fn objects_are_capped_at_1024_entries_in_key_order() {
        let big: serde_json::Map<String, Value> = (0..1100)
            .map(|i| (format!("k{i:04}"), Value::from(0.5)))
            .collect();
        let v = parse_app_volumes(&Value::Object(big).to_string()).unwrap();
        assert_eq!(v.len(), MAX_ENTRIES);
        assert!(v.contains_key("k0000") && !v.contains_key("k1024"));
    }

    #[test]
    fn id_lists_are_cleaned_deduplicated_and_capped() {
        let raw: Vec<String> = [" a", "b", "a", "", "c"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(clean_id_list(&raw, 64), ["a", "b", "c"]);
        assert_eq!(clean_id_list(&raw, 2), ["a", "b"]);
    }
}

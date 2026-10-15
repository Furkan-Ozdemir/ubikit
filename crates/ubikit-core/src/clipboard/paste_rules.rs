// SPDX-License-Identifier: GPL-3.0-or-later
//! App keys and per-app plain-paste rules (§8.2).

/// The key an app is known by in rules and lists: a desktop id or WM class,
/// trimmed, without `.desktop`, lowercased (shared with the Shell's appKey).
pub fn app_key(id: &str) -> String {
    let trimmed = id.trim();
    let lower = trimmed.to_lowercase();
    let stem = lower.strip_suffix(".desktop").unwrap_or(&lower);
    stem.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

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
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Vorssaint's looksSensitive heuristic (§7.4).

const KEYWORDS: [&str; 7] = [
    "password",
    "passwd",
    "secret",
    "token",
    "apikey",
    "api_key",
    "authorization",
];

/// An http(s) URL with a host (Vorssaint: `URL(string:)` with a scheme and host).
fn is_web_url(t: &str) -> bool {
    let Some((scheme, rest)) = t.split_once("://") else {
        return false;
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return false;
    }
    let authority = rest.find(['/', '?', '#']).map_or(rest, |end| &rest[..end]);
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host.starts_with('[') {
        host
    } else {
        host.split(':').next().unwrap_or_default()
    };
    !host.is_empty() && !t.chars().any(char::is_whitespace)
}

/// 8-4-4-4-12 hexadecimal, optionally in braces.
fn is_guid(t: &str) -> bool {
    let inner = t
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or(t);
    let groups: Vec<&str> = inner.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Vorssaint `looksSensitive` (R§2.6): secrets by keyword, or a 20–160
/// character token without spaces mixing letters, digits and symbols. Web
/// URLs and GUIDs are not secrets.
pub fn looks_sensitive(text: &str) -> bool {
    let lower = text.to_lowercase();
    if KEYWORDS.iter().any(|k| lower.contains(k)) {
        return true;
    }
    let t = text.trim();
    if is_web_url(t) || is_guid(t) {
        return false;
    }
    let count = t.chars().count();
    if !(20..=160).contains(&count) || t.chars().any(char::is_whitespace) {
        return false;
    }
    let letter = t.chars().any(char::is_alphabetic);
    let digit = t.chars().any(|c| c.is_numeric());
    let symbol = t.chars().any(|c| !c.is_alphanumeric());
    letter && digit && symbol
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn vorssaint_vectors() {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/clipboard-sensitive.json"
        ));
        let cases: Value = serde_json::from_str(text).unwrap();
        for case in cases.as_array().unwrap() {
            let input = match case["text"].as_str() {
                Some(t) => t.to_string(),
                None => {
                    case["repeat"]
                        .as_str()
                        .unwrap()
                        .repeat(case["times"].as_u64().unwrap() as usize)
                        + case["suffix"].as_str().unwrap()
                }
            };
            assert_eq!(
                looks_sensitive(&input),
                case["expected"].as_bool().unwrap(),
                "{case}"
            );
        }
    }
}

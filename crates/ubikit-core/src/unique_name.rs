// SPDX-License-Identifier: GPL-3.0-or-later
//! A file name that does not collide with a folder's listing: "ad.png" →
//! "ad 2.png" → "ad 3.png" (Files' own numbering). The number goes before
//! the last extension; names without one (or dotfiles) get it at the end.
//! Shared vectors: tests/vectors/unique-names.json (Rust and Python).

/// `name` if `existing` does not contain it, else the first free
/// "stem N.ext" with N = 2, 3, … Comparison is exact (Linux file names are
/// case-sensitive).
pub fn unique_name<S: AsRef<str>>(existing: &[S], name: &str) -> String {
    let taken = |candidate: &str| existing.iter().any(|e| e.as_ref() == candidate);
    if !taken(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    (2u64..)
        .map(|n| format!("{stem} {n}{ext}"))
        .find(|candidate| !taken(candidate))
        .expect("an unbounded range always finds a free name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn shared_vectors() {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/unique-names.json"
        ));
        let cases: Value = serde_json::from_str(text).unwrap();
        for case in cases.as_array().unwrap() {
            let existing: Vec<String> = case["existing"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect();
            let name = case["name"].as_str().unwrap();
            assert_eq!(
                unique_name(&existing, name),
                case["expected"].as_str().unwrap(),
                "{case}"
            );
        }
    }

    #[test]
    fn accepts_str_slices() {
        assert_eq!(unique_name(&["a.txt"], "a.txt"), "a 2.txt");
    }
}

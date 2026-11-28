// SPDX-License-Identifier: GPL-3.0-or-later
//! Sizes as GNOME shows them (decimal units), shared with the extension
//! through `tests/vectors/format-size.json`.

/// `bytes` in GLib's words ("1.5\u{a0}MB"), in the app's language.
#[cfg_attr(not(test), allow(dead_code))] // used by Task 17 (memory column) or Task 33
pub fn format(bytes: u64) -> String {
    glib::format_size(bytes).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Case {
        bytes: u64,
        text: String,
    }

    #[test]
    fn matches_the_vector() {
        let cases: Vec<Case> = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/format-size.json"
        )))
        .unwrap();
        assert_eq!(cases.len(), 9);
        for case in cases {
            assert_eq!(format(case.bytes), case.text, "{} bytes", case.bytes);
        }
    }
}

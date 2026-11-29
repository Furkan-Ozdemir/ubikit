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

    /// Runs on this thread in the "C" locale and restores the thread's
    /// own one when dropped, even on a failed assertion.
    struct CLocale {
        c: libc::locale_t,
        old: libc::locale_t,
    }

    impl CLocale {
        fn new() -> CLocale {
            // SAFETY: a valid category mask and a NUL-terminated name; a
            // null base asks for a new object.
            let c =
                unsafe { libc::newlocale(libc::LC_ALL_MASK, c"C".as_ptr(), std::ptr::null_mut()) };
            assert!(!c.is_null(), "no C locale");
            // SAFETY: `c` is a valid locale object; only this thread uses it.
            let old = unsafe { libc::uselocale(c) };
            CLocale { c, old }
        }
    }

    impl Drop for CLocale {
        fn drop(&mut self) {
            // SAFETY: `old` came from uselocale on this thread and `c` is
            // no longer in use once the old locale is back.
            unsafe {
                libc::uselocale(self.old);
                libc::freelocale(self.c);
            }
        }
    }

    /// The vector is GLib's English output. GLib formats numbers and looks
    /// up its unit names in the thread's locale, and `gtk::init()` in other
    /// tests sets the process locale from the environment (a Turkish one
    /// gives "1,5 kB"), so the check pins "C" for this thread alone
    /// (`uselocale`), which never races with the other tests' threads.
    #[test]
    fn matches_the_vector() {
        let _c = CLocale::new();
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

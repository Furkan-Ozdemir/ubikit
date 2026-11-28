// SPDX-License-Identifier: GPL-3.0-or-later

use gettextrs::{bind_textdomain_codeset, bindtextdomain, setlocale, textdomain, LocaleCategory};

pub const DOMAIN: &str = "ubikit";

pub fn init() {
    // First, before gettext is bound and before any string is translated.
    ubikit_core::language::apply(language_key().as_deref());
    let exe = std::env::current_exe().ok();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let dir = ubikit_core::paths::locale_dir(
        exe.as_deref(),
        home.as_deref(),
        std::env::var_os("UBIKIT_LOCALEDIR"),
    );
    // SAFETY: called once at start-up, before any thread of ours. Reading the
    // `language` key may have started dconf's worker thread, which reads the
    // environment (the bus address) while `apply` and setlocale run; glibc
    // keeps the arrays a concurrent reader walks valid, so this is benign.
    unsafe { setlocale(LocaleCategory::LcAll, "") };
    if let Err(e) = bindtextdomain(DOMAIN, dir) {
        eprintln!("ubikit-settings: cannot bind translations: {e}");
    }
    let _ = bind_textdomain_codeset(DOMAIN, "UTF-8");
    let _ = textdomain(DOMAIN);
}

/// The root `language` key (spec §27); `None` without the schema or the key,
/// which `language::apply` treats as `system`. GSettings may start dconf's
/// worker thread here (see the SAFETY note in `init`).
fn language_key() -> Option<String> {
    use ubikit_core::{catalog::ROOT_SCHEMA, settings::KEY_LANGUAGE};
    let schema = gio::SettingsSchemaSource::default()?.lookup(ROOT_SCHEMA, true)?;
    if !schema.has_key(KEY_LANGUAGE) {
        return None;
    }
    let settings = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
    Some(gio::prelude::SettingsExt::string(&settings, KEY_LANGUAGE).to_string())
}

/// Replaces each `{}` in a translated template with the next argument. One
/// pass over the template, so an argument that contains `{}` is left alone.
pub fn fill(template: &str, args: &[&str]) -> String {
    let mut args = args.iter();
    let mut out = String::new();
    for (i, part) in template.split("{}").enumerate() {
        if i > 0 {
            out.push_str(args.next().copied().unwrap_or("{}"));
        }
        out.push_str(part);
    }
    out
}

/// Replaces `{1}` … `{9}` in a translated template with the argument of
/// that 1-based index, so translators may reorder them. One pass: an
/// argument's own text is left alone, and an index with no argument stays.
pub fn fill_n(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let bytes = tail.as_bytes();
        let arg = match (bytes.get(1), bytes.get(2)) {
            (Some(d @ b'1'..=b'9'), Some(b'}')) => args.get(usize::from(d - b'1')),
            _ => None,
        };
        match arg {
            Some(arg) => {
                out.push_str(arg);
                rest = &tail[3..];
            }
            None => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_replaces_placeholders_in_one_pass() {
        assert_eq!(fill("a {} b {}", &["{}", "x"]), "a {} b x");
        assert_eq!(fill("a {}", &[]), "a {}");
    }

    #[test]
    fn fill_n_reorders() {
        assert_eq!(fill_n("{2} before {1}", &["a", "b"]), "b before a");
        assert_eq!(fill_n("{1}{1}", &["x"]), "xx");
        // Missing or out-of-range indices stay; arguments are not expanded.
        assert_eq!(
            fill_n("{1} {3} {0} {} {x}", &["{2}", "b"]),
            "{2} {3} {0} {} {x}"
        );
        assert_eq!(fill_n("{1", &["a"]), "{1");
        assert_eq!(fill_n("ü {1}", &["ğ"]), "ü ğ");
    }
}

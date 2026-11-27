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
        tracing::warn!("cannot bind translations: {e}");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_substitutes_in_order_and_once() {
        assert_eq!(fill("{}: expected {}", &["a", "b"]), "a: expected b");
        assert_eq!(fill("Unknown: {}", &["{}"]), "Unknown: {}");
        assert_eq!(fill("no placeholders", &["x"]), "no placeholders");
        assert_eq!(fill("{} {}", &["only"]), "only {}");
    }
}

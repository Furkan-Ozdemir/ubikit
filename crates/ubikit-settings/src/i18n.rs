// SPDX-License-Identifier: GPL-3.0-or-later

use gettextrs::{bind_textdomain_codeset, bindtextdomain, setlocale, textdomain, LocaleCategory};

pub const DOMAIN: &str = "ubikit";

pub fn init() {
    let exe = std::env::current_exe().ok();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let dir = ubikit_core::paths::locale_dir(
        exe.as_deref(),
        home.as_deref(),
        std::env::var_os("UBIKIT_LOCALEDIR"),
    );
    // SAFETY: called once at startup before any other thread exists.
    unsafe { setlocale(LocaleCategory::LcAll, "") };
    if let Err(e) = bindtextdomain(DOMAIN, dir) {
        eprintln!("ubikit-settings: cannot bind translations: {e}");
    }
    let _ = bind_textdomain_codeset(DOMAIN, "UTF-8");
    let _ = textdomain(DOMAIN);
}

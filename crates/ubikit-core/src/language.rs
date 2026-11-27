// SPDX-License-Identifier: GPL-3.0-or-later
//! The app-level language option (spec §27): the root `language` key picks
//! the language of Ubikit's own processes, the rest of the session keeps the
//! system one.

use std::ffi::OsString;
use std::sync::OnceLock;

/// The variable glibc's gettext reads the language list from.
pub const LANGUAGE_VAR: &str = "LANGUAGE";

/// `LANGUAGE` before `apply` changed it; unset while `apply` left it alone.
static ORIGINAL: OnceLock<Option<OsString>> = OnceLock::new();
/// The choice `apply` started this process with.
static STARTED: OnceLock<&'static str> = OnceLock::new();

/// The key's value as one of `system`, `tr` or `en`; anything else is `system`.
pub fn choice(value: Option<&str>) -> &'static str {
    language_env(value).unwrap_or("system")
}

/// The choice this process started with (`system` before `apply`).
pub fn started() -> &'static str {
    STARTED.get().copied().unwrap_or("system")
}

/// The `LANGUAGE` value the `language` key asks for, or `None` to follow
/// the process locale (`system`, an unknown value or no key at all).
pub fn language_env(value: Option<&str>) -> Option<&'static str> {
    match value {
        Some("tr") => Some("tr"),
        Some("en") => Some("en"),
        _ => None,
    }
}

/// Sets `LANGUAGE` for the `language` key's value. Called once at start-up,
/// before gettext is set up and before any translated string; the value it
/// replaced is kept for the processes Ubikit starts (`child_language`).
pub fn apply(value: Option<&str>) {
    let _ = STARTED.set(choice(value));
    let Some(lang) = language_env(value) else {
        return;
    };
    let _ = ORIGINAL.set(std::env::var_os(LANGUAGE_VAR));
    std::env::set_var(LANGUAGE_VAR, lang);
}

/// What a child process should get as `LANGUAGE`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildLanguage {
    /// This process did not change it: the child inherits it as is.
    Inherit,
    Set(OsString),
    Remove,
}

/// `original` is what `apply` replaced (`None`: it changed nothing).
pub fn child_language(original: Option<&Option<OsString>>) -> ChildLanguage {
    match original {
        None => ChildLanguage::Inherit,
        Some(Some(value)) => ChildLanguage::Set(value.clone()),
        Some(None) => ChildLanguage::Remove,
    }
}

/// The session's `LANGUAGE` for a child of this process, so apps that Ubikit
/// starts (and a re-executed Ubikit) do not inherit Ubikit's own choice.
pub fn for_child() -> ChildLanguage {
    child_language(ORIGINAL.get())
}

/// Applies `for_child` to a command.
pub fn restore_for_child(command: &mut std::process::Command) {
    match for_child() {
        ChildLanguage::Inherit => {}
        ChildLanguage::Set(value) => {
            command.env(LANGUAGE_VAR, value);
        }
        ChildLanguage::Remove => {
            command.env_remove(LANGUAGE_VAR);
        }
    }
}

/// Opening files and links from Ubikit's GTK windows in the session's
/// language (spec §27): GTK's own launchers pass this process's
/// environment, `LANGUAGE` included, to apps that are not D-Bus-activated.
#[cfg(feature = "gio")]
pub mod launch {
    use gio::prelude::*;

    use super::{for_child, ChildLanguage, LANGUAGE_VAR};

    /// Gives apps that `context` starts the `LANGUAGE` in `child`.
    pub fn restore_in(context: &impl IsA<gio::AppLaunchContext>, child: &ChildLanguage) {
        match child {
            ChildLanguage::Inherit => {}
            ChildLanguage::Set(value) => context.setenv(LANGUAGE_VAR, value),
            ChildLanguage::Remove => context.unsetenv(LANGUAGE_VAR),
        }
    }

    /// A plain launch context with the session's `LANGUAGE`.
    pub fn context() -> gio::AppLaunchContext {
        let context = gio::AppLaunchContext::new();
        restore_in(&context, &for_child());
        context
    }

    /// Opens `uri` in its default app. `context` is the display's launch
    /// context (focus and startup notification); it gets the session's
    /// `LANGUAGE` first.
    pub fn open_uri(
        uri: &str,
        context: &impl IsA<gio::AppLaunchContext>,
        done: impl FnOnce(Result<(), gio::glib::Error>) + 'static,
    ) {
        restore_in(context, &for_child());
        gio::AppInfo::launch_default_for_uri_async(
            uri,
            Some(context),
            gio::Cancellable::NONE,
            done,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_maps_to_a_language_variable() {
        assert_eq!(language_env(Some("tr")), Some("tr"));
        assert_eq!(language_env(Some("en")), Some("en"));
        assert_eq!(language_env(Some("system")), None);
        assert_eq!(language_env(Some("")), None);
        assert_eq!(language_env(Some("de")), None);
        assert_eq!(language_env(Some("TR")), None);
        assert_eq!(language_env(None), None);
    }

    #[test]
    fn values_normalize_to_a_choice() {
        assert_eq!(choice(Some("tr")), "tr");
        assert_eq!(choice(Some("en")), "en");
        assert_eq!(choice(Some("system")), "system");
        assert_eq!(choice(Some("de")), "system");
        assert_eq!(choice(None), "system");
    }

    #[test]
    fn a_child_gets_the_language_the_session_had() {
        // Not overridden: the child inherits whatever this process has.
        assert_eq!(child_language(None), ChildLanguage::Inherit);
        assert_eq!(
            child_language(Some(&Some("de:en".into()))),
            ChildLanguage::Set("de:en".into())
        );
        assert_eq!(child_language(Some(&None)), ChildLanguage::Remove);
    }
}

#[cfg(all(test, feature = "gio"))]
mod launch_tests {
    use super::launch::restore_in;
    use super::ChildLanguage;
    use gio::prelude::*;

    fn language_entries(context: &gio::AppLaunchContext) -> Vec<String> {
        context
            .environment()
            .iter()
            .filter_map(|e| e.to_str())
            .filter(|e| e.starts_with("LANGUAGE="))
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn a_launch_context_gets_the_session_language() {
        let context = gio::AppLaunchContext::new();
        context.setenv("LANGUAGE", "tr");
        restore_in(&context, &ChildLanguage::Set("de:en".into()));
        assert_eq!(language_entries(&context), ["LANGUAGE=de:en"]);

        let context = gio::AppLaunchContext::new();
        context.setenv("LANGUAGE", "tr");
        restore_in(&context, &ChildLanguage::Remove);
        assert!(language_entries(&context).is_empty());

        // Nothing was overridden: the context is left as it is.
        let context = gio::AppLaunchContext::new();
        context.setenv("LANGUAGE", "fr");
        restore_in(&context, &ChildLanguage::Inherit);
        assert_eq!(language_entries(&context), ["LANGUAGE=fr"]);
    }
}

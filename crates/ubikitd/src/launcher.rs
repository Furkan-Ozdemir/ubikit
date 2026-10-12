// SPDX-License-Identifier: GPL-3.0-or-later
//! Starts ubikit-settings, including the first-run wizard.

use std::io;
use std::path::PathBuf;
use std::process::Command;

use ubikit_core::catalog::ROOT_SCHEMA;
use ubikit_core::settings::{get_bool, SettingsBackend, KEY_HAS_ONBOARDED};

/// `ubikit-settings` next to this binary, or from PATH.
fn settings_binary() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("ubikit-settings")))
        .filter(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from("ubikit-settings"))
}

/// Arguments for a settings page. Page names are catalog-style ids, which
/// also keeps callers from passing arbitrary flags.
pub fn settings_args(page: &str) -> io::Result<Vec<String>> {
    if page.is_empty() {
        return Ok(Vec::new());
    }
    if !page
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid settings page {page:?}"),
        ));
    }
    Ok(vec![format!("--page={page}")])
}

fn spawn(args: &[String]) -> io::Result<()> {
    let mut child = Command::new(settings_binary()).args(args).spawn()?;
    // Reap the child so it never lingers as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn open_settings(page: &str) -> io::Result<()> {
    spawn(&settings_args(page)?)
}

pub fn should_start_wizard(onboarded: Option<bool>, disabled_by_env: bool) -> bool {
    !disabled_by_env && onboarded == Some(false)
}

pub fn maybe_start_wizard(settings: &dyn SettingsBackend) {
    let disabled = std::env::var_os("UBIKIT_NO_WIZARD").is_some();
    if should_start_wizard(get_bool(settings, ROOT_SCHEMA, KEY_HAS_ONBOARDED), disabled) {
        if let Err(e) = spawn(&["--wizard".to_string()]) {
            tracing::warn!("cannot start the setup wizard: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_arguments_are_validated() {
        assert_eq!(settings_args("").unwrap(), Vec::<String>::new());
        assert_eq!(
            settings_args("keep_awake").unwrap(),
            vec!["--page=keep_awake"]
        );
        assert!(settings_args("--wizard").is_err());
        assert!(settings_args("a b").is_err());
    }

    #[test]
    fn wizard_only_before_onboarding() {
        assert!(should_start_wizard(Some(false), false));
        assert!(!should_start_wizard(Some(true), false));
        assert!(!should_start_wizard(Some(false), true));
        assert!(!should_start_wizard(None, false));
    }
}

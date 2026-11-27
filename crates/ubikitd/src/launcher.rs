// SPDX-License-Identifier: GPL-3.0-or-later
//! Starts ubikit-settings, including the first-run wizard, and the apps
//! Ubikit opens, each in its own systemd scope.

use std::io;
use std::path::{Path, PathBuf};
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

/// XDG app scope name for one launch. A fresh random part per launch keeps
/// two windows started by the same service from colliding; no `-` inside it,
/// so XDG parsing stays unambiguous. No slice: `systemd-run --user --scope`
/// uses `app.slice`, like GNOME's own app scopes.
pub fn scope_unit(random: u32) -> String {
    format!("app-io.github.furkan.Ubikit-{random:08x}.scope")
}

/// Escapes a unit name part the way XDG app scopes need it: `-` and every
/// byte outside `[A-Za-z0-9:_.]` become `\xNN`.
fn escape_unit_part(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    for b in part.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'.') {
            out.push(b as char);
        } else {
            out.push_str(&format!("\\x{b:02x}"));
        }
    }
    out
}

/// XDG scope name for an app Ubikit opens (launcher "ubikit"), so the app
/// is attributed to itself rather than to Ubikit.
pub fn app_scope_unit(app_id: &str, random: u32) -> String {
    format!("app-ubikit-{}-{random:08x}.scope", escape_unit_part(app_id))
}

/// Program and arguments that run `binary args...` in its own transient
/// systemd scope, so restarting or killing ubikitd.service (which kills its
/// whole control group) leaves the settings windows alone.
fn scoped_command(binary: &Path, args: &[String], unit: &str) -> (String, Vec<String>) {
    let mut scoped: Vec<String> = ["--user", "--scope", "--collect", "--quiet"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    scoped.push(format!("--unit={unit}"));
    scoped.push("--".to_string());
    scoped.push(binary.to_string_lossy().into_owned());
    scoped.extend(args.iter().cloned());
    ("systemd-run".to_string(), scoped)
}

/// Starts `program args...` in its own transient systemd scope (Ubikit's
/// own scope name, or `app_id`'s), so restarting ubikitd.service leaves it
/// alone; without systemd-run it starts in the service's cgroup. The child
/// is reaped on a thread so it never lingers as a zombie.
pub fn spawn_scoped(program: &Path, args: &[String], app_id: Option<&str>) -> io::Result<()> {
    let random = glib::random_int();
    let unit = match app_id {
        Some(id) => app_scope_unit(id, random),
        None => scope_unit(random),
    };
    let name = program.display().to_string();
    let (runner, scoped_args) = scoped_command(program, args, &unit);
    // Apps keep the session's language, not Ubikit's own choice (§27).
    let mut scoped = Command::new(&runner);
    ubikit_core::language::restore_for_child(&mut scoped);
    let mut child = match scoped.args(&scoped_args).spawn() {
        Ok(child) => child,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            tracing::warn!("{runner} not found; starting {name} in the service's cgroup");
            let mut plain = Command::new(program);
            ubikit_core::language::restore_for_child(&mut plain);
            plain.args(args).spawn()?
        }
        Err(e) => return Err(e),
    };
    // Reap the child so it never lingers as a zombie, and say why it failed.
    std::thread::spawn(move || match child.wait() {
        Ok(status) if !status.success() => tracing::warn!("{name} exited with {status}"),
        Ok(_) => {}
        Err(e) => tracing::warn!("cannot wait for {name}: {e}"),
    });
    Ok(())
}

fn spawn(args: &[String]) -> io::Result<()> {
    spawn_scoped(&settings_binary(), args, None)
}

pub fn open_settings(page: &str) -> io::Result<()> {
    spawn(&settings_args(page)?)
}

/// The "Install package" window of ubikit-settings for `path` (§12.3).
pub fn install_package_window(path: &Path) -> io::Result<()> {
    let path = path.to_str().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "the package path is not UTF-8")
    })?;
    spawn(&[format!("--install-package={path}")])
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
    fn scope_names_follow_the_xdg_app_format() {
        assert_eq!(
            scope_unit(0xdead_beef),
            "app-io.github.furkan.Ubikit-deadbeef.scope"
        );
        assert_eq!(scope_unit(1), "app-io.github.furkan.Ubikit-00000001.scope");
    }

    #[test]
    fn settings_run_in_their_own_scope() {
        let (program, args) = scoped_command(
            Path::new("/usr/bin/ubikit-settings"),
            &["--page=general".to_string()],
            "app-io.github.furkan.Ubikit-0000002a.scope",
        );
        assert_eq!(program, "systemd-run");
        assert_eq!(
            args,
            [
                "--user",
                "--scope",
                "--collect",
                "--quiet",
                "--unit=app-io.github.furkan.Ubikit-0000002a.scope",
                "--",
                "/usr/bin/ubikit-settings",
                "--page=general"
            ]
        );
        let (_, args) = scoped_command(Path::new("ubikit-settings"), &[], "u.scope");
        assert_eq!(args.last().map(String::as_str), Some("ubikit-settings"));
    }

    #[test]
    fn opened_apps_get_their_own_xdg_scope() {
        assert_eq!(
            app_scope_unit("ubikit-appimage-krita", 0x2a),
            "app-ubikit-ubikit\\x2dappimage\\x2dkrita-0000002a.scope"
        );
        assert_eq!(
            app_scope_unit("org.gnome.Maps", 1),
            "app-ubikit-org.gnome.Maps-00000001.scope"
        );
        assert_eq!(
            app_scope_unit("ş b", 1),
            "app-ubikit-\\xc5\\x9f\\x20b-00000001.scope"
        );
    }

    #[test]
    fn any_program_runs_in_a_scope() {
        let (program, args) = scoped_command(
            Path::new("gio"),
            &["launch".to_string(), "/h/a.desktop".to_string()],
            "u.scope",
        );
        assert_eq!(program, "systemd-run");
        assert_eq!(
            args,
            [
                "--user",
                "--scope",
                "--collect",
                "--quiet",
                "--unit=u.scope",
                "--",
                "gio",
                "launch",
                "/h/a.desktop"
            ]
        );
    }

    #[test]
    fn wizard_only_before_onboarding() {
        assert!(should_start_wizard(Some(false), false));
        assert!(!should_start_wizard(Some(true), false));
        assert!(!should_start_wizard(Some(false), true));
        assert!(!should_start_wizard(None, false));
    }
}

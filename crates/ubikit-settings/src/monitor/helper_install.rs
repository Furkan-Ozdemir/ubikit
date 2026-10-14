// SPDX-License-Identifier: GPL-3.0-or-later
//! "Administrator Helper" (spec §9.6, §10.2): where the read-only helper is,
//! its install dialog (`pkexec … --self-install --grant`) and its removal.
//! pkexec runs only from the two buttons the user confirms here; never sudo.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};

use super::access::toast;
use super::Ctx;
use crate::i18n::fill;
use crate::live;

const PACKAGE_HELPER: &str = "/usr/libexec/ubikit/ubikit-privileged-helper";
const LOCAL_HELPER: &str = "/usr/local/libexec/ubikit/ubikit-privileged-helper";
const USER_HELPER: &str = ".local/libexec/ubikit/ubikit-privileged-helper";
/// By absolute path: a `pkexec` earlier in `PATH` (~/.local/bin) could fake the prompt.
const PKEXEC: &str = "/usr/bin/pkexec";
const HELPER_BUS: &str = "io.github.furkan.UbikitHelper1";
const HELPER_PATH: &str = "/io/github/furkan/UbikitHelper";

#[derive(Debug, PartialEq)]
pub enum PkexecOutcome {
    Done,
    Cancelled,
    Failed(String),
}

/// pkexec exits 126 when the user dismisses the dialog, 127 when not authorized.
pub fn pkexec_outcome(code: i32, stderr: &str) -> PkexecOutcome {
    match code {
        0 => PkexecOutcome::Done,
        126 => PkexecOutcome::Cancelled,
        127 => PkexecOutcome::Failed(gettext("Not authorized")),
        _ => PkexecOutcome::Failed(stderr.lines().last().unwrap_or_default().trim().to_string()),
    }
}

/// Where the helper binary is: installed system-wide (deb or /usr/local), or the user copy to install.
#[derive(Debug, PartialEq)]
pub enum HelperFiles {
    Package,
    Local,
    UserCopy(PathBuf),
    Absent,
}

pub fn locate(exists: impl Fn(&Path) -> bool, home: &Path) -> HelperFiles {
    let user = home.join(USER_HELPER);
    if exists(Path::new(PACKAGE_HELPER)) {
        HelperFiles::Package
    } else if exists(Path::new(LOCAL_HELPER)) {
        HelperFiles::Local
    } else if exists(&user) {
        HelperFiles::UserCopy(user)
    } else {
        HelperFiles::Absent
    }
}

/// What the user copy would do with the helper.
#[derive(Debug, PartialEq)]
pub enum Installer {
    /// No helper is installed yet.
    Install(PathBuf),
    /// Overwrite a /usr/local helper (§9.6 "update" is the same flow); only
    /// when `copy_is_newer` says so.
    Update(PathBuf),
}

/// The user copy that installs or updates the helper. A packaged helper is
/// updated by the package.
pub fn installer(exists: impl Fn(&Path) -> bool, home: &Path) -> Option<Installer> {
    let user = home.join(USER_HELPER);
    match locate(&exists, home) {
        HelperFiles::Package | HelperFiles::Absent => None,
        HelperFiles::UserCopy(path) => Some(Installer::Install(path)),
        HelperFiles::Local => exists(&user).then_some(Installer::Update(user)),
    }
}

/// An update never downgrades the installed helper and never reinstalls the
/// same version: the user copy must be strictly newer. An unknown version is
/// never newer.
pub fn copy_is_newer(copy: Option<u32>, installed: Option<u32>) -> bool {
    matches!((copy, installed), (Some(copy), Some(installed)) if copy > installed)
}

/// The version a helper binary prints for `--version`.
pub fn parse_version(stdout: &str) -> Option<u32> {
    stdout.trim().parse().ok()
}

/// The status row's text from the service's `helper` field and the files.
pub fn status_text(helper: &str, files: &HelperFiles) -> String {
    match (helper, files) {
        ("outdated", _) => gettext("Out of date"),
        ("missing", _) => gettext("Not installed"),
        (_, HelperFiles::Package) => gettext("Installed (system package)"),
        (_, HelperFiles::Local) => gettext("Installed (/usr/local)"),
        _ => gettext("Not installed"),
    }
}

/// The group shows when a helper can be had at all, and it is installed or
/// some reading waits for permission.
pub fn shows_group(files: &HelperFiles, helper: &str, states: &[Value]) -> bool {
    let installed = matches!(helper, "installed" | "outdated")
        || matches!(files, HelperFiles::Package | HelperFiles::Local);
    let waiting = states.iter().any(|state| {
        state["access"]
            .as_object()
            .is_some_and(|access| access.values().any(|e| e["state"] == "needs_permission"))
    });
    *files != HelperFiles::Absent && (installed || waiting)
}

fn files_now() -> HelperFiles {
    locate(|p| p.exists(), &glib::home_dir())
}

pub fn group(ctx: &Rc<Ctx>) -> Option<adw::PreferencesGroup> {
    let group = adw::PreferencesGroup::builder()
        .name("monitor-helper")
        .title(gettext("Administrator Helper"))
        .description(gettext(
            "Some readings need administrator permission. Ubikit reads them only after you allow it, through a read-only helper.",
        ))
        .visible(false)
        .build();
    let status = adw::ActionRow::builder()
        .name("monitor-helper-status")
        .title(gettext("Status"))
        .build();
    group.add(&status);

    let remove = adw::ActionRow::builder()
        .name("monitor-helper-remove")
        .title(gettext("Remove Administrator Helper"))
        .visible(false)
        .build();
    let remove_button = gtk::Button::builder()
        .label(gettext("Remove"))
        .valign(gtk::Align::Center)
        .css_classes(["destructive-action"])
        .build();
    let weak = Rc::downgrade(ctx);
    remove_button.connect_clicked(move |button| {
        let Some(ctx) = weak.upgrade() else { return };
        let anchor: gtk::Widget = button.clone().upcast();
        glib::spawn_future_local(async move { uninstall(ctx, anchor).await });
    });
    remove.add_suffix(&remove_button);
    remove.set_activatable_widget(Some(&remove_button));
    group.add(&remove);

    let (weak_ctx, weak_group, weak_status, weak_remove) = (
        Rc::downgrade(ctx),
        group.downgrade(),
        status.downgrade(),
        remove.downgrade(),
    );
    let update = move || {
        let (Some(ctx), Some(group), Some(status), Some(remove)) = (
            weak_ctx.upgrade(),
            weak_group.upgrade(),
            weak_status.upgrade(),
            weak_remove.upgrade(),
        ) else {
            return;
        };
        let files = files_now();
        let helper = super::access::helper_state(&ctx);
        let states: Vec<Value> = ctx.states.borrow().values().cloned().collect();
        group.set_visible(shows_group(&files, &helper, &states));
        status.set_subtitle(&status_text(&helper, &files));
        remove.set_visible(files == HelperFiles::Local);
    };
    update();
    ctx.on_change(update);
    Some(group)
}

fn parent(ctx: &Ctx) -> Option<gtk::Widget> {
    ctx.toast.upgrade().map(|o| o.upcast())
}

/// What `--self-install --dry-run` would write, one path per line.
async fn planned_files(path: &Path) -> Result<String, String> {
    let proc = gio::Subprocess::newv(
        &[
            path.as_os_str(),
            OsStr::new("--self-install"),
            OsStr::new("--dry-run"),
        ],
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|e| e.message().to_string())?;
    let (stdout, stderr) = proc
        .communicate_utf8_future(None)
        .await
        .map_err(|e| e.message().to_string())?;
    if proc.has_exited() && proc.exit_status() == 0 {
        Ok(stdout.map(|s| s.trim_end().to_string()).unwrap_or_default())
    } else {
        Err(last_line(stderr.as_deref()))
    }
}

fn last_line(text: Option<&str>) -> String {
    text.unwrap_or_default()
        .lines()
        .last()
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// The user copy's helper version (`--version`, run unprivileged). A copy
/// too old to know the flag has no version.
async fn copy_version(path: &Path) -> Option<u32> {
    let proc = gio::Subprocess::newv(
        &[path.as_os_str(), OsStr::new("--version")],
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .ok()?;
    let (stdout, _) = proc.communicate_utf8_future(None).await.ok()?;
    if !(proc.has_exited() && proc.exit_status() == 0) {
        return None;
    }
    parse_version(stdout.as_deref()?)
}

/// The installed helper's version, from its `Version` D-Bus property (every
/// helper version has it).
async fn installed_version() -> Option<u32> {
    let conn = zbus::connection::Builder::system()
        .ok()?
        .method_timeout(std::time::Duration::from_secs(10))
        .build()
        .await
        .ok()?;
    let props = zbus::fdo::PropertiesProxy::builder(&conn)
        .destination(HELPER_BUS)
        .ok()?
        .path(HELPER_PATH)
        .ok()?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .ok()?;
    let interface = zbus::names::InterfaceName::try_from(HELPER_BUS).ok()?;
    u32::try_from(props.get(interface, "Version").await.ok()?).ok()
}

/// Runs `pkexec <args>` and reads how it ended.
async fn pkexec(args: &[&OsStr]) -> PkexecOutcome {
    let mut argv = vec![OsStr::new(PKEXEC)];
    argv.extend_from_slice(args);
    let proc = match gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDERR_PIPE) {
        Ok(proc) => proc,
        Err(e) => return PkexecOutcome::Failed(e.message().to_string()),
    };
    let stderr = match proc.communicate_utf8_future(None).await {
        Ok((_, stderr)) => stderr,
        Err(e) => return PkexecOutcome::Failed(e.message().to_string()),
    };
    if proc.has_exited() {
        pkexec_outcome(proc.exit_status(), stderr.as_deref().unwrap_or_default())
    } else {
        // Killed by a signal: the exit status means nothing.
        PkexecOutcome::Failed(last_line(stderr.as_deref()))
    }
}

/// The install (or update) dialog (§9.6), then `pkexec <user copy>
/// --self-install --grant <cap>`.
pub async fn install_and_grant(ctx: &Ctx, cap: &str) -> PkexecOutcome {
    let home = glib::home_dir();
    let Some(installer) = installer(|p| p.exists(), &home) else {
        return PkexecOutcome::Failed(if locate(|p| p.exists(), &home) == HelperFiles::Package {
            gettext("The helper comes with the ubikit package; update or reinstall the package.")
        } else {
            gettext("The helper is not installed with this copy of Ubikit.")
        });
    };
    let (path, update) = match installer {
        Installer::Install(path) => (path, false),
        Installer::Update(path) => (path, true),
    };
    if update && !copy_is_newer(copy_version(&path).await, installed_version().await) {
        return PkexecOutcome::Failed(gettext(
            "This copy of Ubikit has no newer helper than the installed one.",
        ));
    }
    let files = match planned_files(&path).await {
        Ok(files) => files,
        Err(e) => return PkexecOutcome::Failed(e),
    };
    let (title, action) = if update {
        (
            gettext("Update the Administrator Helper?"),
            gettext("Update and Grant Access"),
        )
    } else {
        (
            gettext("Install the Administrator Helper?"),
            gettext("Install and Grant Access"),
        )
    };
    let dialog = adw::AlertDialog::new(
        Some(&title),
        Some(&gettext(
            "Ubikit only reads; raw energy counters and disk serial numbers never leave the helper. This step needs the same trust as sudo make install.",
        )),
    );
    let list = gtk::Label::builder()
        .label(files)
        .selectable(true)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .css_classes(["monospace"])
        .build();
    dialog.set_extra_child(Some(&list));
    dialog.add_response("cancel", &gettext("Cancel"));
    dialog.add_response("install", &action);
    dialog.set_response_appearance("install", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    if dialog.choose_future(parent(ctx).as_ref()).await != "install" {
        return PkexecOutcome::Cancelled;
    }
    pkexec(&[
        path.as_os_str(),
        OsStr::new("--self-install"),
        OsStr::new("--grant"),
        OsStr::new(cap),
    ])
    .await
}

/// "Remove Administrator Helper": confirm, `pkexec … --self-uninstall`, then
/// ask both features to look again.
async fn uninstall(ctx: Rc<Ctx>, anchor: gtk::Widget) {
    let dialog = adw::AlertDialog::new(
        Some(&gettext("Remove the Administrator Helper?")),
        Some(&gettext(
            "Readings that need administrator permission stop until you install the helper and grant access again.",
        )),
    );
    dialog.add_response("cancel", &gettext("Cancel"));
    dialog.add_response("remove", &gettext("Remove"));
    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    if dialog.choose_future(Some(&anchor)).await != "remove" {
        return;
    }
    match pkexec(&[OsStr::new(LOCAL_HELPER), OsStr::new("--self-uninstall")]).await {
        PkexecOutcome::Done | PkexecOutcome::Cancelled => {}
        PkexecOutcome::Failed(e) => toast(&ctx, &fill(&gettext("Removal failed: {}"), &[&e])),
    }
    for feature in ["monitor_power", "monitor_disk"] {
        if ctx.is_installed(feature) {
            let _ = live::invoke(&ctx.proxy, feature, "refresh_access", json!({})).await;
        }
    }
    // The files changed even if no state did.
    ctx.notify();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pkexec_exit_codes() {
        assert_eq!(pkexec_outcome(0, ""), PkexecOutcome::Done);
        assert_eq!(pkexec_outcome(126, ""), PkexecOutcome::Cancelled);
        assert_eq!(
            pkexec_outcome(127, ""),
            PkexecOutcome::Failed("Not authorized".into())
        );
        assert_eq!(
            pkexec_outcome(1, "x\nerror: no space\n"),
            PkexecOutcome::Failed("error: no space".into())
        );
    }

    #[test]
    fn the_helper_is_found_where_it_was_installed() {
        let home = Path::new("/home/u");
        let user = home.join(".local/libexec/ubikit/ubikit-privileged-helper");
        assert_eq!(
            locate(
                |p| p == Path::new("/usr/libexec/ubikit/ubikit-privileged-helper") || p == user,
                home
            ),
            HelperFiles::Package
        );
        assert_eq!(
            locate(
                |p| p == Path::new("/usr/local/libexec/ubikit/ubikit-privileged-helper")
                    || p == user,
                home
            ),
            HelperFiles::Local
        );
        assert_eq!(
            locate(|p| p == user, home),
            HelperFiles::UserCopy(user.clone())
        );
        assert_eq!(locate(|_| false, home), HelperFiles::Absent);
    }

    #[test]
    fn the_user_copy_installs_or_updates_a_local_helper_only() {
        let home = Path::new("/home/u");
        let user = home.join(".local/libexec/ubikit/ubikit-privileged-helper");
        let local = Path::new("/usr/local/libexec/ubikit/ubikit-privileged-helper");
        let package = Path::new("/usr/libexec/ubikit/ubikit-privileged-helper");
        assert_eq!(
            installer(|p| p == user, home),
            Some(Installer::Install(user.clone()))
        );
        assert_eq!(
            installer(|p| p == user || p == local, home),
            Some(Installer::Update(user.clone()))
        );
        assert_eq!(installer(|p| p == local, home), None);
        assert_eq!(installer(|p| p == user || p == package, home), None);
        assert_eq!(installer(|_| false, home), None);
    }

    #[test]
    fn an_update_needs_a_strictly_newer_user_copy() {
        assert!(copy_is_newer(Some(2), Some(1)));
        // Equally old: reinstalling would change nothing and loop.
        assert!(!copy_is_newer(Some(1), Some(1)));
        // Never a downgrade.
        assert!(!copy_is_newer(Some(1), Some(2)));
        // A version that cannot be read is never newer.
        assert!(!copy_is_newer(None, Some(1)));
        assert!(!copy_is_newer(Some(2), None));
        assert!(!copy_is_newer(None, None));
    }

    #[test]
    fn helper_versions_are_read_from_its_output() {
        assert_eq!(parse_version("2\n"), Some(2));
        assert_eq!(parse_version(" 1 "), Some(1));
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("unknown argument --version"), None);
    }

    #[test]
    fn the_status_names_how_the_helper_is_installed() {
        assert_eq!(
            status_text("missing", &HelperFiles::UserCopy("/x".into())),
            "Not installed"
        );
        assert_eq!(
            status_text("installed", &HelperFiles::Package),
            "Installed (system package)"
        );
        assert_eq!(
            status_text("installed", &HelperFiles::Local),
            "Installed (/usr/local)"
        );
        assert_eq!(status_text("outdated", &HelperFiles::Local), "Out of date");
    }

    #[test]
    fn the_group_shows_only_when_it_can_help() {
        let needs = [json!({"access": {"system_power": {"state": "needs_permission"}}})];
        let granted = [json!({"access": {"system_power": {"state": "granted"}}})];
        assert!(!shows_group(&HelperFiles::Absent, "installed", &needs));
        assert!(shows_group(
            &HelperFiles::UserCopy("/x".into()),
            "missing",
            &needs
        ));
        assert!(!shows_group(
            &HelperFiles::UserCopy("/x".into()),
            "missing",
            &granted
        ));
        assert!(shows_group(&HelperFiles::Local, "installed", &granted));
    }
}

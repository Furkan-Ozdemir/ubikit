// SPDX-License-Identifier: GPL-3.0-or-later
//! `--self-install [--dry-run] [--grant CAP]` and `--self-uninstall
//! [--dry-run]` (§9.6, D35). Run through pkexec from the settings app (or
//! sudo from `make install-helper`): copies this binary to /usr/local and
//! writes the embedded D-Bus, systemd and polkit files.

use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::Config;
use crate::grants::Grants;

pub const LIBEXEC: &str = "/usr/local/libexec/ubikit";
/// By absolute path, like smartctl: a root process does not search PATH.
const SYSTEMCTL: &str = "/usr/bin/systemctl";
const DBUS_SERVICE: &str =
    include_str!("../../../data/helper/io.github.furkan.UbikitHelper1.service.in");
const DBUS_CONF: &str = include_str!("../../../data/helper/io.github.furkan.UbikitHelper1.conf");
const UNIT: &str = include_str!("../../../data/helper/ubikit-helper.service.in");
const POLICY: &str = include_str!("../../../data/helper/io.github.furkan.Ubikit.policy");

pub enum Content {
    /// This binary.
    SelfBinary,
    Text(String),
}

pub struct InstallFile {
    pub path: &'static str,
    pub content: Content,
    pub mode: u32,
}

/// What a /usr/local install writes. Polkit reads /usr/local/share too
/// (Ubuntu 24.04's polkitd 124-2ubuntu1.24.04.1 and later); /usr/share is
/// left to the .deb, whose policy file an uninstall must not remove.
pub fn plan() -> Vec<InstallFile> {
    let render = |t: &str| Content::Text(t.replace("@LIBEXECDIR@", LIBEXEC));
    vec![
        InstallFile {
            path: "/usr/local/libexec/ubikit/ubikit-privileged-helper",
            content: Content::SelfBinary,
            mode: 0o755,
        },
        InstallFile {
            path: "/usr/local/share/dbus-1/system-services/io.github.furkan.UbikitHelper1.service",
            content: render(DBUS_SERVICE),
            mode: 0o644,
        },
        InstallFile {
            path: "/etc/dbus-1/system.d/io.github.furkan.UbikitHelper1.conf",
            content: render(DBUS_CONF),
            mode: 0o644,
        },
        InstallFile {
            path: "/usr/local/lib/systemd/system/ubikit-helper.service",
            content: render(UNIT),
            mode: 0o644,
        },
        InstallFile {
            path: "/usr/local/share/polkit-1/actions/io.github.furkan.Ubikit.policy",
            content: render(POLICY),
            mode: 0o644,
        },
    ]
}

pub const GRANTS_PATH: &str = "/var/lib/ubikit-helper/grants.json";
pub const STATE_DIR: &str = "/var/lib/ubikit-helper";

fn target(root: &Path, path: &str) -> PathBuf {
    root.join(path.trim_start_matches('/'))
}

/// Creates `dir` and its missing parents whatever the caller's umask (pkexec
/// keeps it): new parents get 0755 and `dir` itself `mode`. Each is made 0700
/// first, so none is ever wider than its final mode. Existing directories
/// are left as they are.
pub fn create_dirs(dir: &Path, mode: u32) -> std::io::Result<()> {
    let mut missing = Vec::new();
    let mut p = Some(dir);
    while let Some(d) = p.filter(|d| !d.as_os_str().is_empty() && !d.exists()) {
        missing.push(d);
        p = d.parent();
    }
    for d in missing.into_iter().rev() {
        match DirBuilder::new().mode(0o700).create(d) {
            Ok(()) => {
                let m = if d == dir { mode } else { 0o755 };
                fs::set_permissions(d, Permissions::from_mode(m))?;
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// [`create_dirs`], then `mode` on `dir` even if it existed (our own dirs).
fn own_dir(dir: &Path, mode: u32) -> std::io::Result<()> {
    create_dirs(dir, mode)?;
    fs::set_permissions(dir, Permissions::from_mode(mode))
}

fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    create_dirs(path.parent().expect("absolute path"), 0o755)?;
    let tmp = path.with_extension("ubikit-tmp");
    let _ = fs::remove_file(&tmp);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&tmp)?;
    f.write_all(bytes)?;
    // The caller's umask must not hide the D-Bus files from the bus daemon.
    f.set_permissions(Permissions::from_mode(mode))?;
    f.sync_all()?;
    fs::rename(&tmp, path)
}

fn is_root() -> bool {
    fs::metadata("/proc/self")
        .map(|m| m.uid() == 0)
        .unwrap_or(false)
}

/// systemctl daemon-reload and the bus's ReloadConfig; skipped for test roots.
fn reload(root: &Path) {
    if root != Path::new("/") {
        return;
    }
    let _ = Command::new(SYSTEMCTL).arg("daemon-reload").status();
    let reloaded = zbus::blocking::Connection::system().and_then(|c| {
        let proxy = zbus::blocking::fdo::DBusProxy::new(&c)?;
        proxy.reload_config().map_err(zbus::Error::from)
    });
    if let Err(e) = reloaded {
        eprintln!("cannot reload the D-Bus configuration: {e}");
    }
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// Only `--dry-run` and, when `grant` is allowed, one `--grant CAP` pair.
fn args_known(args: &[String], grant: bool) -> bool {
    let mut rest = args.iter();
    let mut grants = 0;
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--dry-run" => {}
            "--grant" if grant && rest.next().is_some() => grants += 1,
            _ => return false,
        }
    }
    grants <= 1
}

fn print_plan() {
    for f in plan() {
        println!("{}", f.path);
    }
    println!("{GRANTS_PATH}");
}

/// Returns the process exit code.
pub fn self_install(args: &[String], cfg: &Config) -> u8 {
    if !args_known(args, true) {
        eprintln!("usage: --self-install [--dry-run] [--grant system_power|disk_health]");
        return 2;
    }
    let grant = flag_value(args, "--grant");
    if let Some(cap) = grant {
        if !crate::service::CAPABILITIES.contains(&cap) {
            eprintln!("unknown capability {cap}");
            return 2;
        }
    }
    if args.iter().any(|a| a == "--dry-run") {
        print_plan();
        return 0;
    }
    let root = &cfg.install_root;
    if root == Path::new("/") && cfg!(debug_assertions) {
        eprintln!("a debug build cannot install itself; use the release build");
        return 1;
    }
    if root == Path::new("/") && !is_root() {
        eprintln!("--self-install must run as root (pkexec or sudo)");
        return 1;
    }
    // The running image (the one that was authorized), not whatever its path
    // holds now.
    let me = match fs::read("/proc/self/exe") {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("cannot read this program: {e}");
            return 1;
        }
    };
    if let Err(e) = own_dir(&target(root, LIBEXEC), 0o755) {
        eprintln!("cannot create {LIBEXEC}: {e}");
        return 1;
    }
    for f in plan() {
        let bytes = match &f.content {
            Content::SelfBinary => me.clone(),
            Content::Text(t) => t.clone().into_bytes(),
        };
        if let Err(e) = write_atomic(&target(root, f.path), &bytes, f.mode) {
            eprintln!("cannot write {}: {e}", f.path);
            return 1;
        }
    }
    if let Some(cap) = grant {
        let uid = std::env::var("PKEXEC_UID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok());
        match uid {
            Some(uid) => {
                let dir = target(root, STATE_DIR);
                let written =
                    own_dir(&dir, 0o700).and_then(|()| Grants::new(dir).set(uid, cap, true));
                if let Err(e) = written {
                    eprintln!("cannot record the grant: {e}");
                    return 1;
                }
            }
            None => eprintln!("PKEXEC_UID is not set; installed without a grant"),
        }
    }
    reload(root);
    0
}

pub fn self_uninstall(args: &[String], cfg: &Config) -> u8 {
    if !args_known(args, false) {
        eprintln!("usage: --self-uninstall [--dry-run]");
        return 2;
    }
    if args.iter().any(|a| a == "--dry-run") {
        print_plan();
        return 0;
    }
    let root = &cfg.install_root;
    if root == Path::new("/") && !is_root() {
        eprintln!("--self-uninstall must run as root (pkexec or sudo)");
        return 1;
    }
    if root == Path::new("/") {
        let _ = Command::new(SYSTEMCTL)
            .args(["stop", "ubikit-helper.service"])
            .status();
    }
    for f in plan() {
        let _ = fs::remove_file(target(root, f.path));
    }
    let _ = fs::remove_dir(target(root, LIBEXEC));
    let _ = fs::remove_dir_all(target(root, STATE_DIR));
    reload(root);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_renders_paths_and_stays_out_of_package_directories() {
        let p = plan();
        assert_eq!(p.len(), 5);
        assert!(p
            .iter()
            .any(|f| f.path == "/usr/local/share/polkit-1/actions/io.github.furkan.Ubikit.policy"));
        // /usr/share belongs to the .deb, which ships the same policy there.
        assert!(p.iter().all(|f| !f.path.starts_with("/usr/share/")));
        for f in &p {
            if let Content::Text(t) = &f.content {
                assert!(!t.contains("@LIBEXECDIR@"), "{}", f.path);
            }
        }
        let Content::Text(unit) = &p[3].content else {
            panic!()
        };
        assert!(unit.contains("ExecStart=/usr/local/libexec/ubikit/ubikit-privileged-helper"));
    }

    #[test]
    fn unknown_arguments_are_refused_before_anything_is_written() {
        let root = std::env::temp_dir().join(format!("ubikit-args-{}", std::process::id()));
        let cfg = Config {
            install_root: root.clone(),
            ..Config::default()
        };
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(self_install(&args(&["--force"]), &cfg), 2);
        assert_eq!(self_install(&args(&["--grant"]), &cfg), 2);
        assert_eq!(self_install(&args(&["--grant", "--dry-run"]), &cfg), 2);
        assert_eq!(
            self_install(&args(&["--grant", "disk_health", "--grant", "x"]), &cfg),
            2
        );
        assert_eq!(self_uninstall(&args(&["--grant", "system_power"]), &cfg), 2);
        assert!(!root.exists());
    }

    #[test]
    fn install_and_uninstall_into_a_test_root() {
        let root = std::env::temp_dir().join(format!("ubikit-install-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let cfg = Config {
            install_root: root.clone(),
            ..Config::default()
        };
        std::env::set_var("PKEXEC_UID", "1000");
        assert_eq!(
            self_install(&["--grant".into(), "system_power".into()], &cfg),
            0
        );
        for f in plan() {
            assert!(target(&root, f.path).exists(), "{}", f.path);
        }
        let grants = fs::read_to_string(target(&root, GRANTS_PATH)).unwrap();
        assert_eq!(
            grants,
            r#"{"version":1,"grants":{"1000":["system_power"]}}"#
        );
        assert_eq!(
            self_install(&["--grant".into(), "everything".into()], &cfg),
            2
        );
        // The .deb's copy of the policy is not ours to remove.
        let package_policy = target(
            &root,
            "/usr/share/polkit-1/actions/io.github.furkan.Ubikit.policy",
        );
        create_dirs(package_policy.parent().unwrap(), 0o755).unwrap();
        fs::write(&package_policy, POLICY).unwrap();
        assert_eq!(self_uninstall(&[], &cfg), 0);
        for f in plan() {
            assert!(!target(&root, f.path).exists(), "{}", f.path);
        }
        assert!(package_policy.exists());
        assert!(!target(&root, GRANTS_PATH).exists());
        fs::remove_dir_all(&root).unwrap();
    }
}

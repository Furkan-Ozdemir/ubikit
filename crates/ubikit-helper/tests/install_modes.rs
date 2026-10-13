// SPDX-License-Identifier: GPL-3.0-or-later
//! `--self-install` into a test root (UBIKIT_HELPER_INSTALL_ROOT, debug
//! builds only) under a restrictive and a permissive umask: every directory
//! and file it creates gets a fixed mode, whatever the caller's umask.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Every directory and file below `root` (not `root` itself), with its mode.
fn modes(root: &Path) -> Vec<(String, u32)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, u32)>) {
        for e in fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            out.push((rel, meta.permissions().mode() & 0o7777));
            if meta.is_dir() {
                walk(root, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

fn install_with_umask(umask: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "ubikit-install-modes-{}-{umask}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let status = Command::new("sh")
        .args(["-c", &format!("umask {umask} && exec \"$0\" \"$@\"")])
        .arg(env!("CARGO_BIN_EXE_ubikit-privileged-helper"))
        .args(["--self-install", "--grant", "system_power"])
        .env("UBIKIT_HELPER_INSTALL_ROOT", &root)
        .env("PKEXEC_UID", "1000")
        .status()
        .unwrap();
    assert!(status.success(), "umask {umask}: {status}");
    root
}

fn expected() -> Vec<(String, u32)> {
    let mut v: Vec<(String, u32)> = [
        ("etc", 0o755),
        ("etc/dbus-1", 0o755),
        ("etc/dbus-1/system.d", 0o755),
        (
            "etc/dbus-1/system.d/io.github.furkan.UbikitHelper1.conf",
            0o644,
        ),
        ("usr", 0o755),
        ("usr/local", 0o755),
        ("usr/local/lib", 0o755),
        ("usr/local/lib/systemd", 0o755),
        ("usr/local/lib/systemd/system", 0o755),
        ("usr/local/lib/systemd/system/ubikit-helper.service", 0o644),
        ("usr/local/libexec", 0o755),
        ("usr/local/libexec/ubikit", 0o755),
        ("usr/local/libexec/ubikit/ubikit-privileged-helper", 0o755),
        ("usr/local/share", 0o755),
        ("usr/local/share/dbus-1", 0o755),
        ("usr/local/share/dbus-1/system-services", 0o755),
        (
            "usr/local/share/dbus-1/system-services/io.github.furkan.UbikitHelper1.service",
            0o644,
        ),
        ("usr/share", 0o755),
        ("usr/share/polkit-1", 0o755),
        ("usr/share/polkit-1/actions", 0o755),
        (
            "usr/share/polkit-1/actions/io.github.furkan.Ubikit.policy",
            0o644,
        ),
        ("var", 0o755),
        ("var/lib", 0o755),
        ("var/lib/ubikit-helper", 0o700),
        ("var/lib/ubikit-helper/grants.json", 0o600),
    ]
    .iter()
    .map(|(p, m)| (p.to_string(), *m))
    .collect();
    v.sort();
    v
}

#[test]
fn modes_do_not_depend_on_the_umask() {
    for umask in ["077", "000"] {
        let root = install_with_umask(umask);
        assert_eq!(modes(&root), expected(), "umask {umask}");
        fs::remove_dir_all(&root).unwrap();
    }
}

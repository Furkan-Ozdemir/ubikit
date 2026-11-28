// SPDX-License-Identifier: GPL-3.0-or-later
//! Process identity and the kill rules (§3.3, D27, D28).

use std::collections::{HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::monitor::procs::{app_of, ProcSample};

/// One process: a reused pid has another start (`stat` field 22).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "(u32, u64)", into = "(u32, u64)")]
pub struct Identity {
    pub pid: u32,
    pub start: u64,
}

impl From<(u32, u64)> for Identity {
    fn from((pid, start): (u32, u64)) -> Self {
        Identity { pid, start }
    }
}

impl From<Identity> for (u32, u64) {
    fn from(id: Identity) -> Self {
        (id.pid, id.start)
    }
}

pub const KILL_GRACE_MS: u64 = 5000;
pub const RECONCILE_MS: u64 = 500;
pub const LIST_CACHE_MS: u64 = 3000;
pub const RESTART_WAIT_MS: u64 = 10_000;
pub const TREE_LIMIT: usize = 4096;
pub const COMM_LEN: usize = 15;

/// Session processes that are never signalled (D28); names are cut to
/// their 15-byte comm by `comm_matches`.
pub const PROTECTED: &[&str] = &[
    "systemd",
    "systemd-*",
    "gnome-shell",
    "Xwayland",
    "gnome-session-binary",
    "gnome-session-ctl",
    "gnome-session-init-worker",
    "dbus-daemon",
    "dbus-broker",
    "dbus-broker-launch",
    "gdm*",
];

/// System units without a "Stop service" action (D28).
pub const PROTECTED_UNITS: &[&str] = &[
    "dbus*.service",
    "systemd-*.service",
    "gdm*.service",
    "display-manager.service",
    "polkit.service",
    "user@*.service",
    "user-runtime-dir@*.service",
    "getty@*.service",
    "accounts-daemon.service",
    "ubikit*",
];

/// The first `COMM_LEN` bytes, as the kernel cuts a process name.
fn cut(name: &str) -> &[u8] {
    let b = name.as_bytes();
    &b[..b.len().min(COMM_LEN)]
}

/// comm (≤ 15 bytes) equals `name` cut to 15 bytes; a pattern ending in '*' matches the cut prefix.
pub fn comm_matches(comm: &str, pattern: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => comm.as_bytes().starts_with(cut(prefix)),
        None => comm.as_bytes() == cut(pattern),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protected {
    Init,
    Kernel,
    Ubikitd,
    Session,
    NoStart,
}

/// Why a process may not be signalled (§3.3 `PROTECTED`), if it may not.
pub fn protected_reason(s: &ProcSample, own_pid: u32) -> Option<Protected> {
    if s.pid <= 1 {
        Some(Protected::Init)
    } else if s.pid == 2 || s.ppid == 2 {
        Some(Protected::Kernel)
    } else if s.pid == own_pid {
        Some(Protected::Ubikitd)
    } else if PROTECTED.iter().any(|p| comm_matches(&s.comm, p)) {
        Some(Protected::Session)
    } else if s.start.is_none() {
        Some(Protected::NoStart)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warn {
    Audio,
    GnomeRestarts,
    Portal,
}

/// Allowed, but the confirmation says what happens (§3.3).
pub fn warn_reason(comm: &str) -> Option<Warn> {
    if ["pipewire", "pipewire-pulse", "wireplumber"]
        .iter()
        .any(|p| comm_matches(comm, p))
    {
        Some(Warn::Audio)
    } else if comm_matches(comm, "gsd-*") {
        Some(Warn::GnomeRestarts)
    } else if comm_matches(comm, "xdg-desktop-portal*") {
        Some(Warn::Portal)
    } else {
        None
    }
}

/// Descendants of `root` deepest first, then `root`; cycle-safe; at most TREE_LIMIT pids.
pub fn tree(root: u32, ppids: &[(u32, u32)]) -> Vec<u32> {
    let mut seen: HashSet<u32> = HashSet::from([root]);
    // Breadth first, so the limit keeps the shallowest descendants.
    let mut found: Vec<(u32, usize)> = vec![(root, 0)];
    let mut queue: VecDeque<(u32, usize)> = VecDeque::from([(root, 0)]);
    'walk: while let Some((parent, depth)) = queue.pop_front() {
        for &(pid, ppid) in ppids {
            if ppid != parent || !seen.insert(pid) {
                continue;
            }
            if found.len() == TREE_LIMIT {
                break 'walk;
            }
            found.push((pid, depth + 1));
            queue.push_back((pid, depth + 1));
        }
    }
    // Stable: equal depths keep their walk order; the root (depth 0) is last.
    found.sort_by(|a, b| b.1.cmp(&a.1));
    found.into_iter().map(|(pid, _)| pid).collect()
}

/// "/system.slice/<n>.service" or ".../<n>@<i>.service" → unit name; anything under user.slice → None.
pub fn service_unit(cgroup: &str) -> Option<String> {
    let rest = cgroup.strip_prefix("/system.slice/")?;
    rest.rsplit('/')
        .find(|c| c.len() > ".service".len() && c.ends_with(".service"))
        .map(str::to_string)
}

/// `*` matches any run of characters; at most one `*` per pattern.
fn glob(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        Some((head, tail)) => {
            name.len() >= head.len() + tail.len() && name.starts_with(head) && name.ends_with(tail)
        }
        None => name == pattern,
    }
}

/// §3.3 `PROTECTED_UNITS` patterns.
pub fn unit_protected(unit: &str) -> bool {
    PROTECTED_UNITS.iter().any(|p| glob(p, unit))
}

/// Units the systemd port never stops, kills or disables, whatever the
/// operation (D28): stopping them takes the session or the system down.
pub const REFUSED_UNITS: &[&str] = &[
    "*.slice",
    "*.target",
    "*.mount",
    "*.device",
    "*.swap",
    "session-*.scope",
    "init.scope",
    "org.gnome.Shell*",
    "gnome-session*",
    "dbus*",
    "systemd-*",
    "gdm*",
    "polkit*",
];

/// What the systemd port does with a unit (§3.3, §12.2, D29, D31).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitOp {
    /// `KillUnit` on the user manager: an app's scope, or a terminal tab's
    /// scope (D29).
    Kill,
    /// `StopUnit` on the system manager: a service or a socket (D31).
    StopSystem,
    /// `StopUnit` on the user manager: a service (§12.2).
    StopUser,
    /// `DisableUnitFiles` on the user manager: a service (§12.2).
    DisableUser,
}

/// A D28 protected unit or one of `REFUSED_UNITS`.
pub fn unit_refused(unit: &str) -> bool {
    unit_protected(unit) || REFUSED_UNITS.iter().any(|p| glob(p, unit))
}

/// The unit types each operation may touch, and never a refused unit.
pub fn unit_allowed(op: UnitOp, unit: &str) -> bool {
    if unit_refused(unit) {
        return false;
    }
    match op {
        // A terminal's tabs (`vte-spawn-*.scope`) are scopes of their own;
        // `app_scopes` puts them only in their app's set (R§10.7).
        UnitOp::Kill => {
            glob("app-*.scope", unit)
                || glob("snap.*.scope", unit)
                || glob("vte-spawn-*.scope", unit)
        }
        UnitOp::StopSystem => unit.ends_with(".service") || unit.ends_with(".socket"),
        UnitOp::StopUser | UnitOp::DisableUser => unit.ends_with(".service"),
    }
}

/// Scope units (from `(unit, control group)`) whose cgroup app key equals `app_key` ("app:<id>").
pub fn app_scopes(scopes: &[(String, String)], app_key: &str) -> Vec<String> {
    scopes
        .iter()
        .filter(|(_, cgroup)| {
            let key = app_of(Some(cgroup), "", 0, 0);
            key.app_id().is_some() && key.key() == app_key
        })
        .map(|(unit, _)| unit.clone())
        .collect()
}

/// Ubikit's own windows by exe basename: ubikit-scratchpad / ubikit-shelf / ubikit-settings → their app id.
pub fn ubikit_app(exe_name: &str) -> Option<&'static str> {
    match exe_name {
        "ubikit-scratchpad" => Some("io.github.furkan.Ubikit.Scratchpad"),
        "ubikit-shelf" => Some("io.github.furkan.Ubikit.Shelf"),
        "ubikit-settings" => Some("io.github.furkan.Ubikit"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, ppid: u32, comm: &str) -> ProcSample {
        ProcSample {
            pid,
            ppid,
            uid: 1000,
            comm: comm.into(),
            start: Some(100),
            ..Default::default()
        }
    }

    #[test]
    fn long_names_match_their_15_byte_comm() {
        assert!(comm_matches("gnome-session-b", "gnome-session-binary"));
        assert!(comm_matches("dbus-broker-lau", "dbus-broker-launch"));
        assert!(comm_matches("gdm-session-wor", "gdm*"));
        assert!(!comm_matches("gnome-shell-cal", "gnome-shell"));
        assert!(comm_matches("gnome-shell", "gnome-shell"));
        assert!(comm_matches("xdg-desktop-por", "xdg-desktop-portal*"));
        assert!(!comm_matches("gnome-shel", "gnome-shell"));
    }

    #[test]
    fn protected_and_warned() {
        let own = 4000;
        let reason = |s: ProcSample| protected_reason(&s, own);
        assert_eq!(reason(proc(1, 0, "systemd")), Some(Protected::Init));
        assert_eq!(reason(proc(0, 0, "swapper")), Some(Protected::Init));
        assert_eq!(reason(proc(2, 0, "kthreadd")), Some(Protected::Kernel));
        assert_eq!(reason(proc(77, 2, "kworker/0:1")), Some(Protected::Kernel));
        assert_eq!(reason(proc(own, 1, "ubikitd")), Some(Protected::Ubikitd));
        for comm in [
            "gnome-shell",
            "Xwayland",
            "systemd",
            "gnome-session-b",
            "gnome-session-c",
            "gnome-session-i",
            "dbus-daemon",
            "dbus-broker",
            "dbus-broker-lau",
            "gdm-wayland-ses",
            "systemd-journal",
        ] {
            assert_eq!(
                reason(proc(2200, 1900, comm)),
                Some(Protected::Session),
                "{comm}"
            );
        }
        // The user's own systemd manager is protected too.
        let manager = ProcSample {
            uid: 1000,
            ..proc(1900, 1, "systemd")
        };
        assert_eq!(reason(manager), Some(Protected::Session));
        let no_start = ProcSample {
            start: None,
            ..proc(3000, 1900, "yes")
        };
        assert_eq!(reason(no_start), Some(Protected::NoStart));
        assert_eq!(reason(proc(3001, 1900, "pipewire")), None);
        assert_eq!(reason(proc(3002, 1900, "gnome-shell-cal")), None);
        assert_eq!(warn_reason("pipewire"), Some(Warn::Audio));
        assert_eq!(warn_reason("pipewire-pulse"), Some(Warn::Audio));
        assert_eq!(warn_reason("wireplumber"), Some(Warn::Audio));
        assert_eq!(warn_reason("gsd-media-keys"), Some(Warn::GnomeRestarts));
        assert_eq!(warn_reason("xdg-desktop-por"), Some(Warn::Portal));
        assert_eq!(warn_reason("gnome-text-edit"), None);
    }

    #[test]
    fn tree_is_deepest_first_and_bounded() {
        assert_eq!(
            tree(10, &[(11, 10), (12, 11), (13, 10)]),
            vec![12, 11, 13, 10]
        );
        assert_eq!(tree(10, &[(10, 11), (11, 10)]).last(), Some(&10)); // cycle-safe
        assert_eq!(tree(10, &[(10, 10)]), vec![10]);
        assert_eq!(tree(10, &[]), vec![10]);
        let big: Vec<(u32, u32)> = (1..=5000).map(|p| (p + 100, 100)).collect();
        assert_eq!(tree(100, &big).len(), TREE_LIMIT);
        assert_eq!(tree(100, &big).last(), Some(&100));
        // A protected process anywhere in the tree turns the tree action off.
        let table = [
            proc(20, 1900, "gnome-terminal-"),
            proc(21, 20, "bash"),
            proc(22, 21, "Xwayland"),
            proc(30, 1900, "make"),
            proc(31, 30, "cc1"),
        ];
        let ppids: Vec<(u32, u32)> = table.iter().map(|s| (s.pid, s.ppid)).collect();
        let blocked = |root: u32| {
            tree(root, &ppids).iter().any(|pid| {
                table
                    .iter()
                    .find(|s| s.pid == *pid)
                    .is_some_and(|s| protected_reason(s, 4000).is_some())
            })
        };
        assert!(blocked(20));
        assert!(!blocked(30));
    }

    #[test]
    fn service_units_and_scopes() {
        assert_eq!(
            service_unit("/system.slice/system-postgresql.slice/postgresql@16-main.service"),
            Some("postgresql@16-main.service".into())
        );
        assert_eq!(
            service_unit("/system.slice/cups.service"),
            Some("cups.service".into())
        );
        assert_eq!(
            service_unit("/user.slice/user-1000.slice/user@1000.service/app.slice/x.service"),
            None
        );
        assert_eq!(service_unit("/init.scope"), None);
        assert_eq!(service_unit("/system.slice/docker-1.scope"), None);
        assert!(
            unit_protected("dbus-broker.service")
                && unit_protected("user@1000.service")
                && unit_protected("ubikitd.service")
        );
        for unit in [
            "dbus.service",
            "systemd-journald.service",
            "gdm.service",
            "display-manager.service",
            "polkit.service",
            "user-runtime-dir@1000.service",
            "getty@tty1.service",
            "accounts-daemon.service",
        ] {
            assert!(unit_protected(unit), "{unit}");
        }
        assert!(!unit_protected("postgresql@16-main.service"));
        assert!(!unit_protected("cups.service"));
        let base = "/user.slice/user-1000.slice/user@1000.service/app.slice/";
        let scope = |unit: &str, cg: &str| (unit.to_string(), format!("{base}{cg}"));
        let scopes = [
            scope(
                "vte-spawn-1b2c3d4e-0000-1111-2222-333344445555.scope",
                "app-org.gnome.Terminal.slice/vte-spawn-1b2c3d4e-0000-1111-2222-333344445555.scope",
            ),
            scope(
                "vte-spawn-2b2c3d4e-0000-1111-2222-333344445555.scope",
                "app-org.gnome.Terminal.slice/vte-spawn-2b2c3d4e-0000-1111-2222-333344445555.scope",
            ),
            scope(
                "app-gnome-org.gnome.TextEditor-77.scope",
                "app-gnome-org.gnome.TextEditor-77.scope",
            ),
        ];
        assert_eq!(app_scopes(&scopes, "app:org.gnome.Terminal").len(), 2);
        assert_eq!(
            app_scopes(&scopes, "app:org.gnome.TextEditor"),
            ["app-gnome-org.gnome.TextEditor-77.scope"]
        );
        assert!(app_scopes(&scopes, "app:org.gnome.Nautilus").is_empty());
        // A tab scope outside an app's slice belongs to no app.
        let stray = [scope(
            "vte-spawn-3b2c3d4e-0000-1111-2222-333344445555.scope",
            "vte-spawn-3b2c3d4e-0000-1111-2222-333344445555.scope",
        )];
        assert!(app_scopes(&stray, "app:org.gnome.Terminal").is_empty());
    }

    #[test]
    fn unit_operations_allow_only_their_unit_types() {
        use UnitOp::*;
        // A terminal's tabs are scopes of their own (R§10.7); `app_scopes`
        // puts them only in the set of the app whose slice holds them.
        for unit in [
            "app-gnome-org.gnome.Terminal-4321.scope",
            "snap.firefox.firefox-1234.scope",
            "vte-spawn-1b2c3d4e-0000-1111-2222-333344445555.scope",
        ] {
            assert!(unit_allowed(Kill, unit), "{unit}");
        }
        for unit in [
            "org.gnome.Shell@wayland.service",
            "app.slice",
            "session.slice",
            "session-2.scope",
            "pipewire.service",
            "vte-spawn-1.service",
            "vte-spawn.slice",
            "init.scope",
        ] {
            assert!(!unit_allowed(Kill, unit), "{unit}");
        }
        for unit in ["cups.service", "cups.socket", "postgresql@16-main.service"] {
            assert!(unit_allowed(StopSystem, unit), "{unit}");
        }
        for unit in [
            "dbus.socket",
            "systemd-journald.socket",
            "session-2.scope",
            "user.slice",
            "user-1000.slice",
            "graphical.target",
            "multi-user.target",
            "-.mount",
            "dev-sda.device",
            "swapfile.swap",
            "init.scope",
            "polkit.socket",
            "gdm3.service",
            "dbus.service",
            "cups.timer",
        ] {
            assert!(!unit_allowed(StopSystem, unit), "{unit}");
        }
        for op in [StopUser, DisableUser] {
            assert!(unit_allowed(op, "orphan.service"));
            for unit in [
                "orphan.socket",
                "app-x-1.scope",
                "org.gnome.Shell@wayland.service",
                "gnome-session-manager@ubuntu.service",
                "dbus-broker.service",
                "systemd-tmpfiles-clean.service",
                "ubikitd.service",
                "default.target",
            ] {
                assert!(!unit_allowed(op, unit), "{op:?} {unit}");
            }
        }
        assert!(unit_refused("dbus.service") && unit_refused("gnome-session-x.service"));
        assert!(!unit_refused("cups.service"));
    }

    #[test]
    fn identity_is_a_json_pair_and_ubikit_apps_are_known() {
        let id = Identity {
            pid: 42,
            start: 9000,
        };
        assert_eq!(serde_json::to_string(&id).unwrap(), "[42,9000]");
        assert_eq!(serde_json::from_str::<Identity>("[42,9000]").unwrap(), id);
        assert_eq!(
            ubikit_app("ubikit-scratchpad"),
            Some("io.github.furkan.Ubikit.Scratchpad")
        );
        assert_eq!(
            ubikit_app("ubikit-shelf"),
            Some("io.github.furkan.Ubikit.Shelf")
        );
        assert_eq!(
            ubikit_app("ubikit-settings"),
            Some("io.github.furkan.Ubikit")
        );
        assert_eq!(ubikit_app("ubikitd"), None);
    }
}

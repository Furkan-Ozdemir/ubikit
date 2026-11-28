// SPDX-License-Identifier: GPL-3.0-or-later
//! Apps and packages the uninstaller refuses (spec §11.2): essential or
//! required/important debs, the desktop's core, base snaps, Flatpak
//! runtimes and Ubikit itself.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Essential,
    DesktopCore,
    SnapBase,
    Runtime,
    Ubikit,
}

/// The Ubikit deb package.
pub const UBIKIT_PACKAGE: &str = "ubikit";

/// `essential` and `priority` come from `dpkg-query -W -f='${Essential}\t${Priority}'`.
pub fn refuse_package(name: &str, essential: bool, priority: &str) -> Option<Refusal> {
    let name = name.split(':').next().unwrap_or(name);
    if name == UBIKIT_PACKAGE {
        Some(Refusal::Ubikit)
    } else if essential || matches!(priority.trim(), "required" | "important") {
        Some(Refusal::Essential)
    } else if DESKTOP_CORE.contains(&name)
        || DESKTOP_CORE_PREFIXES.iter().any(|p| name.starts_with(p))
    {
        Some(Refusal::DesktopCore)
    } else {
        None
    }
}

/// The desktop's core packages, by exact name (§11.2).
const DESKTOP_CORE: &[&str] = &[
    "gnome-shell",
    "gnome-session",
    "nautilus",
    "gnome-control-center",
    "gdm3",
    "snapd",
    "ubuntu-desktop",
    "ubuntu-session",
    "packagekit",
    "policykit-1",
    "polkitd",
    "network-manager",
    "pipewire",
    "wireplumber",
    "systemd",
    "apt",
    "dpkg",
    "xdg-desktop-portal",
];

/// The `*` patterns of §11.2 (`gnome-session*`, `ubuntu-desktop*`,
/// `yaru-theme-*`, `pipewire*`, `systemd*`, `xdg-desktop-portal*`).
const DESKTOP_CORE_PREFIXES: &[&str] = &[
    "gnome-session",
    "ubuntu-desktop",
    "yaru-theme-",
    "pipewire",
    "systemd",
    "xdg-desktop-portal",
];

/// Snap types that are part of the system, not apps (§11.2).
const SNAP_SYSTEM_KINDS: &[&str] = &["base", "core", "snapd", "os", "kernel", "gadget"];

/// `kind` is the snap's `type` from snapd.
pub fn refuse_snap(name: &str, kind: &str) -> Option<Refusal> {
    if SNAP_SYSTEM_KINDS.contains(&kind) {
        Some(Refusal::SnapBase)
    } else if name == "snapd-desktop-integration" {
        Some(Refusal::DesktopCore)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals() {
        let core = Some(Refusal::DesktopCore);
        for name in [
            "gnome-shell",
            "gnome-session",
            "gnome-session-bin",
            "nautilus",
            "gnome-control-center",
            "gdm3",
            "snapd",
            "ubuntu-desktop",
            "ubuntu-desktop-minimal",
            "ubuntu-session",
            "yaru-theme-icon",
            "yaru-theme-gtk",
            "packagekit",
            "policykit-1",
            "polkitd",
            "network-manager",
            "pipewire",
            "pipewire-pulse",
            "wireplumber",
            "systemd",
            "systemd-oomd",
            "apt",
            "dpkg",
            "xdg-desktop-portal",
            "xdg-desktop-portal-gnome",
        ] {
            assert_eq!(refuse_package(name, false, "optional"), core, "{name}");
        }
        assert_eq!(
            refuse_package("bash", true, "required"),
            Some(Refusal::Essential)
        );
        assert_eq!(
            refuse_package("foo", true, "optional"),
            Some(Refusal::Essential)
        );
        assert_eq!(
            refuse_package("foo", false, "required"),
            Some(Refusal::Essential)
        );
        assert_eq!(
            refuse_package("foo", false, "important"),
            Some(Refusal::Essential)
        );
        assert_eq!(
            refuse_package(UBIKIT_PACKAGE, false, "optional"),
            Some(Refusal::Ubikit)
        );
        assert_eq!(refuse_package("gimp", false, "optional"), None);
        assert_eq!(refuse_package("gimp", false, "standard"), None);
        assert_eq!(refuse_package("gimp", false, "extra"), None);
        // Exact names stay exact: these are ordinary apps.
        for name in [
            "gnome-shell-extension-manager",
            "nautilus-share",
            "aptitude",
            "dpkg-dev",
            "yaru",
        ] {
            assert_eq!(refuse_package(name, false, "optional"), None, "{name}");
        }
        // An arch-qualified name is judged by its package name.
        assert_eq!(refuse_package("systemd:amd64", false, "optional"), core);

        for kind in ["base", "core", "snapd", "os", "kernel", "gadget"] {
            assert_eq!(refuse_snap("x", kind), Some(Refusal::SnapBase), "{kind}");
        }
        assert_eq!(refuse_snap("core22", "base"), Some(Refusal::SnapBase));
        assert_eq!(refuse_snap("snapd-desktop-integration", "app"), core);
        assert_eq!(refuse_snap("firefox", "app"), None);
        assert_eq!(refuse_snap("gtk-common-themes", "app"), None);
    }
}

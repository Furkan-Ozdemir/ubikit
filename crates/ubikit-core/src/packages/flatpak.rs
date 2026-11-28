// SPDX-License-Identifier: GPL-3.0-or-later
//! The Flatpak CLI commands Ubikit runs (Phase 8 §6.3). Task 24 adds their
//! argument lists and the parsers of their output.

/// One `flatpak` command. `installation` is `user` or `system` (or the name
/// of another installation), as `flatpak list --columns=installation` shows
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlatpakCmd {
    ListApps,
    ListRuntimes,
    RemoteLsUpdates {
        installation: String,
    },
    Search(String),
    RemoteInfo {
        remote: String,
        id: String,
    },
    InfoLocation(String),
    Install {
        installation: String,
        remote: String,
        id: String,
    },
    Uninstall {
        installation: String,
        id: String,
    },
    Update {
        installation: String,
        ids: Vec<String>,
    },
}

impl FlatpakCmd {
    /// The command's name without its arguments: the key of `desk_flatpak`
    /// `outputs` and `fail`, and of log lines (never a package name).
    pub fn key(&self) -> &'static str {
        match self {
            FlatpakCmd::ListApps => "list_apps",
            FlatpakCmd::ListRuntimes => "list_runtimes",
            FlatpakCmd::RemoteLsUpdates { .. } => "remote_ls_updates",
            FlatpakCmd::Search(_) => "search",
            FlatpakCmd::RemoteInfo { .. } => "remote_info",
            FlatpakCmd::InfoLocation(_) => "info_location",
            FlatpakCmd::Install { .. } => "install",
            FlatpakCmd::Uninstall { .. } => "uninstall",
            FlatpakCmd::Update { .. } => "update",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_stable_key() {
        let s = |v: &str| v.to_string();
        let cmds = [
            (FlatpakCmd::ListApps, "list_apps"),
            (FlatpakCmd::ListRuntimes, "list_runtimes"),
            (
                FlatpakCmd::RemoteLsUpdates {
                    installation: s("user"),
                },
                "remote_ls_updates",
            ),
            (FlatpakCmd::Search(s("gimp")), "search"),
            (
                FlatpakCmd::RemoteInfo {
                    remote: s("flathub"),
                    id: s("org.gimp.GIMP"),
                },
                "remote_info",
            ),
            (
                FlatpakCmd::InfoLocation(s("org.gimp.GIMP")),
                "info_location",
            ),
            (
                FlatpakCmd::Install {
                    installation: s("system"),
                    remote: s("flathub"),
                    id: s("org.gimp.GIMP"),
                },
                "install",
            ),
            (
                FlatpakCmd::Uninstall {
                    installation: s("user"),
                    id: s("org.gimp.GIMP"),
                },
                "uninstall",
            ),
            (
                FlatpakCmd::Update {
                    installation: s("system"),
                    ids: vec![s("org.gimp.GIMP")],
                },
                "update",
            ),
        ];
        for (cmd, key) in &cmds {
            assert_eq!(cmd.key(), *key, "{cmd:?}");
        }
    }
}

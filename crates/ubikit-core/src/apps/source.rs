// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a desktop app came from (spec §6.4, R§10.1 table): snap,
//! Flatpak, Ubikit AppImage, deb (dpkg owner), unowned `/usr` file, or a
//! user launcher.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::desktop::DesktopKeys;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Source {
    Deb { package: String },
    Snap { name: String },
    Flatpak { id: String, installation: String },
    UbikitAppimage { path: PathBuf },
    User,
    Unknown,
}

impl Source {
    /// "deb", "snap", "flatpak", "appimage", "user", "unknown".
    pub fn badge(&self) -> &'static str {
        match self {
            Source::Deb { .. } => "deb",
            Source::Snap { .. } => "snap",
            Source::Flatpak { .. } => "flatpak",
            Source::UbikitAppimage { .. } => "appimage",
            Source::User => "user",
            Source::Unknown => "unknown",
        }
    }
}

const SNAP_APPLICATIONS: &str = "/var/lib/snapd/desktop/applications";
const SYSTEM_FLATPAK: &str = "/var/lib/flatpak";
const USER_FLATPAK: &str = ".local/share/flatpak";
const FLATPAK_EXPORTS: &str = "exports/share/applications";
const USER_APPLICATIONS: &str = ".local/share/applications";
const APPIMAGE_DESKTOP_PREFIX: &str = "ubikit-appimage-";

/// The §6.4 order: snap, Flatpak, Ubikit AppImage, deb (`dpkg_owner` of
/// the file or of its Exec program), unowned `/usr` file, user launcher;
/// anything else is `Unknown`.
pub fn classify(
    desktop_path: &Path,
    keys: &DesktopKeys,
    dpkg_owner: Option<&str>,
    home: &Path,
) -> Source {
    let file_name = desktop_path.file_name().and_then(|n| n.to_str());
    let stem = file_name.and_then(|n| n.strip_suffix(".desktop"));
    if let Some(name) = keys.snap_instance.as_deref().or_else(|| {
        desktop_path
            .parent()
            .filter(|dir| *dir == Path::new(SNAP_APPLICATIONS))
            .and(stem)
            .and_then(|s| s.split('_').next())
            .filter(|s| !s.is_empty())
    }) {
        return Source::Snap {
            name: name.to_string(),
        };
    }
    let installation = if desktop_path.starts_with(home.join(USER_FLATPAK).join(FLATPAK_EXPORTS)) {
        Some("user")
    } else if desktop_path.starts_with(Path::new(SYSTEM_FLATPAK).join(FLATPAK_EXPORTS)) {
        Some("system")
    } else {
        None
    };
    if let Some(id) = keys.flatpak.as_deref().or(installation.and(stem)) {
        let installation = installation.unwrap_or(if desktop_path.starts_with(home) {
            "user"
        } else {
            "system"
        });
        return Source::Flatpak {
            id: id.to_string(),
            installation: installation.to_string(),
        };
    }
    let named = file_name.is_some_and(|n| n.starts_with(APPIMAGE_DESKTOP_PREFIX));
    if keys.ubikit_appimage.is_some() || named {
        let path = keys
            .ubikit_appimage
            .as_deref()
            .or(keys.try_exec.as_deref())
            .map(PathBuf::from)
            .filter(|p| is_applications_child(p, home));
        if let Some(path) = path {
            return Source::UbikitAppimage { path };
        }
    }
    if let Some(package) = dpkg_owner {
        return Source::Deb {
            package: package.to_string(),
        };
    }
    if desktop_path.starts_with("/usr") {
        Source::Unknown
    } else if desktop_path.parent() == Some(home.join(USER_APPLICATIONS).as_path()) {
        Source::User
    } else {
        Source::Unknown
    }
}

/// Phase 5 installs AppImages only as direct children of `~/Applications`;
/// any other path named by a launcher is not trusted as one.
fn is_applications_child(path: &Path, home: &Path) -> bool {
    path.parent() == Some(home.join("Applications").as_path())
        && path.file_name().is_some()
        && !path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/u";

    fn keys(f: impl FnOnce(&mut DesktopKeys)) -> DesktopKeys {
        let mut k = DesktopKeys {
            name: "App".into(),
            ..DesktopKeys::default()
        };
        f(&mut k);
        k
    }

    fn class(path: &str, k: &DesktopKeys, owner: Option<&str>) -> Source {
        classify(Path::new(path), k, owner, Path::new(HOME))
    }

    #[test]
    fn classify_five_sources() {
        // snap: /var/lib/snapd/desktop/applications/<snap>_<app>.desktop + X-SnapInstanceName.
        let snap = keys(|k| k.snap_instance = Some("firefox".into()));
        assert_eq!(
            class(
                "/var/lib/snapd/desktop/applications/firefox_firefox.desktop",
                &snap,
                None
            ),
            Source::Snap {
                name: "firefox".into()
            }
        );
        // deb: the dpkg owner of the desktop file (or of its Exec program).
        let deb = keys(|k| k.exec = Some("gnome-text-editor %U".into()));
        assert_eq!(
            class(
                "/usr/share/applications/org.gnome.TextEditor.desktop",
                &deb,
                Some("gnome-text-editor")
            ),
            Source::Deb {
                package: "gnome-text-editor".into()
            }
        );
        // flatpak: the exports path + X-Flatpak, per installation.
        let flat = keys(|k| k.flatpak = Some("org.gimp.GIMP".into()));
        assert_eq!(
            class(
                "/var/lib/flatpak/exports/share/applications/org.gimp.GIMP.desktop",
                &flat,
                None
            ),
            Source::Flatpak {
                id: "org.gimp.GIMP".into(),
                installation: "system".into()
            }
        );
        assert_eq!(
            class(
                "/home/u/.local/share/flatpak/exports/share/applications/org.gimp.GIMP.desktop",
                &keys(|_| ()),
                None
            ),
            Source::Flatpak {
                id: "org.gimp.GIMP".into(),
                installation: "user".into()
            }
        );
        // Ubikit AppImage: X-Ubikit-AppImage or the ubikit-appimage-* name.
        let appimage = keys(|k| {
            k.ubikit_appimage = Some("/home/u/Applications/Foo.AppImage".into());
        });
        assert_eq!(
            class(
                "/home/u/.local/share/applications/ubikit-appimage-foo.desktop",
                &appimage,
                None
            ),
            Source::UbikitAppimage {
                path: "/home/u/Applications/Foo.AppImage".into()
            }
        );
        let by_name = keys(|k| k.try_exec = Some("/home/u/Applications/Foo.AppImage".into()));
        assert_eq!(
            class(
                "/home/u/.local/share/applications/ubikit-appimage-foo.desktop",
                &by_name,
                None
            ),
            Source::UbikitAppimage {
                path: "/home/u/Applications/Foo.AppImage".into()
            }
        );
        // Unowned: a /usr file without a package, and a user launcher.
        assert_eq!(
            class(
                "/usr/share/applications/vendor-tool.desktop",
                &keys(|_| ()),
                None
            ),
            Source::Unknown
        );
        assert_eq!(
            class(
                "/usr/local/share/applications/x.desktop",
                &keys(|_| ()),
                None
            ),
            Source::Unknown
        );
        assert_eq!(
            class(
                "/home/u/.local/share/applications/x.desktop",
                &keys(|_| ()),
                None
            ),
            Source::User
        );
        assert_eq!(
            class("/opt/x/x.desktop", &keys(|_| ()), None),
            Source::Unknown
        );
    }

    #[test]
    fn snap_desktop_without_the_key_uses_its_file_name() {
        assert_eq!(
            class(
                "/var/lib/snapd/desktop/applications/code_code.desktop",
                &keys(|_| ()),
                None
            ),
            Source::Snap {
                name: "code".into()
            }
        );
    }

    #[test]
    fn appimage_outside_applications_is_only_a_user_launcher() {
        // A launcher naming a path other than a ~/Applications child is not
        // trusted as an Ubikit AppImage (its files would be pre-checked).
        for path in [
            "/home/u/.ssh",
            "/home/u/Applications",
            "/home/u/Applications/sub/Foo.AppImage",
            "/home/u/Applications/../.ssh",
            "relative/Foo.AppImage",
        ] {
            let k = keys(|k| k.ubikit_appimage = Some(path.into()));
            assert_eq!(
                class(
                    "/home/u/.local/share/applications/ubikit-appimage-foo.desktop",
                    &k,
                    None
                ),
                Source::User,
                "{path}"
            );
        }
        let none = keys(|_| ());
        assert_eq!(
            class(
                "/home/u/.local/share/applications/ubikit-appimage-foo.desktop",
                &none,
                None
            ),
            Source::User
        );
    }

    #[test]
    fn badges_and_serde_tag() {
        let all = [
            (
                Source::Deb {
                    package: "p".into(),
                },
                "deb",
            ),
            (Source::Snap { name: "s".into() }, "snap"),
            (
                Source::Flatpak {
                    id: "a.b.C".into(),
                    installation: "user".into(),
                },
                "flatpak",
            ),
            (Source::UbikitAppimage { path: "/x".into() }, "appimage"),
            (Source::User, "user"),
            (Source::Unknown, "unknown"),
        ];
        for (s, badge) in all {
            assert_eq!(s.badge(), badge);
        }
        assert_eq!(
            serde_json::to_value(Source::Deb {
                package: "p".into()
            })
            .unwrap(),
            serde_json::json!({"source": "deb", "package": "p"})
        );
        assert_eq!(
            serde_json::to_value(Source::UbikitAppimage { path: "/x".into() }).unwrap(),
            serde_json::json!({"source": "ubikit_appimage", "path": "/x"})
        );
    }
}

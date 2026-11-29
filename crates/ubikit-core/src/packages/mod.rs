// SPDX-License-Identifier: GPL-3.0-or-later
//! Package installer rules (spec §12): .deb metadata, AppImage parsing and
//! the Downloads filter. Pure: tool output comes in as text.

pub mod appimage;
pub mod deb;
pub mod downloads;
pub mod flatpak;
pub mod pk;
pub mod snapd;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageKind {
    Deb,
    AppImage,
}

impl PackageKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            PackageKind::Deb => "deb",
            PackageKind::AppImage => "appimage",
        }
    }
}

/// `.deb` or `.AppImage`, any case; the name must have a stem.
pub fn kind_for_name(name: &str) -> Option<PackageKind> {
    let lower = name.to_ascii_lowercase();
    if lower.len() > 4 && lower.ends_with(".deb") {
        Some(PackageKind::Deb)
    } else if lower.len() > 9 && lower.ends_with(".appimage") {
        Some(PackageKind::AppImage)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_come_from_the_extension() {
        assert_eq!(kind_for_name("x_1.0_amd64.deb"), Some(PackageKind::Deb));
        assert_eq!(kind_for_name("X.DEB"), Some(PackageKind::Deb));
        assert_eq!(
            kind_for_name("Tool-x86_64.AppImage"),
            Some(PackageKind::AppImage)
        );
        assert_eq!(kind_for_name("tool.appimage"), Some(PackageKind::AppImage));
        assert_eq!(kind_for_name("x.deb.part"), None);
        assert_eq!(kind_for_name("deb"), None);
        assert_eq!(kind_for_name("x.zip"), None);
        assert_eq!(PackageKind::Deb.as_str(), "deb");
        assert_eq!(PackageKind::AppImage.as_str(), "appimage");
    }
}

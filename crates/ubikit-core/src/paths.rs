// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Where compiled translations live. `UBIKIT_LOCALEDIR` wins; a user install
/// under `~/.local/bin` uses `~/.local/share/locale`; otherwise the system dir.
pub fn locale_dir(
    exe: Option<&Path>,
    home: Option<&Path>,
    override_dir: Option<OsString>,
) -> PathBuf {
    if let Some(dir) = override_dir {
        return PathBuf::from(dir);
    }
    if let (Some(exe), Some(home)) = (exe, home) {
        if exe.starts_with(home.join(".local/bin")) {
            return home.join(".local/share/locale");
        }
    }
    PathBuf::from("/usr/share/locale")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_wins() {
        let d = locale_dir(Some(Path::new("/usr/bin/x")), None, Some("/tmp/loc".into()));
        assert_eq!(d, PathBuf::from("/tmp/loc"));
    }

    #[test]
    fn user_install_uses_home_share() {
        let d = locale_dir(
            Some(Path::new("/home/u/.local/bin/ubikitd")),
            Some(Path::new("/home/u")),
            None,
        );
        assert_eq!(d, PathBuf::from("/home/u/.local/share/locale"));
    }

    #[test]
    fn system_install_uses_usr_share() {
        let d = locale_dir(
            Some(Path::new("/usr/bin/ubikitd")),
            Some(Path::new("/home/u")),
            None,
        );
        assert_eq!(d, PathBuf::from("/usr/share/locale"));
        assert_eq!(
            locale_dir(None, None, None),
            PathBuf::from("/usr/share/locale")
        );
    }
}

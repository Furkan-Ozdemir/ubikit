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

/// `$XDG_STATE_HOME/ubikit`, or `~/.local/state/ubikit`. Relative or empty
/// XDG values are ignored, as the XDG spec requires.
pub fn state_dir(xdg_state_home: Option<OsString>, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = xdg_state_home.map(PathBuf::from) {
        if dir.is_absolute() {
            return Some(dir.join("ubikit"));
        }
    }
    home.map(|h| h.join(".local/state/ubikit"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_dir_prefers_xdg_state_home() {
        assert_eq!(
            state_dir(Some("/x/state".into()), Some(Path::new("/home/u"))),
            Some(PathBuf::from("/x/state/ubikit"))
        );
        assert_eq!(
            state_dir(Some("".into()), Some(Path::new("/home/u"))),
            Some(PathBuf::from("/home/u/.local/state/ubikit"))
        );
        assert_eq!(
            state_dir(Some("relative".into()), Some(Path::new("/home/u"))),
            Some(PathBuf::from("/home/u/.local/state/ubikit"))
        );
        assert_eq!(state_dir(None, None), None);
    }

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

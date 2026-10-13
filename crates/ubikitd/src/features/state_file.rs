// SPDX-License-Identifier: GPL-3.0-or-later
//! `~/.local/state/ubikit/mic-mute.json` (§6.4): written atomically
//! (temporary file + rename); unreadable content counts as "not muted".

use std::path::PathBuf;

use ubikit_core::paths::state_dir;
use ubikit_core::sound::mic::MuteFile;

pub trait MuteStore {
    fn load(&self) -> MuteFile;
    fn save(&self, file: &MuteFile);
}

pub struct JsonStateFile {
    path: Option<PathBuf>,
}

impl JsonStateFile {
    pub fn new(path: Option<PathBuf>) -> Self {
        JsonStateFile { path }
    }

    pub fn default_path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        state_dir(std::env::var_os("XDG_STATE_HOME"), home.as_deref())
            .map(|d| d.join("mic-mute.json"))
    }
}

impl MuteStore for JsonStateFile {
    fn load(&self) -> MuteFile {
        let Some(path) = &self.path else {
            return MuteFile::default();
        };
        match std::fs::read_to_string(path) {
            Ok(text) => MuteFile::parse(&text).unwrap_or_else(|| {
                tracing::warn!(
                    "{} is not valid; assuming the microphones are not muted",
                    path.display()
                );
                MuteFile::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => MuteFile::default(),
            Err(e) => {
                tracing::warn!("cannot read {}: {e}", path.display());
                MuteFile::default()
            }
        }
    }

    fn save(&self, file: &MuteFile) {
        let Some(path) = &self.path else { return };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, file.to_json())?;
            std::fs::rename(&tmp, path)
        };
        if let Err(e) = write() {
            tracing::warn!("cannot save {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_missing_and_broken_files() {
        let dir = std::env::temp_dir().join(format!("ubikit-state-test-{}", std::process::id()));
        let path = dir.join("nested/mic-mute.json");
        let store = JsonStateFile::new(Some(path.clone()));
        assert_eq!(store.load(), MuteFile::default());
        let f = MuteFile {
            version: 1,
            muted: true,
            claimed: None,
        };
        store.save(&f);
        assert_eq!(store.load(), f);
        assert!(!path.with_extension("json.tmp").exists());
        std::fs::write(&path, "{broken").unwrap();
        assert_eq!(store.load(), MuteFile::default());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(JsonStateFile::new(None).load(), MuteFile::default());
    }
}

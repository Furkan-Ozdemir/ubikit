// SPDX-License-Identifier: GPL-3.0-or-later
//! Persistent per-uid grants (§9.2): `{"version":1,"grants":{"1000":["system_power"]}}`
//! in a root-owned 0600 file, written atomically.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "grants.json";

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct GrantsFile {
    version: u32,
    grants: BTreeMap<String, Vec<String>>,
}

pub struct Grants {
    dir: PathBuf,
}

impl Grants {
    pub fn new(dir: impl Into<PathBuf>) -> Grants {
        Grants { dir: dir.into() }
    }

    fn load(&self) -> GrantsFile {
        fs::read_to_string(self.dir.join(FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(GrantsFile {
                version: 1,
                grants: BTreeMap::new(),
            })
    }

    pub fn has(&self, uid: u32, cap: &str) -> bool {
        Self::has_in(&self.load(), uid, cap)
    }

    fn has_in(f: &GrantsFile, uid: u32, cap: &str) -> bool {
        f.grants
            .get(&uid.to_string())
            .is_some_and(|c| c.iter().any(|x| x == cap))
    }

    /// Adds or removes one capability of one uid. Writes nothing when that
    /// changes nothing (Revoke needs no authentication).
    pub fn set(&self, uid: u32, cap: &str, on: bool) -> std::io::Result<()> {
        let mut f = self.load();
        if Self::has_in(&f, uid, cap) == on {
            return Ok(());
        }
        f.version = 1;
        let caps = f.grants.entry(uid.to_string()).or_default();
        caps.retain(|c| c != cap);
        if on {
            caps.push(cap.to_string());
            caps.sort();
        }
        f.grants.retain(|_, c| !c.is_empty());
        crate::install::create_dirs(&self.dir, 0o700)?;
        let tmp = self.dir.join(format!(".{FILE}.tmp"));
        // A leftover temporary file would keep its old mode through `open`.
        let _ = fs::remove_file(&tmp);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(
            serde_json::to_string(&f)
                .expect("grants serialize")
                .as_bytes(),
        )?;
        // 0600 whatever the umask.
        file.set_permissions(Permissions::from_mode(0o600))?;
        file.sync_all()?;
        fs::rename(&tmp, self.dir.join(FILE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn grants_are_per_uid_atomic_and_private() {
        let dir = std::env::temp_dir().join(format!("ubikit-grants-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let g = Grants::new(&dir);
        assert!(!g.has(1000, "system_power"));
        // Revoking what nobody has creates nothing.
        g.set(1000, "system_power", false).unwrap();
        assert!(!dir.exists());
        g.set(1000, "system_power", true).unwrap();
        g.set(1001, "disk_health", true).unwrap();
        assert!(g.has(1000, "system_power"));
        assert!(!g.has(1001, "system_power"));
        let text = fs::read_to_string(dir.join(FILE)).unwrap();
        assert_eq!(
            text,
            r#"{"version":1,"grants":{"1000":["system_power"],"1001":["disk_health"]}}"#
        );
        assert_eq!(
            fs::metadata(dir.join(FILE)).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        g.set(1000, "system_power", false).unwrap();
        assert!(!g.has(1000, "system_power"));
        assert!(!fs::read_to_string(dir.join(FILE)).unwrap().contains("1000"));
        fs::remove_dir_all(&dir).unwrap();
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Validated spool reads (spec §5.6, D6). Writers (the Shell, ubikit-shelf)
//! put large data in `$XDG_RUNTIME_DIR/ubikit/spool/<uuid>` and pass only
//! the uuid. The daemon opens without following links or blocking, checks
//! that it is a regular file, its owner, link count and size, reads, and
//! deletes the file in every case.

use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Leftovers older than this are removed (§5.6).
pub const SPOOL_TTL: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SpoolError {
    #[error("invalid spool name")]
    BadName,
    #[error("not a regular file")]
    NotRegular,
    #[error("owned by another user")]
    WrongOwner,
    #[error("a link")]
    Linked,
    #[error("too large")]
    TooLarge,
    #[error("{0}")]
    Io(String),
}

pub struct Spool {
    dir: PathBuf,
}

/// `^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$`
pub fn valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    if b.len() != 36 {
        return false;
    }
    let hex = |c: u8| c.is_ascii_digit() || (b'a'..=b'f').contains(&c);
    b.iter().enumerate().all(|(i, &c)| match i {
        8 | 13 | 18 | 23 => c == b'-',
        14 => c == b'4',
        19 => matches!(c, b'8' | b'9' | b'a' | b'b'),
        _ => hex(c),
    })
}

impl Spool {
    /// `$XDG_RUNTIME_DIR/ubikit/spool` (or `/run/user/<uid>/ubikit/spool`).
    pub fn from_env() -> Spool {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| {
                // SAFETY: getuid cannot fail.
                PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }))
            });
        Spool::new(runtime.join("ubikit/spool"))
    }

    pub fn new(dir: impl Into<PathBuf>) -> Spool {
        Spool { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Reads `<dir>/<uuid>` (at most `max` bytes) and deletes it, whatever
    /// happens. Errors never contain the file's content.
    pub fn take(&self, uuid: &str, max: u64) -> Result<Vec<u8>, SpoolError> {
        if !valid_name(uuid) {
            return Err(SpoolError::BadName);
        }
        let path = self.dir.join(uuid);
        let result = Self::read_checked(&path, max);
        let _ = std::fs::remove_file(&path);
        if let Err(e) = &result {
            tracing::warn!("spool file refused: {e}");
        }
        result
    }

    fn read_checked(path: &Path, max: u64) -> Result<Vec<u8>, SpoolError> {
        // O_NONBLOCK: opening a FIFO must not wait for a writer (it is then
        // refused as not regular); it changes nothing for regular files.
        let file = std::fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(path)
            .map_err(|e| match e.raw_os_error() {
                Some(libc::ELOOP) => SpoolError::Linked,
                _ => SpoolError::Io(e.kind().to_string()),
            })?;
        let meta = file
            .metadata()
            .map_err(|e| SpoolError::Io(e.kind().to_string()))?;
        if !meta.is_file() {
            return Err(SpoolError::NotRegular);
        }
        // SAFETY: getuid cannot fail.
        if meta.uid() != unsafe { libc::getuid() } {
            return Err(SpoolError::WrongOwner);
        }
        if meta.nlink() != 1 {
            return Err(SpoolError::Linked);
        }
        if meta.len() > max {
            return Err(SpoolError::TooLarge);
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(max + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| SpoolError::Io(e.kind().to_string()))?;
        if bytes.len() as u64 > max {
            return Err(SpoolError::TooLarge);
        }
        Ok(bytes)
    }

    /// Deletes entries older than `SPOOL_TTL` (links are not followed).
    pub fn sweep(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let old = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|age| age > SPOOL_TTL);
            if old && !meta.is_dir() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::time::SystemTime;

    const A: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const B: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

    fn spool(name: &str) -> Spool {
        let dir = std::env::temp_dir().join(format!("ubikit-spool-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Spool::new(dir)
    }

    #[test]
    fn names_must_be_v4_uuids() {
        assert!(valid_name(A));
        assert!(!valid_name("0F8FAD5B-D9CB-469F-A165-70867728950E"));
        assert!(
            !valid_name("0f8fad5b-d9cb-169f-a165-70867728950e"),
            "version 1"
        );
        assert!(
            !valid_name("0f8fad5b-d9cb-469f-c165-70867728950e"),
            "variant c"
        );
        assert!(!valid_name("../etc/passwd"));
        assert!(!valid_name(""));
    }

    #[test]
    fn take_reads_and_deletes() {
        let s = spool("take");
        std::fs::write(s.dir().join(A), b"png bytes").unwrap();
        assert_eq!(s.take(A, 64).unwrap(), b"png bytes");
        assert!(!s.dir().join(A).exists());
        assert!(matches!(s.take(A, 64), Err(SpoolError::Io(_))));
    }

    #[test]
    fn bad_names_are_rejected_without_touching_files() {
        let s = spool("names");
        std::fs::write(s.dir().join("keep"), b"x").unwrap();
        assert_eq!(s.take("keep", 64), Err(SpoolError::BadName));
        assert!(s.dir().join("keep").exists());
    }

    #[test]
    fn links_and_large_files_are_refused_and_deleted() {
        let s = spool("links");
        let target = s.dir().join("target");
        std::fs::write(&target, b"secret").unwrap();
        symlink(&target, s.dir().join(A)).unwrap();
        assert_eq!(s.take(A, 64), Err(SpoolError::Linked));
        assert!(
            std::fs::symlink_metadata(s.dir().join(A)).is_err(),
            "link removed"
        );
        assert!(target.exists(), "the target is never touched");

        std::fs::hard_link(&target, s.dir().join(B)).unwrap();
        assert_eq!(s.take(B, 64), Err(SpoolError::Linked));
        assert!(!s.dir().join(B).exists());
        assert!(target.exists());

        std::fs::write(s.dir().join(A), vec![0u8; 65]).unwrap();
        assert_eq!(s.take(A, 64), Err(SpoolError::TooLarge));
        assert!(!s.dir().join(A).exists());
    }

    #[test]
    fn directories_are_not_regular_files() {
        let s = spool("dirs");
        std::fs::create_dir(s.dir().join(A)).unwrap();
        assert_eq!(s.take(A, 64), Err(SpoolError::NotRegular));
    }

    #[test]
    fn a_fifo_is_refused_without_blocking() {
        let s = spool("fifo");
        let path =
            std::ffi::CString::new(s.dir().join(A).into_os_string().into_encoded_bytes()).unwrap();
        // SAFETY: a valid, NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = s.dir().to_path_buf();
        // Without O_NONBLOCK, open() waits for a writer forever.
        std::thread::spawn(move || {
            let _ = tx.send(Spool::new(dir).take(A, 64));
        });
        let result = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("take() must not block on a FIFO");
        assert_eq!(result, Err(SpoolError::NotRegular));
        assert!(
            std::fs::symlink_metadata(s.dir().join(A)).is_err(),
            "FIFO removed"
        );
    }

    #[test]
    fn sweep_removes_only_old_leftovers() {
        let s = spool("sweep");
        let old = s.dir().join(A);
        std::fs::write(&old, b"old").unwrap();
        let file = std::fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(SystemTime::now() - SPOOL_TTL - std::time::Duration::from_secs(5))
            .unwrap();
        std::fs::write(s.dir().join(B), b"new").unwrap();
        s.sweep();
        assert!(!old.exists());
        assert!(s.dir().join(B).exists());
        // A missing directory is fine.
        Spool::new(s.dir().join("missing")).sweep();
    }
}

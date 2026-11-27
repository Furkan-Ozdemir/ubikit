// SPDX-License-Identifier: GPL-3.0-or-later
//! pads.json of the scratchpad (spec §12.1, §10.6): strict reading, atomic
//! private writes verified by reading back. An unreadable file is never
//! changed here; it is set aside only on the user's request.

use std::collections::HashSet;
use std::ffi::CString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use super::{clean_name, Document, Pad, MAX_DOC_BYTES};
use crate::clipboard::persist::{read_private, write_private_atomic, PrivateRead};

pub const FILE: &str = "pads.json";
pub const FORMAT: &str = "ubikit-scratchpad";
pub const VERSION: u64 = 1;

/// Why an existing pads.json could not be read. Carries no note text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    Link,
    NotRegular,
    TooLarge,
    Io(io::ErrorKind),
    Utf8,
    Json,
    Format,
    Version,
    Shape,
}

#[derive(Debug, PartialEq)]
pub enum Loaded {
    /// No file, or a file holding no pads: nothing can be lost.
    Empty,
    Doc(Document),
    /// The file exists but must be left exactly as it is (§10.6).
    Unreadable(Unreadable),
}

#[derive(Serialize)]
struct Out<'a> {
    format: &'a str,
    version: u64,
    selected_id: &'a str,
    pads: &'a [Pad],
}

fn out(doc: &Document) -> Out<'_> {
    Out {
        format: FORMAT,
        version: VERSION,
        selected_id: &doc.selected_id,
        pads: &doc.pads,
    }
}

/// The §12.1 document; the array order is the tab order.
pub fn to_bytes(doc: &Document) -> Vec<u8> {
    serde_json::to_vec(&out(doc)).expect("a document always serializes")
}

/// `to_bytes(doc).len()` without building the bytes.
pub(crate) fn byte_len(doc: &Document) -> usize {
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, &out(doc)).expect("a document always serializes");
    count.0
}

fn parse_pad(v: &Value) -> Option<Pad> {
    let id = v.get("id")?.as_str().filter(|id| !id.is_empty())?;
    let name = v.get("name")?.as_str()?;
    let text = v.get("text")?.as_str()?;
    let modified_at = match v.get("modified_at")? {
        Value::Null => None,
        Value::Number(n) => Some(n.as_f64()?),
        _ => return None,
    };
    Some(Pad {
        id: id.to_string(),
        name: clean_name(name),
        text: text.to_string(),
        modified_at,
    })
}

fn parse(bytes: &[u8]) -> Result<Option<Document>, Unreadable> {
    let text = std::str::from_utf8(bytes).map_err(|_| Unreadable::Utf8)?;
    let doc: Value = serde_json::from_str(text).map_err(|_| Unreadable::Json)?;
    if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(Unreadable::Format);
    }
    match doc.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(v) if v > VERSION => return Err(Unreadable::Version),
        _ => return Err(Unreadable::Shape),
    }
    let raw = doc
        .get("pads")
        .and_then(Value::as_array)
        .ok_or(Unreadable::Shape)?;
    let mut seen = HashSet::new();
    let mut pads = Vec::with_capacity(raw.len());
    for v in raw {
        let pad = parse_pad(v).ok_or(Unreadable::Shape)?;
        if !seen.insert(pad.id.clone()) {
            return Err(Unreadable::Shape);
        }
        pads.push(pad);
    }
    let Some(first) = pads.first() else {
        return Ok(None);
    };
    let selected_id = match doc.get("selected_id").and_then(Value::as_str) {
        Some(id) if seen.contains(id) => id.to_string(),
        _ => first.id.clone(),
    };
    Ok(Some(Document { pads, selected_id }))
}

/// Reads `<dir>/pads.json` without following links or blocking (§10.6).
/// Names are cleaned in memory; the file is never written here.
pub fn load(dir: &Path) -> Loaded {
    load_raw(dir).0
}

/// `load`, with the bytes the file holds (`None`: no file, or one that
/// could not be read): what a later `write_checked` must find unchanged.
pub fn load_raw(dir: &Path) -> (Loaded, Option<Vec<u8>>) {
    let bytes = match current(dir) {
        Ok(None) => return (Loaded::Empty, None),
        Ok(Some(bytes)) => bytes,
        Err(why) => return (Loaded::Unreadable(why), None),
    };
    match parse(&bytes) {
        Ok(Some(doc)) => (Loaded::Doc(doc), Some(bytes)),
        Ok(None) => (Loaded::Empty, Some(bytes)),
        Err(why) => (Loaded::Unreadable(why), None),
    }
}

/// The bytes `<dir>/pads.json` holds now: `None` when there is no file,
/// `Err` when it is a link, not a plain file, too large or unreadable.
fn current(dir: &Path) -> Result<Option<Vec<u8>>, Unreadable> {
    let path = dir.join(FILE);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Unreadable::Io(e.kind())),
        Ok(m) if m.file_type().is_symlink() => return Err(Unreadable::Link),
        Ok(m) if !m.file_type().is_file() => return Err(Unreadable::NotRegular),
        Ok(_) => {}
    }
    match read_private(&path, MAX_DOC_BYTES as u64) {
        PrivateRead::Bytes(b) => Ok(Some(b)),
        // Gone or turned into a link since the check above.
        PrivateRead::Missing => Err(Unreadable::Link),
        PrivateRead::NotRegular => Err(Unreadable::NotRegular),
        PrivateRead::TooLarge => Err(Unreadable::TooLarge),
        PrivateRead::Failed(e) => Err(Unreadable::Io(e.kind())),
    }
}

/// Why `write_checked` did not write.
#[derive(Debug)]
pub enum WriteError {
    /// pads.json no longer holds what this process last read or wrote:
    /// another process (a second service, a sync tool, a hand edit) changed
    /// it, and memory is never written over its work.
    Changed,
    Io(io::Error),
}

/// `write`, only if `<dir>/pads.json` still holds `known` (`None`: there is
/// no file). A file that differs, appeared, went away, became a link or
/// grew past the limit is left exactly as it is and `Changed` says so; an
/// I/O failure of the check is `Io`, like one of the write (§10.6, final
/// review R3).
pub fn write_checked(dir: &Path, bytes: &[u8], known: Option<&[u8]>) -> Result<(), WriteError> {
    match current(dir) {
        Ok(now) if now.as_deref() == known => write(dir, bytes).map_err(WriteError::Io),
        Ok(_) => Err(WriteError::Changed),
        Err(Unreadable::Io(kind)) => Err(WriteError::Io(io::Error::from(kind))),
        Err(_) => Err(WriteError::Changed),
    }
}

/// Atomic private write of `<dir>/pads.json` (0600 file, 0700 folder, both
/// re-applied), verified by reading it back. More than 16 MiB is refused
/// (`InvalidInput`) before the file is touched: `load` would refuse it.
pub fn write(dir: &Path, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_DOC_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the notes are larger than 16 MiB",
        ));
    }
    let path = dir.join(FILE);
    write_private_atomic(&path, bytes)?;
    match read_private(&path, bytes.len() as u64) {
        PrivateRead::Bytes(back) if back == bytes => Ok(()),
        PrivateRead::Failed(e) => Err(e),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the notes read back differ from the notes written",
        )),
    }
}

/// `rename` that never replaces an existing `to`.
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let c = |p: &Path| {
        CString::new(p.as_os_str().as_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
    };
    let (from_c, to_c) = (c(from)?, c(to)?);
    // SAFETY: both pointers are valid NUL-terminated paths for the call.
    let rc = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from_c.as_ptr(),
            libc::AT_FDCWD,
            to_c.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if rc == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        // The file system cannot refuse to replace: check, then rename.
        Some(libc::EINVAL) | Some(libc::ENOSYS) => match fs::symlink_metadata(to) {
            Ok(_) => Err(io::Error::from(io::ErrorKind::AlreadyExists)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => fs::rename(from, to),
            Err(e) => Err(e),
        },
        _ => Err(err),
    }
}

/// The user's "set aside and start fresh": `pads.json` becomes
/// `pads.json.bad-<unix>` (`-1`, `-2`, … if taken). Nothing is deleted and
/// set-aside copies are never pruned (D17).
pub fn set_aside(dir: &Path, now_unix: u64) -> io::Result<PathBuf> {
    let from = dir.join(FILE);
    for n in 0u32.. {
        let name = if n == 0 {
            format!("{FILE}.bad-{now_unix}")
        } else {
            format!("{FILE}.bad-{now_unix}-{n}")
        };
        let to = dir.join(name);
        match rename_no_replace(&from, &to) {
            Ok(()) => {
                if let Ok(d) = fs::File::open(dir) {
                    let _ = d.sync_all();
                }
                return Ok(to);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratchpad::{Document, Pad, MAX_DOC_BYTES};
    use std::fs;
    use std::ops::Deref;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    /// A fresh temp folder, removed when the test ends.
    struct Temp(PathBuf);

    impl Deref for Temp {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl AsRef<Path> for Temp {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp(name: &str) -> Temp {
        let d =
            std::env::temp_dir().join(format!("ubikit-scratchpad-{}-{name}", std::process::id()));
        let _ = fs::set_permissions(&d, fs::Permissions::from_mode(0o700));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Temp(d)
    }

    /// Permission bits do not stop root.
    fn is_root() -> bool {
        // SAFETY: geteuid has no preconditions.
        unsafe { libc::geteuid() == 0 }
    }

    fn sample() -> Document {
        Document {
            pads: vec![
                Pad {
                    id: "0f6e".into(),
                    name: "Karalama defteri 1".into(),
                    text: "# Yapılacaklar\n- süt \"tam\" İğdır".into(),
                    modified_at: Some(1761650000.25),
                },
                Pad {
                    id: "9a1c".into(),
                    name: "Alışveriş".into(),
                    text: String::new(),
                    modified_at: None,
                },
            ],
            selected_id: "9a1c".into(),
        }
    }

    fn mode(p: &Path) -> u32 {
        fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn round_trip_with_private_modes() {
        let root = temp("round-trip");
        let dir = root.join("scratchpad");
        let d = sample();
        write(&dir, &to_bytes(&d)).unwrap();
        assert_eq!(load(&dir), Loaded::Doc(d.clone()));
        assert_eq!(mode(&dir.join(FILE)), 0o600);
        assert_eq!(mode(&dir), 0o700);

        fs::set_permissions(dir.join(FILE), fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        write(&dir, &to_bytes(&d)).unwrap();
        assert_eq!(mode(&dir.join(FILE)), 0o600);
        assert_eq!(mode(&dir), 0o700);
    }

    #[test]
    fn load_raw_returns_the_bytes_the_file_holds() {
        let root = temp("load-raw");
        let dir = root.join("scratchpad");
        assert_eq!(load_raw(&dir), (Loaded::Empty, None));
        fs::create_dir_all(&dir).unwrap();
        // A hand-formatted file: its bytes differ from `to_bytes`.
        let pretty = br#"{
  "format": "ubikit-scratchpad",
  "version": 1,
  "selected_id": "a",
  "pads": [{"id": "a", "name": "A", "text": "t", "modified_at": null}]
}
"#;
        fs::write(dir.join(FILE), pretty).unwrap();
        let (loaded, bytes) = load_raw(&dir);
        assert!(matches!(loaded, Loaded::Doc(_)));
        assert_eq!(bytes.as_deref(), Some(&pretty[..]));
        // A file with no pads is empty, but it is there.
        let none = br#"{"format": "ubikit-scratchpad", "version": 1, "pads": []}"#;
        fs::write(dir.join(FILE), none).unwrap();
        assert_eq!(load_raw(&dir), (Loaded::Empty, Some(none.to_vec())));
        fs::write(dir.join(FILE), b"{garbage").unwrap();
        assert_eq!(load_raw(&dir), (Loaded::Unreadable(Unreadable::Json), None));
    }

    #[test]
    fn write_checked_never_overwrites_a_file_changed_underneath() {
        // Final review R3: `known` is what this process last read or wrote
        // (`None`: no file); anything else on disk is someone else's.
        let root = temp("write-checked");
        let dir = root.join("scratchpad");
        let a = to_bytes(&sample());
        let mut other = sample();
        other.pads[0].text = "theirs".into();
        let theirs = to_bytes(&other);
        let mut mine = sample();
        mine.pads[0].text = "mine".into();
        let b = to_bytes(&mine);
        // No file yet, none known: the first write lands.
        write_checked(&dir, &a, None).unwrap();
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), a);
        // Unchanged since: the next write lands too.
        write_checked(&dir, &b, Some(&a)).unwrap();
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), b);
        // Changed underneath: refused, the other side's bytes stay.
        fs::write(dir.join(FILE), &theirs).unwrap();
        assert!(matches!(
            write_checked(&dir, &a, Some(&b)),
            Err(WriteError::Changed)
        ));
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), theirs);
        // A file appeared where none was known.
        assert!(matches!(
            write_checked(&dir, &a, None),
            Err(WriteError::Changed)
        ));
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), theirs);
        // The file went away (or is no longer a plain file): refused as well.
        fs::remove_file(dir.join(FILE)).unwrap();
        assert!(matches!(
            write_checked(&dir, &a, Some(&theirs)),
            Err(WriteError::Changed)
        ));
        assert!(!dir.join(FILE).exists());
        fs::create_dir(dir.join(FILE)).unwrap();
        assert!(matches!(
            write_checked(&dir, &a, None),
            Err(WriteError::Changed)
        ));
        fs::remove_dir(dir.join(FILE)).unwrap();
        // Back in step: writes again, and an I/O failure is still `Io`.
        write_checked(&dir, &theirs, None).unwrap();
        if !is_root() {
            let before = fs::read(dir.join(FILE)).unwrap();
            // The folder cannot be reached: the check itself fails to read.
            fs::set_permissions(&root, fs::Permissions::from_mode(0o000)).unwrap();
            let result = write_checked(&dir, &a, Some(&theirs));
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
            assert!(matches!(result, Err(WriteError::Io(_))), "{result:?}");
            assert_eq!(fs::read(dir.join(FILE)).unwrap(), before);
        }
    }

    #[test]
    fn a_file_without_read_permission_is_unreadable_and_kept() {
        if is_root() {
            return;
        }
        let dir = temp("no-permission");
        let path = dir.join(FILE);
        let bytes = to_bytes(&sample());
        fs::write(&path, &bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(
            load(&dir),
            Loaded::Unreadable(Unreadable::Io(io::ErrorKind::PermissionDenied))
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn unknown_fields_are_ignored_and_a_bad_selection_picks_the_first() {
        let dir = temp("unknown");
        let json = r#"{"format":"ubikit-scratchpad","version":1,"selected_id":"zz","extra":[1],
            "pads":[{"id":"a","name":"A","text":"x","modified_at":null,"color":"red"},
                    {"id":"b","name":"B","text":"","modified_at":12.5}]}"#;
        fs::write(dir.join(FILE), json).unwrap();
        let Loaded::Doc(d) = load(&dir) else {
            panic!("not read")
        };
        assert_eq!(d.selected_id, "a");
        assert_eq!(d.pads.len(), 2);
        assert_eq!(d.pads[1].modified_at, Some(12.5));
    }

    #[test]
    fn names_are_cleaned_in_memory_only() {
        let dir = temp("names");
        let json = r#"{"format":"ubikit-scratchpad","version":1,"selected_id":"a",
            "pads":[{"id":"a","name":"  A \t B ","text":"","modified_at":null}]}"#;
        fs::write(dir.join(FILE), json).unwrap();
        let Loaded::Doc(d) = load(&dir) else {
            panic!("not read")
        };
        assert_eq!(d.pads[0].name, "A B");
        assert_eq!(fs::read_to_string(dir.join(FILE)).unwrap(), json);
    }

    #[test]
    fn unreadable_files_are_never_changed() {
        let dir = temp("unreadable");
        let pad = |fields: &str| {
            format!(
                r#"{{"format":"ubikit-scratchpad","version":1,"selected_id":"a","pads":[{fields}]}}"#
            )
            .into_bytes()
        };
        let cases: Vec<(Vec<u8>, Unreadable)> = vec![
            (
                br#"{"format":"ubikit-scratchpad","version":2,"selected_id":"a","pads":[]}"#
                    .to_vec(),
                Unreadable::Version,
            ),
            (
                br#"{"format":"other","version":1,"selected_id":"a","pads":[]}"#.to_vec(),
                Unreadable::Format,
            ),
            (b"{".to_vec(), Unreadable::Json),
            (vec![0xff, 0xfe], Unreadable::Utf8),
            (
                pad(r#"{"id":"a","name":"A","modified_at":null}"#),
                Unreadable::Shape,
            ),
            (
                pad(r#"{"id":"a","name":5,"text":"","modified_at":null}"#),
                Unreadable::Shape,
            ),
            (pad(r#"{"id":"a","name":"A","text":""}"#), Unreadable::Shape),
            (
                pad(r#"{"id":"","name":"A","text":"","modified_at":null}"#),
                Unreadable::Shape,
            ),
            (
                pad(r#"{"id":"a","name":"A","text":"","modified_at":null},
                       {"id":"a","name":"B","text":"","modified_at":null}"#),
                Unreadable::Shape,
            ),
            (
                br#"{"format":"ubikit-scratchpad","version":1,"selected_id":"a","pads":{}}"#
                    .to_vec(),
                Unreadable::Shape,
            ),
        ];
        let path = dir.join(FILE);
        for (bytes, expected) in cases {
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                load(&dir),
                Loaded::Unreadable(expected),
                "{}",
                String::from_utf8_lossy(&bytes)
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::write(&path, b"").unwrap();
        let f = fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_len(MAX_DOC_BYTES as u64 + 1).unwrap();
        assert_eq!(load(&dir), Loaded::Unreadable(Unreadable::TooLarge));
        assert_eq!(fs::metadata(&path).unwrap().len(), MAX_DOC_BYTES as u64 + 1);
    }

    #[test]
    fn links_and_fifos_are_unreadable_without_blocking() {
        let start = Instant::now();
        let dir = temp("links");
        let path = dir.join(FILE);
        fs::write(dir.join("other.json"), to_bytes(&sample())).unwrap();
        std::os::unix::fs::symlink(dir.join("other.json"), &path).unwrap();
        assert_eq!(load(&dir), Loaded::Unreadable(Unreadable::Link));
        fs::remove_file(&path).unwrap();

        let c = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(load(&dir), Loaded::Unreadable(Unreadable::NotRegular));
        fs::remove_file(&path).unwrap();

        fs::create_dir(&path).unwrap();
        assert_eq!(load(&dir), Loaded::Unreadable(Unreadable::NotRegular));
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn missing_or_empty_list_reads_as_empty() {
        let dir = temp("empty");
        assert_eq!(load(&dir), Loaded::Empty);
        assert_eq!(load(&dir.join("absent")), Loaded::Empty);
        fs::write(
            dir.join(FILE),
            r#"{"format":"ubikit-scratchpad","version":1,"selected_id":"","pads":[]}"#,
        )
        .unwrap();
        assert_eq!(load(&dir), Loaded::Empty);
    }

    #[test]
    fn set_aside_keeps_every_copy() {
        let dir = temp("set-aside");
        let path = dir.join(FILE);
        fs::write(&path, b"{ first").unwrap();
        let bad = set_aside(&dir, 1700).unwrap();
        assert_eq!(bad, dir.join("pads.json.bad-1700"));
        assert_eq!(fs::read(&bad).unwrap(), b"{ first");
        assert!(fs::symlink_metadata(&path).is_err());

        fs::write(&path, b"{ second").unwrap();
        assert_eq!(
            set_aside(&dir, 1700).unwrap(),
            dir.join("pads.json.bad-1700-1")
        );
        fs::write(&path, b"{ third").unwrap();
        assert_eq!(
            set_aside(&dir, 1700).unwrap(),
            dir.join("pads.json.bad-1700-2")
        );
        assert_eq!(fs::read(&bad).unwrap(), b"{ first");
        assert_eq!(
            fs::read(dir.join("pads.json.bad-1700-1")).unwrap(),
            b"{ second"
        );
        assert!(set_aside(&dir, 1701).is_err());
    }

    #[test]
    fn a_write_over_16_mib_is_refused_and_the_file_kept() {
        let dir = temp("oversize");
        let good = to_bytes(&sample());
        write(&dir, &good).unwrap();
        let err = write(&dir, &vec![b' '; MAX_DOC_BYTES + 1]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), good);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[test]
    fn write_fails_in_a_read_only_folder() {
        // write() re-applies 0700 to its own folder (§12), so the read-only
        // folder is the one that has to hold it.
        if is_root() {
            return;
        }
        let parent = temp("read-only");
        let dir = parent.join("scratchpad");
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o500)).unwrap();
        let bytes = to_bytes(&sample());
        let refused = write(&dir, &bytes);
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(refused.is_err());
        write(&dir, &bytes).unwrap();
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), bytes);
    }
}

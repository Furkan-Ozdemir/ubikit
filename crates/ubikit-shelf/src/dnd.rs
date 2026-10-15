// SPDX-License-Identifier: GPL-3.0-or-later
//! What a drop holds and how it becomes `shelf add` items (spec §10.3).

use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Raw image bytes the daemon accepts through the spool (§5.6).
pub const MAX_SPOOL_BYTES: usize = 64 << 20;

pub const FILE_MIMES: [&str; 2] = ["text/uri-list", "x-special/gnome-copied-files"];
pub const GIF_MIME: &str = "image/gif";
pub const IMAGE_MIMES: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/bmp",
    "image/tiff",
    "image/avif",
];
pub const LINK_MIME: &str = "text/x-moz-url";
pub const TEXT_MIMES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "STRING",
    "TEXT",
];

/// One drop, already read.
#[derive(Debug, PartialEq)]
pub enum Dropped {
    Files(Vec<PathBuf>),
    Gif(Vec<u8>),
    Image(Vec<u8>),
    Link(String),
    Text(String),
}

/// Every format the drop target accepts, in priority order:
/// files > GIF > image > link > text (R§6.2).
pub fn accepted_mimes() -> impl Iterator<Item = &'static str> {
    FILE_MIMES
        .iter()
        .chain(std::iter::once(&GIF_MIME))
        .chain(IMAGE_MIMES.iter())
        .chain(std::iter::once(&LINK_MIME))
        .chain(TEXT_MIMES.iter())
        .copied()
}

/// The best format on offer, as one of our own constants.
pub fn pick_format(mimes: &[&str]) -> Option<&'static str> {
    accepted_mimes().find(|wanted| mimes.iter().any(|m| m.eq_ignore_ascii_case(wanted)))
}

/// `text` when it is exactly one http(s) URL with a host.
pub fn link_from_text(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    if host.is_empty() || host.starts_with(':') {
        return None;
    }
    Some(t.to_string())
}

/// Local paths of a `text/uri-list` or `x-special/gnome-copied-files`
/// payload, and its first http(s) link (a browser's link drag).
pub fn parse_uri_list(text: &str) -> (Vec<PathBuf>, Option<String>) {
    let mut paths = Vec::new();
    let mut link = None;
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') || line == "copy" || line == "cut" {
            continue;
        }
        match glib::filename_from_uri(line) {
            Ok((path, host)) if host.as_deref().is_none_or(|h| h == "localhost") => {
                paths.push(path)
            }
            _ => {
                if link.is_none() {
                    link = link_from_text(line);
                }
            }
        }
    }
    (paths, link)
}

/// Firefox's `text/x-moz-url` ("url\ntitle", usually UTF-16LE).
pub fn decode_moz_url(bytes: &[u8]) -> Option<String> {
    let utf16 = bytes.len() >= 2
        && bytes.len() % 2 == 0
        && bytes.iter().skip(1).step_by(2).any(|b| *b == 0);
    let text = if utf16 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let first = text
        .trim_start_matches('\u{feff}')
        .lines()
        .next()?
        .trim_end_matches('\0')
        .to_string();
    link_from_text(&first)
}

/// `$XDG_RUNTIME_DIR/ubikit/spool`.
pub fn spool_dir() -> PathBuf {
    glib::user_runtime_dir().join("ubikit").join("spool")
}

/// Writes `bytes` to a new private spool file and returns its UUID name.
pub fn write_spool_in(dir: &Path, bytes: &[u8]) -> io::Result<String> {
    if bytes.len() > MAX_SPOOL_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "too large"));
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    if let Some(parent) = dir.parent().filter(|p| p.ends_with("ubikit")) {
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    }
    let uuid = glib::uuid_string_random().to_string();
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(dir.join(&uuid))?;
    file.write_all(bytes)?;
    Ok(uuid)
}

pub fn write_spool(bytes: &[u8]) -> io::Result<String> {
    write_spool_in(&spool_dir(), bytes)
}

/// The `add` items of a drop; images and GIFs go through the spool.
pub fn items_for(
    dropped: Dropped,
    spool: &dyn Fn(&[u8]) -> io::Result<String>,
) -> io::Result<Vec<Value>> {
    Ok(match dropped {
        Dropped::Files(paths) => paths
            .iter()
            .filter_map(|p| p.to_str())
            .map(|p| json!({"kind": "file", "path": p}))
            .collect(),
        Dropped::Gif(bytes) => vec![json!({"kind": "gif", "spool": spool(&bytes)?})],
        Dropped::Image(bytes) => vec![json!({"kind": "image", "spool": spool(&bytes)?})],
        Dropped::Link(url) => vec![json!({"kind": "link", "url": url})],
        Dropped::Text(text) => vec![json!({"kind": "text", "text": text})],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    #[test]
    fn formats_follow_the_shelf_priority() {
        assert_eq!(
            pick_format(&["text/plain", "text/uri-list", "image/png"]),
            Some("text/uri-list")
        );
        assert_eq!(
            pick_format(&["x-special/gnome-copied-files", "UTF8_STRING"]),
            Some("x-special/gnome-copied-files")
        );
        assert_eq!(pick_format(&["image/png", "image/gif"]), Some("image/gif"));
        assert_eq!(
            pick_format(&["text/plain;charset=utf-8", "image/jpeg"]),
            Some("image/jpeg")
        );
        assert_eq!(
            pick_format(&["text/plain", "text/x-moz-url"]),
            Some("text/x-moz-url")
        );
        assert_eq!(pick_format(&["UTF8_STRING"]), Some("UTF8_STRING"));
        assert_eq!(pick_format(&["TEXT/PLAIN"]), Some("text/plain"));
        assert_eq!(pick_format(&["application/x-unknown"]), None);
        assert_eq!(pick_format(&[]), None);
    }

    #[test]
    fn links_are_single_http_urls() {
        assert_eq!(
            link_from_text("  https://example.com/a?b=1 \n"),
            Some("https://example.com/a?b=1".to_string())
        );
        assert_eq!(
            link_from_text("HTTP://Example.com"),
            Some("HTTP://Example.com".to_string())
        );
        assert_eq!(link_from_text("https://"), None);
        assert_eq!(link_from_text("https:///x"), None);
        assert_eq!(link_from_text("see https://example.com"), None);
        assert_eq!(link_from_text("https://a.com https://b.com"), None);
        assert_eq!(link_from_text("ftp://example.com"), None);
        assert_eq!(link_from_text("example.com"), None);
        assert_eq!(link_from_text(""), None);
    }

    #[test]
    fn uri_lists_give_local_paths_or_a_link() {
        let (paths, link) = parse_uri_list("file:///home/u/a%20b.txt\r\nfile:///tmp/c\r\n");
        assert_eq!(
            paths,
            [PathBuf::from("/home/u/a b.txt"), PathBuf::from("/tmp/c")]
        );
        assert_eq!(link, None);
        let (paths, _) = parse_uri_list("copy\nfile:///tmp/x");
        assert_eq!(paths, [PathBuf::from("/tmp/x")]);
        let (paths, link) = parse_uri_list("# comment\nhttps://example.com/a\n");
        assert!(paths.is_empty());
        assert_eq!(link.as_deref(), Some("https://example.com/a"));
        assert_eq!(parse_uri_list("sftp://host/x"), (Vec::new(), None));
        assert_eq!(parse_uri_list(""), (Vec::new(), None));
    }

    #[test]
    fn moz_urls_decode_utf16_and_utf8() {
        let text = "https://example.com/x\nExample";
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(
            decode_moz_url(&utf16).as_deref(),
            Some("https://example.com/x")
        );
        assert_eq!(
            decode_moz_url(text.as_bytes()).as_deref(),
            Some("https://example.com/x")
        );
        assert_eq!(decode_moz_url(b"not a link"), None);
        assert_eq!(decode_moz_url(b""), None);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ubikit-shelf-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn spool_files_are_private_and_unique() {
        let root = temp_dir("spool");
        let dir = root.join("ubikit/spool");
        let a = write_spool_in(&dir, b"one").unwrap();
        let b = write_spool_in(&dir, b"two").unwrap();
        assert_ne!(a, b);
        for uuid in [&a, &b] {
            assert_eq!(uuid.len(), 36);
            assert_eq!(uuid.as_bytes()[14], b'4');
        }
        assert_eq!(std::fs::read(dir.join(&a)).unwrap(), b"one");
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir.join(&a)), 0o600);
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&root.join("ubikit")), 0o700);
        let big = vec![0u8; MAX_SPOOL_BYTES + 1];
        assert_eq!(
            write_spool_in(&dir, &big).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn drops_become_add_items() {
        let spool =
            |bytes: &[u8]| -> std::io::Result<String> { Ok(format!("uuid-{}", bytes.len())) };
        let files = Dropped::Files(vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")]);
        assert_eq!(
            items_for(files, &spool).unwrap(),
            [
                serde_json::json!({"kind": "file", "path": "/tmp/a"}),
                serde_json::json!({"kind": "file", "path": "/tmp/b"})
            ]
        );
        assert_eq!(
            items_for(Dropped::Gif(vec![1, 2]), &spool).unwrap(),
            [serde_json::json!({"kind": "gif", "spool": "uuid-2"})]
        );
        assert_eq!(
            items_for(Dropped::Image(vec![1, 2, 3]), &spool).unwrap(),
            [serde_json::json!({"kind": "image", "spool": "uuid-3"})]
        );
        assert_eq!(
            items_for(Dropped::Link("https://x.org".into()), &spool).unwrap(),
            [serde_json::json!({"kind": "link", "url": "https://x.org"})]
        );
        assert_eq!(
            items_for(Dropped::Text("note".into()), &spool).unwrap(),
            [serde_json::json!({"kind": "text", "text": "note"})]
        );
        let failing = |_: &[u8]| -> std::io::Result<String> { Err(std::io::Error::other("full")) };
        assert!(items_for(Dropped::Image(vec![1]), &failing).is_err());
    }
}

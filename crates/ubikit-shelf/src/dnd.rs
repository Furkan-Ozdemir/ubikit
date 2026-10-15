// SPDX-License-Identifier: GPL-3.0-or-later
//! What a drop holds and how it becomes `shelf add` items (spec §10.3).

use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use gettextrs::gettext;
use gio::prelude::*;
use serde_json::{json, Value};
pub use ubikit_core::shelf::MAX_TEXT_CHARS;

/// Raw image bytes the daemon accepts through the spool (§5.6).
pub const MAX_SPOOL_BYTES: usize = 64 << 20;
/// A file list larger than this is not a drag of at most 200 local files.
pub const MAX_URI_LIST_BYTES: usize = 4 << 20;
/// `text/x-moz-url`: one URL and its title, UTF-16.
pub const MAX_MOZ_URL_BYTES: usize = 4 * ubikit_core::shelf::MAX_LINK_BYTES;
/// Decoded images beyond this are refused before they are decoded (≈ 200 MB RGBA).
pub const MAX_IMAGE_PIXELS: u64 = 50_000_000;
/// Drop streams are read in chunks of this size.
pub const READ_CHUNK: usize = 64 << 10;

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

/// Every acceptable format on offer, best first, as our own constants.
pub fn offered_formats(mimes: &[&str]) -> Vec<&'static str> {
    accepted_mimes()
        .filter(|wanted| mimes.iter().any(|m| m.eq_ignore_ascii_case(wanted)))
        .collect()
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

/// Why a drop could not become shelf items; each has a translated message.
#[derive(Clone, Debug, PartialEq)]
pub enum DropError {
    TooLarge,
    TextTooLong,
    NotAnImage,
    NotLocal,
    Nothing,
    Spool,
    Read(String),
}

impl DropError {
    pub fn message(&self) -> String {
        match self {
            DropError::TooLarge => gettext("This item is too large for the shelf."),
            DropError::TextTooLong => gettext("Text is too long"),
            DropError::NotAnImage => gettext("This image cannot be read."),
            DropError::NotLocal => gettext("Only files on this computer can be added."),
            DropError::Nothing => gettext("Nothing to add."),
            DropError::Spool => gettext("Could not store the dropped item."),
            DropError::Read(e) => e.clone(),
        }
    }
}

/// How many bytes of `format` a drop may hand us before it is refused.
pub fn read_limit(format: &str) -> usize {
    if FILE_MIMES.contains(&format) {
        MAX_URI_LIST_BYTES
    } else if format == GIF_MIME || IMAGE_MIMES.contains(&format) {
        MAX_SPOOL_BYTES
    } else if format == LINK_MIME {
        MAX_MOZ_URL_BYTES
    } else {
        // UTF-8 needs at most four bytes per character.
        MAX_TEXT_CHARS * 4
    }
}

/// Reads `stream` to its end, giving up as soon as more than `limit` bytes arrive.
pub async fn read_stream_capped(
    stream: &gio::InputStream,
    limit: usize,
) -> Result<Vec<u8>, DropError> {
    let mut out = Vec::new();
    loop {
        let chunk = stream
            .read_bytes_future(READ_CHUNK, glib::Priority::DEFAULT)
            .await
            .map_err(|e| DropError::Read(e.message().to_string()))?;
        if chunk.is_empty() {
            break;
        }
        if out.len() + chunk.len() > limit {
            let _ = stream.close_future(glib::Priority::DEFAULT).await;
            return Err(DropError::TooLarge);
        }
        out.extend_from_slice(&chunk);
    }
    let _ = stream.close_future(glib::Priority::DEFAULT).await;
    Ok(out)
}

/// A text drop: a single URL is a link, anything else a note within the shelf's limit.
pub fn text_drop(bytes: &[u8]) -> Result<Dropped, DropError> {
    let text = String::from_utf8_lossy(bytes).into_owned();
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(DropError::TextTooLong);
    }
    Ok(match link_from_text(&text) {
        Some(url) => Dropped::Link(url),
        None => Dropped::Text(text),
    })
}

/// Turns a drop into one item, reading formats best first through `read`
/// (which applies [`read_limit`]). A uri-list without local files (a browser
/// image or link drag) falls through to the image formats; its link is used
/// only when no image is offered (§10.3).
pub async fn resolve_drop<F, Fut>(
    offered: &[&'static str],
    mut read: F,
) -> Result<Dropped, DropError>
where
    F: FnMut(&'static str) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<u8>, DropError>>,
{
    let mut remote_link: Option<String> = None;
    let mut files_read = false;
    for &format in offered {
        if FILE_MIMES.contains(&format) {
            if files_read {
                continue;
            }
            files_read = true;
            let bytes = read(format).await?;
            let (paths, link) = parse_uri_list(&String::from_utf8_lossy(&bytes));
            if !paths.is_empty() {
                return Ok(Dropped::Files(paths));
            }
            remote_link = remote_link.or(link);
            continue;
        }
        if format == GIF_MIME {
            return Ok(Dropped::Gif(read(format).await?));
        }
        if IMAGE_MIMES.contains(&format) {
            return Ok(Dropped::Image(read(format).await?));
        }
        if let Some(url) = remote_link {
            return Ok(Dropped::Link(url));
        }
        if format == LINK_MIME {
            return decode_moz_url(&read(format).await?)
                .map(Dropped::Link)
                .ok_or(DropError::Nothing);
        }
        return match read(format).await {
            Ok(bytes) => text_drop(&bytes),
            Err(DropError::TooLarge) => Err(DropError::TextTooLong),
            Err(e) => Err(e),
        };
    }
    match (remote_link, files_read) {
        (Some(url), _) => Ok(Dropped::Link(url)),
        (None, true) => Err(DropError::NotLocal),
        (None, false) => Err(DropError::Nothing),
    }
}

/// Decodes any image gdk-pixbuf reads and re-encodes it as PNG. Images over
/// `max_pixels` are refused before their pixels are decoded. Blocking: run it
/// off the main thread.
pub fn png_from_image(bytes: &[u8], max_pixels: u64) -> Result<Vec<u8>, DropError> {
    use gdk_pixbuf::prelude::*;
    let loader = gdk_pixbuf::PixbufLoader::new();
    let too_big = std::rc::Rc::new(std::cell::Cell::new(false));
    let flag = too_big.clone();
    loader.connect_size_prepared(move |loader, width, height| {
        if width as u64 * height as u64 > max_pixels {
            flag.set(true);
            // Decode at 1×1 instead; the result is thrown away.
            loader.set_size(1, 1);
        }
    });
    let written = loader.write(bytes).and_then(|_| loader.close());
    if too_big.get() {
        return Err(DropError::TooLarge);
    }
    let pixbuf = written
        .ok()
        .and_then(|_| loader.pixbuf())
        .map(|p| p.apply_embedded_orientation().unwrap_or(p))
        .ok_or(DropError::NotAnImage)?;
    pixbuf
        .save_to_bufferv("png", &[])
        .map_err(|_| DropError::NotAnImage)
}

/// The `add` items of a drop, with images re-encoded as PNG and spooled.
/// Blocking (decoding, encoding, spool writes): run it off the main thread.
pub fn prepare_items(
    dropped: Dropped,
    spool: &dyn Fn(&[u8]) -> io::Result<String>,
    max_pixels: u64,
) -> Result<Vec<Value>, DropError> {
    let dropped = match dropped {
        Dropped::Image(raw) => Dropped::Image(png_from_image(&raw, max_pixels)?),
        other => other,
    };
    let items = items_for(dropped, spool).map_err(|e| match e.kind() {
        io::ErrorKind::InvalidInput => DropError::TooLarge,
        _ => DropError::Spool,
    })?;
    if items.is_empty() {
        return Err(DropError::Nothing);
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn best(mimes: &[&str]) -> Option<&'static str> {
        offered_formats(mimes).first().copied()
    }

    #[test]
    fn formats_follow_the_shelf_priority() {
        // Every acceptable format on offer, best first: a uri-list may hold only
        // remote URLs (a browser image drag), so the image must stay reachable.
        assert_eq!(
            offered_formats(&["text/plain", "text/uri-list", "image/png"]),
            ["text/uri-list", "image/png", "text/plain"]
        );
        assert!(offered_formats(&["application/x-unknown"]).is_empty());
        assert_eq!(
            best(&["x-special/gnome-copied-files", "UTF8_STRING"]),
            Some("x-special/gnome-copied-files")
        );
        assert_eq!(best(&["image/png", "image/gif"]), Some("image/gif"));
        assert_eq!(
            best(&["text/plain;charset=utf-8", "image/jpeg"]),
            Some("image/jpeg")
        );
        assert_eq!(
            best(&["text/plain", "text/x-moz-url"]),
            Some("text/x-moz-url")
        );
        assert_eq!(best(&["UTF8_STRING"]), Some("UTF8_STRING"));
        assert_eq!(best(&["TEXT/PLAIN"]), Some("text/plain"));
        assert_eq!(best(&["application/x-unknown"]), None);
        assert_eq!(best(&[]), None);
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

    fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
        glib::MainContext::new().block_on(f)
    }

    /// Resolves a drop against canned format payloads and records what was read.
    fn resolve(
        offered: &[&'static str],
        payloads: &[(&str, Result<Vec<u8>, DropError>)],
    ) -> (Result<Dropped, DropError>, Vec<&'static str>) {
        let reads = std::cell::RefCell::new(Vec::new());
        let result = block_on(resolve_drop(offered, |format| {
            reads.borrow_mut().push(format);
            let found = payloads
                .iter()
                .find(|(m, _)| *m == format)
                .map(|(_, r)| r.clone())
                .unwrap_or(Err(DropError::Nothing));
            async move { found }
        }));
        (result, reads.into_inner())
    }

    #[test]
    fn local_files_win_and_nothing_else_is_read() {
        let (r, reads) = resolve(
            &["text/uri-list", "image/png"],
            &[("text/uri-list", Ok(b"file:///tmp/a\r\n".to_vec()))],
        );
        assert_eq!(r, Ok(Dropped::Files(vec![PathBuf::from("/tmp/a")])));
        assert_eq!(reads, ["text/uri-list"]);
    }

    #[test]
    fn browser_image_drags_keep_the_image() {
        let (r, reads) = resolve(
            &["text/uri-list", "image/png", "text/plain"],
            &[
                ("text/uri-list", Ok(b"https://example.com/cat.png".to_vec())),
                ("image/png", Ok(vec![1, 2, 3])),
            ],
        );
        assert_eq!(r, Ok(Dropped::Image(vec![1, 2, 3])));
        assert_eq!(reads, ["text/uri-list", "image/png"]);
        let (r, _) = resolve(
            &["text/uri-list", "image/gif"],
            &[
                ("text/uri-list", Ok(b"https://example.com/cat.gif".to_vec())),
                ("image/gif", Ok(vec![7])),
            ],
        );
        assert_eq!(r, Ok(Dropped::Gif(vec![7])));
    }

    #[test]
    fn link_and_text_drags_stay_links_and_notes() {
        let (r, reads) = resolve(
            &["text/uri-list", "text/x-moz-url", "text/plain"],
            &[("text/uri-list", Ok(b"https://example.com/a".to_vec()))],
        );
        assert_eq!(r, Ok(Dropped::Link("https://example.com/a".into())));
        assert_eq!(reads, ["text/uri-list"]);
        let (r, _) = resolve(
            &["text/x-moz-url"],
            &[(
                "text/x-moz-url",
                Ok(b"https://example.com/m\ntitle".to_vec()),
            )],
        );
        assert_eq!(r, Ok(Dropped::Link("https://example.com/m".into())));
        let (r, _) = resolve(&["UTF8_STRING"], &[("UTF8_STRING", Ok(b"a note".to_vec()))]);
        assert_eq!(r, Ok(Dropped::Text("a note".into())));
        let (r, _) = resolve(
            &["text/uri-list"],
            &[("text/uri-list", Ok(b"sftp://h/x".to_vec()))],
        );
        assert_eq!(r, Err(DropError::NotLocal));
        assert_eq!(resolve(&[], &[]).0, Err(DropError::Nothing));
    }

    #[test]
    fn oversized_drops_are_refused() {
        let (r, _) = resolve(&["image/png"], &[("image/png", Err(DropError::TooLarge))]);
        assert_eq!(r, Err(DropError::TooLarge));
        let (r, _) = resolve(&["text/plain"], &[("text/plain", Err(DropError::TooLarge))]);
        assert_eq!(r, Err(DropError::TextTooLong));
        let long = "a".repeat(MAX_TEXT_CHARS + 1);
        assert_eq!(text_drop(long.as_bytes()), Err(DropError::TextTooLong));
        let fits = "é".repeat(MAX_TEXT_CHARS);
        assert_eq!(text_drop(fits.as_bytes()), Ok(Dropped::Text(fits)));
        assert_eq!(read_limit("text/plain"), MAX_TEXT_CHARS * 4);
        assert_eq!(read_limit("image/png"), MAX_SPOOL_BYTES);
        assert_eq!(read_limit("image/gif"), MAX_SPOOL_BYTES);
        assert_eq!(read_limit("text/uri-list"), MAX_URI_LIST_BYTES);
        assert!(read_limit("text/x-moz-url") < MAX_URI_LIST_BYTES);
    }

    #[test]
    fn stream_reads_stop_past_the_limit() {
        let stream = |n: usize| -> gio::InputStream {
            gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(vec![b'x'; n])).upcast()
        };
        assert_eq!(
            block_on(read_stream_capped(&stream(10), 10)).unwrap().len(),
            10
        );
        assert_eq!(
            block_on(read_stream_capped(&stream(11), 10)),
            Err(DropError::TooLarge)
        );
        let big = 3 * READ_CHUNK + 5;
        assert_eq!(
            block_on(read_stream_capped(&stream(big), big))
                .unwrap()
                .len(),
            big
        );
    }

    fn image_bytes(kind: &str, width: i32, height: i32) -> Vec<u8> {
        let pixbuf =
            gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, width, height).unwrap();
        pixbuf.fill(0x3366ccff);
        pixbuf.save_to_bufferv(kind, &[]).unwrap()
    }

    #[test]
    fn images_become_png_within_a_pixel_budget() {
        let png = png_from_image(&image_bytes("jpeg", 8, 6), 100).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(
            png_from_image(&image_bytes("png", 20, 10), 100),
            Err(DropError::TooLarge)
        );
        assert_eq!(
            png_from_image(b"not an image", 100),
            Err(DropError::NotAnImage)
        );
    }

    #[test]
    fn prepared_items_map_errors() {
        let ok = |b: &[u8]| -> io::Result<String> { Ok(format!("uuid-{}", b.len())) };
        let items = prepare_items(Dropped::Image(image_bytes("png", 2, 2)), &ok, 100).unwrap();
        assert_eq!(items[0]["kind"], "image");
        let too_big = |_: &[u8]| -> io::Result<String> { Err(io::ErrorKind::InvalidInput.into()) };
        assert_eq!(
            prepare_items(Dropped::Gif(vec![1]), &too_big, 100),
            Err(DropError::TooLarge)
        );
        let full = |_: &[u8]| -> io::Result<String> { Err(io::Error::other("full")) };
        assert_eq!(
            prepare_items(Dropped::Gif(vec![1]), &full, 100),
            Err(DropError::Spool)
        );
        let bad = PathBuf::from(std::ffi::OsString::from_vec(vec![0x66, 0xff]));
        assert_eq!(
            prepare_items(Dropped::Files(vec![bad]), &ok, 100),
            Err(DropError::Nothing)
        );
        assert_eq!(
            DropError::TooLarge.message(),
            "This item is too large for the shelf."
        );
        assert_eq!(DropError::TextTooLong.message(), "Text is too long");
    }
}

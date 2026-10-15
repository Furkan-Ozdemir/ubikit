// SPDX-License-Identifier: GPL-3.0-or-later
//! Clipboard images (spec §7.2, D13, D22): decode with gdk-pixbuf, convert
//! to PNG unless already PNG, measure, make a ≤ 320×320 thumbnail and hash
//! the PNG with SHA-256. Only the six clipboard image types are decoded and
//! never beyond `MAX_PIXELS`. Decoding runs on gio's blocking pool so the
//! main loop never stalls on a 4K image.

use std::cell::Cell;
use std::rc::Rc;

use gdk_pixbuf::prelude::*;
use gdk_pixbuf::{InterpType, Pixbuf, PixbufLoader};

pub const THUMB_MAX: i32 = 320;

/// Decoded pixels allowed (≈ 128 MB as RGBA): a small file may declare a
/// huge size, so larger images are refused before they are decoded.
pub const MAX_PIXELS: i64 = 32_000_000;

/// The clipboard image types the Shell records (spec §6.1); only their
/// loaders run, never content sniffing across every installed loader.
pub const IMAGE_MIMES: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/bmp",
    "image/tiff",
    "image/gif",
];

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessedImage {
    pub png: Vec<u8>,
    pub thumb_png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    #[error("the image cannot be decoded")]
    Undecodable,
    #[error("the image is too large")]
    TooLarge,
}

/// The largest size within `max`×`max` with the same aspect ratio; images
/// that fit keep their size.
pub fn thumb_size(w: i32, h: i32, max: i32) -> (i32, i32) {
    if w <= max && h <= max {
        return (w, h);
    }
    let scale = (max as f64 / w as f64).min(max as f64 / h as f64);
    let fit = |v: i32| ((v as f64 * scale).round() as i32).clamp(1, max);
    (fit(w), fit(h))
}

/// Decodes `bytes` of `mime` (one of `IMAGE_MIMES`) with only that type's
/// loader. A declared size above `max_pixels` stops the loader before it
/// allocates the pixels, the way `gdk_pixbuf_get_file_info` stops it.
fn decode(bytes: &[u8], mime: &str, max_pixels: i64) -> Result<Pixbuf, ImageError> {
    if !IMAGE_MIMES.contains(&mime) {
        return Err(ImageError::Undecodable);
    }
    let loader = PixbufLoader::with_mime_type(mime).map_err(|_| ImageError::Undecodable)?;
    let too_large = Rc::new(Cell::new(false));
    let flag = too_large.clone();
    loader.connect_size_prepared(move |loader, w, h| {
        if i64::from(w) * i64::from(h) > max_pixels {
            flag.set(true);
            loader.set_size(0, 0);
        }
    });
    // A failed write closes the loader itself; close only after success.
    let decoded = loader.write(bytes).and_then(|()| loader.close());
    if too_large.get() {
        return Err(ImageError::TooLarge);
    }
    decoded.map_err(|_| ImageError::Undecodable)?;
    loader.pixbuf().ok_or(ImageError::Undecodable)
}

/// Decodes `bytes` of `mime`, converting to PNG unless it is PNG already;
/// a PNG larger than `max_png` or an image over `MAX_PIXELS` is refused.
pub fn process(bytes: &[u8], mime: &str, max_png: usize) -> Result<ProcessedImage, ImageError> {
    process_capped(bytes, mime, max_png, MAX_PIXELS)
}

fn process_capped(
    bytes: &[u8],
    mime: &str,
    max_png: usize,
    max_pixels: i64,
) -> Result<ProcessedImage, ImageError> {
    if mime == "image/png" && bytes.len() > max_png {
        return Err(ImageError::TooLarge);
    }
    let pixbuf = decode(bytes, mime, max_pixels)?;
    let (w, h) = (pixbuf.width(), pixbuf.height());
    if w <= 0 || h <= 0 {
        return Err(ImageError::Undecodable);
    }
    let png = if mime == "image/png" {
        bytes.to_vec()
    } else {
        pixbuf
            .save_to_bufferv("png", &[])
            .map_err(|_| ImageError::Undecodable)?
    };
    if png.len() > max_png {
        return Err(ImageError::TooLarge);
    }
    let (tw, th) = thumb_size(w, h, THUMB_MAX);
    let thumb_png = if (tw, th) == (w, h) {
        png.clone()
    } else {
        pixbuf
            .scale_simple(tw, th, InterpType::Bilinear)
            .ok_or(ImageError::Undecodable)?
            .save_to_bufferv("png", &[])
            .map_err(|_| ImageError::Undecodable)?
    };
    let sha256 = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &png)
        .map(|s| s.to_string())
        .ok_or(ImageError::Undecodable)?;
    Ok(ProcessedImage {
        png,
        thumb_png,
        width: w as u32,
        height: h as u32,
        sha256,
    })
}

/// `process` on gio's blocking thread pool (D22, the one thread exception);
/// the result comes back on the caller's main context.
pub async fn process_blocking(
    bytes: Vec<u8>,
    mime: String,
    max_png: usize,
) -> Result<ProcessedImage, ImageError> {
    match gio::spawn_blocking(move || process(&bytes, &mime, max_png)).await {
        Ok(result) => result,
        Err(_) => {
            tracing::warn!("the image worker panicked");
            Err(ImageError::Undecodable)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gdk_pixbuf::{Colorspace, Pixbuf};

    fn image(w: i32, h: i32, format: &str) -> Vec<u8> {
        let p = Pixbuf::new(Colorspace::Rgb, format == "png", 8, w, h).unwrap();
        p.fill(0x3366ccff);
        p.save_to_bufferv(format, &[]).unwrap()
    }

    #[test]
    fn thumbnails_fit_in_320_and_keep_the_aspect() {
        assert_eq!(thumb_size(100, 50, 320), (100, 50));
        assert_eq!(thumb_size(1920, 1080, 320), (320, 180));
        assert_eq!(thumb_size(1080, 1920, 320), (180, 320));
        assert_eq!(thumb_size(10000, 1, 320), (320, 1));
    }

    #[test]
    fn png_is_kept_and_jpeg_is_converted() {
        let png = image(640, 480, "png");
        let out = process(&png, "image/png", 16 << 20).unwrap();
        assert_eq!(out.png, png);
        assert_eq!((out.width, out.height), (640, 480));
        assert_eq!(out.sha256.len(), 64);
        assert_eq!(
            Some(out.sha256.clone()),
            glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &png)
                .map(|s| s.to_string())
        );
        let thumb = Pixbuf::from_read(std::io::Cursor::new(out.thumb_png)).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (320, 240));

        let jpeg = image(200, 100, "jpeg");
        let out = process(&jpeg, "image/jpeg", 16 << 20).unwrap();
        assert_eq!(&out.png[1..4], b"PNG");
        assert_eq!((out.width, out.height), (200, 100));
        // Small images are their own thumbnail.
        assert_eq!(out.thumb_png, out.png);
    }

    #[test]
    fn undecodable_and_oversized_images_are_refused() {
        assert_eq!(
            process(b"not an image", "image/png", 1 << 20).unwrap_err(),
            ImageError::Undecodable
        );
        let png = image(64, 64, "png");
        assert_eq!(
            process(&png, "image/png", png.len() - 1).unwrap_err(),
            ImageError::TooLarge
        );
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        let mut chunk = kind.to_vec();
        chunk.extend(data);
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(&chunk);
        out.extend(crc32(&chunk).to_be_bytes());
    }

    /// A PNG declaring `w`×`h` RGBA whose IDAT holds only a zlib header (the
    /// loader learns the size when it reaches IDAT).
    fn png_header(w: u32, h: u32) -> Vec<u8> {
        let mut ihdr = w.to_be_bytes().to_vec();
        ihdr.extend(h.to_be_bytes());
        ihdr.extend([8, 6, 0, 0, 0]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        png_chunk(&mut out, b"IHDR", &ihdr);
        png_chunk(&mut out, b"IDAT", &[0x78, 0x9c]);
        png_chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    fn a_huge_declared_size_is_refused_before_decoding() {
        const { assert!(12_000 * 12_000 > MAX_PIXELS) };
        assert_eq!(
            process(&png_header(12_000, 12_000), "image/png", 16 << 20).unwrap_err(),
            ImageError::TooLarge
        );
        // A small declared size without its pixel data is merely broken.
        assert_eq!(
            process(&png_header(64, 64), "image/png", 16 << 20).unwrap_err(),
            ImageError::Undecodable
        );
    }

    #[test]
    fn the_pixel_cap_stops_real_decodes() {
        let jpeg = image(64, 64, "jpeg");
        assert_eq!(
            process_capped(&jpeg, "image/jpeg", 16 << 20, 64 * 64 - 1).unwrap_err(),
            ImageError::TooLarge
        );
        assert!(process_capped(&jpeg, "image/jpeg", 16 << 20, 64 * 64).is_ok());
    }

    #[test]
    fn only_clipboard_image_mimes_are_decoded() {
        let png = image(8, 8, "png");
        for mime in [
            "application/octet-stream",
            "image/x-icon",
            "image/svg+xml",
            "",
        ] {
            assert_eq!(
                process(&png, mime, 16 << 20).unwrap_err(),
                ImageError::Undecodable,
                "{mime:?}"
            );
        }
        let bmp = image(8, 8, "bmp");
        assert_eq!(process(&bmp, "image/bmp", 16 << 20).unwrap().width, 8);
    }

    #[test]
    fn an_oversized_png_is_refused_before_decoding() {
        // Not even a valid image: the size check comes first.
        assert_eq!(
            process(&[0u8; 65], "image/png", 64).unwrap_err(),
            ImageError::TooLarge
        );
    }

    #[test]
    fn blocking_processing_returns_on_the_main_context() {
        let ctx = glib::MainContext::new();
        let png = image(32, 16, "png");
        let out = ctx
            .with_thread_default(|| {
                ctx.block_on(process_blocking(png, "image/png".into(), 1 << 20))
            })
            .unwrap()
            .unwrap();
        assert_eq!((out.width, out.height), (32, 16));
    }
}

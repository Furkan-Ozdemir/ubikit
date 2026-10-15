// SPDX-License-Identifier: GPL-3.0-or-later
//! Clipboard images (spec §7.2, D13, D22): decode with gdk-pixbuf, convert
//! to PNG unless already PNG, measure, make a ≤ 320×320 thumbnail and hash
//! the PNG with SHA-256. Decoding runs on gio's blocking pool so the main
//! loop never stalls on a 4K image.

use gdk_pixbuf::prelude::*;
use gdk_pixbuf::{InterpType, PixbufLoader};

pub const THUMB_MAX: i32 = 320;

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

/// Decodes `bytes` of `mime`, converting to PNG unless it is PNG already;
/// a PNG larger than `max_png` is refused.
pub fn process(bytes: &[u8], mime: &str, max_png: usize) -> Result<ProcessedImage, ImageError> {
    let loader = PixbufLoader::with_mime_type(mime).unwrap_or_else(|_| PixbufLoader::new());
    loader.write(bytes).map_err(|_| ImageError::Undecodable)?;
    loader.close().map_err(|_| ImageError::Undecodable)?;
    let pixbuf = loader.pixbuf().ok_or(ImageError::Undecodable)?;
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
    gio::spawn_blocking(move || process(&bytes, &mime, max_png))
        .await
        .unwrap_or(Err(ImageError::Undecodable))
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

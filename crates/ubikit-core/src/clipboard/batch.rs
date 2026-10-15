// SPDX-License-Identifier: GPL-3.0-or-later
//! Batch paste payload (§7.6).

use crate::clipboard::store::{Content, ImageMeta, Item};

/// The rich text limit of a batch with images (§7.6).
pub const MAX_BATCH_HTML: usize = 64 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchPayload {
    pub text: String,
    /// `<p>` texts and `data:image/png` images; `None` without images or
    /// when it would pass 64 MiB (then every image counts as skipped).
    pub html: Option<String>,
    pub skipped_images: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Batch {
    Files(Vec<String>),
    Mixed(BatchPayload),
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' => out.push_str("<br>"),
            c => out.push(c),
        }
    }
    out
}

/// Vorssaint `ClipboardHistoryBatch.pasteMode` (§7.6), items in display order.
pub fn build_batch(items: &[Item], image_png: &dyn Fn(&ImageMeta) -> Option<Vec<u8>>) -> Batch {
    build_batch_within(items, image_png, MAX_BATCH_HTML)
}

pub(crate) fn build_batch_within(
    items: &[Item],
    image_png: &dyn Fn(&ImageMeta) -> Option<Vec<u8>>,
    max_html: usize,
) -> Batch {
    if !items.is_empty() && items.iter().all(|i| matches!(i.content, Content::Files(_))) {
        return Batch::Files(
            items
                .iter()
                .flat_map(|i| match &i.content {
                    Content::Files(p) => p.clone(),
                    _ => Vec::new(),
                })
                .collect(),
        );
    }
    let text = items
        .iter()
        .filter_map(|i| match &i.content {
            Content::Text(t) => Some(t.clone()),
            Content::Files(p) => Some(p.join("\n")),
            Content::Image(_) => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let images = items
        .iter()
        .filter(|i| matches!(i.content, Content::Image(_)))
        .count() as u32;
    if images == 0 {
        return Batch::Mixed(BatchPayload {
            text,
            html: None,
            skipped_images: 0,
        });
    }
    let mut html = String::new();
    let mut skipped = 0;
    for item in items {
        match &item.content {
            Content::Text(t) => html.push_str(&format!("<p>{}</p>", escape(t))),
            Content::Files(p) => html.push_str(&format!("<p>{}</p>", escape(&p.join("\n")))),
            Content::Image(m) => match image_png(m) {
                Some(png) => html.push_str(&format!(
                    "<p><img src=\"data:image/png;base64,{}\"></p>",
                    base64(&png)
                )),
                None => skipped += 1,
            },
        }
        if html.len() > max_html {
            return Batch::Mixed(BatchPayload {
                text,
                html: None,
                skipped_images: images,
            });
        }
    }
    Batch::Mixed(BatchPayload {
        text,
        html: Some(html),
        skipped_images: skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(content: Content) -> Item {
        Item {
            id: "x".into(),
            content,
            copied_at: 0.0,
            pinned: false,
            app_id: None,
        }
    }

    fn image(file: &str) -> Content {
        Content::Image(ImageMeta {
            file: file.into(),
            thumb: "t.png".into(),
            sha256: "s".into(),
            width: 1,
            height: 1,
        })
    }

    #[test]
    fn base64_matches_rfc_4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(&[0xff, 0xfe, 0xfd, 0x00]), "//79AA==");
    }

    #[test]
    fn only_files_make_one_file_payload() {
        let items = [
            item(Content::Files(vec!["/a".into(), "/b".into()])),
            item(Content::Files(vec!["/c".into()])),
        ];
        assert_eq!(
            build_batch(&items, &|_| None),
            Batch::Files(vec!["/a".into(), "/b".into(), "/c".into()])
        );
    }

    #[test]
    fn texts_and_files_join_with_newlines() {
        let items = [
            item(Content::Text("a".into())),
            item(Content::Files(vec!["/x/y".into(), "/z".into()])),
            item(Content::Text("b".into())),
        ];
        assert_eq!(
            build_batch(&items, &|_| None),
            Batch::Mixed(BatchPayload {
                text: "a\n/x/y\n/z\nb".into(),
                html: None,
                skipped_images: 0
            })
        );
    }

    #[test]
    fn images_go_into_escaped_html() {
        let items = [item(Content::Text("a & <b>".into())), item(image("i.png"))];
        let Batch::Mixed(p) =
            build_batch(&items, &|m| (m.file == "i.png").then(|| b"Man".to_vec()))
        else {
            panic!("not mixed")
        };
        assert_eq!(p.text, "a & <b>");
        assert_eq!(
            p.html.as_deref(),
            Some("<p>a &amp; &lt;b&gt;</p><p><img src=\"data:image/png;base64,TWFu\"></p>")
        );
        assert_eq!(p.skipped_images, 0);
    }

    #[test]
    fn missing_images_and_oversized_html_are_counted() {
        let items = [
            item(Content::Text("a\nb".into())),
            item(image("gone.png")),
            item(image("i.png")),
        ];
        let png = |m: &ImageMeta| (m.file == "i.png").then(|| b"Man".to_vec());
        let Batch::Mixed(p) = build_batch(&items, &png) else {
            panic!()
        };
        assert_eq!(p.skipped_images, 1);
        assert_eq!(
            p.html.as_deref(),
            Some("<p>a<br>b</p><p><img src=\"data:image/png;base64,TWFu\"></p>")
        );
        let Batch::Mixed(p) = build_batch_within(&items, &png, 20) else {
            panic!()
        };
        assert_eq!((p.html, p.skipped_images), (None, 2));
        assert_eq!(p.text, "a\nb");
    }
}

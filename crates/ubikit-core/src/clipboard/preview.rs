// SPDX-License-Identifier: GPL-3.0-or-later
//! List previews, colour swatches, top bar labels and JSON indenting (§7.5).

use crate::clipboard::store::Content;

pub const PREVIEW_LINES: usize = 3;
pub const PREVIEW_CHARS: usize = 300;
pub const MAX_JSON_INPUT: usize = 256 * 1024;
pub const MAX_JSON_OUTPUT: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListPreview {
    pub text: String,
    /// Lines and characters of the whole text.
    pub lines: usize,
    pub chars: usize,
}

pub fn list_preview(text: &str) -> ListPreview {
    let head: Vec<String> = text
        .lines()
        .take(PREVIEW_LINES)
        .map(|l| l.replace('\t', " "))
        .collect();
    ListPreview {
        text: head.join("\n").chars().take(PREVIEW_CHARS).collect(),
        lines: text.lines().count(),
        chars: text.chars().count(),
    }
}

fn hex6(r: u32, g: u32, b: u32) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// `#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb(r, g, b)` or `rgba(r, g, b, a)` → `#RRGGBB`.
pub fn color_value(text: &str) -> Option<String> {
    let t = text.trim();
    if let Some(hex) = t.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let full = match hex.len() {
            3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
            6 => hex.to_string(),
            8 => hex[..6].to_string(),
            _ => return None,
        };
        return Some(format!("#{}", full.to_ascii_uppercase()));
    }
    let lower = t.to_ascii_lowercase();
    let (inner, alpha) = if let Some(rest) = lower.strip_prefix("rgba(") {
        (rest.strip_suffix(')')?, true)
    } else {
        (lower.strip_prefix("rgb(")?.strip_suffix(')')?, false)
    };
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() != if alpha { 4 } else { 3 } {
        return None;
    }
    let channel = |s: &str| s.parse::<u32>().ok().filter(|v| *v <= 255);
    let (r, g, b) = (channel(parts[0])?, channel(parts[1])?, channel(parts[2])?);
    if alpha {
        let a: f64 = parts[3].parse().ok()?;
        if !(0.0..=1.0).contains(&a) {
            return None;
        }
    }
    Some(hex6(r, g, b))
}

fn shorten(text: &str, length: usize) -> String {
    if text.chars().count() > length {
        format!("{}…", text.chars().take(length).collect::<String>())
    } else {
        text.to_string()
    }
}

/// The latest copy as a top bar label (§7.5): first line, `length` (5–50)
/// characters and "…"; images and files by their labels.
pub fn topbar_label(
    content: &Content,
    length: u32,
    image_label: &dyn Fn(u32, u32) -> String,
    files_label: &dyn Fn(usize) -> String,
) -> String {
    let length = length.clamp(5, 50) as usize;
    match content {
        Content::Text(t) => shorten(t.lines().next().unwrap_or_default().trim(), length),
        Content::Image(m) => image_label(m.width, m.height),
        Content::Files(paths) if paths.len() == 1 => {
            shorten(paths[0].rsplit('/').next().unwrap_or(&paths[0]), length)
        }
        Content::Files(paths) => files_label(paths.len()),
    }
}

fn newline(out: &mut String, depth: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n(' ', depth * 2));
}

/// Valid JSON objects and arrays re-indented token by token (key order
/// kept); `None` for other text, > 256 KiB input or > 1 MiB output.
pub fn pretty_json(text: &str) -> Option<String> {
    let t = text.trim();
    if t.len() > MAX_JSON_INPUT || !(t.starts_with('{') || t.starts_with('[')) {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(t).ok()?;
    let mut out = String::with_capacity(t.len() * 2);
    let mut depth = 0usize;
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push('"');
                while let Some(s) = chars.next() {
                    out.push(s);
                    match s {
                        '\\' => out.push(chars.next()?),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '{' | '[' => {
                let close = if c == '{' { '}' } else { ']' };
                while chars.peek().is_some_and(|n| n.is_whitespace()) {
                    chars.next();
                }
                out.push(c);
                if chars.peek() == Some(&close) {
                    chars.next();
                    out.push(close);
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(',');
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            other => out.push(other),
        }
        if out.len() > MAX_JSON_OUTPUT {
            return None;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::store::ImageMeta;

    #[test]
    fn list_previews_keep_three_lines_and_300_characters() {
        let p = list_preview("a\nb\tc\nd\ne");
        assert_eq!(
            p,
            ListPreview {
                text: "a\nb c\nd".into(),
                lines: 4,
                chars: 9
            }
        );
        let long = "ş".repeat(400);
        let p = list_preview(&long);
        assert_eq!(p.text.chars().count(), 300);
        assert_eq!((p.lines, p.chars), (1, 400));
        assert_eq!(
            list_preview(""),
            ListPreview {
                text: String::new(),
                lines: 0,
                chars: 0
            }
        );
    }

    #[test]
    fn colour_values() {
        for (input, want) in [
            ("#fff", Some("#FFFFFF")),
            (" #12ab34 ", Some("#12AB34")),
            ("#12ab34cc", Some("#12AB34")),
            ("rgb(255, 0, 10)", Some("#FF000A")),
            ("rgba(0,0,0,0.5)", Some("#000000")),
            ("RGB(1,2,3)", Some("#010203")),
            ("rgb(256,0,0)", None),
            ("rgba(0,0,0,2)", None),
            ("rgb(1,2)", None),
            ("#12345", None),
            ("#ggg", None),
            ("hello", None),
        ] {
            assert_eq!(color_value(input).as_deref(), want, "{input}");
        }
    }

    #[test]
    fn top_bar_labels() {
        let image = |w, h| format!("Image · {w}×{h}");
        let files = |n| format!("{n} files");
        let text = Content::Text("Merhaba dünya, bu bir deneme\nikinci".into());
        assert_eq!(
            topbar_label(&text, 20, &image, &files),
            "Merhaba dünya, bu bi…"
        );
        assert_eq!(topbar_label(&text, 3, &image, &files), "Merha…");
        assert_eq!(
            topbar_label(&Content::Text("kısa".into()), 20, &image, &files),
            "kısa"
        );
        let img = Content::Image(ImageMeta {
            file: "a.png".into(),
            thumb: "a.thumb.png".into(),
            sha256: "s".into(),
            width: 10,
            height: 5,
        });
        assert_eq!(topbar_label(&img, 20, &image, &files), "Image · 10×5");
        let one = Content::Files(vec!["/home/u/rapor.pdf".into()]);
        assert_eq!(topbar_label(&one, 20, &image, &files), "rapor.pdf");
        let three = Content::Files(vec!["/a".into(), "/b".into(), "/c".into()]);
        assert_eq!(topbar_label(&three, 20, &image, &files), "3 files");
    }

    #[test]
    fn json_is_reindented_keeping_key_order() {
        let input = r#"{"b":1,"a":[1,2,{"c":"x, y: \"z\""}],"e":{},"f":[ ]}"#;
        let want = "{\n  \"b\": 1,\n  \"a\": [\n    1,\n    2,\n    {\n      \"c\": \"x, y: \\\"z\\\"\"\n    }\n  ],\n  \"e\": {},\n  \"f\": []\n}";
        assert_eq!(pretty_json(input).as_deref(), Some(want));
        assert_eq!(
            pretty_json("  [true, null]  ").as_deref(),
            Some("[\n  true,\n  null\n]")
        );
        assert_eq!(pretty_json("42"), None);
        assert_eq!(pretty_json("{nope"), None);
        let big = format!("[{}]", vec!["1"; 140_000].join(","));
        assert!(big.len() > 256 * 1024);
        assert_eq!(pretty_json(&big), None);
        // Deep and wide: valid input, but the indented output passes 1 MiB.
        let wide = format!(
            "{}{}{}",
            "[".repeat(100),
            vec!["1"; 40_000].join(","),
            "]".repeat(100)
        );
        assert!(wide.len() <= 256 * 1024);
        assert_eq!(pretty_json(&wide), None);
    }
}

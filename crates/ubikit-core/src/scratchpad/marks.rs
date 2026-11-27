// SPDX-License-Identifier: GPL-3.0-or-later
//! Format bar marks (spec §10.3). Positions are Unicode scalar counts, not bytes.
//! Shared vectors: tests/vectors/scratchpad-marks.json.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Strike,
    Code,
    Heading,
    Bullet,
    Numbered,
    Quote,
    Link,
}

impl Mark {
    pub fn parse(name: &str) -> Option<Mark> {
        Some(match name {
            "bold" => Mark::Bold,
            "italic" => Mark::Italic,
            "strike" => Mark::Strike,
            "code" => Mark::Code,
            "heading" => Mark::Heading,
            "bullet" => Mark::Bullet,
            "numbered" => Mark::Numbered,
            "quote" => Mark::Quote,
            "link" => Mark::Link,
            _ => return None,
        })
    }
}

/// The new text and selection after a mark (character positions).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub text: String,
    pub selection: (usize, usize),
}

/// Placeholder that a link mark selects.
const LINK_URL: &str = "url";

/// Applies `mark` to `selection` (start, end in characters; either order, clamped to the text).
pub fn apply(mark: Mark, text: &str, selection: (usize, usize)) -> Edit {
    let chars = text.chars().count();
    let s = selection.0.min(selection.1).min(chars);
    let e = selection.0.max(selection.1).min(chars);
    match mark {
        Mark::Bold => wrap(text, s, e, "**"),
        Mark::Italic => italic(text, s, e),
        Mark::Strike => wrap(text, s, e, "~~"),
        Mark::Code => wrap(text, s, e, "`"),
        Mark::Heading => lines(text, s, e, heading),
        Mark::Bullet => lines(text, s, e, |l| prefix(l, "- ")),
        Mark::Numbered => lines(text, s, e, |l| prefix(l, "1. ")),
        Mark::Quote => lines(text, s, e, |l| prefix(l, "> ")),
        Mark::Link => link(text, s, e),
    }
}

/// Byte offset of character `pos` (or the end).
fn byte_at(text: &str, pos: usize) -> usize {
    text.char_indices().nth(pos).map_or(text.len(), |(b, _)| b)
}

fn edit(parts: &[&str], selection: (usize, usize)) -> Edit {
    Edit {
        text: parts.concat(),
        selection,
    }
}

/// Toggles a symmetric mark (`**`, `~~`, `` ` ``) around the selection.
fn wrap(text: &str, s: usize, e: usize, m: &str) -> Edit {
    let (sb, eb) = (byte_at(text, s), byte_at(text, e));
    let (before, sel, after) = (&text[..sb], &text[sb..eb], &text[eb..]);
    // Marks are ASCII, so their byte and character lengths agree.
    let n = m.len();
    if s == e {
        return edit(&[before, m, m, after], (s + n, s + n));
    }
    if before.ends_with(m) && after.starts_with(m) {
        let before = &before[..before.len() - n];
        return edit(&[before, sel, &after[n..]], (s - n, e - n));
    }
    if e - s >= 2 * n && sel.starts_with(m) && sel.ends_with(m) {
        let inner = &sel[n..sel.len() - n];
        return edit(&[before, inner, after], (s, e - 2 * n));
    }
    edit(&[before, m, sel, m, after], (s + n, e + n))
}

/// Italic is an odd run of `*`: `**x**` is bold only, `***x***` is bold and italic.
fn italic(text: &str, s: usize, e: usize) -> Edit {
    let (sb, eb) = (byte_at(text, s), byte_at(text, e));
    let (before, sel, after) = (&text[..sb], &text[sb..eb], &text[eb..]);
    let stars = |x: &str| x.len() - x.trim_start_matches('*').len();
    let stars_end = |x: &str| x.len() - x.trim_end_matches('*').len();
    if s == e {
        return edit(&[before, "**", after], (s + 1, s + 1));
    }
    if stars_end(before) % 2 == 1 && stars(after) % 2 == 1 {
        return edit(&[&before[..sb - 1], sel, &after[1..]], (s - 1, e - 1));
    }
    let (lead, trail) = (stars(sel), stars_end(sel));
    if lead < sel.len() && lead % 2 == 1 && trail % 2 == 1 {
        let inner = &sel[1..sel.len() - 1];
        return edit(&[before, inner, after], (s, e - 2));
    }
    edit(&[before, "*", sel, "*", after], (s + 1, e + 1))
}

/// Rewrites every line the selection touches; selects them all afterwards.
/// A non-empty selection that ends at the start of a line does not touch that line.
fn lines(text: &str, s: usize, e: usize, change: impl Fn(&[&str]) -> Vec<String>) -> Edit {
    let (sb, mut eb) = (byte_at(text, s), byte_at(text, e));
    if e > s && text[..eb].ends_with('\n') {
        eb -= 1;
    }
    let start = text[..sb].rfind('\n').map_or(0, |i| i + 1);
    let end = text[eb..].find('\n').map_or(text.len(), |i| eb + i);
    let old: Vec<&str> = text[start..end].split('\n').collect();
    let block = change(&old).join("\n");
    let first = text[..start].chars().count();
    let last = first + block.chars().count();
    edit(&[&text[..start], &block, &text[end..]], (first, last))
}

/// Removes `p` from every line if all have it; otherwise adds it where missing.
fn prefix(lines: &[&str], p: &str) -> Vec<String> {
    if lines.iter().all(|l| l.starts_with(p)) {
        lines.iter().map(|l| l[p.len()..].to_string()).collect()
    } else {
        lines
            .iter()
            .map(|l| {
                if l.starts_with(p) {
                    l.to_string()
                } else {
                    format!("{p}{l}")
                }
            })
            .collect()
    }
}

/// Heading level (1–3) of a line, 0 if none.
fn heading_level(line: &str) -> usize {
    let hashes = line.len() - line.trim_start_matches('#').len();
    if (1..=3).contains(&hashes) && line[hashes..].starts_with(' ') {
        hashes
    } else {
        0
    }
}

/// Cycles none → `# ` → `## ` → `### ` → none, from the first line's level; every line gets it.
fn heading(lines: &[&str]) -> Vec<String> {
    let next = (heading_level(lines[0]) + 1) % 4;
    let marker = if next == 0 {
        String::new()
    } else {
        format!("{} ", "#".repeat(next))
    };
    lines
        .iter()
        .map(|l| {
            let level = heading_level(l);
            let rest = if level == 0 { l } else { &l[level + 1..] };
            format!("{marker}{rest}")
        })
        .collect()
}

/// `[selection](url)` with `url` selected.
fn link(text: &str, s: usize, e: usize) -> Edit {
    let (sb, eb) = (byte_at(text, s), byte_at(text, e));
    let url = s + 1 + (e - s) + 2;
    edit(
        &[
            &text[..sb],
            "[",
            &text[sb..eb],
            "](",
            LINK_URL,
            ")",
            &text[eb..],
        ],
        (url, url + LINK_URL.len()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn vectors() -> Vec<Value> {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/scratchpad-marks.json"
        )))
        .unwrap()
    }

    fn pair(v: &Value) -> (usize, usize) {
        (
            v[0].as_u64().unwrap() as usize,
            v[1].as_u64().unwrap() as usize,
        )
    }

    #[test]
    fn every_vector_case_matches() {
        for case in vectors() {
            let name = case["name"].as_str().unwrap();
            let mark = Mark::parse(case["mark"].as_str().unwrap())
                .unwrap_or_else(|| panic!("{name}: unknown mark"));
            let got = apply(
                mark,
                case["text"].as_str().unwrap(),
                pair(&case["selection"]),
            );
            let want = Edit {
                text: case["text_out"].as_str().unwrap().to_string(),
                selection: pair(&case["selection_out"]),
            };
            assert_eq!(got, want, "{name}");
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Vorssaint's clipboard search scoring and highlight segments (§7.3).

use serde::Serialize;

use crate::clipboard::store::{Content, Item};
use crate::text::{fold, fold_with_map};

/// A piece of a preview; `m` marks a match (D19: JS needs no offsets).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Segment {
    pub t: String,
    pub m: bool,
}

pub fn tokens(query: &str) -> Vec<String> {
    fold(query)
        .split(' ')
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

/// Vorssaint `ClipboardHistorySearch` (§7.3); `None` unless every token is
/// in the folded text.
pub fn score(haystack: &str, pinned: bool, query: &str) -> Option<u32> {
    let toks = tokens(query);
    if toks.is_empty() {
        return None;
    }
    let h = fold(haystack);
    if !toks.iter().all(|t| h.contains(t.as_str())) {
        return None;
    }
    let q = toks.join(" ");
    let mut s = if pinned { 30 } else { 0 };
    s += if h == q {
        1200
    } else if h.starts_with(&q) {
        900
    } else if h.contains(&q) {
        700
    } else {
        0
    };
    for t in &toks {
        s += if words(&h).any(|w| w == t) {
            140
        } else if words(&h).any(|w| w.starts_with(t.as_str())) {
            80
        } else {
            40
        };
    }
    Some(s)
}

/// The text an item is found by: its text, "Image · W×H" or its file names.
pub fn haystack(item: &Item, image_label: &dyn Fn(u32, u32) -> String) -> String {
    match &item.content {
        Content::Text(t) => t.clone(),
        Content::Image(m) => image_label(m.width, m.height),
        Content::Files(paths) => paths
            .iter()
            .map(|p| p.rsplit('/').next().unwrap_or(p))
            .collect::<Vec<_>>()
            .join(" "),
    }
}

/// Indices of matching items, best first; ties keep display order. An
/// empty query matches everything in display order.
pub fn rank(items: &[Item], query: &str, image_label: &dyn Fn(u32, u32) -> String) -> Vec<usize> {
    if tokens(query).is_empty() {
        return (0..items.len()).collect();
    }
    let mut scored: Vec<(usize, u32)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| score(&haystack(it, image_label), it.pinned, query).map(|s| (i, s)))
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.into_iter().map(|(i, _)| i).collect()
}

fn is_combining(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

/// `text` split into matched and unmatched pieces: every occurrence of every
/// token (folded), mapped back to whole original characters.
pub fn highlight_segments(text: &str, tokens: &[String]) -> Vec<Segment> {
    let (folded, map) = fold_with_map(text);
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for t in tokens.iter().filter(|t| !t.is_empty()) {
        for (at, _) in folded.match_indices(t.as_str()) {
            let start = map[at];
            let last = map[at + t.len() - 1];
            let mut end = last + text[last..].chars().next().map_or(0, char::len_utf8);
            for c in text[end..].chars() {
                if !is_combining(c) {
                    break;
                }
                end += c.len_utf8();
            }
            ranges.push((start, end));
        }
    }
    ranges.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in ranges {
        match merged.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    let mut out = Vec::new();
    let mut at = 0;
    for (s, e) in merged {
        if s > at {
            out.push(Segment {
                t: text[at..s].to_string(),
                m: false,
            });
        }
        out.push(Segment {
            t: text[s..e].to_string(),
            m: true,
        });
        at = e;
    }
    if at < text.len() {
        out.push(Segment {
            t: text[at..].to_string(),
            m: false,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::store::ImageMeta;
    use serde_json::Value;

    fn vectors() -> Value {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/clipboard-search.json"
        )))
        .unwrap()
    }

    fn label(w: u32, h: u32) -> String {
        format!("Image · {w}×{h}")
    }

    fn item(i: usize, content: Content, pinned: bool) -> Item {
        Item {
            id: format!("i{i}"),
            content,
            copied_at: 0.0,
            pinned,
            app_id: None,
        }
    }

    #[test]
    fn rank_vectors() {
        for case in vectors()["rank"].as_array().unwrap() {
            let query = case["query"].as_str().unwrap();
            let items: Vec<Item> = case["items"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    item(
                        i,
                        Content::Text(v["text"].as_str().unwrap().into()),
                        v["pinned"].as_bool().unwrap(),
                    )
                })
                .collect();
            for (it, expected) in items.iter().zip(case["scores"].as_array().unwrap()) {
                let Content::Text(t) = &it.content else {
                    unreachable!()
                };
                assert_eq!(
                    score(t, it.pinned, query),
                    expected.as_u64().map(|s| s as u32),
                    "{}: {t}",
                    case["name"]
                );
            }
            let order: Vec<usize> = case["order"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap() as usize)
                .collect();
            assert_eq!(rank(&items, query, &label), order, "{}", case["name"]);
        }
    }

    #[test]
    fn highlight_vectors() {
        for case in vectors()["highlight"].as_array().unwrap() {
            let segments = highlight_segments(
                case["text"].as_str().unwrap(),
                &tokens(case["query"].as_str().unwrap()),
            );
            assert_eq!(
                serde_json::to_value(&segments).unwrap(),
                case["segments"],
                "{case}"
            );
        }
    }

    #[test]
    fn images_and_files_are_searched_by_their_labels() {
        let items = vec![
            item(
                0,
                Content::Image(ImageMeta {
                    file: "a.png".into(),
                    thumb: "a.thumb.png".into(),
                    sha256: "s".into(),
                    width: 1920,
                    height: 1080,
                }),
                false,
            ),
            item(
                1,
                Content::Files(vec!["/home/u/Belgeler/rapor.pdf".into()]),
                false,
            ),
            item(2, Content::Text("Belgeler".into()), false),
        ];
        assert_eq!(rank(&items, "image 1920", &label), vec![0]);
        assert_eq!(rank(&items, "rapor", &label), vec![1]);
        // Only the file name counts, not the folder.
        assert_eq!(rank(&items, "belgeler", &label), vec![2]);
        assert_eq!(rank(&items, "  ", &label), vec![0, 1, 2]);
    }

    #[test]
    fn tokens_are_folded_words() {
        assert_eq!(tokens("  Kırmızı   ELMA "), vec!["kirmizi", "elma"]);
        assert!(tokens("").is_empty());
    }
}

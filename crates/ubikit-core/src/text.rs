// SPDX-License-Identifier: GPL-3.0-or-later
//! Search folding shared by the settings search and the clipboard history
//! (Phase 5 spec §7.3): case, accents and Turkish dotted/dotless I fold
//! away, whitespace runs become one space.

fn unaccented(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

fn is_combining(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

/// Lowercases and strips accents so "ŞARKI", "şarkı" and "sarki" compare
/// equal; Turkish dotted and dotless I both fold to "i". Runs of whitespace
/// become one space and the ends are trimmed.
pub fn fold(text: &str) -> String {
    fold_with_map(text).0
}

/// `fold` plus, for every byte of the folded text, the byte offset of the
/// original character it came from; the extra last element is the end of
/// the last non-whitespace character. A match `folded[a..b]` covers the
/// original `text[map[a]..]` up to the character at `map[b - 1]`.
pub fn fold_with_map(text: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len() + 1);
    let mut end = 0;
    let mut space_at: Option<usize> = None;
    for (at, c) in text.char_indices() {
        if c.is_whitespace() {
            if !out.is_empty() && space_at.is_none() {
                space_at = Some(at);
            }
            continue;
        }
        if let Some(space) = space_at.take() {
            out.push(' ');
            map.push(space);
        }
        // "İ" lowercases to "i" + U+0307, whose dot goes with the other
        // combining marks.
        for lower in c.to_lowercase() {
            let before = out.len();
            match unaccented(lower) {
                Some(base) => out.push_str(base),
                None if is_combining(lower) => {}
                None => out.push(lower),
            }
            map.extend(std::iter::repeat_n(at, out.len() - before));
        }
        end = at + c.len_utf8();
    }
    map.push(end);
    (out, map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_ignores_case_accents_and_turkish_i() {
        assert_eq!(fold("ŞARKI Çalar"), "sarki calar");
        assert_eq!(fold("İstanbul ISPARTA ılık"), "istanbul isparta ilik");
        assert_eq!(fold("Géçmiş  ÖĞÜ\tdöner "), "gecmis ogu doner");
        assert_eq!(fold("  Straße  "), "strasse");
        // A decomposed accent (e + U+0301) folds like the composed one.
        assert_eq!(fold("Me\u{301}tric"), "metric");
    }

    #[test]
    fn fold_with_map_folds_like_fold() {
        for text in [
            "",
            "   ",
            "ŞARKI Çalar",
            "İstanbul ISPARTA ılık",
            "Géçmiş  ÖĞÜ\tdöner ",
            "  Straße  ",
            "Me\u{301}tric",
            "\u{301} a",
            "a \u{301}",
            "æble ÆBLE",
            "日本語 テキスト",
        ] {
            let (folded, map) = fold_with_map(text);
            assert_eq!(folded, fold(text), "{text:?}");
            assert_eq!(map.len(), folded.len() + 1, "{text:?}");
        }
    }

    #[test]
    fn map_points_at_the_original_bytes() {
        let text = "  İSTANBUL  ve\tStraße";
        let (folded, map) = fold_with_map(text);
        assert_eq!(folded, "istanbul ve strasse");
        // "istanbul" starts at the "İ" (byte 2) and ends after "L".
        let at = folded.find("istanbul").unwrap();
        let end = at + "istanbul".len();
        // The next folded byte is the space: the first whitespace after "L".
        assert_eq!(&text[map[at]..map[end]], "İSTANBUL");
        assert_eq!(map[end - 1], text.find('L').unwrap());
        // "ss" comes from one "ß": both bytes point at it.
        let ss = folded.find("ss").unwrap();
        assert_eq!(map[ss], map[ss + 1]);
        assert_eq!(&text[map[ss]..], "ße");
        assert_eq!(*map.last().unwrap(), text.len());
    }

    #[test]
    fn map_end_skips_trailing_whitespace() {
        let text = "ab  ";
        let (folded, map) = fold_with_map(text);
        assert_eq!(folded, "ab");
        assert_eq!(map, vec![0, 1, 2]);
    }
}

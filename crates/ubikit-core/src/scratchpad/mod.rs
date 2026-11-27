// SPDX-License-Identifier: GPL-3.0-or-later
//! Scratchpad document rules (spec §10.5): pads, names and limits.

pub mod markdown;
pub mod marks;
pub mod persist;
pub mod retention;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::catalog::schema_id;
use crate::settings::{
    get_bool, get_str, get_str_list, get_u32, SettingsBackend, SP_BACKGROUND_OPACITY,
    SP_CLOSE_ON_CLICK_OUTSIDE, SP_RETENTION, SP_SHORTCUT, SP_SHORTCUT_ENABLED, SP_SHOW_IN_PANEL,
    SP_TEXT_SIZE,
};

pub const MAX_PADS: usize = 12;
/// Unicode scalars.
pub const MAX_NAME_CHARS: usize = 40;
/// Serialized pads.json.
pub const MAX_DOC_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pad {
    pub id: String,
    pub name: String,
    pub text: String,
    /// UNIX seconds of the last edit; `None` if never edited.
    pub modified_at: Option<f64>,
}

/// At least one pad; `selected_id` names one of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub pads: Vec<Pad>,
    pub selected_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadError {
    Full,
    LastPad,
    UnknownId,
    EmptyName,
    TooLarge,
    NotPermutation,
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Marks that belong to the character before them (plan rule for §19.1).
fn is_combining(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}'
            | '\u{200D}'
    )
}

/// Whitespace runs become one space, control and bidi characters are
/// dropped, the ends are trimmed and the name is cut to 40 scalars without
/// leaving a base character split from its marks.
pub fn clean_name(raw: &str) -> String {
    let mut chars: Vec<char> = Vec::new();
    let mut space = false;
    for c in raw.chars() {
        if c.is_whitespace() {
            space = true;
        } else if !(c.is_control() || is_bidi_control(c)) {
            if space && !chars.is_empty() {
                chars.push(' ');
            }
            space = false;
            chars.push(c);
        }
    }
    if chars.len() > MAX_NAME_CHARS {
        let split = is_combining(chars[MAX_NAME_CHARS]);
        chars.truncate(MAX_NAME_CHARS);
        if split {
            while chars.last().is_some_and(|c| is_combining(*c)) {
                chars.pop();
            }
            chars.pop();
        }
        while chars.last() == Some(&' ') {
            chars.pop();
        }
    }
    chars.into_iter().collect()
}

/// `template` holds one `%d`.
pub fn default_name(template: &str, n: u32) -> String {
    template.replacen("%d", &n.to_string(), 1)
}

/// The smallest n ≥ 1 whose default name no pad uses. One of
/// 1..=pads.len() + 1 is always free (a template without `%d` gives
/// pads.len() + 1 when its one name is taken).
pub fn next_default_number(pads: &[Pad], template: &str) -> u32 {
    let used: HashSet<&str> = pads.iter().map(|p| p.name.as_str()).collect();
    let last = pads.len() as u32 + 1;
    (1..=last)
        .find(|n| !used.contains(default_name(template, *n).as_str()))
        .unwrap_or(last)
}

fn empty_pad(id: String, name: String) -> Pad {
    Pad {
        id,
        name,
        text: String::new(),
        modified_at: None,
    }
}

impl Document {
    /// One empty pad named `default_name(template, 1)`, selected.
    pub fn fresh(id: String, template: &str) -> Document {
        Document {
            pads: vec![empty_pad(id.clone(), default_name(template, 1))],
            selected_id: id,
        }
    }

    /// Whether pads.json of this document stays within 16 MiB. Every change
    /// that can grow it is checked here and undone when it does not fit, so
    /// the store never writes a file that `persist::load` refuses.
    fn fits(&self) -> bool {
        persist::byte_len(self) <= MAX_DOC_BYTES
    }

    fn index(&self, id: &str) -> Result<usize, PadError> {
        self.pads
            .iter()
            .position(|p| p.id == id)
            .ok_or(PadError::UnknownId)
    }

    /// Appends an empty pad with the next default name and selects it. An
    /// empty or already used id is refused (`UnknownId`), as `load` would
    /// refuse the file.
    pub fn create(&mut self, id: String, template: &str) -> Result<(), PadError> {
        if self.pads.len() >= MAX_PADS {
            return Err(PadError::Full);
        }
        if id.is_empty() || self.index(&id).is_ok() {
            return Err(PadError::UnknownId);
        }
        let name = default_name(template, next_default_number(&self.pads, template));
        self.pads.push(empty_pad(id.clone(), name));
        let old_selected = std::mem::replace(&mut self.selected_id, id);
        if !self.fits() {
            self.pads.pop();
            self.selected_id = old_selected;
            return Err(PadError::TooLarge);
        }
        Ok(())
    }

    /// `Ok(false)` when the cleaned name is the current one.
    pub fn rename(&mut self, id: &str, raw: &str) -> Result<bool, PadError> {
        let i = self.index(id)?;
        let name = clean_name(raw);
        if name.is_empty() {
            return Err(PadError::EmptyName);
        }
        if self.pads[i].name == name {
            return Ok(false);
        }
        let old = std::mem::replace(&mut self.pads[i].name, name);
        if !self.fits() {
            self.pads[i].name = old;
            return Err(PadError::TooLarge);
        }
        Ok(true)
    }

    /// The last pad stays; closing the selected pad selects the one to its
    /// right, or else the one to its left.
    pub fn close(&mut self, id: &str) -> Result<(), PadError> {
        let i = self.index(id)?;
        if self.pads.len() == 1 {
            return Err(PadError::LastPad);
        }
        self.pads.remove(i);
        if self.selected_id == id {
            let next = i.min(self.pads.len() - 1);
            self.selected_id = self.pads[next].id.clone();
        }
        Ok(())
    }

    pub fn select(&mut self, id: &str) -> Result<bool, PadError> {
        self.index(id)?;
        if self.selected_id == id {
            return Ok(false);
        }
        let old = std::mem::replace(&mut self.selected_id, id.to_string());
        if !self.fits() {
            self.selected_id = old;
            return Err(PadError::TooLarge);
        }
        Ok(true)
    }

    /// Same text → `Ok(false)` and nothing changes. A change that would make
    /// pads.json larger than 16 MiB is refused and leaves the document as is.
    pub fn save(&mut self, id: &str, text: &str, now: f64) -> Result<bool, PadError> {
        let i = self.index(id)?;
        if self.pads[i].text == text {
            return Ok(false);
        }
        let old_text = std::mem::replace(&mut self.pads[i].text, text.to_string());
        let old_modified = self.pads[i].modified_at.replace(now);
        if !self.fits() {
            self.pads[i].text = old_text;
            self.pads[i].modified_at = old_modified;
            return Err(PadError::TooLarge);
        }
        Ok(true)
    }

    /// `ids` must name every pad exactly once; `Ok(false)` if the order is
    /// unchanged.
    pub fn reorder(&mut self, ids: &[String]) -> Result<bool, PadError> {
        let mut seen = HashSet::new();
        let unique = ids.iter().all(|id| seen.insert(id.as_str()));
        if !unique || ids.len() != self.pads.len() {
            return Err(PadError::NotPermutation);
        }
        let mut order = Vec::with_capacity(ids.len());
        for id in ids {
            order.push(self.index(id).map_err(|_| PadError::NotPermutation)?);
        }
        if order.iter().enumerate().all(|(at, i)| at == *i) {
            return Ok(false);
        }
        let mut old: Vec<Option<Pad>> = std::mem::take(&mut self.pads)
            .into_iter()
            .map(Some)
            .collect();
        self.pads = order.into_iter().filter_map(|i| old[i].take()).collect();
        Ok(true)
    }

    /// Closing a pad that holds text asks first.
    pub fn requires_close_confirmation(&self, id: &str) -> bool {
        self.pads.iter().any(|p| p.id == id && !p.text.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScratchpadPrefs {
    pub shortcut_enabled: bool,
    pub shortcut: Vec<String>,
    pub retention: retention::Retention,
    pub close_on_click_outside: bool,
    /// 0–100, a multiple of 5.
    pub background_opacity: u32,
    /// 10–22.
    pub text_size: u32,
    pub show_in_panel: bool,
}

impl ScratchpadPrefs {
    /// Out-of-range values are clamped (opacity also snapped to the nearest
    /// multiple of 5); an unknown retention reads as `never` (§11.4, §11.5).
    pub fn read(b: &dyn SettingsBackend) -> ScratchpadPrefs {
        let s = schema_id("scratchpad");
        let flag = |key: &str, default: bool| get_bool(b, &s, key).unwrap_or(default);
        let opacity = get_u32(b, &s, SP_BACKGROUND_OPACITY).unwrap_or(0).min(100);
        ScratchpadPrefs {
            shortcut_enabled: flag(SP_SHORTCUT_ENABLED, false),
            shortcut: get_str_list(b, &s, SP_SHORTCUT)
                .unwrap_or_else(|| vec!["<Control><Alt><Super>n".into()]),
            retention: get_str(b, &s, SP_RETENTION)
                .and_then(|r| retention::Retention::parse(&r))
                .unwrap_or(retention::Retention::Never),
            close_on_click_outside: flag(SP_CLOSE_ON_CLICK_OUTSIDE, true),
            background_opacity: (opacity + 2) / 5 * 5,
            text_size: get_u32(b, &s, SP_TEXT_SIZE).unwrap_or(13).clamp(10, 22),
            show_in_panel: flag(SP_SHOW_IN_PANEL, true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{
        MemoryBackend, SettingValue, SettingsBackend, SP_BACKGROUND_OPACITY, SP_RETENTION,
        SP_TEXT_SIZE,
    };

    const T: &str = "Scratchpad %d";

    fn pad(id: &str, name: &str, text: &str) -> Pad {
        Pad {
            id: id.into(),
            name: name.into(),
            text: text.into(),
            modified_at: None,
        }
    }

    fn doc(ids: &[&str], selected: &str) -> Document {
        Document {
            pads: ids.iter().map(|i| pad(i, i, "")).collect(),
            selected_id: selected.into(),
        }
    }

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|i| i.to_string()).collect()
    }

    #[test]
    fn names_are_cleaned_and_cut_without_half_characters() {
        assert_eq!(clean_name("  Alışveriş \t listesi\n "), "Alışveriş listesi");
        assert_eq!(clean_name(&"ğ".repeat(45)).chars().count(), 40);
        assert_eq!(
            clean_name(&format!("{}e\u{301}", "a".repeat(39))),
            "a".repeat(39)
        );
        assert_eq!(
            clean_name(&format!("{}e\u{301}b", "a".repeat(38))),
            format!("{}e\u{301}", "a".repeat(38))
        );
        assert_eq!(clean_name("a\u{0}b\u{202e}c"), "abc");
        assert_eq!(clean_name(" \n "), "");
    }

    #[test]
    fn default_names_take_the_smallest_free_number() {
        let pads = [
            pad("a", "Scratchpad 1", ""),
            pad("b", "Scratchpad 3", ""),
            pad("c", "Shopping", ""),
        ];
        assert_eq!(next_default_number(&pads, T), 2);
        assert_eq!(default_name(T, 2), "Scratchpad 2");
        // A translation that lost its %d still ends at once.
        let same = [pad("a", "Scratchpad", ""), pad("b", "Scratchpad", "")];
        assert_eq!(next_default_number(&same, "Scratchpad"), 3);
    }

    #[test]
    fn twelve_pads_at_most_and_new_ones_are_selected() {
        let mut d = Document::fresh("p0".into(), T);
        assert_eq!(d.create("p0".into(), T), Err(PadError::UnknownId));
        assert_eq!(d.create(String::new(), T), Err(PadError::UnknownId));
        assert_eq!(d.pads.len(), 1);
        for i in 1..12 {
            d.create(format!("p{i}"), T).unwrap();
        }
        assert_eq!(
            (
                d.pads.len(),
                d.selected_id.as_str(),
                d.pads[11].name.as_str()
            ),
            (12, "p11", "Scratchpad 12")
        );
        assert_eq!(d.create("p12".into(), T), Err(PadError::Full));
    }

    #[test]
    fn rename_rejects_empty_names() {
        let mut d = Document::fresh("a".into(), T);
        assert_eq!(d.rename("a", "  "), Err(PadError::EmptyName));
        assert_eq!(d.pads[0].name, "Scratchpad 1");
        assert_eq!(d.rename("a", "Scratchpad 1"), Ok(false));
        assert_eq!(d.rename("nope", "x"), Err(PadError::UnknownId));
    }

    #[test]
    fn closing_selects_a_neighbor_and_keeps_the_last_pad() {
        let mut d = doc(&["a", "b", "c"], "b");
        d.close("b").unwrap();
        assert_eq!(d.selected_id, "c");
        d.close("c").unwrap();
        assert_eq!(d.selected_id, "a");
        assert_eq!(d.close("a"), Err(PadError::LastPad));
    }

    #[test]
    fn saving_the_same_text_changes_nothing() {
        let mut d = Document::fresh("a".into(), T);
        assert_eq!(d.save("a", "", 10.0), Ok(false));
        assert_eq!(d.pads[0].modified_at, None);
        assert_eq!(d.save("a", "x", 10.5), Ok(true));
        assert_eq!(d.pads[0].modified_at, Some(10.5));
    }

    #[test]
    fn a_document_over_16_mib_is_refused_and_left_as_is() {
        let mut d = Document::fresh("a".into(), T);
        d.save("a", "x", 1.5).unwrap();
        let overhead = persist::to_bytes(&d).len() - 1;
        assert_eq!(
            d.save("a", &"y".repeat(MAX_DOC_BYTES - overhead), 1.5),
            Ok(true)
        );
        let before = d.clone();
        assert_eq!(
            d.save("a", &"z".repeat(MAX_DOC_BYTES - overhead + 1), 1.5),
            Err(PadError::TooLarge)
        );
        assert_eq!(d, before);
    }

    /// "a" selected, `extra` pads after it, pads.json exactly 16 MiB.
    fn at_the_limit(extra: &[&str]) -> Document {
        let mut d = Document::fresh("a".into(), T);
        for id in extra {
            d.create(id.to_string(), T).unwrap();
        }
        d.select("a").unwrap();
        d.save("a", "x", 1.5).unwrap();
        let overhead = persist::to_bytes(&d).len() - 1;
        d.save("a", &"y".repeat(MAX_DOC_BYTES - overhead), 1.5)
            .unwrap();
        assert_eq!(persist::to_bytes(&d).len(), MAX_DOC_BYTES);
        d
    }

    #[test]
    fn adding_renaming_or_selecting_past_16_mib_is_refused_and_left_as_is() {
        let mut d = at_the_limit(&["bb"]);
        let before = d.clone();
        assert_eq!(d.create("c".into(), T), Err(PadError::TooLarge));
        assert_eq!(d, before);
        assert_eq!(d.rename("a", "A longer name"), Err(PadError::TooLarge));
        assert_eq!(d, before);
        assert_eq!(d.select("bb"), Err(PadError::TooLarge));
        assert_eq!(d, before);
        assert_eq!(d.rename("a", "S"), Ok(true));
        assert!(persist::to_bytes(&d).len() <= MAX_DOC_BYTES);
    }

    #[test]
    fn reorder_needs_every_id_once() {
        let mut d = doc(&["a", "b", "c"], "a");
        assert_eq!(d.reorder(&ids(&["c", "a", "b"])), Ok(true));
        let order = |d: &Document| d.pads.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(order(&d), ids(&["c", "a", "b"]));
        assert_eq!(d.reorder(&ids(&["c", "a", "b"])), Ok(false));
        assert_eq!(d.reorder(&ids(&["a", "b"])), Err(PadError::NotPermutation));
        assert_eq!(
            d.reorder(&ids(&["a", "a", "b"])),
            Err(PadError::NotPermutation)
        );
        assert_eq!(
            d.reorder(&ids(&["a", "b", "x"])),
            Err(PadError::NotPermutation)
        );
        assert_eq!(order(&d), ids(&["c", "a", "b"]));
        assert!(!d.requires_close_confirmation("a"));
        d.save("a", "x", 1.0).unwrap();
        assert!(d.requires_close_confirmation("a"));
        assert!(!d.requires_close_confirmation("nope"));
    }

    #[test]
    fn prefs_clamp_and_snap() {
        let mut b = MemoryBackend::with_defaults();
        let id = crate::catalog::schema_id("scratchpad");
        b.set(&id, SP_RETENTION, SettingValue::Str("yearly".into()))
            .unwrap();
        b.set(&id, SP_TEXT_SIZE, SettingValue::U32(30)).unwrap();
        let read = |b: &MemoryBackend, v: u32| {
            let mut b = b.clone();
            b.set(&id, SP_BACKGROUND_OPACITY, SettingValue::U32(v))
                .unwrap();
            ScratchpadPrefs::read(&b).background_opacity
        };
        assert_eq!((read(&b, 103), read(&b, 42), read(&b, 43)), (100, 40, 45));
        let p = ScratchpadPrefs::read(&b);
        assert_eq!(
            (p.retention, p.text_size),
            (retention::Retention::Never, 22)
        );
        b.set(&id, SP_TEXT_SIZE, SettingValue::U32(5)).unwrap();
        assert_eq!(ScratchpadPrefs::read(&b).text_size, 10);
    }
}

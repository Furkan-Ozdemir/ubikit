// SPDX-License-Identifier: GPL-3.0-or-later
//! The in-memory history: record, dedupe, order, pin, trim (§7.2).

use serde::{Deserialize, Serialize};

use crate::clipboard::persist::estimate_size;
use crate::clipboard::prefs::HistoryPrefs;
use crate::clipboard::sensitive::looks_sensitive;
use crate::clipboard::{ItemKind, SkipReason, MAX_FILES, MAX_TEXT_CHARS, STORE_CAP, TEXT_BUDGET};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageMeta {
    /// File names inside `clipboard/images/`; never paths.
    pub file: String,
    pub thumb: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    Image(ImageMeta),
    Files(Vec<String>),
}

impl Content {
    pub fn kind(&self) -> ItemKind {
        match self {
            Content::Text(_) => ItemKind::Text,
            Content::Image(_) => ItemKind::Image,
            Content::Files(_) => ItemKind::Files,
        }
    }

    /// The duplicate rule (§7.2): same text, same SHA-256, same path list.
    fn same(&self, other: &Content) -> bool {
        match (self, other) {
            (Content::Text(a), Content::Text(b)) => a == b,
            (Content::Image(a), Content::Image(b)) => a.sha256 == b.sha256,
            (Content::Files(a), Content::Files(b)) => a == b,
            _ => false,
        }
    }

    fn text_bytes(&self) -> usize {
        match self {
            Content::Text(t) => t.len(),
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub content: Content,
    /// UNIX seconds.
    pub copied_at: f64,
    pub pinned: bool,
    pub app_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recorded {
    Added(String),
    Updated(String),
    Skipped(SkipReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("no such item")]
    NotFound,
    #[error("not a text item")]
    NotText,
    #[error("empty text")]
    Empty,
    #[error("text too long")]
    TooLong,
    #[error("pinned items exceed the storage limit")]
    PinnedOverBudget,
    #[error("the item is no longer available")]
    Unavailable,
}

/// Display order: pinned items in their own order, then the rest from the
/// newest copy to the oldest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryStore {
    items: Vec<Item>,
}

impl HistoryStore {
    /// Takes items in display order (history.json); stray unpinned items
    /// before pinned ones are moved after them.
    pub fn new(items: Vec<Item>) -> HistoryStore {
        let mut store = HistoryStore { items };
        store.normalize();
        store
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn find(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn index(&self, id: &str) -> Result<usize, StoreError> {
        self.items
            .iter()
            .position(|i| i.id == id)
            .ok_or(StoreError::NotFound)
    }

    fn pinned_count(&self) -> usize {
        self.items.iter().take_while(|i| i.pinned).count()
    }

    /// Pinned items first; both groups keep their relative order (the file
    /// stores the display order, including manual moves).
    fn normalize(&mut self) {
        let (mut pinned, mut recent): (Vec<Item>, Vec<Item>) =
            self.items.drain(..).partition(|i| i.pinned);
        pinned.append(&mut recent);
        self.items = pinned;
    }

    pub fn counts(&self) -> (usize, usize) {
        let pinned = self.pinned_count();
        (pinned, self.items.len() - pinned)
    }

    /// §7.2 for one copy. Trimming to the limits is `retain`'s job.
    pub fn record(
        &mut self,
        content: Content,
        app_id: Option<String>,
        now: f64,
        new_id: impl FnOnce() -> String,
        prefs: &HistoryPrefs,
    ) -> Recorded {
        self.record_with(content, app_id, now, new_id, prefs, false)
    }

    /// `record` for a copy whose result arrives after newer copies (an image
    /// decoded off the main loop): the item goes among the recent ones by
    /// `copied_at` instead of on top, and an update never moves an item's
    /// copy time back.
    pub fn record_late(
        &mut self,
        content: Content,
        app_id: Option<String>,
        copied_at: f64,
        new_id: impl FnOnce() -> String,
        prefs: &HistoryPrefs,
    ) -> Recorded {
        self.record_with(content, app_id, copied_at, new_id, prefs, true)
    }

    /// The recent-group index for an item copied at `copied_at`.
    fn slot_by_time(&self, copied_at: f64) -> usize {
        let first = self.pinned_count();
        self.items[first..]
            .iter()
            .position(|i| i.copied_at < copied_at)
            .map_or(self.items.len(), |p| first + p)
    }

    fn record_with(
        &mut self,
        content: Content,
        app_id: Option<String>,
        now: f64,
        new_id: impl FnOnce() -> String,
        prefs: &HistoryPrefs,
        late: bool,
    ) -> Recorded {
        if !prefs.save_history {
            return Recorded::Skipped(SkipReason::Paused);
        }
        let content = match content {
            Content::Text(t) => {
                let t = t.trim();
                if t.is_empty() {
                    return Recorded::Skipped(SkipReason::Empty);
                }
                if t.chars().count() > MAX_TEXT_CHARS {
                    return Recorded::Skipped(SkipReason::TooLarge);
                }
                if prefs.skip_sensitive && looks_sensitive(t) {
                    return Recorded::Skipped(SkipReason::Sensitive);
                }
                Content::Text(t.to_string())
            }
            _ if !prefs.include_images_files => return Recorded::Skipped(SkipReason::Unsupported),
            Content::Files(paths) => {
                if paths.len() > MAX_FILES {
                    return Recorded::Skipped(SkipReason::TooLarge);
                }
                let paths: Vec<String> = paths.into_iter().filter(|p| p.starts_with('/')).collect();
                if paths.is_empty() {
                    return Recorded::Skipped(SkipReason::Empty);
                }
                Content::Files(paths)
            }
            image @ Content::Image(_) => image,
        };
        if let Some(at) = self.items.iter().position(|i| i.content.same(&content)) {
            let mut item = self.items.remove(at);
            item.copied_at = if late { item.copied_at.max(now) } else { now };
            let id = item.id.clone();
            if item.pinned {
                self.items.insert(at, item);
            } else {
                let slot = if late {
                    self.slot_by_time(item.copied_at)
                } else {
                    self.pinned_count()
                };
                self.items.insert(slot, item);
            }
            return Recorded::Updated(id);
        }
        let id = new_id();
        let slot = if late {
            self.slot_by_time(now)
        } else {
            self.pinned_count()
        };
        self.items.insert(
            slot,
            Item {
                id: id.clone(),
                content,
                copied_at: now,
                pinned: false,
                app_id,
            },
        );
        Recorded::Added(id)
    }

    pub fn pin(&mut self, id: &str, pinned: bool) -> Result<(), StoreError> {
        self.pin_within(id, pinned, TEXT_BUDGET, STORE_CAP)
    }

    fn pinned_fit(items: &[&Item], text_budget: usize, cap: usize) -> bool {
        let text: usize = items.iter().map(|i| i.content.text_bytes()).sum();
        let owned: Vec<Item> = items.iter().map(|i| (*i).clone()).collect();
        text <= text_budget && estimate_size(&owned) <= cap
    }

    pub(crate) fn pin_within(
        &mut self,
        id: &str,
        pinned: bool,
        text_budget: usize,
        cap: usize,
    ) -> Result<(), StoreError> {
        let at = self.index(id)?;
        if self.items[at].pinned == pinned {
            return Ok(());
        }
        if pinned {
            let mut group: Vec<&Item> = self.items.iter().filter(|i| i.pinned).collect();
            group.push(&self.items[at]);
            if !Self::pinned_fit(&group, text_budget, cap) {
                return Err(StoreError::PinnedOverBudget);
            }
            let mut item = self.items.remove(at);
            item.pinned = true;
            let end = self.pinned_count();
            self.items.insert(end, item);
        } else {
            let mut item = self.items.remove(at);
            item.pinned = false;
            // Back among the recent items by copy time.
            let pos = self.slot_by_time(item.copied_at);
            self.items.insert(pos, item);
        }
        Ok(())
    }

    /// Moves one step up (`delta < 0`) or down inside its own group; at a
    /// group edge nothing changes.
    pub fn move_item(&mut self, id: &str, delta: i32) -> Result<(), StoreError> {
        let at = self.index(id)?;
        let pinned = self.pinned_count();
        let group = if self.items[at].pinned {
            0..pinned
        } else {
            pinned..self.items.len()
        };
        let target = if delta < 0 {
            at.checked_sub(1)
        } else {
            Some(at + 1)
        };
        if let Some(target) = target.filter(|t| group.contains(t)) {
            self.items.swap(at, target);
        }
        Ok(())
    }

    pub fn delete(&mut self, ids: &[String]) -> usize {
        let before = self.items.len();
        self.items.retain(|i| !ids.contains(&i.id));
        before - self.items.len()
    }

    pub fn edit(&mut self, id: &str, text: &str) -> Result<(), StoreError> {
        self.edit_within(id, text, TEXT_BUDGET, STORE_CAP)
    }

    pub(crate) fn edit_within(
        &mut self,
        id: &str,
        text: &str,
        text_budget: usize,
        cap: usize,
    ) -> Result<(), StoreError> {
        let at = self.index(id)?;
        if !matches!(self.items[at].content, Content::Text(_)) {
            return Err(StoreError::NotText);
        }
        let text = text.trim();
        if text.is_empty() {
            return Err(StoreError::Empty);
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(StoreError::TooLong);
        }
        let new = Content::Text(text.to_string());
        let duplicate = self
            .items
            .iter()
            .position(|i| i.id != id && i.content.same(&new));
        let pinned = self.items[at].pinned || duplicate.is_some_and(|d| self.items[d].pinned);
        if pinned {
            let mut edited = self.items[at].clone();
            edited.content = new.clone();
            let mut group: Vec<&Item> = self
                .items
                .iter()
                .filter(|i| {
                    i.pinned
                        && i.id != id
                        && Some(i.id.as_str()) != duplicate.map(|d| self.items[d].id.as_str())
                })
                .collect();
            group.push(&edited);
            if !Self::pinned_fit(&group, text_budget, cap) {
                return Err(StoreError::PinnedOverBudget);
            }
        }
        if let Some(d) = duplicate {
            self.items.remove(d);
        }
        let at = self.index(id)?;
        self.items[at].content = new;
        if pinned && !self.items[at].pinned {
            let mut item = self.items.remove(at);
            item.pinned = true;
            let end = self.pinned_count();
            self.items.insert(end, item);
        }
        Ok(())
    }

    pub fn clear_unpinned(&mut self) -> usize {
        let before = self.items.len();
        self.items.retain(|i| i.pinned);
        before - self.items.len()
    }

    /// Items for pasting, in the given order. Reusing one unpinned item
    /// moves it to the top of the recent items; batches never reorder.
    pub fn use_items(&mut self, ids: &[String], now: f64) -> Result<Vec<Item>, StoreError> {
        let found: Vec<Item> = ids
            .iter()
            .map(|id| self.find(id).cloned().ok_or(StoreError::NotFound))
            .collect::<Result<_, _>>()?;
        if let [only] = found.as_slice() {
            if !only.pinned {
                let at = self.index(&only.id)?;
                let mut item = self.items.remove(at);
                item.copied_at = now;
                let top = self.pinned_count();
                self.items.insert(top, item);
            }
        }
        Ok(found)
    }

    /// Applies the history limit, the text budget and the record cap; the
    /// dropped items come back (their images must be swept).
    pub fn retain(&mut self, limit: u32) -> Vec<Item> {
        self.retain_within(limit, TEXT_BUDGET, STORE_CAP)
    }

    pub(crate) fn retain_within(
        &mut self,
        limit: u32,
        text_budget: usize,
        cap: usize,
    ) -> Vec<Item> {
        let mut dropped = Vec::new();
        let pinned = self.pinned_count();
        if limit > 0 {
            let keep = pinned + limit as usize;
            if self.items.len() > keep {
                dropped.extend(self.items.drain(keep..));
            }
        }
        let text = |items: &[Item]| items.iter().map(|i| i.content.text_bytes()).sum::<usize>();
        while self.items.len() > pinned && text(&self.items) > text_budget {
            dropped.push(self.items.pop().expect("an unpinned item"));
        }
        while self.items.len() > pinned && estimate_size(&self.items) > cap {
            dropped.push(self.items.pop().expect("an unpinned item"));
        }
        dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::MemoryBackend;
    use std::cell::Cell;

    fn prefs() -> HistoryPrefs {
        HistoryPrefs::read(&MemoryBackend::with_defaults())
    }

    struct Ids(Cell<u32>);

    impl Ids {
        fn new() -> Ids {
            Ids(Cell::new(0))
        }
        fn next(&self) -> String {
            self.0.set(self.0.get() + 1);
            format!("id{}", self.0.get())
        }
    }

    fn text(s: &str) -> Content {
        Content::Text(s.to_string())
    }

    fn image(sha: &str) -> Content {
        Content::Image(ImageMeta {
            file: format!("{sha}.png"),
            thumb: format!("{sha}.thumb.png"),
            sha256: sha.to_string(),
            width: 10,
            height: 5,
        })
    }

    fn order(s: &HistoryStore) -> Vec<String> {
        s.items().iter().map(|i| i.id.clone()).collect()
    }

    fn add(s: &mut HistoryStore, ids: &Ids, c: Content, now: f64) -> Recorded {
        s.record(
            c,
            Some("org.gnome.texteditor".into()),
            now,
            || ids.next(),
            &prefs(),
        )
    }

    #[test]
    fn text_is_trimmed_and_checked() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        assert_eq!(
            add(&mut s, &ids, text("  hello \n"), 1.0),
            Recorded::Added("id1".into())
        );
        assert_eq!(s.items()[0].content, text("hello"));
        assert_eq!(s.items()[0].app_id.as_deref(), Some("org.gnome.texteditor"));
        assert_eq!(
            add(&mut s, &ids, text(" \n\t"), 2.0),
            Recorded::Skipped(SkipReason::Empty)
        );
        let long = "x".repeat(MAX_TEXT_CHARS + 1);
        assert_eq!(
            add(&mut s, &ids, Content::Text(long), 3.0),
            Recorded::Skipped(SkipReason::TooLarge)
        );
        assert_eq!(
            add(&mut s, &ids, text("password: abc"), 4.0),
            Recorded::Skipped(SkipReason::Sensitive)
        );
        let mut p = prefs();
        p.skip_sensitive = false;
        assert!(matches!(
            s.record(text("password: abc"), None, 5.0, || ids.next(), &p),
            Recorded::Added(_)
        ));
    }

    #[test]
    fn recording_off_and_media_off_are_respected() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        let mut p = prefs();
        p.save_history = false;
        assert_eq!(
            s.record(text("x"), None, 1.0, || ids.next(), &p),
            Recorded::Skipped(SkipReason::Paused)
        );
        let mut p = prefs();
        p.include_images_files = false;
        assert_eq!(
            s.record(image("a"), None, 1.0, || ids.next(), &p),
            Recorded::Skipped(SkipReason::Unsupported)
        );
        assert_eq!(
            s.record(
                Content::Files(vec!["/a".into()]),
                None,
                1.0,
                || ids.next(),
                &p
            ),
            Recorded::Skipped(SkipReason::Unsupported)
        );
    }

    #[test]
    fn files_need_absolute_paths_and_at_most_100() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        assert_eq!(
            add(&mut s, &ids, Content::Files(vec!["relative".into()]), 1.0),
            Recorded::Skipped(SkipReason::Empty)
        );
        let many: Vec<String> = (0..101).map(|i| format!("/f{i}")).collect();
        assert_eq!(
            add(&mut s, &ids, Content::Files(many), 1.0),
            Recorded::Skipped(SkipReason::TooLarge)
        );
        assert!(matches!(
            add(
                &mut s,
                &ids,
                Content::Files(vec!["/a".into(), "x".into(), "/b".into()]),
                1.0
            ),
            Recorded::Added(_)
        ));
        assert_eq!(
            s.items()[0].content,
            Content::Files(vec!["/a".into(), "/b".into()])
        );
    }

    #[test]
    fn duplicates_move_to_the_top_and_keep_their_identity() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        add(&mut s, &ids, text("a"), 1.0);
        add(&mut s, &ids, image("sha"), 2.0);
        add(
            &mut s,
            &ids,
            Content::Files(vec!["/x".into(), "/y".into()]),
            3.0,
        );
        assert_eq!(order(&s), ["id3", "id2", "id1"]);
        assert_eq!(
            add(&mut s, &ids, text("a"), 4.0),
            Recorded::Updated("id1".into())
        );
        assert_eq!(
            add(&mut s, &ids, image("sha"), 5.0),
            Recorded::Updated("id2".into())
        );
        assert_eq!(order(&s), ["id2", "id1", "id3"]);
        assert_eq!(s.find("id1").unwrap().copied_at, 4.0);
        // A different order of the same paths is a new item.
        assert!(matches!(
            add(
                &mut s,
                &ids,
                Content::Files(vec!["/y".into(), "/x".into()]),
                6.0
            ),
            Recorded::Added(_)
        ));
    }

    #[test]
    fn pinned_items_stay_in_place_when_copied_again() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        add(&mut s, &ids, text("a"), 1.0);
        add(&mut s, &ids, text("b"), 2.0);
        add(&mut s, &ids, text("c"), 3.0);
        s.pin("id1", true).unwrap();
        s.pin("id3", true).unwrap();
        assert_eq!(order(&s), ["id1", "id3", "id2"]);
        assert_eq!(
            add(&mut s, &ids, text("a"), 9.0),
            Recorded::Updated("id1".into())
        );
        assert_eq!(order(&s), ["id1", "id3", "id2"]);
        assert_eq!(s.counts(), (2, 1));
        s.pin("id1", false).unwrap();
        // Back among the recent items by copy time (9.0 is the newest).
        assert_eq!(order(&s), ["id3", "id1", "id2"]);
        assert_eq!(s.pin("nope", true), Err(StoreError::NotFound));
    }

    #[test]
    fn retain_trims_only_unpinned_items() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        for i in 0..25 {
            add(&mut s, &ids, text(&format!("t{i}")), i as f64);
        }
        s.pin("id1", true).unwrap();
        let dropped = s.retain(20);
        assert_eq!(dropped.len(), 4);
        assert_eq!(s.counts(), (1, 20));
        assert!(s.find("id1").is_some(), "pinned survives");
        assert!(s.find("id2").is_none(), "oldest unpinned dropped");
        assert!(s.retain(0).is_empty(), "0 is unlimited");
        assert_eq!(s.retain(7).len(), 13);
    }

    #[test]
    fn budgets_drop_the_oldest_unpinned_items() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        for i in 0..5 {
            add(
                &mut s,
                &ids,
                text(&format!("{i}{}", "x".repeat(99))),
                i as f64,
            );
        }
        // Text budget of 300 bytes keeps the three newest 100-byte texts.
        let dropped = s.retain_within(0, 300, usize::MAX);
        assert_eq!(
            dropped.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            ["id1", "id2"]
        );
        // A record cap just above two items keeps two.
        let cap = estimate_size(&s.items()[..2]) + 10;
        s.retain_within(0, usize::MAX, cap);
        assert_eq!(order(&s), ["id5", "id4"]);
    }

    #[test]
    fn pins_and_edits_that_overflow_the_budget_are_refused() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        add(&mut s, &ids, text(&"a".repeat(100)), 1.0);
        add(&mut s, &ids, text(&"b".repeat(100)), 2.0);
        s.pin_within("id1", true, 150, usize::MAX).unwrap();
        assert_eq!(
            s.pin_within("id2", true, 150, usize::MAX),
            Err(StoreError::PinnedOverBudget)
        );
        assert_eq!(
            s.edit_within("id1", &"c".repeat(200), 150, usize::MAX),
            Err(StoreError::PinnedOverBudget)
        );
        // Unpinned edits are not limited by the pinned budget.
        s.edit_within("id2", &"d".repeat(200), 150, usize::MAX)
            .unwrap();
    }

    #[test]
    fn edits_trim_validate_and_merge_duplicates() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        add(&mut s, &ids, text("one"), 1.0);
        add(&mut s, &ids, text("two"), 2.0);
        add(&mut s, &ids, image("img"), 3.0);
        assert_eq!(s.edit("id1", "  "), Err(StoreError::Empty));
        assert_eq!(
            s.edit("id1", &"x".repeat(MAX_TEXT_CHARS + 1)),
            Err(StoreError::TooLong)
        );
        assert_eq!(s.edit("id3", "x"), Err(StoreError::NotText));
        assert_eq!(s.edit("nope", "x"), Err(StoreError::NotFound));
        s.edit("id1", " uno ").unwrap();
        assert_eq!(s.find("id1").unwrap().content, text("uno"));
        s.pin("id2", true).unwrap();
        s.edit("id1", "two").unwrap();
        assert!(
            s.find("id2").is_none(),
            "the duplicate merged into the edited item"
        );
        let merged = s.find("id1").unwrap();
        assert!(merged.pinned, "pinned state survives the merge");
        assert_eq!(order(&s), ["id1", "id3"]);
    }

    #[test]
    fn moves_stay_inside_their_group() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        for (i, t) in ["a", "b", "c", "d"].iter().enumerate() {
            add(&mut s, &ids, text(t), i as f64);
        }
        s.pin("id1", true).unwrap();
        s.pin("id2", true).unwrap();
        assert_eq!(order(&s), ["id1", "id2", "id4", "id3"]);
        s.move_item("id2", -1).unwrap();
        assert_eq!(order(&s), ["id2", "id1", "id4", "id3"]);
        s.move_item("id1", 1).unwrap();
        assert_eq!(
            order(&s),
            ["id2", "id1", "id4", "id3"],
            "the last pinned item does not leave its group"
        );
        s.move_item("id4", 1).unwrap();
        assert_eq!(order(&s), ["id2", "id1", "id3", "id4"]);
        assert_eq!(s.move_item("x", 1), Err(StoreError::NotFound));
    }

    #[test]
    fn delete_clear_and_use() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        for (i, t) in ["a", "b", "c", "d"].iter().enumerate() {
            add(&mut s, &ids, text(t), i as f64);
        }
        s.pin("id1", true).unwrap();
        assert_eq!(order(&s), ["id1", "id4", "id3", "id2"]);
        let used = s.use_items(&["id2".into()], 10.0).unwrap();
        assert_eq!(used[0].content, text("b"));
        assert_eq!(
            order(&s),
            ["id1", "id2", "id4", "id3"],
            "a reused unpinned item goes to the top"
        );
        s.use_items(&["id1".into()], 11.0).unwrap();
        assert_eq!(
            order(&s),
            ["id1", "id2", "id4", "id3"],
            "a pinned item stays"
        );
        let batch = s.use_items(&["id4".into(), "id3".into()], 12.0).unwrap();
        assert_eq!(batch.len(), 2);
        assert_eq!(
            order(&s),
            ["id1", "id2", "id4", "id3"],
            "a batch does not reorder"
        );
        assert_eq!(
            s.use_items(&["id4".into(), "zz".into()], 13.0),
            Err(StoreError::NotFound)
        );
        assert_eq!(s.delete(&["id4".into(), "zz".into()]), 1);
        assert_eq!(s.clear_unpinned(), 2);
        assert_eq!(order(&s), ["id1"]);
    }

    #[test]
    fn a_late_copy_goes_in_by_its_copy_time_and_never_back_in_time() {
        let (mut s, ids) = (HistoryStore::new(Vec::new()), Ids::new());
        add(&mut s, &ids, text("old"), 1.0); // id1
        add(&mut s, &ids, text("pinned"), 2.0); // id2
        s.pin("id2", true).unwrap();
        add(&mut s, &ids, text("newer"), 5.0); // id3
        let late = s.record_late(image("a"), None, 3.0, || ids.next(), &prefs());
        assert_eq!(late, Recorded::Added("id4".into()));
        assert_eq!(order(&s), ["id2", "id3", "id4", "id1"]);
        // A later copy of the same content that already landed keeps its time.
        add(&mut s, &ids, image("b"), 9.0); // id5
        assert_eq!(
            s.record_late(image("b"), None, 4.0, || ids.next(), &prefs()),
            Recorded::Updated("id5".into())
        );
        assert_eq!(s.find("id5").unwrap().copied_at, 9.0);
        assert_eq!(order(&s), ["id2", "id5", "id3", "id4", "id1"]);
        // An older duplicate moves up to its new time, pinned ones stay.
        assert_eq!(
            s.record_late(text("old"), None, 6.0, || ids.next(), &prefs()),
            Recorded::Updated("id1".into())
        );
        assert_eq!(order(&s), ["id2", "id5", "id1", "id3", "id4"]);
        assert_eq!(
            s.record_late(text("pinned"), None, 7.0, || ids.next(), &prefs()),
            Recorded::Updated("id2".into())
        );
        assert_eq!(order(&s), ["id2", "id5", "id1", "id3", "id4"]);
        assert_eq!(
            s.record_late(text(" "), None, 8.0, || ids.next(), &prefs()),
            Recorded::Skipped(SkipReason::Empty)
        );
    }
}

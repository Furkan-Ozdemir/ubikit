// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure scratchpad window rules (spec §10.2, §19.7): save debounce, hiding, export name.

use std::collections::HashMap;

/// Edits to one pad are sent this long after the last one (spec §10.1).
pub const SAVE_DEBOUNCE_MS: u64 = 800;
/// "Copied" stays on the Copy all button this long.
pub const COPIED_MS: u64 = 1500;
/// The process leaves 60 s after its window is gone (§10.2).
pub const IDLE_EXIT_MS: u32 = 60_000;

/// What the window still owes the daemon, per pad id. A pad is in at most one
/// of `pending` (edited, not sent) and `failed` (sent, refused or lost); it may
/// also be `in_flight` (sent, no answer yet) while newer edits are pending.
#[derive(Debug, Default)]
pub struct SaveQueue {
    /// Latest unsent text and the time of its last edit.
    pending: HashMap<String, (String, u64)>,
    /// Latest text sent and the number of answers still due.
    in_flight: HashMap<String, (String, u32)>,
    /// Text whose save failed; sent again by the next flush or edit.
    failed: HashMap<String, String>,
}

impl SaveQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records the pad's new text; its 800 ms start again.
    pub fn edit(&mut self, pad_id: &str, text: &str, now_ms: u64) {
        self.failed.remove(pad_id);
        self.pending
            .insert(pad_id.to_string(), (text.to_string(), now_ms));
    }

    /// Pads idle for at least 800 ms, now in flight.
    pub fn due(&mut self, now_ms: u64) -> Vec<(String, String)> {
        let ids: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, (_, at))| now_ms.saturating_sub(*at) >= SAVE_DEBOUNCE_MS)
            .map(|(id, _)| id.clone())
            .collect();
        let mut out: Vec<(String, String)> = ids
            .into_iter()
            .filter_map(|id| {
                let (text, _) = self.pending.remove(&id)?;
                Some(self.launch(id, text))
            })
            .collect();
        out.sort();
        out
    }

    /// Everything not yet confirmed, now: pending, failed and unanswered text.
    pub fn flush(&mut self) -> Vec<(String, String)> {
        let mut latest: HashMap<String, String> = self
            .in_flight
            .iter()
            .map(|(id, (text, _))| (id.clone(), text.clone()))
            .collect();
        latest.extend(self.failed.drain());
        latest.extend(self.pending.drain().map(|(id, (text, _))| (id, text)));
        let mut out: Vec<(String, String)> = latest
            .into_iter()
            .map(|(id, text)| self.launch(id, text))
            .collect();
        out.sort();
        out
    }

    fn launch(&mut self, id: String, text: String) -> (String, String) {
        let entry = self
            .in_flight
            .entry(id.clone())
            .or_insert_with(|| (String::new(), 0));
        entry.0 = text.clone();
        entry.1 += 1;
        (id, text)
    }

    /// One answer for the pad's oldest unanswered save, in sending order.
    /// `!ok` keeps the latest sent text for the next flush, unless newer edits
    /// are pending anyway.
    pub fn sent(&mut self, pad_id: &str, ok: bool) {
        let Some((text, count)) = self.in_flight.get_mut(pad_id) else {
            return;
        };
        *count = count.saturating_sub(1);
        let done = *count == 0;
        if !ok && !self.pending.contains_key(pad_id) {
            self.failed.insert(pad_id.to_string(), text.clone());
        }
        if done {
            self.in_flight.remove(pad_id);
            if ok {
                // The newest text sent is on disk; an older failure is moot.
                self.failed.remove(pad_id);
            }
        }
    }

    /// Drops everything owed for a pad that no longer exists (closed).
    pub fn forget(&mut self, pad_id: &str) {
        self.pending.remove(pad_id);
        self.in_flight.remove(pad_id);
        self.failed.remove(pad_id);
    }

    pub fn has_unsaved(&self) -> bool {
        !(self.pending.is_empty() && self.in_flight.is_empty() && self.failed.is_empty())
    }

    /// A pad whose last save failed.
    pub fn has_failed(&self) -> bool {
        !self.failed.is_empty()
    }

    /// When the next pending pad becomes due.
    pub fn next_deadline(&self) -> Option<u64> {
        self.pending
            .values()
            .map(|(_, at)| at + SAVE_DEBOUNCE_MS)
            .min()
    }
}

/// Focus left the window: hide unless pinned or one of our dialogs has it.
pub fn should_hide(pinned: bool, dialog_open: bool, active: bool) -> bool {
    !active && !pinned && !dialog_open
}

/// Suggested file name for "Save as file": "<name> yyyy-MM-dd.txt".
pub fn export_name(pad_name: &str, date: (i32, u32, u32)) -> String {
    let name: String = pad_name
        .chars()
        .map(|c| if c == '/' || c == '\0' { '-' } else { c })
        .collect();
    format!("{name} {:04}-{:02}-{:02}.txt", date.0, date.1, date.2)
}

/// Background alpha for `background-opacity` percent (D23).
pub fn opacity_alpha(percent: u32) -> f64 {
    // In hundredths, so the steps of 5 % are exact (0.925, not 0.92499…).
    (85.0 + 15.0 * f64::from(percent.min(100)) / 100.0) / 100.0
}

/// The tab title: the pad's name, or "Scratchpad <n>" for a pad whose name is
/// empty (an older or hand-edited file).
pub fn tab_title(name: &str, position: usize, template: &str) -> String {
    if name.is_empty() {
        ubikit_core::scratchpad::default_name(template, position as u32 + 1)
    } else {
        name.to_string()
    }
}

/// The smallest replacement turning `old` into `new`, in characters:
/// (start, end in `old`, inserted text). A mark becomes one small undo step.
pub fn changed_span(old: &str, new: &str) -> (usize, usize, String) {
    let a: Vec<char> = old.chars().collect();
    let b: Vec<char> = new.chars().collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let inserted: String = b[prefix..b.len() - suffix].iter().collect();
    (prefix, a.len() - suffix, inserted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_are_saved_once_800_ms_after_the_last_one() {
        let mut q = SaveQueue::new();
        q.edit("a", "1", 0);
        q.edit("a", "12", 300);
        q.edit("a", "123", 600);
        assert!(q.due(1399).is_empty());
        assert_eq!(q.due(1400), vec![("a".to_string(), "123".to_string())]);
        assert_eq!(q.next_deadline(), None);
    }

    #[test]
    fn hiding_flushes_at_once() {
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0);
        q.edit("b", "y", 5);
        let mut sent = q.flush();
        sent.sort();
        assert_eq!(
            sent,
            vec![("a".into(), "x".into()), ("b".into(), "y".into())]
        );
    }

    #[test]
    fn unsent_text_blocks_hiding() {
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0);
        for (id, _) in q.flush() {
            q.sent(&id, false);
        }
        assert!(q.has_unsaved());
    }

    #[test]
    fn failed_flush_keeps_text_for_retry() {
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0);
        q.flush();
        q.sent("a", false);
        assert_eq!(q.flush(), vec![("a".to_string(), "x".to_string())]);
        q.sent("a", true);
        assert!(!q.has_unsaved());
    }

    #[test]
    fn an_answer_for_older_text_does_not_confirm_newer_edits() {
        let mut q = SaveQueue::new();
        q.edit("a", "1", 0);
        assert_eq!(q.due(800).len(), 1);
        q.edit("a", "12", 900);
        q.sent("a", true);
        assert!(q.has_unsaved());
        assert_eq!(q.next_deadline(), Some(1700));
        assert_eq!(q.flush(), vec![("a".to_string(), "12".to_string())]);
        q.sent("a", true);
        assert!(!q.has_unsaved());
    }

    #[test]
    fn flush_resends_unanswered_text_and_waits_for_every_answer() {
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0);
        q.due(800);
        assert_eq!(q.flush(), vec![("a".to_string(), "x".to_string())]);
        q.sent("a", false);
        q.sent("a", true);
        assert!(!q.has_unsaved());
        q.edit("b", "y", 0);
        q.due(800);
        q.flush();
        q.sent("b", true);
        q.sent("b", false);
        assert!(q.has_unsaved() && q.has_failed());
    }

    #[test]
    fn a_new_edit_replaces_failed_text_and_a_closed_pad_is_forgotten() {
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0);
        q.flush();
        q.sent("a", false);
        q.edit("a", "xy", 10);
        assert!(!q.has_failed());
        assert_eq!(q.due(810), vec![("a".to_string(), "xy".to_string())]);
        q.edit("b", "z", 20);
        q.forget("a");
        q.forget("b");
        assert!(!q.has_unsaved());
        assert_eq!(q.next_deadline(), None);
        q.sent("a", true);
        assert!(!q.has_unsaved());
    }

    #[test]
    fn export_names_drop_nul_and_tabs_have_a_fallback_title() {
        assert_eq!(export_name("a\0b", (2026, 12, 31)), "a-b 2026-12-31.txt");
        assert_eq!(tab_title("", 2, "Scratchpad %d"), "Scratchpad 3");
        assert_eq!(tab_title("Notes", 2, "Scratchpad %d"), "Notes");
    }

    #[test]
    fn changed_span_is_the_smallest_replacement() {
        assert_eq!(changed_span("ab", "a**b**"), (1, 2, "**b**".to_string()));
        assert_eq!(
            changed_span("İğ x", "İğ **x**"),
            (3, 4, "**x**".to_string())
        );
        assert_eq!(changed_span("same", "same"), (4, 4, String::new()));
        assert_eq!(changed_span("**x**", "x"), (0, 5, "x".to_string()));
        assert_eq!(changed_span("", "- "), (0, 0, "- ".to_string()));
    }

    #[test]
    fn small_rules() {
        assert!(should_hide(false, false, false));
        assert!(
            !should_hide(true, false, false)
                && !should_hide(false, true, false)
                && !should_hide(false, false, true)
        );
        assert_eq!(
            export_name("Alışveriş", (2026, 10, 28)),
            "Alışveriş 2026-10-28.txt"
        );
        assert_eq!(export_name("a/b", (2026, 1, 2)), "a-b 2026-01-02.txt");
        assert_eq!(
            (
                opacity_alpha(0),
                opacity_alpha(50),
                opacity_alpha(100),
                opacity_alpha(150)
            ),
            (0.85, 0.925, 1.0, 1.0)
        );
    }
}

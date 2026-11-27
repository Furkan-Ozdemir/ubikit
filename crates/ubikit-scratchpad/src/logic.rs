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

    /// The queue owes the daemon text for this pad.
    pub fn owes(&self, pad_id: &str) -> bool {
        self.pending.contains_key(pad_id)
            || self.in_flight.contains_key(pad_id)
            || self.failed.contains_key(pad_id)
    }

    /// Drops everything owed for a pad that no longer exists (closed).
    pub fn forget(&mut self, pad_id: &str) {
        self.pending.remove(pad_id);
        self.in_flight.remove(pad_id);
        self.failed.remove(pad_id);
    }

    /// The user chose to lose everything unsent (a stranded window, §18).
    pub fn discard(&mut self) {
        self.pending.clear();
        self.in_flight.clear();
        self.failed.clear();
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

/// What the band over the pads shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    Hidden,
    /// One message (a failed save, a refused action, `save_error`).
    Message,
    /// The notes file became unreadable while this window holds unsent text
    /// (§18): the text stays, with the recovery actions.
    Stranded,
    /// The file is fine but some text has no pad to go to (12 are full).
    NoRoom,
    /// The daemon could not write because pads.json changed outside Ubikit
    /// (R3): "Try again" reads the file and merges this window's text in.
    Conflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandAction {
    TryAgain,
    OpenFolder,
    SetAside,
    CopyAll,
}

impl Band {
    pub fn actions(self) -> &'static [BandAction] {
        use BandAction::*;
        match self {
            Band::Stranded => &[TryAgain, OpenFolder, SetAside, CopyAll],
            Band::NoRoom | Band::Conflict => &[TryAgain, CopyAll],
            Band::Hidden | Band::Message => &[],
        }
    }

    /// The window holds text the daemon cannot take: closing asks first.
    pub fn holds_text(self) -> bool {
        matches!(self, Band::Stranded | Band::NoRoom)
    }
}

/// `ready`: pads are shown; `writable`: the daemon can store them;
/// `unsaved`: the queue owes it text; `window_only`: a pad the document lacks
/// holds text; `message`: a notice or `save_error`; `conflict`: the daemon's
/// `save_error` is a file changed outside Ubikit.
pub fn band(
    ready: bool,
    writable: bool,
    unsaved: bool,
    window_only: bool,
    message: bool,
    conflict: bool,
) -> Band {
    if !ready {
        Band::Hidden
    } else if !writable && (unsaved || window_only) {
        Band::Stranded
    } else if window_only {
        Band::NoRoom
    } else if conflict {
        Band::Conflict
    } else if message {
        Band::Message
    } else {
        Band::Hidden
    }
}

/// The sender an `Unwritten` mark is kept for. A `conflict` state's text is
/// held as from an unknown process: "Try again" makes the daemon drop its
/// memory and read the changed file, so its later `save_error: false` says
/// nothing about this window's text; only a merge clears the mark (R3).
pub fn mark_sender(sender: Option<&str>, conflict: bool) -> Option<&str> {
    if conflict {
        None
    } else {
        sender
    }
}

/// One pad of the window when a document arrives (§18 merge rule).
#[derive(Clone, Debug)]
pub struct WindowPad<'a> {
    pub id: &'a str,
    /// The tab title (the name, or its fallback).
    pub title: &'a str,
    /// What the editor shows now.
    pub text: &'a str,
    /// The pad's text as this window last knew it on disk (`None`: never).
    pub base: Option<&'a str>,
    /// The save queue owes the daemon text for this pad.
    pub unsent: bool,
}

/// What becomes of one window pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadAction {
    /// The editor shows the file's text (a conflicting unsent text goes to a copy pad).
    FileWins,
    /// The file is what this window last saw: the unsent text continues it.
    KeepWindow,
    /// The document lacks it: it goes into a new (or reused empty) pad.
    Recreate,
    /// The document lacks it and it holds nothing: it goes.
    Drop,
}

/// Text that needs a pad of its own in the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPad {
    /// Index of the window pad it comes from.
    pub from: usize,
    pub name: String,
    pub text: String,
    /// An empty document pad the window does not show, used instead of `create`.
    pub reuse: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merge {
    /// One per window pad, in order.
    pub actions: Vec<PadAction>,
    /// Pads to fill, in window order.
    pub new_pads: Vec<NewPad>,
    /// Text without room (12 pads): it stays in the window only.
    pub no_room: Vec<NewPad>,
}

/// The coordinator's merge rule (spec §18, 2026-11-27): file text is never
/// overwritten except by the user's own edit after the merge. `file` is the
/// document's (id, text) in order; `copy_name` names a conflict copy.
pub fn merge(
    file: &[(&str, &str)],
    window: &[WindowPad],
    max_pads: usize,
    copy_name: &dyn Fn(&str) -> String,
) -> Merge {
    let mut reusable: Vec<String> = file
        .iter()
        .filter(|(id, text)| text.is_empty() && !window.iter().any(|w| w.id == *id))
        .map(|(id, _)| id.to_string())
        .rev()
        .collect();
    let mut room = max_pads.saturating_sub(file.len());
    let mut m = Merge {
        actions: Vec::new(),
        new_pads: Vec::new(),
        no_room: Vec::new(),
    };
    for (i, w) in window.iter().enumerate() {
        let wanted = match file.iter().find(|(id, _)| *id == w.id) {
            Some((_, file_text)) => {
                if !w.unsent || w.text == *file_text {
                    m.actions.push(PadAction::FileWins);
                    None
                } else if w.base == Some(*file_text) {
                    m.actions.push(PadAction::KeepWindow);
                    None
                } else {
                    m.actions.push(PadAction::FileWins);
                    Some(copy_name(w.title))
                }
            }
            None if w.text.is_empty() && !w.unsent => {
                m.actions.push(PadAction::Drop);
                None
            }
            None => {
                m.actions.push(PadAction::Recreate);
                Some(w.title.to_string())
            }
        };
        let Some(name) = wanted else { continue };
        let mut pad = NewPad {
            from: i,
            name,
            text: w.text.to_string(),
            reuse: reusable.pop(),
        };
        if pad.reuse.is_some() {
            m.new_pads.push(pad);
        } else if room > 0 {
            room -= 1;
            m.new_pads.push(pad);
        } else {
            pad.reuse = None;
            m.no_room.push(pad);
        }
    }
    m
}

/// One step of hiding the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HideStep {
    /// Send everything unsent, then decide with `after_flush`.
    Flush,
    /// Keep the window (the band says why).
    Stay,
    /// Ask "Unsaved notes will be lost." first; hide only on `discard_confirmed`.
    AskDiscard,
    /// Typed meanwhile: flush again.
    Again,
    Hide,
}

/// A hide was asked for; `explicit` is the user's or the daemon's request,
/// not a focus change. A window holding text it cannot store never hides
/// without confirmation.
pub fn hide_request(holds_text: bool, explicit: bool) -> HideStep {
    match (holds_text, explicit) {
        (true, true) => HideStep::AskDiscard,
        (true, false) => HideStep::Stay,
        (false, _) => HideStep::Flush,
    }
}

/// After every answer to the flush: `refocused` is a focus-loss hide whose
/// window got the focus back meanwhile.
pub fn after_flush(all_ok: bool, unsaved: bool, refocused: bool) -> HideStep {
    if !all_ok || refocused {
        HideStep::Stay
    } else if unsaved {
        HideStep::Again
    } else {
        HideStep::Hide
    }
}

/// ubikitd's Restart and Quit (spec §27, §28) ask the app to leave; unlike
/// SIGTERM (logout, §21) it leaves only when disk has everything it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitStep {
    /// Stay, show the window and its band (or "Unsaved notes will be
    /// lost."); ubikitd then gives up and keeps running.
    Refuse,
    /// Send what is queued first, then decide with `after_quit_saves`.
    Save,
    Leave,
}

/// `window_only`: pads that exist only in the window; `unwritten`: the
/// daemon accepted text it could not write; `holds_text`: the stranded band.
pub fn quit_step(window_only: bool, unwritten: bool, holds_text: bool, queued: bool) -> QuitStep {
    if window_only || unwritten || holds_text {
        QuitStep::Refuse
    } else if queued {
        QuitStep::Save
    } else {
        QuitStep::Leave
    }
}

/// The `save` arguments; `sync` (only on the quit path) asks the daemon to
/// write before it answers, so a failed write refuses the quit (§27/§28).
pub fn save_args(id: &str, text: &str, sync: bool) -> serde_json::Value {
    let mut args = serde_json::json!({"id": id, "text": text});
    if sync {
        args["sync"] = serde_json::Value::Bool(true);
    }
    args
}

pub fn after_quit_saves(all_ok: bool, unsaved: bool, unwritten: bool) -> QuitStep {
    if all_ok && !unsaved && !unwritten {
        QuitStep::Leave
    } else {
        QuitStep::Refuse
    }
}

/// The response of the "Unsaved notes will be lost." dialog that hides.
pub fn discard_confirmed(response: &str) -> bool {
    response == "close"
}

/// Text ubikitd accepted but could not write (`save_error`, spec §18): the
/// window holds it until a merge has dealt with it or the same daemon process
/// reports a good write. `sender` is the unique bus name of the state signal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unwritten {
    /// Set: the process that reported it (`None`: unknown).
    by: Option<Option<String>>,
    /// "Close anyway" gave up the text that process could not write: until
    /// a new edit (or a merge resending window text), its continuing
    /// `save_error` no longer marks the window, so Quit and Restart pass
    /// (spec §28). `Some(None)`: the process was unknown.
    consent: Option<Option<String>>,
}

impl Unwritten {
    /// A new state. True when the flag was just set: every pad's merge base
    /// must be forgotten, since disk may not hold it.
    ///
    /// Only the process that reported the failure can clear the mark, with a
    /// `save_error: false` state of its *running* feature: then its memory,
    /// which holds the text, is on disk. The sender is forgotten (and the
    /// mark then outlives every state, until a merge or "Close anyway") when
    /// - the feature stops (a "stopped" or "error" state carries a save error
    ///   only when its final write failed): the memory copy is dropped, and a
    ///   later start reads the older file and reports `save_error: false`
    ///   from the very same process;
    /// - a second process (or an unknown sender) fails too: its later good
    ///   write says nothing about the first process's text.
    pub fn on_state_of(&mut self, save_error: bool, running: bool, sender: Option<&str>) -> bool {
        if self.by.is_none() && self.consented(sender) {
            if !save_error || !running {
                // Written after all, or the memory copy is gone: nothing is left to give up.
                self.consent = None;
            }
            return false;
        }
        let same = matches!(&self.by, Some(Some(by)) if Some(by.as_str()) == sender);
        let newly = save_error && self.by.is_none();
        if save_error {
            if newly {
                self.by = Some(sender.map(str::to_string));
            } else if !same {
                self.by = Some(None);
            }
        } else if running && same {
            self.by = None;
        }
        if !running && self.by.is_some() {
            self.by = Some(None);
        }
        newly
    }

    pub fn active(&self) -> bool {
        self.by.is_some()
    }

    /// A merge has kept the window's text (as copies where the file differs).
    /// It sends that text again, so a later failure counts again.
    pub fn merged(&mut self) {
        self.by = None;
        self.consent = None;
    }

    /// `merged`, unless the mark changed since `planned` (the merge's
    /// snapshot when it computed its plan): a failure reported while the
    /// merge awaited its `create`/`rename` calls is not text it dealt with.
    pub fn merged_unless_changed(&mut self, planned: &Unwritten) {
        if self.by == planned.by {
            self.merged();
        }
    }

    /// "Close anyway" (the user gives up what disk lacks now).
    pub fn discard(&mut self) {
        if let Some(by) = self.by.take() {
            self.consent = Some(by);
        }
    }

    /// The user changed the pads: new text deserves the mark again.
    pub fn edited(&mut self) {
        self.consent = None;
    }

    fn consented(&self, sender: Option<&str>) -> bool {
        match &self.consent {
            Some(None) => true,
            Some(Some(by)) => Some(by.as_str()) == sender,
            None => false,
        }
    }

    /// The window took the daemon's document whole while it showed no text of
    /// its own (first load, or shown again after a hide). What it shows now
    /// is that process's memory, so the mark follows that process's
    /// `save_error`: its good write will clear it; its absence means the
    /// text the mark protected is already gone.
    pub fn populated(&mut self, save_error: bool, sender: Option<&str>) {
        if save_error && self.consented(sender) {
            // That memory is the text "Close anyway" gave up.
            self.by = None;
            return;
        }
        self.consent = None;
        self.by = save_error.then(|| sender.map(str::to_string));
    }
}

/// Focus left the window: hide unless pinned, one of our dialogs has it, or
/// the compositor is moving or resizing the window (`grabbed`).
pub fn should_hide(pinned: bool, dialog_open: bool, grabbed: bool, active: bool) -> bool {
    !active && !pinned && !dialog_open && !grabbed
}

/// What a focus or grab change does to the hide-on-focus-loss wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settle {
    /// Start (or restart) the wait; `FocusHold::should_hide` decides at its end.
    Start,
    /// Drop a running wait.
    Cancel,
    /// Leave the wait as it is.
    Keep,
}

/// Holds the hide while the compositor's move or resize grab lasts. On
/// Wayland the grab takes the keyboard focus away exactly as a click outside
/// would, and the window cannot tell the two apart; the extension sees the
/// grab and reports it through the daemon state (`grabbed`, §10.2).
#[derive(Debug, Default)]
pub struct FocusHold {
    grabbed: bool,
}

impl FocusHold {
    /// `is-active` changed. The focus coming back means the compositor's
    /// grab is over (it keeps the focus for the whole grab), so a hold whose
    /// release never arrived cannot stop a later click outside.
    pub fn focus_changed(&mut self, active: bool) -> Settle {
        if active {
            self.grabbed = false;
            Settle::Cancel
        } else if self.grabbed {
            Settle::Cancel
        } else {
            Settle::Start
        }
    }

    /// The state's `grabbed` arrived; `active` is the window's focus now.
    /// A grab that ends while the focus is still away gets the usual wait,
    /// so a focus that comes back a moment later still keeps the window.
    pub fn grab_changed(&mut self, grabbed: bool, active: bool) -> Settle {
        let was = std::mem::replace(&mut self.grabbed, grabbed);
        match (was, grabbed) {
            (false, true) => Settle::Cancel,
            (true, false) if !active => Settle::Start,
            _ => Settle::Keep,
        }
    }

    /// The wait ended.
    pub fn should_hide(&self, pinned: bool, dialog_open: bool, active: bool) -> bool {
        should_hide(pinned, dialog_open, self.grabbed, active)
    }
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
mod quit_tests {
    use super::*;

    #[test]
    fn quit_refuses_while_the_window_holds_text_disk_lacks() {
        assert_eq!(quit_step(false, false, false, false), QuitStep::Leave);
        assert_eq!(quit_step(false, false, false, true), QuitStep::Save);
        // Window-only pads, writes that fail, the stranded band.
        assert_eq!(quit_step(true, false, false, false), QuitStep::Refuse);
        assert_eq!(quit_step(false, true, false, true), QuitStep::Refuse);
        assert_eq!(quit_step(false, false, true, false), QuitStep::Refuse);
    }

    fn quit_of(u: &Unwritten) -> QuitStep {
        quit_step(false, u.active(), false, false)
    }

    #[test]
    fn close_anyway_lets_the_next_quit_through_while_writes_keep_failing() {
        let mut u = Unwritten::default();
        u.on_state_of(true, true, Some(":1.5"));
        assert_eq!(quit_of(&u), QuitStep::Refuse);
        u.discard();
        // The same daemon still reports its error (hide, report_visible).
        assert!(!u.on_state_of(true, true, Some(":1.5")));
        assert_eq!(quit_of(&u), QuitStep::Leave);
        // Shown again: it shows that daemon's memory, the text given up.
        u.populated(true, Some(":1.5"));
        assert_eq!(quit_of(&u), QuitStep::Leave);
    }

    #[test]
    fn a_new_edit_after_close_anyway_is_protected_again() {
        let mut u = Unwritten::default();
        u.on_state_of(true, true, Some(":1.5"));
        u.discard();
        u.edited();
        assert!(u.on_state_of(true, true, Some(":1.5")));
        assert_eq!(quit_of(&u), QuitStep::Refuse);

        // A merge resends window text: a failure after it counts again.
        let mut u = Unwritten::default();
        u.on_state_of(true, true, Some(":1.5"));
        u.discard();
        u.merged();
        u.on_state_of(true, true, Some(":1.5"));
        assert_eq!(quit_of(&u), QuitStep::Refuse);

        // Another daemon process failing is not what the user gave up.
        let mut u = Unwritten::default();
        u.on_state_of(true, true, Some(":1.5"));
        u.discard();
        u.on_state_of(true, true, Some(":1.9"));
        assert_eq!(quit_of(&u), QuitStep::Refuse);
    }

    #[test]
    fn close_anyway_without_a_write_failure_records_nothing() {
        let mut u = Unwritten::default();
        u.discard();
        assert!(u.on_state_of(true, true, Some(":1.5")));
        assert!(u.active());
    }

    #[test]
    fn quit_leaves_only_after_every_save_landed() {
        assert_eq!(after_quit_saves(true, false, false), QuitStep::Leave);
        assert_eq!(after_quit_saves(false, false, false), QuitStep::Refuse);
        // Typed while saving, or the daemon only accepted the text.
        assert_eq!(after_quit_saves(true, true, false), QuitStep::Refuse);
        assert_eq!(after_quit_saves(true, false, true), QuitStep::Refuse);
    }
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
    fn a_broken_file_with_unsent_text_strands_the_window_with_actions() {
        // ready, writable, unsaved, window-only text, message
        assert_eq!(band(true, false, true, false, true, false), Band::Stranded);
        assert_eq!(band(true, false, false, true, false, false), Band::Stranded);
        assert_eq!(band(true, false, false, false, true, false), Band::Message);
        assert_eq!(band(true, true, true, false, true, false), Band::Message);
        assert_eq!(band(true, true, true, false, false, false), Band::Hidden);
        assert_eq!(band(false, false, true, true, false, false), Band::Hidden);
        assert_eq!(band(true, true, false, true, true, false), Band::NoRoom);
        use BandAction::*;
        assert_eq!(
            Band::Stranded.actions(),
            &[TryAgain, OpenFolder, SetAside, CopyAll]
        );
        assert_eq!(Band::NoRoom.actions(), &[TryAgain, CopyAll]);
        assert!(Band::Message.actions().is_empty() && Band::Hidden.actions().is_empty());
        assert!(Band::Stranded.holds_text() && Band::NoRoom.holds_text());
        assert!(!Band::Message.holds_text() && !Band::Hidden.holds_text());
    }

    fn wp<'a>(id: &'a str, text: &'a str, base: Option<&'a str>, unsent: bool) -> WindowPad<'a> {
        WindowPad {
            id,
            title: "N",
            text,
            base,
            unsent,
        }
    }

    fn copy(name: &str) -> String {
        format!("{name} (unsaved copy)")
    }

    #[test]
    fn the_file_wins_where_the_window_owes_nothing() {
        let m = merge(
            &[("a", "repaired")],
            &[wp("a", "old", Some("old"), false)],
            12,
            &copy,
        );
        assert_eq!(m.actions, vec![PadAction::FileWins]);
        assert!(m.new_pads.is_empty() && m.no_room.is_empty());
    }

    #[test]
    fn unsent_text_over_a_changed_file_moves_to_a_copy_pad() {
        let m = merge(
            &[("a", "repaired")],
            &[wp("a", "mine", Some("old"), true)],
            12,
            &copy,
        );
        assert_eq!(m.actions, vec![PadAction::FileWins]);
        assert_eq!(
            m.new_pads,
            vec![NewPad {
                from: 0,
                name: "N (unsaved copy)".into(),
                text: "mine".into(),
                reuse: None
            }]
        );
    }

    #[test]
    fn identical_text_or_an_unchanged_file_makes_no_copy() {
        let m = merge(
            &[("a", "same")],
            &[wp("a", "same", Some("old"), true)],
            12,
            &copy,
        );
        assert_eq!(
            (m.actions, m.new_pads.len()),
            (vec![PadAction::FileWins], 0)
        );
        // The file is what this window last saw: the unsent text continues it.
        let m = merge(
            &[("a", "old")],
            &[wp("a", "old and more", Some("old"), true)],
            12,
            &copy,
        );
        assert_eq!(
            (m.actions, m.new_pads.len()),
            (vec![PadAction::KeepWindow], 0)
        );
    }

    #[test]
    fn a_window_only_pad_is_recreated_into_an_empty_file_pad_first() {
        let file = [("fresh", ""), ("b", "theirs")];
        let window = [
            wp("x", "one", Some("one"), false),
            wp("y", "two", None, true),
            wp("z", "", Some(""), false),
        ];
        let m = merge(&file, &window, 12, &copy);
        assert_eq!(
            m.actions,
            vec![PadAction::Recreate, PadAction::Recreate, PadAction::Drop]
        );
        assert_eq!(m.new_pads[0].reuse.as_deref(), Some("fresh"));
        assert_eq!(
            (m.new_pads[1].reuse.clone(), m.new_pads[1].text.as_str()),
            (None, "two")
        );
        assert_eq!(m.new_pads[0].name, "N");
    }

    #[test]
    fn without_room_the_text_stays_in_the_window() {
        let file: Vec<(String, String)> = (0..12)
            .map(|i| (format!("f{i}"), "t".to_string()))
            .collect();
        let file: Vec<(&str, &str)> = file.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let m = merge(
            &file,
            &[
                wp("f0", "mine", Some("old"), true),
                wp("w", "solo", None, true),
            ],
            12,
            &copy,
        );
        assert_eq!(m.actions, vec![PadAction::FileWins, PadAction::Recreate]);
        assert!(m.new_pads.is_empty());
        assert_eq!(
            m.no_room
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>(),
            ["mine", "solo"]
        );
        let file = [("a", "x")];
        let m = merge(&file, &[wp("a", "mine", Some("old"), true)], 2, &copy);
        assert_eq!((m.new_pads.len(), m.no_room.len()), (1, 0));
    }

    #[test]
    fn a_stranded_window_closes_only_after_the_user_confirms() {
        assert_eq!(hide_request(true, true), HideStep::AskDiscard);
        assert_eq!(hide_request(true, false), HideStep::Stay);
        assert_eq!(hide_request(false, true), HideStep::Flush);
        assert_eq!(hide_request(false, false), HideStep::Flush);
        assert!(discard_confirmed("close"));
        for other in ["copy", "cancel", ""] {
            assert!(!discard_confirmed(other));
        }
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0);
        q.flush();
        q.sent("a", false);
        q.discard();
        assert!(!q.has_unsaved());
        assert!(q.flush().is_empty());
    }

    #[test]
    fn after_the_flush_the_window_hides_only_when_everything_landed() {
        // all_ok, unsaved, refocused
        assert_eq!(after_flush(true, false, false), HideStep::Hide);
        assert_eq!(after_flush(false, true, false), HideStep::Stay);
        assert_eq!(after_flush(true, true, false), HideStep::Again);
        assert_eq!(after_flush(true, false, true), HideStep::Stay);
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0);
        assert!(!q.flush().is_empty());
        q.sent("a", false);
        assert_eq!(after_flush(false, q.has_unsaved(), false), HideStep::Stay);
    }

    #[test]
    fn text_the_daemon_could_not_write_survives_an_older_file() {
        // `base` was forgotten when save_error showed up; the text counts as unsent.
        let m = merge(
            &[("a", "older")],
            &[wp("a", "accepted", None, true)],
            12,
            &copy,
        );
        assert_eq!(m.actions, vec![PadAction::FileWins]);
        assert_eq!(m.new_pads.len(), 1);
        assert_eq!(m.new_pads[0].text, "accepted");
    }

    #[test]
    fn unwritten_text_is_remembered_until_merged_or_written_by_the_same_process() {
        let mut u = Unwritten::default();
        assert!(!u.active());
        assert!(
            u.on_state_of(true, true, Some(":1.5")),
            "set now: forget every base"
        );
        assert!(!u.on_state_of(true, true, Some(":1.5")), "already set");
        // A restarted ubikitd says nothing about the old text.
        assert!(!u.on_state_of(false, true, Some(":1.9")) && u.active());
        assert!(!u.on_state_of(false, true, None) && u.active());
        // The same process wrote the document after all.
        u.on_state_of(false, true, Some(":1.5"));
        assert!(!u.active());
        u.on_state_of(true, true, None);
        u.on_state_of(false, true, None);
        assert!(u.active(), "an unknown sender never clears it");
        u.merged();
        assert!(!u.active());
    }

    #[test]
    fn a_feature_restart_inside_the_same_process_keeps_the_mark() {
        // The feature is turned off and on again (or reinstalled): stop()
        // drops the memory copy, start() reads the older file, and both
        // states come from the same process.
        let mut u = Unwritten::default();
        u.on_state_of(true, true, Some(":1.5"));
        assert!(!u.on_state_of(false, false, Some(":1.5")) && u.active());
        assert!(
            !u.on_state_of(false, true, Some(":1.5")) && u.active(),
            "running again with save_error false proves nothing about the old text"
        );
        // Not even a later good write of this process clears it: only a merge.
        u.on_state_of(true, true, Some(":1.5"));
        u.on_state_of(false, true, Some(":1.5"));
        assert!(u.active());
        u.merged();
        assert!(!u.active());
        // Any non-running state ("stopped", "error") forgets the sender.
        u.on_state_of(true, true, Some(":1.5"));
        u.on_state_of(false, false, None);
        u.on_state_of(false, true, Some(":1.5"));
        assert!(u.active());
    }

    #[test]
    fn a_failure_from_another_process_does_not_take_over_the_mark() {
        // The first process's text is still unwritten when a second process
        // fails and then succeeds: neither process may clear the mark.
        let mut u = Unwritten::default();
        u.on_state_of(true, true, Some(":1.5"));
        assert!(!u.on_state_of(true, true, Some(":1.9")), "already set");
        u.on_state_of(false, true, Some(":1.5"));
        assert!(u.active());
        u.on_state_of(false, true, Some(":1.9"));
        assert!(u.active(), "the second process wrote only its own text");
        // A failure from an unknown sender forgets the sender too.
        u.merged();
        u.on_state_of(true, true, Some(":1.5"));
        u.on_state_of(true, true, None);
        u.on_state_of(false, true, Some(":1.5"));
        assert!(u.active());
        // An unknown sender stays unknown when a known one fails later.
        u.merged();
        u.on_state_of(true, true, None);
        u.on_state_of(true, true, Some(":1.5"));
        u.on_state_of(false, true, Some(":1.5"));
        assert!(u.active());
    }

    #[test]
    fn a_merge_after_a_feature_restart_copies_the_unwritten_text() {
        // The window wiring: `unsent = owes || unwritten.active()`.
        let mut u = Unwritten::default();
        u.on_state_of(true, true, Some(":1.5"));
        u.on_state_of(false, false, Some(":1.5"));
        u.on_state_of(false, true, Some(":1.5"));
        let owes = false;
        let m = merge(
            &[("a", "older")],
            &[wp("a", "accepted", None, owes || u.active())],
            12,
            &copy,
        );
        assert_eq!(m.actions, vec![PadAction::FileWins]);
        assert_eq!(
            m.new_pads.len(),
            1,
            "an \"(unsaved copy)\" pad, not a plain FileWins"
        );
        assert_eq!(m.new_pads[0].text, "accepted");
        assert_eq!(m.new_pads[0].name, copy("N"));
        u.merged();
        assert!(!u.active());
    }

    #[test]
    fn a_changed_file_shows_the_conflict_band_with_try_again() {
        // R3: the daemon could not write because pads.json changed outside
        // Ubikit; the band offers the merge (Try again) and Copy all.
        assert_eq!(band(true, true, true, false, true, true), Band::Conflict);
        assert_eq!(
            Band::Conflict.actions(),
            &[BandAction::TryAgain, BandAction::CopyAll]
        );
        // Not over an unreadable file (stranded) or a full window (no room).
        assert_eq!(band(true, false, true, false, true, true), Band::Stranded);
        assert_eq!(band(true, true, false, true, true, true), Band::NoRoom);
        assert_eq!(band(false, true, true, false, true, true), Band::Hidden);
    }

    #[test]
    fn a_conflict_mark_is_cleared_only_by_a_merge() {
        // The daemon drops its memory when "Try again" reads the changed
        // file, so its later `save_error: false` says nothing about the text
        // this window holds: the mark is held as from an unknown process.
        assert_eq!(mark_sender(Some(":1.5"), false), Some(":1.5"));
        assert_eq!(mark_sender(Some(":1.5"), true), None);
        let mut u = Unwritten::default();
        u.on_state_of(true, true, mark_sender(Some(":1.5"), true));
        u.on_state_of(false, true, mark_sender(Some(":1.5"), false));
        assert!(u.active(), "the same process's good state after the reload");
        u.merged();
        assert!(!u.active());
        // Shown from hidden while the conflict stands: the same rule.
        u.populated(true, mark_sender(Some(":1.5"), true));
        u.on_state_of(false, true, Some(":1.5"));
        assert!(u.active());
    }

    #[test]
    fn only_the_quit_path_asks_for_a_synchronous_write() {
        assert_eq!(
            save_args("a", "t", false),
            serde_json::json!({"id": "a", "text": "t"})
        );
        assert_eq!(
            save_args("a", "t", true),
            serde_json::json!({"id": "a", "text": "t", "sync": true})
        );
    }

    #[test]
    fn a_mark_set_while_the_merge_awaited_its_calls_survives_the_merge() {
        // The merge snapshots the mark when it plans; a `save_error` that
        // arrives during its `create`/`rename` awaits is not what it dealt with.
        let planned = Unwritten::default();
        let mut u = planned.clone();
        u.on_state_of(true, true, Some(":1.5"));
        u.merged_unless_changed(&planned);
        assert!(u.active(), "a mark set during the merge is kept");
        // Unchanged since the plan: the merge clears it as before.
        let planned = u.clone();
        u.merged_unless_changed(&planned);
        assert!(!u.active());
        // Cleared meanwhile by the same process: nothing to clear, and no
        // consent is lost either way.
        let mut u = Unwritten::default();
        u.on_state_of(true, true, Some(":1.5"));
        let planned = u.clone();
        u.on_state_of(false, true, Some(":1.5"));
        u.merged_unless_changed(&planned);
        assert!(!u.active());
    }

    #[test]
    fn a_window_that_shows_the_daemons_document_anew_follows_its_save_error() {
        // The window held no text of its own when it took the document
        // (first load, or shown again after a hide): the mark means
        // something only if the current process still reports the error.
        let mut u = Unwritten::default();
        u.on_state_of(true, true, Some(":1.5"));
        u.on_state_of(false, false, Some(":1.5"));
        u.populated(false, Some(":1.9"));
        assert!(!u.active(), "the text is gone with the old process");
        u.on_state_of(true, true, Some(":1.5"));
        u.on_state_of(false, false, Some(":1.5"));
        u.populated(true, Some(":1.5"));
        assert!(u.active());
        // The current process is the one that may clear it now.
        u.on_state_of(false, true, Some(":1.5"));
        assert!(!u.active());
        u.populated(true, None);
        u.on_state_of(false, true, Some(":1.5"));
        assert!(u.active(), "an unknown sender never clears it");
    }

    #[test]
    fn a_move_or_resize_grab_never_counts_as_outside() {
        let mut h = FocusHold::default();
        // No grab: focus loss starts the settle wait, and the wait hides.
        assert_eq!(h.focus_changed(false), Settle::Start);
        assert_eq!(h.focus_changed(true), Settle::Cancel);
        assert!(h.should_hide(false, false, false));
        // The compositor took the focus for its grab: hold.
        assert_eq!(h.grab_changed(true, false), Settle::Cancel);
        assert_eq!(h.focus_changed(false), Settle::Cancel);
        assert!(!h.should_hide(false, false, false));
        assert_eq!(h.grab_changed(true, false), Settle::Keep);
        // The grab ended and the focus came back: nothing to do.
        assert_eq!(h.grab_changed(false, true), Settle::Keep);
        // Grab, then its end while the focus is still away: the usual wait, then hide.
        assert_eq!(h.grab_changed(true, false), Settle::Cancel);
        assert_eq!(h.grab_changed(false, false), Settle::Start);
        assert!(h.should_hide(false, false, false));
        // Pin and dialogs still hold, and the focus coming back cancels.
        assert!(!h.should_hide(true, false, false) && !h.should_hide(false, true, false));
        assert!(!h.should_hide(false, false, true));
        // A release that never arrives: the focus coming back ends the hold,
        // so the next focus loss hides as usual.
        assert_eq!(h.grab_changed(true, false), Settle::Cancel);
        assert_eq!(h.focus_changed(true), Settle::Cancel);
        assert_eq!(h.focus_changed(false), Settle::Start);
        assert!(h.should_hide(false, false, false));
        assert_eq!(h.grab_changed(false, true), Settle::Keep);
    }

    #[test]
    fn small_rules() {
        assert!(should_hide(false, false, false, false));
        assert!(
            !should_hide(true, false, false, false)
                && !should_hide(false, true, false, false)
                && !should_hide(false, false, true, false)
                && !should_hide(false, false, false, true)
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

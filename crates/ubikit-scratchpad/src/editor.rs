// SPDX-License-Identifier: GPL-3.0-or-later
//! One pad's editor and its find (spec §10.3, §10.4): GtkSourceView with a
//! case-insensitive `SearchContext` by default (B1), or a plain `GtkTextView`
//! with `forward_search`/`backward_search` and a match tag without it.

use gettextrs::gettext;
use gtk::prelude::*;
#[cfg(feature = "sourceview")]
use sourceview5::prelude::*;

/// Where a find starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Find {
    /// The search text changed: the match at or after the selection start.
    Here,
    Next,
    Previous,
}

pub struct Editor {
    root: gtk::Overlay,
    view: gtk::TextView,
    buffer: gtk::TextBuffer,
    #[cfg(feature = "sourceview")]
    search: sourceview5::SearchContext,
    #[cfg(not(feature = "sourceview"))]
    needle: std::cell::RefCell<String>,
    #[cfg(not(feature = "sourceview"))]
    tag: gtk::TextTag,
}

#[cfg(feature = "sourceview")]
fn new_view() -> (gtk::TextView, gtk::TextBuffer, sourceview5::SearchContext) {
    let buffer = sourceview5::Buffer::new(None);
    buffer.set_highlight_syntax(false);
    buffer.set_highlight_matching_brackets(false);
    let settings = sourceview5::SearchSettings::new();
    settings.set_case_sensitive(false);
    settings.set_wrap_around(true);
    let search = sourceview5::SearchContext::new(&buffer, Some(&settings));
    search.set_highlight(true);
    follow_style(&buffer);
    let view = sourceview5::View::with_buffer(&buffer);
    (view.upcast(), buffer.upcast(), search)
}

/// GtkSourceView paints with its own colour scheme: keep it on the light or
/// dark one the window uses, or dark text lands on a dark window. The
/// classic pair keeps full-contrast text (the Adwaita pair greys it).
#[cfg(feature = "sourceview")]
fn follow_style(buffer: &sourceview5::Buffer) {
    fn apply(buffer: &sourceview5::Buffer, dark: bool) {
        let name = if dark { "classic-dark" } else { "classic" };
        let scheme = sourceview5::StyleSchemeManager::default().scheme(name);
        buffer.set_style_scheme(scheme.as_ref());
    }
    let manager = adw::StyleManager::default();
    apply(buffer, manager.is_dark());
    let weak = buffer.downgrade();
    let id = manager.connect_dark_notify(move |m| {
        if let Some(buffer) = weak.upgrade() {
            apply(&buffer, m.is_dark());
        }
    });
    // The style manager lives for the process; the buffer does not.
    let manager = manager.downgrade();
    let id = std::cell::Cell::new(Some(id));
    buffer.add_weak_ref_notify_local(move || {
        if let (Some(m), Some(id)) = (manager.upgrade(), id.take()) {
            m.disconnect(id);
        }
    });
}

#[cfg(not(feature = "sourceview"))]
fn new_view() -> (gtk::TextView, gtk::TextBuffer) {
    let buffer = gtk::TextBuffer::new(None);
    let view = gtk::TextView::with_buffer(&buffer);
    (view, buffer)
}

impl Editor {
    pub fn new() -> Editor {
        #[cfg(feature = "sourceview")]
        let (view, buffer, search) = new_view();
        #[cfg(not(feature = "sourceview"))]
        let (view, buffer) = new_view();
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        view.set_left_margin(12);
        view.set_right_margin(12);
        view.set_top_margin(8);
        view.set_bottom_margin(8);
        view.add_css_class("ubikit-scratchpad-text");
        buffer.set_enable_undo(true);

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .child(&view)
            .build();
        // GTK 4.14 text views have no placeholder of their own.
        let placeholder = gtk::Label::builder()
            .label(gettext("Type anything. It saves by itself."))
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(12)
            .margin_top(8)
            .wrap(true)
            .can_target(false)
            .css_classes(["dim-label", "ubikit-scratchpad-text"])
            .build();
        let root = gtk::Overlay::builder().child(&scroller).build();
        root.add_overlay(&placeholder);
        let weak = placeholder.downgrade();
        buffer.connect_changed(move |b| {
            if let Some(label) = weak.upgrade() {
                label.set_visible(b.char_count() == 0);
            }
        });

        #[cfg(not(feature = "sourceview"))]
        let tag = buffer
            .create_tag(
                Some("ubikit-match"),
                &[("background", &"#f6d32d"), ("foreground", &"#000000")],
            )
            .expect("a new buffer has no tag of this name");
        Editor {
            root,
            view,
            buffer,
            #[cfg(feature = "sourceview")]
            search,
            #[cfg(not(feature = "sourceview"))]
            needle: std::cell::RefCell::new(String::new()),
            #[cfg(not(feature = "sourceview"))]
            tag,
        }
    }

    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    pub fn view(&self) -> &gtk::TextView {
        &self.view
    }

    pub fn buffer(&self) -> &gtk::TextBuffer {
        &self.buffer
    }

    pub fn text(&self) -> String {
        let (start, end) = self.buffer.bounds();
        self.buffer.text(&start, &end, true).to_string()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.char_count() == 0
    }

    /// Text from the daemon: not an undo step.
    pub fn set_initial_text(&self, text: &str) {
        self.buffer.begin_irreversible_action();
        self.buffer.set_text(text);
        self.buffer.end_irreversible_action();
        self.buffer.place_cursor(&self.buffer.start_iter());
    }

    /// The selection (or the caret twice), in characters.
    pub fn selection(&self) -> (usize, usize) {
        let (start, end) = self.buffer.selection_bounds().unwrap_or_else(|| {
            let caret = self.buffer.iter_at_mark(&self.buffer.get_insert());
            (caret, caret)
        });
        (offset(&start), offset(&end))
    }

    /// Replaces characters `start..end` with `inserted` and selects
    /// `selection`, as one undo step.
    pub fn replace(&self, start: usize, end: usize, inserted: &str, selection: (usize, usize)) {
        let b = &self.buffer;
        b.begin_user_action();
        if start != end {
            let mut from = b.iter_at_offset(to_i32(start));
            let mut to = b.iter_at_offset(to_i32(end));
            b.delete(&mut from, &mut to);
        }
        if !inserted.is_empty() {
            let mut at = b.iter_at_offset(to_i32(start));
            b.insert(&mut at, inserted);
        }
        b.end_user_action();
        let from = b.iter_at_offset(to_i32(selection.0));
        let to = b.iter_at_offset(to_i32(selection.1));
        b.select_range(&to, &from);
        self.view.scroll_mark_onscreen(&b.get_insert());
    }

    /// Deletes all text as one undo step.
    pub fn clear(&self) {
        let (mut start, mut end) = self.buffer.bounds();
        self.buffer.begin_user_action();
        self.buffer.delete(&mut start, &mut end);
        self.buffer.end_user_action();
    }

    fn select_match(&self, start: &gtk::TextIter, end: &gtk::TextIter) {
        self.buffer.select_range(start, end);
        self.view.scroll_mark_onscreen(&self.buffer.get_insert());
    }

    /// The search text (empty ends the search highlight).
    #[cfg(feature = "sourceview")]
    pub fn set_search(&self, needle: &str) {
        let text = (!needle.is_empty()).then_some(needle);
        self.search.settings().set_search_text(text);
    }

    #[cfg(not(feature = "sourceview"))]
    pub fn set_search(&self, needle: &str) {
        *self.needle.borrow_mut() = needle.to_string();
        let (start, end) = self.buffer.bounds();
        self.buffer.remove_tag(&self.tag, &start, &end);
    }

    /// Selects the next match (case-insensitive, wrapping); false if none.
    #[cfg(feature = "sourceview")]
    pub fn find(&self, how: Find) -> bool {
        let (start, end) = self.selection_iters();
        let found = match how {
            Find::Here => self.search.forward(&start),
            Find::Next => self.search.forward(&end),
            Find::Previous => self.search.backward(&start),
        };
        match found {
            Some((s, e, _wrapped)) => {
                self.select_match(&s, &e);
                true
            }
            None => false,
        }
    }

    #[cfg(not(feature = "sourceview"))]
    pub fn find(&self, how: Find) -> bool {
        let needle = self.needle.borrow().clone();
        let (all_start, all_end) = self.buffer.bounds();
        self.buffer.remove_tag(&self.tag, &all_start, &all_end);
        if needle.is_empty() {
            return false;
        }
        let flags = gtk::TextSearchFlags::CASE_INSENSITIVE | gtk::TextSearchFlags::TEXT_ONLY;
        let (start, end) = self.selection_iters();
        let found = match how {
            Find::Here | Find::Next => {
                let from = if how == Find::Here { start } else { end };
                from.forward_search(&needle, flags, None)
                    .or_else(|| all_start.forward_search(&needle, flags, None))
            }
            Find::Previous => start
                .backward_search(&needle, flags, None)
                .or_else(|| all_end.backward_search(&needle, flags, None)),
        };
        match found {
            Some((s, e)) => {
                self.buffer.apply_tag(&self.tag, &s, &e);
                self.select_match(&s, &e);
                true
            }
            None => false,
        }
    }

    fn selection_iters(&self) -> (gtk::TextIter, gtk::TextIter) {
        self.buffer.selection_bounds().unwrap_or_else(|| {
            let caret = self.buffer.iter_at_mark(&self.buffer.get_insert());
            (caret, caret)
        })
    }
}

fn offset(iter: &gtk::TextIter) -> usize {
    usize::try_from(iter.offset()).unwrap_or(0)
}

fn to_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The format bar (spec §10.3): Markdown marks from `ubikit_core::scratchpad::marks`,
//! each applied as one undo step.

use gettextrs::gettext;
use gtk::prelude::*;
use ubikit_core::scratchpad::marks::{self, Mark};

use crate::editor::Editor;
use crate::logic::changed_span;

enum Face {
    Icon(&'static str),
    Text(&'static str),
}

fn tooltip(mark: Mark) -> String {
    match mark {
        Mark::Bold => gettext("Bold"),
        Mark::Italic => gettext("Italic"),
        Mark::Strike => gettext("Strikethrough"),
        Mark::Code => gettext("Code"),
        Mark::Heading => gettext("Heading"),
        Mark::Bullet => gettext("Bulleted list"),
        Mark::Numbered => gettext("Numbered list"),
        Mark::Quote => gettext("Quote"),
        Mark::Link => gettext("Link"),
    }
}

const MARKS: [(Mark, Face); 9] = [
    (Mark::Bold, Face::Icon("format-text-bold-symbolic")),
    (Mark::Italic, Face::Icon("format-text-italic-symbolic")),
    (
        Mark::Strike,
        Face::Icon("format-text-strikethrough-symbolic"),
    ),
    (Mark::Code, Face::Text("</>")),
    (Mark::Heading, Face::Text("H")),
    (Mark::Bullet, Face::Icon("view-list-bullet-symbolic")),
    (Mark::Numbered, Face::Icon("view-list-ordered-symbolic")),
    (Mark::Quote, Face::Text("\u{201D}")),
    (Mark::Link, Face::Icon("insert-link-symbolic")),
];

/// A row of mark buttons; `on_mark` runs for each click.
pub fn build(on_mark: impl Fn(Mark) + Clone + 'static) -> gtk::Box {
    let bar = gtk::Box::builder()
        .spacing(2)
        .halign(gtk::Align::Center)
        .css_classes(["ubikit-scratchpad-format-bar"])
        .build();
    for (mark, face) in MARKS {
        let button = gtk::Button::builder()
            .tooltip_text(tooltip(mark))
            .css_classes(["flat"])
            .focus_on_click(false)
            .build();
        match face {
            Face::Icon(name) => button.set_icon_name(name),
            Face::Text(label) => button.set_label(label),
        }
        button.update_property(&[gtk::accessible::Property::Label(&tooltip(mark))]);
        let on_mark = on_mark.clone();
        button.connect_clicked(move |_| on_mark(mark));
        bar.append(&button);
    }
    bar
}

/// Applies `mark` to the editor's selection.
pub fn apply(editor: &Editor, mark: Mark) {
    let text = editor.text();
    let edit = marks::apply(mark, &text, editor.selection());
    let (start, end, inserted) = changed_span(&text, &edit.text);
    editor.replace(start, end, &inserted, edit.selection);
    editor.view().grab_focus();
}

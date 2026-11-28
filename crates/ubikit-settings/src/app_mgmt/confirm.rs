// SPDX-License-Identifier: GPL-3.0-or-later
//! Confirmations for the app management pages: an `adw::AlertDialog` whose
//! texts are never parsed as markup, optionally followed by a second one.

use std::cell::Cell;

use adw::prelude::*;

/// One confirmation. All texts are plain (translated) text, never markup.
pub struct ConfirmSpec {
    pub heading: String,
    pub body: String,
    /// More text below the body (paths, names), selectable.
    pub details: Option<String>,
    pub cancel: String,
    pub accept: String,
    /// Red accept button; otherwise the suggested style.
    pub destructive: bool,
    /// Asked after this one is accepted; `on_accept` then waits for it.
    pub second: Option<Box<ConfirmSpec>>,
}

const CANCEL: &str = "cancel";
const ACCEPT: &str = "accept";

/// Asks `spec` over `parent`'s window and runs `on_accept` once it (and its
/// `second`, if any) is accepted. Cancel, Escape and closing do nothing.
pub fn show(parent: &impl IsA<gtk::Widget>, spec: ConfirmSpec, on_accept: impl FnOnce() + 'static) {
    let dialog = adw::AlertDialog::new(None, None);
    dialog.set_heading_use_markup(false);
    dialog.set_body_use_markup(false);
    dialog.set_heading(Some(&spec.heading));
    dialog.set_body(&spec.body);
    if let Some(details) = &spec.details {
        let label = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build();
        label.set_use_markup(false);
        label.set_text(details);
        dialog.set_extra_child(Some(&label));
    }
    dialog.add_response(CANCEL, &spec.cancel);
    dialog.add_response(ACCEPT, &spec.accept);
    dialog.set_response_appearance(
        ACCEPT,
        if spec.destructive {
            adw::ResponseAppearance::Destructive
        } else {
            adw::ResponseAppearance::Suggested
        },
    );
    dialog.set_default_response(Some(CANCEL));
    dialog.set_close_response(CANCEL);
    let second = Cell::new(spec.second);
    let on_accept = Cell::new(Some(on_accept));
    let parent_ref = parent.upcast_ref::<gtk::Widget>().downgrade();
    dialog.connect_response(Some(ACCEPT), move |_, _| {
        let Some(on_accept) = on_accept.take() else {
            return;
        };
        match second.take() {
            Some(next) => {
                // The page may have gone while the first one was open.
                if let Some(parent) = parent_ref.upgrade() {
                    show(&parent, *next, on_accept);
                }
            }
            None => on_accept(),
        }
    });
    dialog.present(Some(parent));
}

#[cfg(test)]
mod tests {
    #[test]
    fn confirm_never_uses_markup() {
        let source = include_str!("confirm.rs");
        assert!(source.contains("set_body_use_markup(false)"));
        assert!(source.contains("set_heading_use_markup(false)"));
        assert!(!source.contains(concat!("use_markup", "(true)")));
    }
}

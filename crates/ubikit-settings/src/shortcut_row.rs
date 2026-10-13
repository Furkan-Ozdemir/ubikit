// SPDX-License-Identifier: GPL-3.0-or-later
//! Shortcut recorder row: shows the accelerator stored in a GSettings `as`
//! key and records a new one in a dialog.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    Cancel,
    /// Bare BackSpace: disable the shortcut.
    Clear,
    /// Only a modifier so far: keep listening.
    Wait,
    Reject,
}

const MODIFIER_KEYS: [&str; 18] = [
    "Shift_L",
    "Shift_R",
    "Control_L",
    "Control_R",
    "Alt_L",
    "Alt_R",
    "Super_L",
    "Super_R",
    "Meta_L",
    "Meta_R",
    "Hyper_L",
    "Hyper_R",
    "ISO_Level3_Shift",
    "ISO_Level5_Shift",
    "Mode_switch",
    "Caps_Lock",
    "Num_Lock",
    "Scroll_Lock",
];

/// F1, F2, … and the multimedia keys may be used without a modifier.
fn stands_alone(key_name: &str) -> bool {
    let function_key = key_name
        .strip_prefix('F')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    function_key || key_name.starts_with("XF86")
}

/// `has_primary_modifier`: Ctrl, Alt or Super held (Shift alone does not count).
pub fn verdict(key_name: &str, has_primary_modifier: bool) -> Verdict {
    if MODIFIER_KEYS.contains(&key_name) {
        return Verdict::Wait;
    }
    if !has_primary_modifier {
        match key_name {
            "Escape" => return Verdict::Cancel,
            "BackSpace" => return Verdict::Clear,
            _ if stands_alone(key_name) => {}
            _ => return Verdict::Reject,
        }
    }
    Verdict::Accept
}

/// The key that opened the dialog may still be held, and its auto-repeat
/// must not be taken for a choice.
#[derive(Default)]
pub struct RepeatGuard {
    held: Option<u32>,
}

impl RepeatGuard {
    pub fn holding(keycode: Option<u32>) -> RepeatGuard {
        RepeatGuard { held: keycode }
    }

    /// Whether this press is the held key repeating. Any other key ends the guard.
    pub fn is_repeat(&mut self, keycode: u32) -> bool {
        if self.held == Some(keycode) {
            return true;
        }
        self.held = None;
        false
    }

    pub fn released(&mut self, keycode: u32) {
        if self.held == Some(keycode) {
            self.held = None;
        }
    }
}

fn hint() -> String {
    gettext("Use Ctrl, Alt or Super with a letter or number.")
}

pub fn shortcut_row(settings: &gio::Settings, key: &'static str, title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .use_markup(false)
        .activatable(true)
        .build();
    let label = gtk::ShortcutLabel::builder()
        .valign(gtk::Align::Center)
        .disabled_text(gettext("Disabled"))
        .build();
    let refresh = {
        let label = label.clone();
        move |settings: &gio::Settings| {
            let accel = settings.strv(key).first().map(|a| a.to_string());
            label.set_accelerator(accel.as_deref().unwrap_or_default());
        }
    };
    refresh(settings);
    settings.connect_changed(Some(key), move |settings, _| refresh(settings));
    row.add_suffix(&label);

    let settings = settings.clone();
    // Remember which key is down, so a keyboard activation can be told apart.
    let held: Rc<Cell<Option<u32>>> = Rc::default();
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let held = held.clone();
        keys.connect_key_pressed(move |_, _, keycode, _| {
            held.set(Some(keycode));
            glib::Propagation::Proceed
        });
    }
    {
        let held = held.clone();
        keys.connect_key_released(move |_, _, keycode, _| {
            if held.get() == Some(keycode) {
                held.set(None);
            }
        });
    }
    row.add_controller(keys);
    row.connect_activated(move |row| record(row.upcast_ref(), &settings, key, held.get()));
    row
}

/// Opens the "Set Shortcut" dialog over `parent` and stores the recorded
/// accelerator in `key`.
fn record(
    parent: &gtk::Widget,
    settings: &gio::Settings,
    key: &'static str,
    activating: Option<u32>,
) {
    let status = adw::StatusPage::builder()
        .icon_name("input-keyboard-symbolic")
        .title(gettext("Press a new shortcut"))
        .description(gettext(
            "Press Escape to cancel or Backspace to disable the shortcut.",
        ))
        .vexpand(true)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&status));
    let dialog = adw::Dialog::builder()
        .title(gettext("Set Shortcut"))
        .content_width(380)
        .content_height(320)
        .child(&toolbar)
        .build();

    let controller = gtk::EventControllerKey::new();
    // Capture, so the dialog's own Escape handling never sees the key.
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    let guard = Rc::new(RefCell::new(RepeatGuard::holding(activating)));
    {
        let guard = guard.clone();
        controller
            .connect_key_released(move |_, _, keycode, _| guard.borrow_mut().released(keycode));
    }
    let (settings, weak_dialog) = (settings.clone(), dialog.downgrade());
    controller.connect_key_pressed(move |controller, keyval, keycode, state| {
        if guard.borrow_mut().is_repeat(keycode) {
            return glib::Propagation::Stop;
        }
        let mods = state & gtk::accelerator_get_default_mod_mask();
        let primary = mods.intersects(
            gtk::gdk::ModifierType::CONTROL_MASK
                | gtk::gdk::ModifierType::ALT_MASK
                | gtk::gdk::ModifierType::SUPER_MASK,
        );
        let name = keyval.name().unwrap_or_default();
        let close = || {
            if let Some(dialog) = weak_dialog.upgrade() {
                dialog.close();
            }
        };
        let store = |accel: &[&str]| match settings.set_strv(key, accel) {
            Ok(()) => close(),
            Err(e) => status.set_description(Some(&e.to_string())),
        };
        match verdict(&name, primary) {
            Verdict::Accept => {
                // The unshifted key, as GTK's recorders store it, so that
                // layouts whose shifted symbols differ (Turkish) still work.
                let (keyval, mods) = controller
                    .current_event()
                    .and_then(|e| e.downcast::<gtk::gdk::KeyEvent>().ok())
                    .and_then(|e| e.match_())
                    .map(|(k, m)| (k, m & gtk::accelerator_get_default_mod_mask()))
                    .unwrap_or((keyval.to_lower(), mods));
                if gtk::accelerator_valid(keyval, mods) {
                    store(&[gtk::accelerator_name(keyval, mods).as_str()]);
                } else {
                    status.set_description(Some(&hint()));
                }
            }
            Verdict::Reject => status.set_description(Some(&hint())),
            Verdict::Clear => store(&[]),
            Verdict::Cancel => close(),
            Verdict::Wait => {}
        }
        glib::Propagation::Stop
    });
    dialog.add_controller(controller);
    dialog.present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_keys_need_a_modifier_except_function_and_media_keys() {
        assert_eq!(verdict("m", true), Verdict::Accept);
        assert_eq!(verdict("m", false), Verdict::Reject);
        assert_eq!(verdict("F10", false), Verdict::Accept);
        assert_eq!(verdict("F", false), Verdict::Reject);
        assert_eq!(verdict("XF86AudioMute", false), Verdict::Accept);
        for bare in [
            "Tab", "Return", "Delete", "Left", "Up", "Home", "End", "space", "Print",
        ] {
            assert_eq!(verdict(bare, false), Verdict::Reject, "{bare}");
        }
        assert_eq!(verdict("Tab", true), Verdict::Accept);
    }

    #[test]
    fn modifier_and_lock_keys_keep_the_recorder_listening() {
        for key in [
            "Control_L",
            "Shift_R",
            "Num_Lock",
            "Scroll_Lock",
            "Caps_Lock",
            "ISO_Level5_Shift",
            "Mode_switch",
        ] {
            assert_eq!(verdict(key, false), Verdict::Wait, "{key}");
        }
    }

    #[test]
    fn escape_cancels_and_backspace_clears_only_when_bare() {
        assert_eq!(verdict("Escape", false), Verdict::Cancel);
        assert_eq!(verdict("Escape", true), Verdict::Accept);
        assert_eq!(verdict("BackSpace", false), Verdict::Clear);
        assert_eq!(verdict("BackSpace", true), Verdict::Accept);
    }

    #[test]
    fn the_activating_key_repeating_is_ignored_until_something_else_happens() {
        let mut guard = RepeatGuard::holding(Some(36));
        assert!(guard.is_repeat(36));
        assert!(guard.is_repeat(36));
        assert!(!guard.is_repeat(37), "another key ends the guard");
        assert!(!guard.is_repeat(36), "and it stays ended");

        let mut guard = RepeatGuard::holding(Some(36));
        guard.released(36);
        assert!(!guard.is_repeat(36));

        let mut guard = RepeatGuard::holding(None);
        assert!(!guard.is_repeat(36));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Shortcut recorder row: shows the accelerator stored in a GSettings `as`
//! key and records a new one in a dialog.

use adw::prelude::*;
use gettextrs::gettext;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    Cancel,
    /// Only a modifier so far: keep listening.
    Wait,
    Reject,
}

const MODIFIER_KEYS: [&str; 14] = [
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
    "Caps_Lock",
];

/// `has_primary_modifier`: Ctrl, Alt or Super held (Shift alone does not count).
pub fn verdict(key_name: &str, has_primary_modifier: bool, printable: bool) -> Verdict {
    if MODIFIER_KEYS.contains(&key_name) {
        return Verdict::Wait;
    }
    if key_name == "Escape" && !has_primary_modifier {
        return Verdict::Cancel;
    }
    if printable && !has_primary_modifier {
        return Verdict::Reject;
    }
    Verdict::Accept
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
    row.connect_activated(move |row| record(row.upcast_ref(), &settings, key));
    row
}

/// Opens the "Set Shortcut" dialog over `parent` and stores the recorded
/// accelerator in `key`.
fn record(parent: &gtk::Widget, settings: &gio::Settings, key: &'static str) {
    let status = adw::StatusPage::builder()
        .icon_name("input-keyboard-symbolic")
        .title(gettext("Press a new shortcut"))
        .description(gettext("Press Escape to cancel."))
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
    let (settings, weak_dialog) = (settings.clone(), dialog.downgrade());
    controller.connect_key_pressed(move |_, keyval, _, state| {
        let mods = state & gtk::accelerator_get_default_mod_mask();
        let primary = mods.intersects(
            gtk::gdk::ModifierType::CONTROL_MASK
                | gtk::gdk::ModifierType::ALT_MASK
                | gtk::gdk::ModifierType::SUPER_MASK,
        );
        let name = keyval.name().unwrap_or_default();
        let printable = keyval.to_unicode().is_some_and(|c| !c.is_control());
        let close = || {
            if let Some(dialog) = weak_dialog.upgrade() {
                dialog.close();
            }
        };
        match verdict(&name, primary, printable) {
            Verdict::Accept if gtk::accelerator_valid(keyval.to_lower(), mods) => {
                let accel = gtk::accelerator_name(keyval.to_lower(), mods);
                if let Err(e) = settings.set_strv(key, [accel.as_str()]) {
                    status.set_description(Some(&e.to_string()));
                } else {
                    close();
                }
            }
            Verdict::Accept | Verdict::Reject => status.set_description(Some(&gettext(
                "Use Ctrl, Alt or Super with a letter or number.",
            ))),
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
    fn shortcuts_need_a_modifier_unless_they_are_not_printable() {
        assert_eq!(verdict("m", true, true), Verdict::Accept);
        assert_eq!(verdict("m", false, true), Verdict::Reject);
        assert_eq!(verdict("F10", false, false), Verdict::Accept);
        assert_eq!(verdict("Control_L", true, false), Verdict::Wait);
        assert_eq!(verdict("Shift_R", false, false), Verdict::Wait);
        assert_eq!(verdict("Escape", false, false), Verdict::Cancel);
        assert_eq!(verdict("Escape", true, false), Verdict::Accept);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Cleaning Mode settings (spec §15.4). The keep-screen-visible row exists
//! only when the G2 gate passed (`ubikit_core::cleaning::VISIBLE_MODE`); the
//! note that replaces it says why. The limits text adds a sentence about
//! media keys only when the G1 gate failed (`MEDIA_KEYS_BLOCKED`).

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::json;
use ubikit_core::catalog::schema_id;
use ubikit_core::cleaning::{AUTO_UNLOCK_RANGE, MEDIA_KEYS_BLOCKED, VISIBLE_MODE};
use ubikit_core::settings::{CM_AUTO_UNLOCK_MINUTES, CM_KEEP_SCREEN_VISIBLE, CM_SHOW_IN_PANEL};

use crate::client::UbikitProxy;
use crate::live;
use crate::plain;
use crate::schemas;

const ID: &str = "cleaning_mode";

/// Which of the two G2 rows is shown: `(cleaning-mode-keep-visible,
/// cleaning-mode-visible-note)`.
pub fn visible_mode_rows() -> (bool, bool) {
    (VISIBLE_MODE, !VISIBLE_MODE)
}

/// What cannot be blocked (spec §9.6), plus a sentence when the media keys
/// pass through to the system (G1 fallback B).
pub fn limits_text() -> String {
    let mut text = gettext(
        "Ctrl+Alt+F1–F12 (console switching) and the power button can't be blocked. Switching to a console ends cleaning mode.",
    );
    if !MEDIA_KEYS_BLOCKED {
        text.push(' ');
        text.push_str(&gettext(
            "Volume, brightness and media keys still work while locked.",
        ));
    }
    text
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();
    let owner: gtk::Widget = shell.root.clone().upcast();

    let enabled = adw::SwitchRow::builder()
        .name("cleaning-mode-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let lock = adw::ActionRow::builder()
        .name("cleaning-mode-lock-now")
        .title(gettext("Lock keyboard now"))
        .subtitle(gettext("Press Escape 5 times or click Unlock to unlock."))
        .build();
    let lock_button = gtk::Button::builder()
        .label(gettext("Lock"))
        .valign(gtk::Align::Center)
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let (lock_proxy, lock_toast) = (proxy.clone(), shell.root.downgrade());
    lock_button.connect_clicked(move |_| {
        live::send(&lock_proxy, ID, &lock_toast, "lock", json!({}));
    });
    lock.add_suffix(&lock_button);
    let top = adw::PreferencesGroup::builder()
        .title(gettext("Cleaning Mode"))
        .description(gettext("Locks the keyboard so you can clean safely."))
        .build();
    top.add(&enabled);
    top.add(&lock);
    shell.page.add(&top);

    let options = adw::PreferencesGroup::new();
    let (keep_visible_shown, note_shown) = visible_mode_rows();
    let keep_visible = adw::SwitchRow::builder()
        .name("cleaning-mode-keep-visible")
        .title(gettext("Keep screen visible"))
        .subtitle(gettext(
            "Shows a discreet indicator in the corner of the screen instead of blacking out content. Clicks stay blocked.",
        ))
        .visible(keep_visible_shown)
        .build();
    settings
        .bind(CM_KEEP_SCREEN_VISIBLE, &keep_visible, "active")
        .build();
    options.add(&keep_visible);
    let note = plain::row(
        adw::ActionRow::builder()
            .name("cleaning-mode-visible-note")
            .visible(note_shown)
            .build(),
        &gettext("Keep screen visible"),
        &gettext(
            "On GNOME 46 clicks can't be blocked safely while the screen stays visible, so the screen goes dark while you clean.",
        ),
    );
    note.add_prefix(&gtk::Image::from_icon_name("dialog-information-symbolic"));
    options.add(&note);

    let (min, max) = (*AUTO_UNLOCK_RANGE.start(), *AUTO_UNLOCK_RANGE.end());
    let auto_unlock = adw::SpinRow::with_range(f64::from(min), f64::from(max), 1.0);
    auto_unlock.set_widget_name("cleaning-mode-auto-unlock");
    auto_unlock.set_title(&gettext("Unlock automatically after"));
    auto_unlock.set_subtitle(&gettext(
        "A safety net in case the keyboard and mouse both stop responding.",
    ));
    auto_unlock.set_snap_to_ticks(true);
    let minutes = gtk::Label::builder()
        .label(gettext("minutes"))
        .css_classes(["dim-label"])
        .valign(gtk::Align::Center)
        .build();
    auto_unlock.add_suffix(&minutes);
    settings
        .bind(CM_AUTO_UNLOCK_MINUTES, &auto_unlock, "value")
        .build();
    options.add(&auto_unlock);

    let show_in_panel = adw::SwitchRow::builder()
        .name("cleaning-mode-show-in-panel")
        .title(gettext("Show in panel"))
        .build();
    settings
        .bind(CM_SHOW_IN_PANEL, &show_in_panel, "active")
        .build();
    options.add(&show_in_panel);
    shell.page.add(&options);

    let limits = adw::PreferencesGroup::new();
    let limits_row = plain::row(
        adw::ActionRow::builder()
            .name("cleaning-mode-limits")
            .build(),
        &gettext("What can't be blocked"),
        &limits_text(),
    );
    limits_row.add_prefix(&gtk::Image::from_icon_name("dialog-information-symbolic"));
    limits.add(&limits_row);
    shell.page.add(&limits);

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let lock_button = lock_button.downgrade();
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        if let Some(button) = lock_button.upgrade() {
            button.set_sensitive(state["status"] == "running");
        }
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_follow_the_g2_result() {
        assert_eq!(
            visible_mode_rows(),
            (
                ubikit_core::cleaning::VISIBLE_MODE,
                !ubikit_core::cleaning::VISIBLE_MODE
            )
        );
    }

    #[test]
    fn limits_mention_media_keys_only_when_they_pass_through() {
        let text = limits_text();
        assert!(text.contains("power button"));
        assert_eq!(
            text.contains("media keys"),
            !ubikit_core::cleaning::MEDIA_KEYS_BLOCKED
        );
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Keep Awake settings, bound straight to GSettings; ubikitd follows changes.

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::catalog::schema_id;

use crate::schemas;

pub fn build() -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id("keep_awake")) else {
        return adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title(gettext("Settings Are Missing"))
            .description(gettext("Reinstall Ubikit to restore its settings."))
            .build()
            .upcast();
    };
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Keep Awake"))
        .description(gettext(
            "Turn it on from the Controls tab of the Ubikit menu in the top bar.",
        ))
        .build();

    let enabled = adw::SwitchRow::builder()
        .name("keep-awake-enabled")
        .title(gettext("Enabled"))
        .subtitle(gettext(
            "When off, Keep Awake stays installed but does nothing.",
        ))
        .build();
    settings.bind("enabled", &enabled, "active").build();

    let duration = adw::SpinRow::builder()
        .name("keep-awake-duration")
        .title(gettext("Default Duration"))
        .subtitle(gettext(
            "Minutes. 0 keeps the computer awake until you turn it off.",
        ))
        .adjustment(&gtk::Adjustment::new(0.0, 0.0, 1440.0, 5.0, 30.0, 0.0))
        .build();
    settings
        .bind("default-duration-minutes", &duration, "value")
        .build();

    let idle = adw::SwitchRow::builder()
        .name("keep-awake-prevent-idle")
        .title(gettext("Prevent Screen Dimming"))
        .subtitle(gettext("Keep the screen on and unlocked."))
        .build();
    settings.bind("prevent-idle", &idle, "active").build();

    let suspend = adw::SwitchRow::builder()
        .name("keep-awake-prevent-suspend")
        .title(gettext("Prevent Suspend"))
        .subtitle(gettext("Keep the computer from going to sleep."))
        .build();
    settings.bind("prevent-suspend", &suspend, "active").build();

    group.add(&enabled);
    group.add(&duration);
    group.add(&idle);
    group.add(&suspend);
    let page = adw::PreferencesPage::new();
    page.add(&group);
    page.upcast()
}

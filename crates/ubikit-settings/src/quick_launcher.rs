// SPDX-License-Identifier: GPL-3.0-or-later
//! Quick Panel settings (spec §15.2). "Open quick panel" asks the service,
//! which counts the request for the Shell extension to act on. The layout
//! (which tools show, in what order) is edited in the panel itself, so the
//! page only points there.

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{
    CH_SHORTCUT, MIC_SHORTCUT, PP_SHORTCUT, QL_SHORTCUT, QL_SHORTCUT_ENABLED, QL_SHOW_IN_PANEL,
    SH_SHORTCUT, SP_SHORTCUT, SWITCHER_SHORTCUT,
};

use crate::client::UbikitProxy;
use crate::live;
use crate::plain;
use crate::schemas;
use crate::shortcut_row::{shortcut_row, Other};

const ID: &str = "quick_launcher";

/// The other Ubikit shortcuts the recorder refuses.
const OTHERS: &[Other] = &[
    Other {
        schema: "mic_mute",
        key: MIC_SHORTCUT,
    },
    Other {
        schema: "sound_output_switcher",
        key: SWITCHER_SHORTCUT,
    },
    Other {
        schema: "clipboard_history",
        key: CH_SHORTCUT,
    },
    Other {
        schema: "paste_plain",
        key: PP_SHORTCUT,
    },
    Other {
        schema: "shelf",
        key: SH_SHORTCUT,
    },
    Other {
        schema: "scratchpad",
        key: SP_SHORTCUT,
    },
];

/// The shortcut warning a state carries: the service's text, if any.
fn shortcut_alert_text(state: &Value) -> Option<String> {
    state["shortcut_error"]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();
    let owner: gtk::Widget = shell.root.clone().upcast();

    let enabled = adw::SwitchRow::builder()
        .name("quick-launcher-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let open = adw::ActionRow::builder()
        .name("quick-launcher-open")
        .title(gettext("Open quick panel"))
        .subtitle(gettext(
            "A floating panel with your favorite tools, summoned by a shortcut from anywhere.",
        ))
        .build();
    let open_button = gtk::Button::builder()
        .label(gettext("Open"))
        .valign(gtk::Align::Center)
        .sensitive(false)
        .build();
    let (open_proxy, open_toast) = (proxy.clone(), shell.root.downgrade());
    open_button.connect_clicked(move |_| {
        live::send(&open_proxy, ID, &open_toast, "open", json!({}));
    });
    open.add_suffix(&open_button);
    let top = adw::PreferencesGroup::builder()
        .title(gettext("Quick Panel"))
        .build();
    top.add(&enabled);
    top.add(&open);
    // Fixed text, shown as plain text like every informational row.
    let hint = plain::row(
        adw::ActionRow::builder()
            .name("quick-launcher-edit-hint")
            .build(),
        &gettext("Arrange tools"),
        &gettext("Use the tune button to choose, hide and drag the tools around."),
    );
    hint.add_prefix(&gtk::Image::from_icon_name("dialog-information-symbolic"));
    top.add(&hint);
    shell.page.add(&top);

    let behaviour = adw::PreferencesGroup::new();
    let shortcut_on = adw::SwitchRow::builder()
        .name("quick-launcher-shortcut-enabled")
        .title(gettext("Quick panel shortcut"))
        .build();
    settings
        .bind(QL_SHORTCUT_ENABLED, &shortcut_on, "active")
        .build();
    behaviour.add(&shortcut_on);
    let shortcut = shortcut_row(&settings, QL_SHORTCUT, &gettext("Shortcut"), OTHERS);
    shortcut.set_widget_name("quick-launcher-shortcut");
    // The recorder only matters while the shortcut is on.
    shortcut_on
        .bind_property("active", &shortcut, "visible")
        .sync_create()
        .build();
    behaviour.add(&shortcut);
    let show_in_panel = adw::SwitchRow::builder()
        .name("quick-launcher-show-in-panel")
        .title(gettext("Show in panel"))
        .build();
    settings
        .bind(QL_SHOW_IN_PANEL, &show_in_panel, "active")
        .build();
    behaviour.add(&show_in_panel);
    shell.page.add(&behaviour);

    // Service text: plain, set after construction (see `plain`).
    let alerts = adw::PreferencesGroup::builder().visible(false).build();
    let shortcut_alert = plain::row(adw::ActionRow::new(), "", "");
    shortcut_alert.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    alerts.add(&shortcut_alert);
    shell.page.add(&alerts);

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let open_button = open_button.downgrade();
    let (alerts, shortcut_alert) = (alerts.downgrade(), shortcut_alert.downgrade());
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        if let Some(button) = open_button.upgrade() {
            button.set_sensitive(state["status"] == "running");
        }
        if let (Some(group), Some(row)) = (alerts.upgrade(), shortcut_alert.upgrade()) {
            let text = shortcut_alert_text(&state);
            if let Some(text) = &text {
                row.set_title(text);
            }
            group.set_visible(text.is_some());
        }
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortcut_is_checked_against_every_other_ubikit_shortcut() {
        let schemas: Vec<&str> = OTHERS.iter().map(|o| o.schema).collect();
        assert_eq!(
            schemas,
            [
                "mic_mute",
                "sound_output_switcher",
                "clipboard_history",
                "paste_plain",
                "shelf",
                "scratchpad"
            ]
        );
        let keys: Vec<&str> = OTHERS.iter().map(|o| o.key).collect();
        assert!(!keys.contains(&QL_SHORTCUT));
    }

    #[test]
    fn every_shortcut_page_knows_the_quick_panel_shortcut() {
        // Only the code before the test module counts, so a test's own text
        // cannot satisfy the check; whitespace is dropped so line breaks
        // cannot hide an entry.
        let code = |source: &str| -> String {
            let end = source.find("#[cfg(test)]").unwrap_or(source.len());
            source[..end].split_whitespace().collect()
        };
        for (name, source) in [
            ("mic_mute.rs", include_str!("mic_mute.rs")),
            ("output_switcher.rs", include_str!("output_switcher.rs")),
            ("clipboard_history.rs", include_str!("clipboard_history.rs")),
            ("paste_plain.rs", include_str!("paste_plain.rs")),
            ("shelf.rs", include_str!("shelf.rs")),
            ("scratchpad.rs", include_str!("scratchpad.rs")),
        ] {
            assert!(
                code(source).contains("Other{schema:\"quick_launcher\",key:QL_SHORTCUT,}"),
                "{name} does not list the quick panel shortcut in its OTHERS"
            );
        }
    }

    #[test]
    fn the_shortcut_warning_is_the_service_text_when_there_is_one() {
        assert_eq!(shortcut_alert_text(&json!({"status": "running"})), None);
        assert_eq!(shortcut_alert_text(&json!({"shortcut_error": ""})), None);
        assert_eq!(
            shortcut_alert_text(&json!({"shortcut_error": "x"})),
            Some("x".to_string())
        );
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Scratchpad settings (spec §15.5). "Open scratchpad" asks the service,
//! which starts the scratchpad app even when the Shell extension is off
//! (the window is then unpositioned); an activation error arrives in the
//! state's `message` and shows on the page.

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{
    CH_SHORTCUT, MIC_SHORTCUT, PP_SHORTCUT, QL_SHORTCUT, SH_SHORTCUT, SP_BACKGROUND_OPACITY,
    SP_CLOSE_ON_CLICK_OUTSIDE, SP_RETENTION, SP_SHORTCUT, SP_SHORTCUT_ENABLED, SP_SHOW_IN_PANEL,
    SP_TEXT_SIZE, SWITCHER_SHORTCUT,
};

use crate::client::UbikitProxy;
use crate::live;
use crate::monitor::string_list;
use crate::plain;
use crate::schemas;
use crate::shortcut_row::{shortcut_row, Other};

const ID: &str = "scratchpad";

/// `retention` choices, in combo row order.
pub const RETENTIONS: [&str; 4] = ["never", "day", "week", "month"];

/// The other Ubikit shortcuts the recorder refuses (the quick panel too).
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
        schema: "quick_launcher",
        key: QL_SHORTCUT,
    },
];

/// The combo row item of a `retention` value (an unknown value shows the
/// first item, "Never").
pub fn retention_index(value: &str) -> u32 {
    RETENTIONS
        .iter()
        .position(|r| *r == value)
        .map_or(0, |i| i as u32)
}

/// `value` as a background opacity: kept in 0–100, rounded to the nearest
/// multiple of 5.
pub fn snap_opacity(value: f64) -> u32 {
    if value.is_nan() {
        return 0;
    }
    ((value.clamp(0.0, 100.0) / 5.0).round() * 5.0) as u32
}

/// The two warnings a state can carry: `(shortcut_error, activation
/// message)`. The message counts only while the feature runs (an error
/// state shows it in the banner).
fn alert_texts(state: &Value) -> (Option<String>, Option<String>) {
    let text = |key: &str| {
        state[key]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let message = if state["status"] == "running" {
        text("message")
    } else {
        None
    };
    (text("shortcut_error"), message)
}

fn storage_dir() -> std::path::PathBuf {
    glib::user_data_dir().join("ubikit").join("scratchpad")
}

/// `/home/me/.local/share/ubikit/scratchpad` → `~/.local/share/ubikit/scratchpad`.
fn tilde(path: &std::path::Path) -> String {
    let home = glib::home_dir();
    match path.strip_prefix(&home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// A warning row (plain text) in its own hidden group.
fn alert_group() -> (adw::PreferencesGroup, adw::ActionRow) {
    let group = adw::PreferencesGroup::builder().visible(false).build();
    let row = plain::row(adw::ActionRow::new(), "", "");
    row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    group.add(&row);
    (group, row)
}

fn set_alert(group: &adw::PreferencesGroup, row: &adw::ActionRow, text: Option<&str>) {
    if let Some(text) = text {
        row.set_title(text);
    }
    group.set_visible(text.is_some());
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();
    let owner: gtk::Widget = shell.root.clone().upcast();

    let enabled = adw::SwitchRow::builder()
        .name("scratchpad-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let open = adw::ActionRow::builder()
        .name("scratchpad-open")
        .title(gettext("Open scratchpad"))
        .subtitle(gettext("Floating pads for short-lived notes."))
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
        .title(gettext("Scratchpad"))
        .build();
    top.add(&enabled);
    top.add(&open);
    shell.page.add(&top);

    let behaviour = adw::PreferencesGroup::new();
    let shortcut_on = adw::SwitchRow::builder()
        .name("scratchpad-shortcut-enabled")
        .title(gettext("Scratchpad shortcut"))
        .build();
    settings
        .bind(SP_SHORTCUT_ENABLED, &shortcut_on, "active")
        .build();
    behaviour.add(&shortcut_on);
    let shortcut = shortcut_row(&settings, SP_SHORTCUT, &gettext("Shortcut"), OTHERS);
    shortcut.set_widget_name("scratchpad-shortcut");
    shortcut_on
        .bind_property("active", &shortcut, "visible")
        .sync_create()
        .build();
    behaviour.add(&shortcut);

    let retention = adw::ComboRow::builder()
        .name("scratchpad-retention")
        .title(gettext("Clear on its own"))
        .subtitle(gettext("Empties a pad's text, not the pad, when it opens."))
        .model(&string_list(&[
            gettext("Never"),
            gettext("After a day unused"),
            gettext("After a week unused"),
            gettext("After a month unused"),
        ]))
        .build();
    settings
        .bind(SP_RETENTION, &retention, "selected")
        .mapping(|v, _| {
            let s: String = v.get()?;
            Some(retention_index(&s).to_value())
        })
        .set_mapping(|v, _| {
            let i: u32 = v.get().ok()?;
            RETENTIONS.get(i as usize).map(|s| s.to_variant())
        })
        .build();
    behaviour.add(&retention);

    let close_outside = adw::SwitchRow::builder()
        .name("scratchpad-close-outside")
        .title(gettext("Close when I click outside"))
        .subtitle(gettext(
            "The pin button changes this until the scratchpad closes.",
        ))
        .build();
    settings
        .bind(SP_CLOSE_ON_CLICK_OUTSIDE, &close_outside, "active")
        .build();
    behaviour.add(&close_outside);
    shell.page.add(&behaviour);

    let look = adw::PreferencesGroup::new();
    let opacity_title = gettext("Background");
    let opacity = adw::ActionRow::builder()
        .name("scratchpad-opacity")
        .title(&opacity_title)
        .build();
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 5.0);
    scale.set_increments(5.0, 5.0);
    scale.set_round_digits(0);
    scale.set_draw_value(false);
    scale.set_hexpand(true);
    scale.set_valign(gtk::Align::Center);
    scale.set_width_request(240);
    scale.add_mark(
        0.0,
        gtk::PositionType::Bottom,
        Some(&gettext("Translucent")),
    );
    scale.add_mark(100.0, gtk::PositionType::Bottom, Some(&gettext("Opaque")));
    scale.update_property(&[gtk::accessible::Property::Label(&opacity_title)]);
    let adjustment = scale.adjustment();
    settings
        .bind(SP_BACKGROUND_OPACITY, &adjustment, "value")
        .mapping(|v, _| {
            let n: u32 = v.get()?;
            Some(f64::from(snap_opacity(f64::from(n))).to_value())
        })
        .set_mapping(|v, _| {
            let n: f64 = v.get().ok()?;
            Some(snap_opacity(n).to_variant())
        })
        .build();
    // A drag between two steps lands on the step.
    adjustment.connect_value_changed(|adjustment| {
        let value = adjustment.value();
        let snapped = f64::from(snap_opacity(value));
        if (snapped - value).abs() > f64::EPSILON {
            adjustment.set_value(snapped);
        }
    });
    opacity.add_suffix(&scale);
    look.add(&opacity);

    let (min, max) = (10.0, 22.0);
    let text_size = adw::SpinRow::with_range(min, max, 1.0);
    text_size.set_widget_name("scratchpad-text-size");
    text_size.set_title(&gettext("Text size"));
    text_size.set_snap_to_ticks(true);
    settings.bind(SP_TEXT_SIZE, &text_size, "value").build();
    look.add(&text_size);
    shell.page.add(&look);

    let more = adw::PreferencesGroup::new();
    let show_in_panel = adw::SwitchRow::builder()
        .name("scratchpad-show-in-panel")
        .title(gettext("Show in panel"))
        .build();
    settings
        .bind(SP_SHOW_IN_PANEL, &show_in_panel, "active")
        .build();
    more.add(&show_in_panel);

    let storage = plain::row(
        adw::ActionRow::builder().name("scratchpad-storage").build(),
        &gettext("Storage location"),
        &gettext("Not encrypted; only your account can read it. Not included in settings export."),
    );
    let path = gtk::Label::builder()
        .label(tilde(&storage_dir()))
        .css_classes(["dim-label"])
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .build();
    storage.add_suffix(&path);
    let open_folder = gtk::Button::builder()
        .label(gettext("Open folder"))
        .valign(gtk::Align::Center)
        .build();
    let folder_toast = shell.root.downgrade();
    open_folder.connect_clicked(move |button| {
        let toast = folder_toast.clone();
        // Not gtk::FileLauncher: the folder opens in the session's language (§27).
        ubikit_core::language::launch::open_uri(
            &gio::File::for_path(storage_dir()).uri(),
            &button.display().app_launch_context(),
            move |result| {
                if let (Err(e), Some(overlay)) = (result, toast.upgrade()) {
                    live::toast(&overlay, &e.to_string());
                }
            },
        );
    });
    storage.add_suffix(&open_folder);
    more.add(&storage);
    shell.page.add(&more);

    // Service text: plain, set after construction (see `plain`).
    let (shortcut_group, shortcut_alert) = alert_group();
    let (message_group, message_alert) = alert_group();
    shell.page.add(&shortcut_group);
    shell.page.add(&message_group);

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let open_button = open_button.downgrade();
    let (shortcut_group, shortcut_alert) = (shortcut_group.downgrade(), shortcut_alert.downgrade());
    let (message_group, message_alert) = (message_group.downgrade(), message_alert.downgrade());
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        if let Some(button) = open_button.upgrade() {
            button.set_sensitive(state["status"] == "running");
        }
        let (shortcut_text, message_text) = alert_texts(&state);
        if let (Some(group), Some(row)) = (shortcut_group.upgrade(), shortcut_alert.upgrade()) {
            set_alert(&group, &row, shortcut_text.as_deref());
        }
        if let (Some(group), Some(row)) = (message_group.upgrade(), message_alert.upgrade()) {
            set_alert(&group, &row, message_text.as_deref());
        }
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_rows_map_to_the_schema_choices() {
        assert_eq!(
            RETENTIONS,
            ubikit_core::settings::str_choices(
                &ubikit_core::catalog::schema_id("scratchpad"),
                "retention"
            )
            .unwrap()
        );
        assert_eq!((retention_index("week"), retention_index("yearly")), (2, 0));
    }

    #[test]
    fn opacity_snaps_to_steps_of_five() {
        assert_eq!(
            (
                snap_opacity(42.0),
                snap_opacity(43.0),
                snap_opacity(-3.0),
                snap_opacity(140.0)
            ),
            (40, 45, 0, 100)
        );
    }

    #[test]
    fn opacity_snaps_ties_and_odd_values() {
        assert_eq!(
            (
                snap_opacity(0.0),
                snap_opacity(2.4),
                snap_opacity(2.5),
                snap_opacity(97.6),
                snap_opacity(f64::NAN)
            ),
            (0, 0, 5, 100, 0)
        );
    }

    #[test]
    fn retention_index_follows_every_choice() {
        for (i, value) in RETENTIONS.iter().enumerate() {
            assert_eq!(retention_index(value), i as u32);
        }
    }

    #[test]
    fn alerts_show_service_text_only_when_meaningful() {
        use serde_json::json;
        assert_eq!(alert_texts(&json!({"status": "running"})), (None, None));
        assert_eq!(
            alert_texts(&json!({"status": "running", "message": "x", "shortcut_error": "y"})),
            (Some("y".to_string()), Some("x".to_string()))
        );
        // An error state shows its message in the banner, not here.
        assert_eq!(
            alert_texts(&json!({"status": "error", "message": "x"})),
            (None, None)
        );
        assert_eq!(
            alert_texts(&json!({"status": "running", "message": ""})),
            (None, None)
        );
    }

    #[test]
    fn the_shortcut_recorder_knows_the_six_other_shortcuts() {
        let keys: Vec<&str> = OTHERS.iter().map(|o| o.key).collect();
        assert_eq!(
            keys,
            [
                "ubikit-mic-mute-shortcut",
                "ubikit-output-switcher-shortcut",
                "ubikit-clipboard-history-shortcut",
                "ubikit-paste-plain-shortcut",
                "ubikit-shelf-shortcut",
                "ubikit-quick-launcher-shortcut"
            ]
        );
        assert!(!keys.contains(&SP_SHORTCUT));
    }
}

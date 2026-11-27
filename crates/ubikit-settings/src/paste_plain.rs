// SPDX-License-Identifier: GPL-3.0-or-later
//! Paste as Plain Text settings (spec §17.3).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::clipboard::paste_rules::{self, Mode, Rule, RuleSource, PLAIN_PASTE};
use ubikit_core::settings::{
    CH_SHORTCUT, MIC_SHORTCUT, PP_APP_RULES, PP_SHORTCUT, QL_SHORTCUT, SH_SHORTCUT, SP_SHORTCUT,
    SWITCHER_SHORTCUT,
};

use crate::app_picker::{app_display, pick_app};
use crate::client::UbikitProxy;
use crate::i18n::fill;
use crate::live;
use crate::plain;
use crate::schemas;
use crate::shortcut_row::{shortcut_row, Other};

const ID: &str = "paste_plain";

/// The G1 result (Task 1): `MULTI_MIME` in extension/…/clipboard/source.js.
/// `true`: the original clipboard (every format) comes back after a plain
/// paste; `false`: only its text does. A test keeps the two in step.
pub const RESTORES_ALL_FORMATS: bool = false;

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
        schema: "shelf",
        key: SH_SHORTCUT,
    },
    Other {
        schema: "scratchpad",
        key: SP_SHORTCUT,
    },
    Other {
        schema: "quick_launcher",
        key: QL_SHORTCUT,
    },
];

/// `user` with `app` set to `mode` (replaced in place or appended); a rule
/// equal to the built-in one is dropped instead of kept as an override.
pub fn set_rule(user: &[(String, Mode)], app: &str, mode: Mode) -> Vec<(String, Mode)> {
    let builtin = paste_rules::builtin_rules()
        .into_iter()
        .any(|b| b.app == app && b.mode == mode);
    if builtin {
        return remove_rule(user, app);
    }
    let mut out = user.to_vec();
    match out.iter_mut().find(|(a, _)| a == app) {
        Some(slot) => slot.1 = mode,
        None => out.push((app.to_string(), mode)),
    }
    out
}

pub fn remove_rule(user: &[(String, Mode)], app: &str) -> Vec<(String, Mode)> {
    user.iter().filter(|(a, _)| a != app).cloned().collect()
}

/// Rows of the rule list: built-ins the user did not override, then the user's.
pub fn rows_for(user: &[Rule]) -> Vec<Rule> {
    let mut rows: Vec<Rule> = paste_rules::builtin_rules()
        .into_iter()
        .filter(|b| !user.iter().any(|u| u.app == b.app))
        .collect();
    rows.extend(user.iter().cloned());
    rows
}

/// The accelerator the "app's own shortcut" choice uses for `app`.
pub fn native_accel_for(app: &str, rows: &[Rule]) -> String {
    let own = rows
        .iter()
        .find(|r| r.app == app)
        .and_then(|r| match &r.mode {
            Mode::Native(a) => Some(a.clone()),
            Mode::Generic => None,
        });
    own.or_else(|| {
        paste_rules::builtin_rules()
            .into_iter()
            .find(|r| r.app == app)
            .and_then(|r| match r.mode {
                Mode::Native(a) => Some(a),
                Mode::Generic => None,
            })
    })
    .unwrap_or_else(|| PLAIN_PASTE.to_string())
}

fn user_rules(settings: &gio::Settings) -> Vec<Rule> {
    paste_rules::parse_user_rules(&settings.string(PP_APP_RULES))
}

fn store_user(settings: &gio::Settings, user: &[(String, Mode)]) {
    if let Err(e) = settings.set_string(PP_APP_RULES, &paste_rules::encode_user_rules(user)) {
        eprintln!("ubikit-settings: cannot save the paste rules: {e}");
    }
}

fn as_pairs(user: &[Rule]) -> Vec<(String, Mode)> {
    user.iter()
        .map(|r| (r.app.clone(), r.mode.clone()))
        .collect()
}

fn accel_label(accel: &str) -> String {
    gtk::accelerator_parse(accel)
        .map(|(key, mods)| gtk::accelerator_get_label(key, mods).to_string())
        .unwrap_or_else(|| accel.to_string())
}

fn rule_row(settings: &gio::Settings, rule: &Rule, rows: &[Rule]) -> adw::ComboRow {
    let (name, icon) = app_display(&rule.app);
    let native = native_accel_for(&rule.app, rows);
    let own = fill(
        &gettext("The app's own shortcut ({})"),
        &[&accel_label(&native)],
    );
    let generic = gettext("Ubikit plain paste");
    let row = plain::row(
        adw::ComboRow::builder()
            .model(&gtk::StringList::new(&[own.as_str(), generic.as_str()]))
            .selected(match rule.mode {
                Mode::Native(_) => 0,
                Mode::Generic => 1,
            })
            .build(),
        &name,
        &rule.app,
    );
    let image = match icon {
        Some(icon) => gtk::Image::from_gicon(&icon),
        None => gtk::Image::from_icon_name("application-x-executable-symbolic"),
    };
    image.set_pixel_size(24);
    row.add_prefix(&image);
    let (settings_for_mode, app) = (settings.clone(), rule.app.clone());
    row.connect_selected_notify(move |row| {
        let mode = if row.selected() == 0 {
            Mode::Native(native.clone())
        } else {
            Mode::Generic
        };
        let user = as_pairs(&user_rules(&settings_for_mode));
        store_user(&settings_for_mode, &set_rule(&user, &app, mode));
    });
    if rule.source == RuleSource::User {
        let remove = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text(gettext("Remove"))
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let (settings, app) = (settings.clone(), rule.app.clone());
        remove.connect_clicked(move |_| {
            let user = as_pairs(&user_rules(&settings));
            store_user(&settings, &remove_rule(&user, &app));
        });
        row.add_suffix(&remove);
    }
    row
}

fn rules_row(settings: &gio::Settings, owner: &gtk::Widget) -> adw::ExpanderRow {
    let expander = adw::ExpanderRow::builder()
        .name("paste-plain-app-rules")
        .title(gettext("App rules"))
        .subtitle(gettext(
            "These apps use their own plain paste shortcut; the clipboard does not change.",
        ))
        .build();
    let shown: Rc<RefCell<Vec<gtk::Widget>>> = Rc::default();
    let rebuild: Rc<dyn Fn()> = {
        let (settings, expander, shown) = (settings.clone(), expander.downgrade(), shown.clone());
        Rc::new(move || {
            let Some(expander) = expander.upgrade() else {
                return;
            };
            for row in shown.borrow_mut().drain(..) {
                expander.remove(&row);
            }
            let rows = rows_for(&user_rules(&settings));
            for rule in &rows {
                let row = rule_row(&settings, rule, &rows);
                expander.add_row(&row);
                shown.borrow_mut().push(row.upcast());
            }
            let add = adw::ActionRow::builder()
                .use_markup(false)
                .title(gettext("Add app…"))
                .activatable(true)
                .build();
            add.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
            let (settings, parent, taken) = (
                settings.clone(),
                expander.downgrade(),
                rows.iter().map(|r| r.app.clone()).collect::<Vec<_>>(),
            );
            add.connect_activated(move |_| {
                let Some(parent) = parent.upgrade() else {
                    return;
                };
                let settings = settings.clone();
                pick_app(&parent, &taken, move |app| {
                    let user = as_pairs(&user_rules(&settings));
                    store_user(
                        &settings,
                        &set_rule(&user, &app.key, Mode::Native(PLAIN_PASTE.to_string())),
                    );
                });
            });
            expander.add_row(&add);
            shown.borrow_mut().push(add.upcast());
        })
    };
    rebuild();
    // A combo or "Remove" inside a row changes the key: rebuild from an idle.
    let later = rebuild.clone();
    let id = settings.connect_changed(Some(PP_APP_RULES), move |_, _| {
        let later = later.clone();
        glib::idle_add_local_once(move || later());
    });
    let (settings, id) = (settings.clone(), RefCell::new(Some(id)));
    owner.connect_destroy(move |_| {
        if let Some(id) = id.borrow_mut().take() {
            settings.disconnect(id);
        }
    });
    expander
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();
    let owner: gtk::Widget = shell.root.clone().upcast();

    let group = adw::PreferencesGroup::builder()
        .title(gettext("Paste as Plain Text"))
        .build();
    let subtitle = if RESTORES_ALL_FORMATS {
        gettext("Pastes what you copied without color, font or formatting. The original stays on the clipboard.")
    } else {
        gettext(
            "Pastes what you copied without color, font or formatting. The original text stays on the clipboard.",
        )
    };
    let enabled = adw::SwitchRow::builder()
        .name("paste-plain-enabled")
        .title(gettext("Paste as plain text"))
        .subtitle(subtitle)
        .build();
    settings.bind("enabled", &enabled, "active").build();
    group.add(&enabled);
    let shortcut = shortcut_row(&settings, PP_SHORTCUT, &gettext("Shortcut"), OTHERS);
    shortcut.set_widget_name("paste-plain-shortcut");
    shortcut.set_subtitle(&gettext(
        "In browsers, terminals and LibreOffice the shortcut goes to the app's own plain paste.",
    ));
    group.add(&shortcut);
    let error = adw::ActionRow::builder()
        .use_markup(false)
        .title_lines(0)
        .visible(false)
        .build();
    error.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    group.add(&error);
    group.add(&rules_row(&settings, &owner));
    shell.page.add(&group);

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let error = error.downgrade();
    live::watch(proxy, ID, &owner, move |state: Value| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        if let Some(row) = error.upgrade() {
            match state["shortcut_error"].as_str() {
                Some(text) => {
                    row.set_title(text);
                    row.set_visible(true);
                }
                None => row.set_visible(false),
            }
        }
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subtitle_follows_the_g1_result_in_the_extension() {
        let source = include_str!("../../../extension/ubikit@furkan.github.io/clipboard/source.js");
        let line = format!("export const MULTI_MIME = {RESTORES_ALL_FORMATS};");
        assert!(
            source.contains(&line),
            "RESTORES_ALL_FORMATS must match MULTI_MIME in clipboard/source.js ({line})"
        );
    }

    #[test]
    fn user_rule_edits_keep_other_rules() {
        let user = vec![
            ("gedit".to_string(), Mode::Generic),
            ("code".to_string(), Mode::Native("<Control><Shift>v".into())),
        ];
        let changed = set_rule(&user, "gedit", Mode::Native("<Control><Shift>v".into()));
        assert_eq!(
            changed,
            vec![
                (
                    "gedit".to_string(),
                    Mode::Native("<Control><Shift>v".into())
                ),
                ("code".to_string(), Mode::Native("<Control><Shift>v".into())),
            ]
        );
        assert_eq!(set_rule(&user, "new", Mode::Generic).len(), 3);
        // Back to what the built-in rule says: no override is kept.
        let overridden = set_rule(&user, "firefox", Mode::Generic);
        assert_eq!(overridden.len(), 3);
        assert_eq!(
            set_rule(&overridden, "firefox", Mode::Native(PLAIN_PASTE.into())),
            user
        );
        assert_eq!(remove_rule(&user, "gedit"), vec![user[1].clone()]);
    }

    #[test]
    fn rows_are_builtins_without_overrides_then_user_rules() {
        let user = paste_rules::parse_user_rules(
            r#"{"firefox": "generic", "gedit": "native:<Control><Shift>v"}"#,
        );
        let rows = rows_for(&user);
        assert_eq!(rows.len(), 27);
        assert_eq!(rows.iter().filter(|r| r.app == "firefox").count(), 1);
        assert_eq!(rows.last().map(|r| r.app.as_str()), Some("gedit"));
        assert_eq!(
            native_accel_for("libreoffice-calc", &rows),
            "<Control><Alt><Shift>v"
        );
        assert_eq!(native_accel_for("gedit", &rows), "<Control><Shift>v");
        assert_eq!(native_accel_for("unknown", &rows), "<Control><Shift>v");
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Clipboard History settings (spec §17.2).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::clipboard::prefs::clean_app_list;
use ubikit_core::settings::{
    CH_AUTO_CLEAR_DELAY, CH_AUTO_CLEAR_DELAY_SECONDS, CH_AUTO_CLEAR_ON_LOCK,
    CH_AUTO_CLEAR_ON_SCREEN_OFF, CH_AUTO_CLEAR_ON_SLEEP, CH_IGNORED_APPS, CH_INCLUDE_IMAGES_FILES,
    CH_LIMIT, CH_SAVE_HISTORY, CH_SHORTCUT, CH_SHORTCUT_ENABLED, CH_SHOW_IN_PANEL,
    CH_SKIP_SENSITIVE, CH_TOPBAR_PREVIEW, CH_TOPBAR_PREVIEW_LENGTH, MIC_SHORTCUT, PP_SHORTCUT,
    QL_SHORTCUT, SH_SHORTCUT, SP_SHORTCUT, SWITCHER_SHORTCUT,
};

use crate::app_picker::{app_display, pick_app};
use crate::client::UbikitProxy;
use crate::i18n::fill;
use crate::live;
use crate::plain;
use crate::schemas;
use crate::shortcut_row::{shortcut_row, Other};

const ID: &str = "clipboard_history";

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
    Other {
        schema: "quick_launcher",
        key: QL_SHORTCUT,
    },
];

/// Combo order: 20 … 10000, then Unlimited (0).
pub const LIMIT_ORDER: [u32; 8] = [20, 50, 100, 250, 500, 1000, 10000, 0];

/// Combo position of a stored limit; a value outside the choices shows as 50
/// (the service reads it as 50 too, spec §13.1).
pub fn limit_index(limit: u32) -> u32 {
    let at = |v: u32| LIMIT_ORDER.iter().position(|x| *x == v);
    at(limit).or_else(|| at(50)).unwrap_or(0) as u32
}

/// `list` plus `raw` as an app key, cleaned as the service reads it (§13.1);
/// unchanged when blank, present or full.
pub fn with_app(list: &[String], raw: &str) -> Vec<String> {
    let mut all = list.to_vec();
    all.push(raw.to_string());
    clean_app_list(&all)
}

pub fn without_app(list: &[String], key: &str) -> Vec<String> {
    list.iter().filter(|k| *k != key).cloned().collect()
}

pub fn stats_text(pinned: u64, recent: u64) -> String {
    fill(
        &gettext("{} pinned · {} recent"),
        &[&pinned.to_string(), &recent.to_string()],
    )
}

fn bind_switch(settings: &gio::Settings, key: &str, row: adw::SwitchRow) -> adw::SwitchRow {
    settings.bind(key, &row, "active").build();
    row
}

/// The "Apps to skip" expander; its rows follow the setting.
fn ignored_apps_row(settings: &gio::Settings, owner: &gtk::Widget) -> adw::ExpanderRow {
    let expander = adw::ExpanderRow::builder()
        .name("clipboard-history-ignored-apps")
        .title(gettext("Apps to skip"))
        .subtitle(gettext(
            "Nothing you copy in these apps is saved to the history.",
        ))
        .build();
    let rows: Rc<RefCell<Vec<gtk::Widget>>> = Rc::default();

    let rebuild: Rc<dyn Fn()> = {
        let (settings, expander, rows) = (settings.clone(), expander.downgrade(), rows.clone());
        Rc::new(move || {
            let Some(expander) = expander.upgrade() else {
                return;
            };
            for row in rows.borrow_mut().drain(..) {
                expander.remove(&row);
            }
            let list: Vec<String> = settings
                .strv(CH_IGNORED_APPS)
                .iter()
                .map(|s| s.to_string())
                .collect();
            for key in &list {
                let (name, icon) = app_display(key);
                let row = plain::row(adw::ActionRow::new(), &name, key);
                let image = match icon {
                    Some(icon) => gtk::Image::from_gicon(&icon),
                    None => gtk::Image::from_icon_name("application-x-executable-symbolic"),
                };
                image.set_pixel_size(24);
                row.add_prefix(&image);
                let remove = gtk::Button::builder()
                    .icon_name("user-trash-symbolic")
                    .tooltip_text(gettext("Remove"))
                    .valign(gtk::Align::Center)
                    .css_classes(["flat"])
                    .build();
                let (settings, key) = (settings.clone(), key.clone());
                remove.connect_clicked(move |_| {
                    let list: Vec<String> = settings
                        .strv(CH_IGNORED_APPS)
                        .iter()
                        .map(|s| s.to_string())
                        .collect();
                    let next = without_app(&list, &key);
                    let refs: Vec<&str> = next.iter().map(String::as_str).collect();
                    let _ = settings.set_strv(CH_IGNORED_APPS, refs.as_slice());
                });
                row.add_suffix(&remove);
                expander.add_row(&row);
                rows.borrow_mut().push(row.upcast());
            }
            let add_row = adw::ActionRow::builder()
                .use_markup(false)
                .title(gettext("Add app…"))
                .activatable(true)
                .build();
            add_row.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
            let (settings, picker_parent) = (settings.clone(), expander.downgrade());
            add_row.connect_activated(move |_| {
                let Some(parent) = picker_parent.upgrade() else {
                    return;
                };
                let current: Vec<String> = settings
                    .strv(CH_IGNORED_APPS)
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
                let settings = settings.clone();
                pick_app(&parent, &current, move |app| {
                    let list: Vec<String> = settings
                        .strv(CH_IGNORED_APPS)
                        .iter()
                        .map(|s| s.to_string())
                        .collect();
                    let next = with_app(&list, &app.key);
                    let refs: Vec<&str> = next.iter().map(String::as_str).collect();
                    let _ = settings.set_strv(CH_IGNORED_APPS, refs.as_slice());
                });
            });
            expander.add_row(&add_row);
            rows.borrow_mut().push(add_row.upcast());
        })
    };
    rebuild();
    // A "Remove" click changes the key from inside the clicked row: rebuild later.
    let later = rebuild.clone();
    let id = settings.connect_changed(Some(CH_IGNORED_APPS), move |_, _| {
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

fn history_group(settings: &gio::Settings, owner: &gtk::Widget) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Clipboard history"))
        .build();
    group.add(&bind_switch(
        settings,
        "enabled",
        adw::SwitchRow::builder()
            .name("clipboard-history-enabled")
            .title(gettext("Enabled"))
            .build(),
    ));
    group.add(&bind_switch(
        settings,
        CH_SAVE_HISTORY,
        adw::SwitchRow::builder()
            .name("clipboard-history-save")
            .title(gettext("Save clipboard history"))
            .subtitle(gettext(
                "Keeps what you copy so you can use it again later. Everything stays on this computer and can be cleared at any time.",
            ))
            .build(),
    ));

    let mut labels: Vec<String> = LIMIT_ORDER[..7].iter().map(|n| n.to_string()).collect();
    labels.push(gettext("Unlimited"));
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let limit = adw::ComboRow::builder()
        .name("clipboard-history-limit")
        .title(gettext("Limit"))
        .subtitle(gettext("Pinned items don't count toward the limit."))
        .model(&gtk::StringList::new(&refs))
        .build();
    settings
        .bind(CH_LIMIT, &limit, "selected")
        .mapping(|v, _| {
            let n: u32 = v.get()?;
            Some(limit_index(n).to_value())
        })
        .set_mapping(|v, _| {
            let i: u32 = v.get().ok()?;
            LIMIT_ORDER.get(i as usize).map(|n| n.to_variant())
        })
        .build();
    group.add(&limit);

    group.add(&bind_switch(
        settings,
        CH_INCLUDE_IMAGES_FILES,
        adw::SwitchRow::builder()
            .name("clipboard-history-images")
            .title(gettext("Also save copied images and files"))
            .build(),
    ));
    group.add(&bind_switch(
        settings,
        CH_SKIP_SENSITIVE,
        adw::SwitchRow::builder()
            .name("clipboard-history-sensitive")
            .title(gettext("Skip text that looks sensitive"))
            .subtitle(gettext(
                "Text that looks like a password, key or token is not saved. Copies marked by password managers are always skipped.",
            ))
            .build(),
    ));
    group.add(&ignored_apps_row(settings, owner));
    group
}

struct ShortcutGroup {
    group: adw::PreferencesGroup,
    takeover: adw::ActionRow,
    error: adw::ActionRow,
}

fn shortcut_group(settings: &gio::Settings) -> ShortcutGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Shortcut and appearance"))
        .build();
    let on = bind_switch(
        settings,
        CH_SHORTCUT_ENABLED,
        adw::SwitchRow::builder()
            .name("clipboard-history-shortcut-enabled")
            .title(gettext("History shortcut"))
            .build(),
    );
    group.add(&on);
    let shortcut = shortcut_row(settings, CH_SHORTCUT, &gettext("Shortcut"), OTHERS);
    shortcut.set_widget_name("clipboard-history-shortcut");
    on.bind_property("active", &shortcut, "visible")
        .sync_create()
        .build();
    group.add(&shortcut);

    let takeover = adw::ActionRow::builder()
        .use_markup(false)
        .title(gettext(
            "Super+V used to open the notification list in GNOME. Ubikit took this shortcut from the notification list; Super+M keeps working. It is given back when the feature is removed.",
        ))
        .title_lines(0)
        .visible(false)
        .build();
    takeover.add_prefix(&gtk::Image::from_icon_name("dialog-information-symbolic"));
    group.add(&takeover);
    let error = adw::ActionRow::builder()
        .use_markup(false)
        .title_lines(0)
        .visible(false)
        .build();
    error.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    group.add(&error);

    group.add(&bind_switch(
        settings,
        CH_SHOW_IN_PANEL,
        adw::SwitchRow::builder()
            .name("clipboard-history-show-in-panel")
            .title(gettext("Show in panel"))
            .build(),
    ));
    let topbar = adw::ExpanderRow::builder()
        .name("clipboard-history-topbar-preview")
        .title(gettext("Show latest copy in the top bar"))
        .show_enable_switch(true)
        .build();
    settings
        .bind(CH_TOPBAR_PREVIEW, &topbar, "enable-expansion")
        .build();
    let length = adw::SpinRow::with_range(5.0, 50.0, 1.0);
    length.set_widget_name("clipboard-history-topbar-length");
    length.set_title(&gettext("Characters to show"));
    length.set_snap_to_ticks(true);
    settings
        .bind(CH_TOPBAR_PREVIEW_LENGTH, &length, "value")
        .build();
    topbar.add_row(&length);
    group.add(&topbar);
    ShortcutGroup {
        group,
        takeover,
        error,
    }
}

fn auto_clear_group(settings: &gio::Settings) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Automatic clearing"))
        .description(gettext(
            "Clears the system clipboard only. Items already saved stay in the history. The selection you paste with a middle click is cleared too.",
        ))
        .build();
    let delay = adw::ExpanderRow::builder()
        .name("clipboard-auto-clear-delay")
        .title(gettext("Auto clear clipboard after a delay"))
        .show_enable_switch(true)
        .build();
    settings
        .bind(CH_AUTO_CLEAR_DELAY, &delay, "enable-expansion")
        .build();
    let seconds = adw::SpinRow::with_range(5.0, 3600.0, 1.0);
    seconds.set_title(&gettext("Delay (seconds)"));
    seconds.set_snap_to_ticks(true);
    settings
        .bind(CH_AUTO_CLEAR_DELAY_SECONDS, &seconds, "value")
        .build();
    delay.add_row(&seconds);
    group.add(&delay);
    group.add(&bind_switch(
        settings,
        CH_AUTO_CLEAR_ON_SLEEP,
        adw::SwitchRow::builder()
            .name("clipboard-auto-clear-sleep")
            .title(gettext("Clear clipboard when the computer sleeps"))
            .build(),
    ));
    group.add(&bind_switch(
        settings,
        CH_AUTO_CLEAR_ON_SCREEN_OFF,
        adw::SwitchRow::builder()
            .name("clipboard-auto-clear-screen-off")
            .title(gettext("Clear clipboard when the screen turns off"))
            .build(),
    ));
    group.add(&bind_switch(
        settings,
        CH_AUTO_CLEAR_ON_LOCK,
        adw::SwitchRow::builder()
            .name("clipboard-auto-clear-lock")
            .title(gettext("Clear clipboard on screen lock"))
            .build(),
    ));
    group
}

fn storage_dir() -> std::path::PathBuf {
    glib::user_data_dir().join("ubikit").join("clipboard")
}

/// `/home/me/.local/share/ubikit/clipboard` → `~/.local/share/ubikit/clipboard`.
fn tilde(path: &std::path::Path) -> String {
    let home = glib::home_dir();
    match path.strip_prefix(&home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn confirm_clear(
    parent: &gtk::Widget,
    proxy: &UbikitProxy<'static>,
    toast: &glib::WeakRef<adw::ToastOverlay>,
    recent: u64,
) {
    let alert = adw::AlertDialog::new(
        Some(&fill(
            &gettext("Clear unpinned ({})?"),
            &[&recent.to_string()],
        )),
        Some(&gettext(
            "Pinned items stay, and so does anything copied after this. This can't be undone.",
        )),
    );
    alert.add_response("cancel", &gettext("Cancel"));
    alert.add_response("clear", &gettext("Clear"));
    alert.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
    alert.set_default_response(Some("cancel"));
    alert.set_close_response("cancel");
    let (proxy, toast) = (proxy.clone(), toast.clone());
    alert.connect_response(Some("clear"), move |_, _| {
        live::send(&proxy, ID, &toast, "clear_unpinned", json!({}));
    });
    alert.present(Some(parent));
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();
    let owner: gtk::Widget = shell.root.clone().upcast();

    shell.page.add(&history_group(&settings, &owner));
    let shortcuts = shortcut_group(&settings);
    shell.page.add(&shortcuts.group);
    shell.page.add(&auto_clear_group(&settings));

    let saved = adw::PreferencesGroup::builder()
        .title(gettext("Saved items"))
        .build();
    let stats = adw::ActionRow::builder()
        .name("clipboard-history-stats")
        .use_markup(false)
        .title(gettext("Saved items"))
        .build();
    let clear = gtk::Button::builder()
        .label(gettext("Clear unpinned"))
        .valign(gtk::Align::Center)
        .css_classes(["destructive-action"])
        .sensitive(false)
        .build();
    stats.add_suffix(&clear);
    saved.add(&stats);
    let recent: Rc<std::cell::Cell<u64>> = Rc::default();
    {
        let (proxy, toast, recent) = (proxy.clone(), shell.root.downgrade(), recent.clone());
        clear.connect_clicked(move |button| {
            confirm_clear(button.upcast_ref(), &proxy, &toast, recent.get());
        });
    }
    let storage = adw::ActionRow::builder()
        .name("clipboard-history-storage")
        .use_markup(false)
        .title(gettext("Storage location"))
        .subtitle(gettext("Not encrypted; only your account can read it."))
        .build();
    let path = gtk::Label::builder()
        .label(tilde(&storage_dir()))
        .css_classes(["dim-label"])
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .build();
    storage.add_suffix(&path);
    let open = gtk::Button::builder()
        .label(gettext("Open folder"))
        .valign(gtk::Align::Center)
        .build();
    let open_toast = shell.root.downgrade();
    open.connect_clicked(move |button| {
        let toast = open_toast.clone();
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
    storage.add_suffix(&open);
    saved.add(&storage);
    shell.page.add(&saved);

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let (takeover, error) = (shortcuts.takeover.downgrade(), shortcuts.error.downgrade());
    let (stats, clear) = (stats.downgrade(), clear.downgrade());
    live::watch(proxy, ID, &owner, move |state: Value| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        if let Some(row) = takeover.upgrade() {
            row.set_visible(state["takeover"]["active"] == true);
        }
        if let Some(row) = error.upgrade() {
            match state["shortcut_error"].as_str() {
                Some(text) => {
                    row.set_title(text);
                    row.set_visible(true);
                }
                None => row.set_visible(false),
            }
        }
        let pinned = state["counts"]["pinned"].as_u64().unwrap_or(0);
        let r = state["counts"]["recent"].as_u64().unwrap_or(0);
        recent.set(r);
        if let Some(row) = stats.upgrade() {
            row.set_subtitle(&stats_text(pinned, r));
        }
        if let Some(button) = clear.upgrade() {
            button.set_sensitive(state["status"] == "running" && r > 0);
        }
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_combo_lists_every_choice_with_unlimited_last() {
        let mut sorted = LIMIT_ORDER.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, ubikit_core::clipboard::LIMIT_CHOICES.to_vec());
        assert_eq!(LIMIT_ORDER[7], 0);
        assert_eq!(limit_index(20), 0);
        assert_eq!(limit_index(0), 7);
        assert_eq!(limit_index(10000), 6);
        assert_eq!(limit_index(7), 1, "an off-list value shows as 50");
    }

    #[test]
    fn ignored_apps_are_normalized_unique_and_capped() {
        let list = vec!["firefox".to_string()];
        assert_eq!(
            with_app(&list, "Org.KeePassXC.KeePassXC.desktop"),
            vec!["firefox".to_string(), "org.keepassxc.keepassxc".to_string()]
        );
        assert_eq!(with_app(&list, "FIREFOX"), list);
        assert_eq!(with_app(&list, "   "), list);
        let full: Vec<String> = (0..256).map(|i| format!("app{i}")).collect();
        assert_eq!(with_app(&full, "one-more").len(), 256);
        assert_eq!(without_app(&list, "firefox"), Vec::<String>::new());
    }

    #[test]
    fn stats_text_counts_pinned_and_recent() {
        assert_eq!(stats_text(2, 37), "2 pinned · 37 recent");
    }
}

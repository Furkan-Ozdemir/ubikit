// SPDX-License-Identifier: GPL-3.0-or-later
//! General page: Ubikit's language (spec §27), export and import settings.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::catalog::ROOT_SCHEMA;
use ubikit_core::settings::{KEY_LANGUAGE, LANGUAGES};

use crate::client::{self, ImportReport, UbikitProxy};
use crate::plain;

/// How long "Apply now" waits for the restarted service before reopening.
const RESTART_WAIT_MS: u64 = 15_000;
const RESTART_POLL_MS: u64 = 200;

pub fn build(
    proxy: UbikitProxy<'static>,
    window: &adw::ApplicationWindow,
    toast: &adw::ToastOverlay,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    if let Some(language) = language_group(proxy.clone(), toast) {
        page.add(&language);
    }
    let group = adw::PreferencesGroup::builder()
        .name("general-backup")
        .title(gettext("Back Up Settings"))
        .description(gettext(
            "Move your Ubikit setup to another computer or restore it later.",
        ))
        .build();

    let (row, export) = button_row(
        &group,
        &gettext("Export Settings"),
        &gettext("Save every Ubikit setting to a JSON file."),
        &gettext("Export…"),
    );
    row.set_widget_name("general-export");
    let (weak, export_proxy, toast) = (window.downgrade(), proxy.clone(), toast.clone());
    export.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            export_to_file(&window, export_proxy.clone(), toast.clone());
        }
    });

    let (row, import) = button_row(
        &group,
        &gettext("Import Settings"),
        &gettext(
            "Replace your settings with a saved file. A file that is not valid changes nothing.",
        ),
        &gettext("Import…"),
    );
    row.set_widget_name("general-import");
    let weak = window.downgrade();
    import.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            import_from_file(&window, proxy.clone());
        }
    });

    page.add(&group);
    page
}

/// The combo labels, in `LANGUAGES` order.
fn language_labels() -> [String; 3] {
    [
        gettext("System language"),
        // Each language in its own language: never translated.
        "Türkçe".to_string(),
        "English".to_string(),
    ]
}

fn language_index(value: &str) -> u32 {
    let value = ubikit_core::language::choice(Some(value));
    LANGUAGES.iter().position(|l| *l == value).unwrap_or(0) as u32
}

fn language_value(index: u32) -> Option<&'static str> {
    LANGUAGES.get(index as usize).copied()
}

/// Whether the key now asks for another language than this process or the
/// service runs in (`service`: its `GetCatalog` `language`, `None` while
/// unknown or from an older service).
fn needs_restart(started: &str, service: Option<&str>, current: &str) -> bool {
    use ubikit_core::language::choice;
    let wanted = choice(Some(current));
    choice(Some(started)) != wanted || service.is_some_and(|s| choice(Some(s)) != wanted)
}

/// The "Language" row and, once it changes, "Restart Ubikit to apply".
/// `None` when the installed schema has no `language` key.
fn language_group(
    proxy: UbikitProxy<'static>,
    toast: &adw::ToastOverlay,
) -> Option<adw::PreferencesGroup> {
    let settings = crate::schemas::open(ROOT_SCHEMA)?;
    if !settings.settings_schema()?.has_key(KEY_LANGUAGE) {
        return None;
    }
    let group = adw::PreferencesGroup::new();
    let labels = language_labels();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let row = adw::ComboRow::builder()
        .name("language")
        .title(gettext("Language"))
        .model(&gtk::StringList::new(&labels))
        .build();
    settings
        .bind(KEY_LANGUAGE, &row, "selected")
        .mapping(|v, _| {
            let s: String = v.get()?;
            Some(language_index(&s).to_value())
        })
        .set_mapping(|v, _| {
            let i: u32 = v.get().ok()?;
            language_value(i).map(|s| s.to_variant())
        })
        .build();
    group.add(&row);

    let restart = adw::ActionRow::builder()
        .name("language-restart")
        .title(gettext("Restart Ubikit to apply"))
        .build();
    let apply = gtk::Button::builder()
        .label(gettext("Apply now"))
        .valign(gtk::Align::Center)
        .css_classes(["suggested-action"])
        .build();
    restart.add_suffix(&apply);
    // The language ubikitd runs in, once GetCatalog answers.
    let service: Rc<RefCell<Option<String>>> = Rc::default();
    let pending = {
        let service = service.clone();
        move |settings: &gio::Settings| {
            let started = ubikit_core::language::started();
            needs_restart(
                started,
                service.borrow().as_deref(),
                &settings.string(KEY_LANGUAGE),
            )
        }
    };
    restart.set_visible(pending(&settings));
    group.add(&restart);
    {
        let (weak, settings, proxy, pending) = (
            restart.downgrade(),
            settings.downgrade(),
            proxy.clone(),
            pending.clone(),
        );
        glib::spawn_future_local(async move {
            let Ok(text) = proxy.get_catalog().await else {
                return;
            };
            let Ok(catalog) = client::Catalog::parse(&text) else {
                return;
            };
            *service.borrow_mut() = catalog.language;
            if let (Some(restart), Some(settings)) = (weak.upgrade(), settings.upgrade()) {
                restart.set_visible(pending(&settings));
            }
        });
    }
    let weak = restart.downgrade();
    let changed = settings.connect_changed(Some(KEY_LANGUAGE), move |settings, _| {
        if let Some(restart) = weak.upgrade() {
            restart.set_visible(pending(settings));
        }
    });
    let (watched, changed) = (settings.clone(), RefCell::new(Some(changed)));
    group.connect_destroy(move |_| {
        if let Some(id) = changed.borrow_mut().take() {
            watched.disconnect(id);
        }
    });
    let toast = toast.clone();
    apply.connect_clicked(move |button| {
        button.set_sensitive(false);
        let (button, proxy, toast) = (button.downgrade(), proxy.clone(), toast.clone());
        glib::spawn_future_local(async move {
            if let Err(e) = restart_and_reopen(proxy).await {
                let text = format!("{}: {e}", gettext("Could not restart Ubikit"));
                toast.add_toast(adw::Toast::new(&glib::markup_escape_text(&text)));
                if let Some(button) = button.upgrade() {
                    button.set_sensitive(true);
                }
            }
        });
    });
    Some(group)
}

/// Asks ubikitd to restart (it first quits the scratchpad and the shelf with
/// their saves), waits for the new service, then runs this app again on the
/// General page so it starts in the new language. Returns only on failure.
async fn restart_and_reopen(proxy: UbikitProxy<'static>) -> Result<(), String> {
    let bus = zbus::fdo::DBusProxy::new(proxy.inner().connection())
        .await
        .map_err(|e| e.to_string())?;
    let name = proxy.inner().destination().to_owned();
    let before = bus.get_name_owner(name.clone()).await.ok();
    proxy.restart().await.map_err(|e| client::error_text(&e))?;
    for _ in 0..RESTART_WAIT_MS / RESTART_POLL_MS {
        glib::timeout_future(Duration::from_millis(RESTART_POLL_MS)).await;
        match bus.get_name_owner(name.clone()).await {
            Ok(owner) if Some(&owner) != before.as_ref() => break,
            _ => {}
        }
    }
    Err(reopen().to_string())
}

/// Replaces this process with a new ubikit-settings; returns only on failure.
fn reopen() -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return e,
    };
    // A value changed a moment ago must reach dconf before this process goes.
    gio::Settings::sync();
    let mut command = std::process::Command::new(exe);
    command.arg("--page=general");
    // The new process reads the key itself, from the session's LANGUAGE.
    ubikit_core::language::restore_for_child(&mut command);
    command.exec()
}

fn button_row(
    group: &adw::PreferencesGroup,
    title: &str,
    subtitle: &str,
    label: &str,
) -> (adw::ActionRow, gtk::Button) {
    let row = plain::row(adw::ActionRow::new(), title, subtitle);
    let button = gtk::Button::builder()
        .label(label)
        .valign(gtk::Align::Center)
        .build();
    row.add_suffix(&button);
    group.add(&row);
    (row, button)
}

fn json_filter() -> gtk::FileFilter {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(&gettext("Ubikit settings (JSON)")));
    filter.add_pattern("*.json");
    filter
}

fn export_to_file(
    window: &adw::ApplicationWindow,
    proxy: UbikitProxy<'static>,
    toast: adw::ToastOverlay,
) {
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Export Settings"))
        .initial_name("ubikit-settings.json")
        .default_filter(&json_filter())
        .modal(true)
        .build();
    dialog.save(Some(window), gio::Cancellable::NONE, move |result| {
        // Cancelling the dialog is not an error.
        let Some(path) = result.ok().and_then(|file| file.path()) else {
            return;
        };
        glib::spawn_future_local(async move {
            let outcome = match proxy.export_settings().await {
                Ok(json) => std::fs::write(&path, json).map_err(|e| e.to_string()),
                Err(e) => Err(client::error_text(&e)),
            };
            let text = match outcome {
                Ok(()) => gettext("Settings exported"),
                Err(e) => format!("{}: {e}", gettext("Export failed")),
            };
            toast.add_toast(adw::Toast::new(&glib::markup_escape_text(&text)));
        });
    });
}

fn import_from_file(window: &adw::ApplicationWindow, proxy: UbikitProxy<'static>) {
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Import Settings"))
        .default_filter(&json_filter())
        .modal(true)
        .build();
    let weak = window.downgrade();
    dialog.open(Some(window), gio::Cancellable::NONE, move |result| {
        let Some(path) = result.ok().and_then(|file| file.path()) else {
            return;
        };
        glib::spawn_future_local(async move {
            let (heading, body) = match std::fs::read_to_string(&path) {
                Err(e) => (gettext("Import failed"), e.to_string()),
                Ok(text) => match proxy.import_settings(&text).await {
                    Ok(report) => import_summary(&report),
                    Err(e) => (gettext("Import failed"), client::error_text(&e)),
                },
            };
            let alert = adw::AlertDialog::new(Some(&heading), Some(&body));
            alert.add_response("close", &gettext("Close"));
            alert.present(weak.upgrade().as_ref());
        });
    });
}

/// Heading and body for the import result dialog.
pub fn import_summary(report_json: &str) -> (String, String) {
    let report: ImportReport = match serde_json::from_str(report_json) {
        Ok(report) => report,
        Err(e) => return (gettext("Import failed"), e.to_string()),
    };
    let applied = gettext("Settings applied: {}").replace("{}", &report.applied.to_string());
    let body = if report.skipped.is_empty() {
        applied
    } else {
        format!(
            "{applied}\n\n{}\n{}",
            gettext("Skipped because this version does not know them:"),
            report.skipped.join("\n")
        )
    };
    (gettext("Settings imported"), body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_rows_follow_the_key() {
        assert_eq!(language_labels(), ["System language", "Türkçe", "English"]);
        assert_eq!(language_index("system"), 0);
        assert_eq!(language_index("tr"), 1);
        assert_eq!(language_index("en"), 2);
        assert_eq!(language_index("de"), 0);
        assert_eq!(language_value(1), Some("tr"));
        assert_eq!(language_value(3), None);
        assert!(needs_restart("system", Some("system"), "tr"));
        assert!(needs_restart("tr", Some("tr"), "en"));
        assert!(!needs_restart("tr", Some("tr"), "tr"));
        // An unknown value counts as "system".
        assert!(!needs_restart("system", Some("system"), "de"));
        // Settings reopened in the new language, ubikitd still in the old one.
        assert!(needs_restart("tr", Some("system"), "tr"));
        assert!(needs_restart("en", Some("de"), "en"));
        // The service's language is not known (yet, or an older service).
        assert!(!needs_restart("tr", None, "tr"));
        assert!(needs_restart("system", None, "tr"));
    }

    #[test]
    fn import_summary_lists_skipped_keys() {
        assert_eq!(
            import_summary(r#"{"applied": 7, "skipped": []}"#),
            (
                "Settings imported".to_string(),
                "Settings applied: 7".to_string()
            )
        );
        let (_, body) = import_summary(r#"{"applied": 2, "skipped": ["a/b", "c/d"]}"#);
        assert!(body.starts_with("Settings applied: 2\n\n"));
        assert!(body.ends_with("a/b\nc/d"));
        assert_eq!(import_summary("nope").0, "Import failed");
    }
}

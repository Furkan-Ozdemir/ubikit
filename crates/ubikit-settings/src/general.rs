// SPDX-License-Identifier: GPL-3.0-or-later
//! General page: export and import settings.

use adw::prelude::*;
use gettextrs::gettext;

use crate::client::{self, ImportReport, UbikitProxy};

pub fn build(
    proxy: UbikitProxy<'static>,
    window: &adw::ApplicationWindow,
    toast: &adw::ToastOverlay,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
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

fn button_row(
    group: &adw::PreferencesGroup,
    title: &str,
    subtitle: &str,
    label: &str,
) -> (adw::ActionRow, gtk::Button) {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(title)
        .subtitle(subtitle)
        .build();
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

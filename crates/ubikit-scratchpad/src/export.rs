// SPDX-License-Identifier: GPL-3.0-or-later
//! "Save as file" (spec §10.3, §16/4): a UTF-8 text file at the path the user
//! picks in the GTK file dialog, which asks before replacing a file.

use gettextrs::gettext;
use gtk::prelude::*;

use crate::logic::export_name;

fn today() -> (i32, u32, u32) {
    glib::DateTime::now_local()
        .map(|d| (d.year(), d.month() as u32, d.day_of_month() as u32))
        .unwrap_or((1970, 1, 1))
}

/// Ok(true) once written, Ok(false) if the user cancelled.
pub async fn save(window: &gtk::Window, pad_name: &str, text: String) -> Result<bool, String> {
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Save as file"))
        .initial_name(export_name(pad_name, today()))
        .modal(true)
        .build();
    let file = match dialog.save_future(Some(window)).await {
        Ok(file) => file,
        Err(e)
            if e.matches(gtk::DialogError::Dismissed) || e.matches(gtk::DialogError::Cancelled) =>
        {
            return Ok(false)
        }
        Err(e) => return Err(e.message().to_string()),
    };
    file.replace_contents_future(text.into_bytes(), None, false, gio::FileCreateFlags::NONE)
        .await
        .map(|_| true)
        .map_err(|(_, e)| e.message().to_string())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-scratchpad: B1 build check (spec §4.3); replaced by the scratchpad app in Task 17.

// The window that uses these rules lands in the next commit.
#[allow(dead_code)]
mod logic;

use adw::prelude::*;
#[cfg(feature = "sourceview")]
use sourceview5::prelude::*;

const APP_ID: &str = "io.github.furkan.Ubikit.Scratchpad";

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(|app| {
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .default_width(380)
            .default_height(300)
            .content(&editor())
            .build();
        window.present();
    });
    app.run()
}

#[cfg(feature = "sourceview")]
fn editor() -> gtk::Widget {
    let buffer = sourceview5::Buffer::new(None);
    let settings = sourceview5::SearchSettings::new();
    settings.set_search_text(Some("a"));
    settings.set_case_sensitive(false);
    let search = sourceview5::SearchContext::new(&buffer, Some(&settings));
    search.set_highlight(true);
    sourceview5::View::with_buffer(&buffer).upcast()
}

#[cfg(not(feature = "sourceview"))]
fn editor() -> gtk::Widget {
    gtk::TextView::new().upcast()
}

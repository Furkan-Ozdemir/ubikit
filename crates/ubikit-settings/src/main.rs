// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-settings: the Features hub, feature settings and the first-run wizard.

mod app_picker;
mod audio_priority;
mod client;
mod clipboard_history;
mod device_list;
mod general;
mod hub;
mod i18n;
mod keep_awake;
mod labels;
mod landing;
mod live;
mod mic_mute;
mod mixer;
mod monitor;
mod nautilus_cut_paste;
mod output_switcher;
mod paste_plain;
mod preset_offer;
mod request;
mod schemas;
mod search;
mod shortcut_conflicts;
mod shortcut_row;
mod url_cleaner;
mod window;
mod wizard;

use adw::prelude::*;

use request::Request;

const APP_ID: &str = "io.github.furkan.Ubikit";

fn main() -> glib::ExitCode {
    i18n::init();
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(|_| load_css());
    app.connect_command_line(|app, cmdline| {
        let args: Vec<String> = cmdline
            .arguments()
            .iter()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        match Request::parse(&args) {
            Request::Wizard => wizard::present(app),
            Request::Page(page) => window::present(app, &page),
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}

/// Styles shared by the sound pages (amber for volumes above 100%), the
/// settings search highlight and the System Monitor's top bar preview.
fn load_css() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&format!(
        ".ubikit-boost {{ color: #e5a50a; }} scale.ubikit-boost trough highlight {{ background: #e5a50a; }}{}{}",
        landing::CSS,
        monitor::CSS
    ));
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

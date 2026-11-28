// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-settings: the Features hub, feature settings and the first-run wizard.

mod app_mgmt;
mod app_picker;
mod audio_priority;
mod cleaning_mode;
mod client;
mod clipboard_history;
mod device_list;
mod general;
mod hub;
mod i18n;
mod install_package;
mod keep_awake;
mod labels;
mod landing;
mod live;
mod mic_mute;
mod mixer;
mod monitor;
mod nautilus_cut_paste;
mod output_switcher;
mod package_installer;
mod paste_plain;
mod plain;
mod port_manager;
mod preset_offer;
mod quick_launcher;
mod quick_toggles;
mod request;
mod schemas;
mod scratchpad;
mod search;
mod shelf;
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
            Request::InstallPackage(path) => {
                // A relative path names a file in the caller's directory.
                let path = match cmdline.cwd() {
                    Some(cwd) => cwd.join(path),
                    None => path,
                };
                // Keep the app alive while the service connection is made.
                let hold = app.hold();
                let app = app.clone();
                glib::spawn_future_local(async move {
                    let _hold = hold;
                    match client::connect().await {
                        Ok(proxy) => install_package::present(&app, proxy, path),
                        Err(e) => {
                            eprintln!("ubikit-settings: {e}");
                            window::present(&app, "hub");
                        }
                    }
                });
            }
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

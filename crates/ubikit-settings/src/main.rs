// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-settings: the Features hub, feature settings and the first-run wizard.

mod client;
mod general;
mod hub;
mod i18n;
mod keep_awake;
mod labels;
mod request;
mod schemas;
mod window;

use adw::prelude::*;

use request::Request;

const APP_ID: &str = "io.github.furkan.Ubikit";

fn main() -> glib::ExitCode {
    i18n::init();
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_command_line(|app, cmdline| {
        let args: Vec<String> = cmdline
            .arguments()
            .iter()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        match Request::parse(&args) {
            // Shown as the hub until the wizard exists.
            Request::Wizard => window::present(app, "hub"),
            Request::Page(page) => window::present(app, &page),
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}

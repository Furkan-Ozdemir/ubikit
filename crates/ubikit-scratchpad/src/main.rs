// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-scratchpad: the Scratchpad window, D-Bus activated by ubikitd
//! (spec §10.2). ubikitd calls the parameterless GApplication actions show,
//! hide, toggle and quit (§27); the extension places the window.

mod client;
mod editor;
mod export;
mod format_bar;
mod i18n;
mod logic;
mod preview;
mod window;

use std::rc::Rc;

use adw::prelude::*;

use window::ScratchpadUi;

pub const APP_ID: &str = "io.github.furkan.Ubikit.Scratchpad";
/// SIGTERM on Linux; `pkill` at install time sends it (§21).
const SIGTERM: i32 = 15;
/// How long SIGTERM waits for the last saves before leaving anyway.
const TERM_GRACE_MS: u64 = 3000;

fn main() -> glib::ExitCode {
    i18n::init();
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.set_inactivity_timeout(logic::IDLE_EXIT_MS);
    let ui = ScratchpadUi::new(&app);
    let startup_ui = Rc::downgrade(&ui);
    app.connect_startup(move |app| {
        let Some(ui) = startup_ui.upgrade() else {
            return;
        };
        ui.attach_css(load_css());
        for (action, accel) in window::ACCELS {
            app.set_accels_for_action(action, &[accel]);
        }
        ui.attach_client();
    });
    install_actions(&app, &ui);
    // Started by hand (not as a D-Bus service): open the window.
    let activate_ui = Rc::downgrade(&ui);
    app.connect_activate(move |_| {
        if let Some(ui) = activate_ui.upgrade() {
            ui.show();
        }
    });
    let term_ui = Rc::downgrade(&ui);
    glib_unix::unix_signal_add_local(SIGTERM, move || {
        if let Some(ui) = term_ui.upgrade() {
            ui.terminate(TERM_GRACE_MS);
        }
        glib::ControlFlow::Break
    });
    app.run()
}

fn install_actions(app: &adw::Application, ui: &Rc<ScratchpadUi>) {
    let actions: [(&str, window::UiAction); 4] = [
        ("show", |ui| ui.show()),
        ("hide", |ui| ui.request_hide(true)),
        ("toggle", |ui| ui.toggle()),
        // ubikitd's Restart and Quit (spec §27, §28): leaves only once
        // everything is saved; SIGTERM keeps the best-effort `terminate`.
        ("quit", |ui| ui.quit_saved()),
    ];
    for (name, f) in actions {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(ui);
        action.connect_activate(move |_, _| {
            if let Some(ui) = weak.upgrade() {
                f(&ui);
            }
        });
        app.add_action(&action);
    }
}

/// Adds the static style and returns the provider for the live settings.
fn load_css() -> gtk::CssProvider {
    let dynamic = gtk::CssProvider::new();
    let Some(display) = gtk::gdk::Display::default() else {
        return dynamic;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    gtk::style_context_add_provider_for_display(
        &display,
        &dynamic,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
    dynamic
}

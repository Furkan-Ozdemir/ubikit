// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-shelf: the Shelf window, D-Bus activated by ubikitd (spec §10.2).
//! ubikitd calls the GApplication actions show/toggle (s reason, i x, i y),
//! hide, drag-ended and quit (§27); the extension places the window.

mod client;
mod dnd;
mod i18n;
mod tiles;
mod window;

use std::rc::Rc;

use adw::prelude::*;

use window::ShelfUi;

pub const APP_ID: &str = "io.github.furkan.Ubikit.Shelf";
/// The process leaves 60 s after its window is gone (§10.2, §21).
const IDLE_EXIT_MS: u32 = 60_000;
/// `quit` leaves after the window's fade-out and its last report (§27). It
/// follows a click on "Apply now" in Settings, so no drag onto the shelf is
/// in progress; a drop already sent is kept by ubikitd, which is still up.
const QUIT_DELAY_MS: u64 = 300;

fn main() -> glib::ExitCode {
    i18n::init();
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.set_inactivity_timeout(IDLE_EXIT_MS);
    let ui = ShelfUi::new(&app);
    let startup_ui = ui.clone();
    app.connect_startup(move |_| {
        load_css();
        startup_ui.attach_client();
    });
    install_actions(&app, &ui);
    // Started by hand (not as a D-Bus service): show the card.
    let activate_ui = ui.clone();
    app.connect_activate(move |_| activate_ui.show("panel"));
    app.run()
}

fn install_actions(app: &adw::Application, ui: &Rc<ShelfUi>) {
    let triple = glib::VariantTy::new("(sii)").expect("valid variant type");
    for (name, toggle) in [("show", false), ("toggle", true)] {
        let action = gio::SimpleAction::new(name, Some(triple));
        let ui = Rc::downgrade(ui);
        action.connect_activate(move |_, param| {
            let Some(ui) = ui.upgrade() else { return };
            let reason = param
                .and_then(|p| p.get::<(String, i32, i32)>())
                .map(|(reason, _, _)| reason)
                .unwrap_or_else(|| "panel".to_string());
            if toggle {
                ui.toggle(&reason);
            } else {
                ui.show(&reason);
            }
        });
        app.add_action(&action);
    }
    let hide = gio::SimpleAction::new("hide", None);
    let weak = Rc::downgrade(ui);
    hide.connect_activate(move |_, _| {
        if let Some(ui) = weak.upgrade() {
            ui.hide();
        }
    });
    app.add_action(&hide);
    let ended = gio::SimpleAction::new("drag-ended", None);
    let weak = Rc::downgrade(ui);
    ended.connect_activate(move |_, _| {
        if let Some(ui) = weak.upgrade() {
            ui.drag_ended();
        }
    });
    app.add_action(&ended);
    // ubikitd's Restart (spec §27). The shelf's items live in ubikitd.
    let quit = gio::SimpleAction::new("quit", None);
    let (weak, app_weak) = (Rc::downgrade(ui), app.downgrade());
    quit.connect_activate(move |_, _| {
        if let Some(ui) = weak.upgrade() {
            ui.hide();
        }
        let app = app_weak.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(QUIT_DELAY_MS), move || {
            if let Some(app) = app.upgrade() {
                app.quit();
            }
        });
    });
    app.add_action(&quit);
}

fn load_css() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

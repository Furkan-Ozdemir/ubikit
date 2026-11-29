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
mod kill_process;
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
    add_quit_action(&app);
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

/// `app.quit`: ubikitd quits a Ubikit window through it instead of a
/// signal (Kill Process, spec §3.3, D27). Every window closes as its close
/// button would (pages save as they go), and the app then ends.
fn add_quit_action(app: &adw::Application) {
    let quit = gio::SimpleAction::new("quit", None);
    let weak = app.downgrade();
    quit.connect_activate(move |_, _| {
        if let Some(app) = weak.upgrade() {
            for window in app.windows() {
                // `close` does nothing to a window never shown, which would
                // still keep the app running.
                if window.is_realized() {
                    window.close();
                } else {
                    window.destroy();
                }
            }
        }
    });
    app.add_action(&quit);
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

#[cfg(test)]
mod tests {
    use adw::prelude::*;

    /// ubikitd's Kill on a Ubikit window activates `app.quit` (spec §3.3,
    /// D27). It needs a display, and GTK may be set up by one test thread
    /// only (mixer's test is that one in a normal run), so it runs alone:
    /// `cargo test -p ubikit-settings quit_action -- --ignored` under a
    /// headless display (gtk4-broadwayd) inside tests/tools/isolated-bus.sh.
    #[test]
    #[ignore = "needs a display; run alone (see the doc comment)"]
    fn quit_action_closes_every_window() {
        if gtk::init().is_err() {
            return;
        }
        let app = adw::Application::builder()
            .application_id("io.github.furkan.Ubikit.QuitTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        super::add_quit_action(&app);
        app.register(None::<&gio::Cancellable>).expect("register");
        // One shown window and one never shown.
        let shown = gtk::Window::new();
        app.add_window(&shown);
        shown.present();
        app.add_window(&gtk::Window::new());
        assert_eq!(app.windows().len(), 2);
        app.activate_action("quit", None);
        assert!(app.windows().is_empty(), "a window stayed open");
    }
}

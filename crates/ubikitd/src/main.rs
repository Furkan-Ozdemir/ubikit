// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikitd: the Ubikit session service.

mod api;
mod app;
mod audio;
// The Phase 5 features consume the desktop ports from Task 22 on.
#[allow(dead_code)]
mod desktop;
mod features;
mod gio_backend;
mod i18n;
mod launcher;
mod logging;
mod metrics;
mod testing;

use std::cell::Cell;
use std::process::ExitCode;
use std::rc::Rc;

fn main() -> ExitCode {
    logging::init();
    if std::env::args().nth(1).as_deref() == Some("--restore-keybindings") {
        return desktop::keybindings::restore_cli();
    }
    i18n::init();
    let main_loop = glib::MainLoop::new(None, false);
    let exit_code = Rc::new(Cell::new(0u8));
    glib::spawn_future_local(app::run(main_loop.clone(), exit_code.clone()));
    main_loop.run();
    ExitCode::from(exit_code.get())
}

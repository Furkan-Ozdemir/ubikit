// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikitd: the Ubikit session service.

mod api;
mod app;
mod audio;
mod features;
mod gio_backend;
mod i18n;
mod launcher;
mod logging;
// Task 13 wires the monitor features up.
#[allow(dead_code)]
mod metrics;
mod testing;

use std::cell::Cell;
use std::process::ExitCode;
use std::rc::Rc;

fn main() -> ExitCode {
    logging::init();
    i18n::init();
    let main_loop = glib::MainLoop::new(None, false);
    let exit_code = Rc::new(Cell::new(0u8));
    glib::spawn_future_local(app::run(main_loop.clone(), exit_code.clone()));
    main_loop.run();
    ExitCode::from(exit_code.get())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-privileged-helper: Ubikit's optional, read-only administrator
//! helper (spec §9). Started by D-Bus activation as root; serves
//! io.github.furkan.UbikitHelper1 and exits after 60 s idle.
#![forbid(unsafe_code)]

mod config;
mod grants;
mod install;
mod polkit;
mod rapl;
mod service;
mod smart;

use std::process::ExitCode;

fn serve(cfg: config::Config) -> Result<(), zbus::Error> {
    let helper = service::Helper::new(cfg.clone());
    let activity = helper.activity.clone();
    let builder = match &cfg.bus {
        Some(address) => zbus::blocking::connection::Builder::address(address.as_str())?,
        None => zbus::blocking::connection::Builder::system()?,
    };
    let _conn = builder
        .name(service::BUS_NAME)?
        .serve_at(service::OBJECT_PATH, helper)?
        .build()?;
    service::idle_loop(&activity, cfg.idle_exit);
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = config::Config::from_env();
    let code = match args.first().map(String::as_str) {
        None => match serve(cfg) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("ubikit-privileged-helper: {e}");
                1
            }
        },
        Some("--self-install") => install::self_install(&args[1..], &cfg),
        Some("--self-uninstall") => install::self_uninstall(&args[1..], &cfg),
        // The settings app compares this with the installed helper's
        // `Version` before it offers an update.
        Some("--version") => {
            println!("{}", service::VERSION);
            0
        }
        Some(other) => {
            eprintln!(
                "unknown argument {other}; use --self-install, --self-uninstall or --version"
            );
            2
        }
    };
    ExitCode::from(code)
}

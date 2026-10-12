// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

#[allow(dead_code)]
pub mod args;
#[allow(dead_code)]
pub mod audio_priority;
pub mod gnome;
pub mod keep_awake;
#[allow(dead_code)]
pub mod mic_mute;
#[allow(dead_code)]
pub mod mixer;
#[allow(dead_code)]
pub mod output_switcher;
#[allow(dead_code)]
pub mod state_file;
#[cfg(test)]
#[allow(dead_code)] // the sound features' tests (Tasks 8-11) use the rest
pub mod test_support;
pub mod timer;

use ubikit_core::feature::Feature;

use crate::app::Msg;

pub fn all(conn: &zbus::Connection, tx: &async_channel::Sender<Msg>) -> Vec<Box<dyn Feature>> {
    vec![Box::new(keep_awake::KeepAwake::new(
        gnome::GnomeInhibitor::new(conn.clone()),
        timer::GlibScheduler::new(tx.clone(), keep_awake::ID),
    ))]
}

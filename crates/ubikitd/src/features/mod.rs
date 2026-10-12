// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

pub mod gnome;
pub mod keep_awake;

use ubikit_core::feature::Feature;

use crate::app::Msg;

pub fn all(conn: &zbus::Connection, tx: &async_channel::Sender<Msg>) -> Vec<Box<dyn Feature>> {
    vec![Box::new(keep_awake::KeepAwake::new(
        gnome::GnomeInhibitor::new(conn.clone()),
        gnome::GlibScheduler::new(tx.clone(), keep_awake::ID),
    ))]
}

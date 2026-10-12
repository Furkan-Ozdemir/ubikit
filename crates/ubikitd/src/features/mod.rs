// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

use ubikit_core::feature::Feature;

use crate::app::Msg;

pub fn all(_conn: &zbus::Connection, _tx: &async_channel::Sender<Msg>) -> Vec<Box<dyn Feature>> {
    Vec::new()
}

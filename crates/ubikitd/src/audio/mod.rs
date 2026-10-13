// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound server access shared by the sound features (§7.2).

pub mod fake;
pub mod hub;
pub mod pulse;
#[cfg(test)]
mod smoke;
pub mod testing;

use async_trait::async_trait;
use gettextrs::gettext;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use ubikit_core::sound::{
    Availability, Device, DeviceId, Direction, Port, PortType, Snapshot, Stream, StreamId,
};

use crate::i18n::fill;

/// What changed. The hub ORs these together for 50 ms before delivering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    pub streams: bool,
    pub sinks: bool,
    pub sources: bool,
    pub defaults: bool,
    /// The connection dropped or came back (full resync after a return).
    pub connection: bool,
    /// Not from the server: the microphone mute policy changed.
    pub policy: bool,
}

impl Change {
    pub const ALL: Change = Change {
        streams: true,
        sinks: true,
        sources: true,
        defaults: true,
        connection: true,
        policy: false,
    };

    pub fn merge(&mut self, o: Change) {
        self.streams |= o.streams;
        self.sinks |= o.sinks;
        self.sources |= o.sources;
        self.defaults |= o.defaults;
        self.connection |= o.connection;
        self.policy |= o.policy;
    }

    /// Parses `_audio` arguments; anything unexpected reads as "nothing".
    pub fn from_args(args: &Value) -> Change {
        serde_json::from_value(args.clone()).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Connected,
    Reconnecting,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum AudioError {
    #[error("not connected to the sound server")]
    NotConnected,
    #[error("the sound server did not answer in time")]
    Timeout,
    #[error("no such device or stream: {0}")]
    NoSuchEntity(String),
    #[error("the sound server refused: {0}")]
    Rejected(String),
    #[error("{0}")]
    Io(String),
}

impl AudioError {
    /// The translated text users see.
    pub fn user_text(&self) -> String {
        match self {
            AudioError::NotConnected => gettext("Not connected to the sound server"),
            AudioError::Timeout => gettext("The sound server did not answer in time"),
            AudioError::NoSuchEntity(id) => fill(&gettext("No such device or stream: {}"), &[id]),
            AudioError::Rejected(what) => fill(&gettext("The sound server refused: {}"), &[what]),
            AudioError::Io(detail) => detail.clone(),
        }
    }
}

/// One sound server connection. Everything runs on the main thread.
/// Gains are linear (0–2), levels cubic (0–1); callers clamp before calling.
#[async_trait(?Send)]
pub trait AudioBackend {
    /// Connects and waits for the first full sync.
    async fn connect(&self) -> Result<(), AudioError>;
    fn disconnect(&self);
    fn connection(&self) -> Connection;
    /// A copy of the cached state; empty when not connected.
    fn snapshot(&self) -> Snapshot;
    /// The listener is called from the main loop, never from inside a call
    /// on this backend, but it must still not call back into the backend
    /// synchronously in ways that would re-enter a pending operation
    /// (`disconnect()` included): schedule that for later.
    fn set_listener(&self, on_change: Box<dyn Fn(Change)>);
    async fn set_stream_gain(&self, id: StreamId, gain: f64) -> Result<(), AudioError>;
    async fn set_stream_mute(&self, id: StreamId, muted: bool) -> Result<(), AudioError>;
    async fn move_stream(&self, id: StreamId, sink: &str) -> Result<(), AudioError>;
    /// Forgets the stream's explicit target so it follows the default again.
    async fn clear_stream_target(&self, id: StreamId) -> Result<(), AudioError>;
    async fn set_default(&self, dir: Direction, id: &str) -> Result<(), AudioError>;
    async fn set_level(&self, dir: Direction, id: &str, level: f64) -> Result<(), AudioError>;
    async fn set_mute(&self, dir: Direction, id: &str, muted: bool) -> Result<(), AudioError>;
}

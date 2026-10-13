// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

pub mod args;
pub mod audio_priority;
// Task 13 registers the monitor features.
#[allow(dead_code)]
pub mod connected_devices;
pub mod gnome;
pub mod keep_awake;
pub mod mic_mute;
pub mod mixer;
#[allow(dead_code)]
pub mod monitor_access;
#[allow(dead_code)]
pub mod monitor_common;
#[allow(dead_code)]
pub mod monitor_cpu;
#[allow(dead_code)]
pub mod monitor_disk;
#[allow(dead_code)]
pub mod monitor_gpu;
#[allow(dead_code)]
pub mod monitor_memory;
#[allow(dead_code)]
pub mod monitor_network;
#[allow(dead_code)]
pub mod monitor_power;
pub mod output_switcher;
pub mod state_file;
#[cfg(test)]
pub mod test_support;
pub mod timer;

use std::rc::Rc;

use ubikit_core::feature::Feature;

use crate::app::Msg;
use crate::audio::fake::FakeBackend;
use crate::audio::hub::AudioHub;
use crate::audio::pulse::PulseBackend;
use crate::audio::AudioBackend;
use state_file::JsonStateFile;
use timer::{GlibScheduler, GlibTimer};

pub struct Built {
    pub features: Vec<Box<dyn Feature>>,
    /// Set when `UBIKIT_AUDIO_BACKEND=fake`: the D-Bus Testing object drives it.
    pub fake: Option<Rc<FakeBackend>>,
}

fn audio_backend() -> (Rc<dyn AudioBackend>, Option<Rc<FakeBackend>>) {
    if std::env::var("UBIKIT_AUDIO_BACKEND").as_deref() != Ok("fake") {
        return (Rc::new(PulseBackend::new()), None);
    }
    let fixture = std::env::var("UBIKIT_AUDIO_FAKE_FIXTURE").unwrap_or_default();
    let snapshot = if fixture.trim().is_empty() {
        Default::default()
    } else {
        serde_json::from_str(&fixture).unwrap_or_else(|e| {
            tracing::warn!("UBIKIT_AUDIO_FAKE_FIXTURE is not a valid snapshot: {e}");
            Default::default()
        })
    };
    tracing::warn!("using the fake audio backend");
    let fake = FakeBackend::new(snapshot);
    (fake.clone(), Some(fake))
}

pub fn all(conn: &zbus::Connection, tx: &async_channel::Sender<Msg>) -> Built {
    let (backend, fake) = audio_backend();
    let hub = AudioHub::new(backend, tx.clone(), Rc::new(GlibTimer));
    let features: Vec<Box<dyn Feature>> = vec![
        Box::new(keep_awake::KeepAwake::new(
            gnome::GnomeInhibitor::new(conn.clone()),
            GlibScheduler::new(tx.clone(), keep_awake::ID),
        )),
        Box::new(mixer::Mixer::new(
            hub.clone(),
            GlibScheduler::new(tx.clone(), mixer::ID),
            std::process::id(),
        )),
        Box::new(output_switcher::OutputSwitcher::new(hub.clone())),
        Box::new(audio_priority::AudioPriority::new(
            hub.clone(),
            GlibScheduler::new(tx.clone(), audio_priority::ID),
        )),
        Box::new(mic_mute::MicMute::new(
            hub,
            JsonStateFile::new(JsonStateFile::default_path()),
        )),
    ];
    Built { features, fake }
}

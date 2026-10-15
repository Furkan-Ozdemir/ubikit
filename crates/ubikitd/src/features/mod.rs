// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

// Phase 5 features are registered in all() by Task 22; until then nothing
// calls them.
#[allow(dead_code)]
pub mod appimage_install;
pub mod args;
pub mod audio_priority;
#[allow(dead_code)]
pub mod clipboard_history;
pub mod connected_devices;
#[allow(dead_code)]
pub mod downloads;
pub mod gnome;
pub mod keep_awake;
pub mod mic_mute;
pub mod mixer;
pub mod monitor_access;
pub mod monitor_common;
pub mod monitor_cpu;
pub mod monitor_disk;
pub mod monitor_gpu;
pub mod monitor_memory;
pub mod monitor_network;
pub mod monitor_power;
#[allow(dead_code)]
pub mod nautilus_cut_paste;
pub mod output_switcher;
#[allow(dead_code)]
pub mod package_installer;
#[allow(dead_code)]
pub mod paste_plain;
#[allow(dead_code)]
pub mod shelf;
pub mod state_file;
#[cfg(test)]
pub mod test_support;
pub mod timer;
#[allow(dead_code)]
pub mod url_cleaner;

use std::rc::Rc;

use ubikit_core::feature::Feature;

use crate::app::Msg;
use crate::audio::fake::FakeBackend;
use crate::audio::hub::AudioHub;
use crate::audio::pulse::PulseBackend;
use crate::audio::AudioBackend;
use crate::metrics::fake::FakeSystem;
use crate::metrics::helper::HelperClient;
use crate::metrics::http::GioTransport;
use crate::metrics::hub::MetricsHub;
use crate::metrics::notify::FdoNotifier;
use crate::metrics::procfs::ProcSource;
use crate::metrics::udisks::UDisksService;
use crate::metrics::upower::UPowerSource;
use crate::metrics::{GlibSpawner, GlibTicker, MonotonicClock, Sources};
use state_file::JsonStateFile;
use timer::{GlibScheduler, GlibTimer};

pub struct Built {
    pub features: Vec<Box<dyn Feature>>,
    /// Set when `UBIKIT_AUDIO_BACKEND=fake`: the D-Bus Testing object drives it.
    pub fake: Option<Rc<FakeBackend>>,
    /// Set when `UBIKIT_SYSTEM_SOURCE=fake` (D39): Testing drives it, no timers.
    pub system_fake: Option<Rc<FakeSystem>>,
    pub monitor: Rc<MetricsHub>,
}

/// Real system sources, or the JSON-driven fake for D-Bus tests (§6.3).
fn system_sources() -> (Sources, Option<Rc<FakeSystem>>) {
    if std::env::var("UBIKIT_SYSTEM_SOURCE").as_deref() == Ok("fake") {
        let fixture = std::env::var("UBIKIT_SYSTEM_FAKE_FIXTURE").unwrap_or_default();
        tracing::warn!("using the fake system sources");
        let fake = FakeSystem::from_json(&fixture);
        return (Sources::fake(&fake), Some(fake));
    }
    let sources = Sources {
        clock: Rc::new(MonotonicClock::new()),
        system: Rc::new(ProcSource::new("/")),
        power: UPowerSource::new(),
        disks: Rc::new(UDisksService::default()),
        helper: Rc::new(HelperClient::default()),
        speed: Rc::new(GioTransport),
        notifier: Rc::new(FdoNotifier::default()),
        ticker: Rc::new(GlibTicker),
        spawner: Rc::new(GlibSpawner),
    };
    (sources, None)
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
    let (sources, system_fake) = system_sources();
    let monitor = MetricsHub::new(sources, tx.clone());
    let mut features = features;
    features.extend([
        Box::new(monitor_cpu::MonitorCpu::new(monitor.clone())) as Box<dyn Feature>,
        Box::new(monitor_gpu::MonitorGpu::new(monitor.clone())),
        Box::new(monitor_memory::MonitorMemory::new(monitor.clone())),
        Box::new(monitor_network::MonitorNetwork::new(monitor.clone())),
        Box::new(monitor_disk::MonitorDisk::new(monitor.clone())),
        Box::new(monitor_power::MonitorPower::new(monitor.clone())),
        Box::new(connected_devices::ConnectedDevices::new(monitor.clone())),
    ]);
    Built {
        features,
        fake,
        system_fake,
        monitor,
    }
}

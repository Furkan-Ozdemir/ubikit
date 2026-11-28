// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

pub mod app_index;
pub mod appimage_install;
pub mod args;
pub mod audio_priority;
pub mod blocking;
pub mod cleaning_mode;
pub mod clipboard_history;
pub mod connected_devices;
pub mod downloads;
pub mod gnome;
pub mod keep_awake;
pub mod kill_process;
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
pub mod nautilus_cut_paste;
pub mod output_switcher;
pub mod package_installer;
pub mod paste_plain;
pub mod port_manager;
pub mod proc_actions;
pub mod quick_launcher;
pub mod quick_toggles;
pub mod scratchpad;
pub mod shared;
pub mod shelf;
pub mod state_file;
#[cfg(test)]
pub mod test_support;
pub mod timer;
pub mod url_cleaner;

use std::rc::Rc;

use ubikit_core::feature::Feature;

use crate::app::Msg;
use crate::audio::fake::FakeBackend;
use crate::audio::hub::AudioHub;
use crate::audio::pulse::PulseBackend;
use crate::audio::AudioBackend;
use crate::desktop::fake::FakeDesktop;
use crate::desktop::spool::Spool;
use crate::desktop::{desktop_from_env, ChannelPost, Post};
use crate::metrics::fake::FakeSystem;
use crate::metrics::helper::HelperClient;
use crate::metrics::http::GioTransport;
use crate::metrics::hub::MetricsHub;
use crate::metrics::notify::FdoNotifier;
use crate::metrics::procfs::ProcSource;
use crate::metrics::udisks::UDisksService;
use crate::metrics::upower::UPowerSource;
use crate::metrics::{GlibSpawner, GlibTicker, MonotonicClock, Sources};
use blocking::GioBlocking;
use shared::{MgmtDeps, SharedFacts};
use state_file::JsonStateFile;
use timer::{GlibScheduler, GlibTimer};

pub struct Built {
    pub features: Vec<Box<dyn Feature>>,
    /// Set when `UBIKIT_AUDIO_BACKEND=fake`: the D-Bus Testing object drives it.
    pub fake: Option<Rc<FakeBackend>>,
    /// Set when `UBIKIT_SYSTEM_SOURCE=fake` (D39): Testing drives it, no timers.
    pub system_fake: Option<Rc<FakeSystem>>,
    pub monitor: Rc<MetricsHub>,
    /// Set when `UBIKIT_DESKTOP_FAKE=1` (§15.8): Testing drives it.
    pub desktop_fake: Option<Rc<FakeDesktop>>,
    /// Activation of Ubikit's own apps, for `Restart` (spec §27).
    pub apps: Rc<dyn crate::desktop::AppActivator>,
    /// The service's own systemd unit, for `Quit` (spec §28).
    pub unit: Rc<dyn crate::desktop::ServiceUnit>,
    /// Set by Quit before the service stops; marks the stopped states (§28).
    pub quitting: Rc<std::cell::Cell<bool>>,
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
    let (desktop, desktop_fake) = desktop_from_env(conn);
    // A process a fake signal kills leaves the fake system too (§15.8).
    if let (Some(desk), Some(system)) = (&desktop_fake, &system_fake) {
        desk.set_signal_sink(crate::metrics::fake::signal_sink(system));
    }
    let quitting = Rc::new(std::cell::Cell::new(false));
    let post = |id: &'static str| -> Rc<dyn Post> { Rc::new(ChannelPost::new(tx.clone(), id)) };
    let data = glib::user_data_dir().join("ubikit");
    // Leftovers of a crashed session (§5.6: swept when the service starts).
    Spool::from_env().sweep();
    features.extend([
        Box::new(clipboard_history::ClipboardHistory::new(
            desktop.clone(),
            post(clipboard_history::ID),
            data.join("clipboard"),
            Spool::from_env(),
        )) as Box<dyn Feature>,
        Box::new(paste_plain::PastePlain::new()),
        Box::new(nautilus_cut_paste::NautilusCutPaste::new(
            desktop.env.clone(),
            glib::home_dir(),
        )),
        Box::new(shelf::Shelf::new(
            desktop.clone(),
            post(shelf::ID),
            data.join("shelf"),
            Spool::from_env(),
        )),
        Box::new(url_cleaner::UrlCleaner::new()),
        Box::new(package_installer::PackageInstaller::new(
            desktop.clone(),
            post(package_installer::ID),
        )),
        Box::new(quick_launcher::QuickLauncher::new()),
        Box::new(cleaning_mode::CleaningMode::new(
            desktop.clock.clone(),
            quitting.clone(),
        )),
        Box::new(quick_toggles::QuickToggles::new(
            desktop.clone(),
            monitor.clone(),
            post(quick_toggles::ID),
        )),
        Box::new(scratchpad::Scratchpad::new(
            desktop.clone(),
            post(scratchpad::ID),
            data.join("scratchpad"),
            ubikit_core::paths::state_dir(
                std::env::var_os("XDG_STATE_HOME"),
                Some(&glib::home_dir()),
            ),
        )),
    ]);
    let home = glib::home_dir();
    let apps = app_index::AppIndex::new(
        desktop.apps_source.clone(),
        monitor.sources().clock.clone(),
        home.clone(),
    );
    let mgmt = MgmtDeps {
        desktop: desktop.clone(),
        hub: monitor.clone(),
        facts: Rc::new(SharedFacts::default()),
        blocking: Rc::new(GioBlocking),
        spawner: monitor.sources().spawner.clone(),
        state_dir: ubikit_core::paths::state_dir(std::env::var_os("XDG_STATE_HOME"), Some(&home)),
        home,
        own_pid: std::process::id(),
        // SAFETY: getuid cannot fail.
        own_uid: unsafe { libc::getuid() },
        apps,
    };
    features.push(Box::new(port_manager::PortManager::new(
        &mgmt,
        post(port_manager::ID),
    )));
    features.push(Box::new(kill_process::KillProcess::new(
        &mgmt,
        post(kill_process::ID),
    )));
    Built {
        features,
        fake,
        system_fake,
        monitor,
        apps: desktop.apps.clone(),
        unit: desktop.unit.clone(),
        quitting,
        desktop_fake,
    }
}

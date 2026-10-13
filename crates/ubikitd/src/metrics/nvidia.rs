// SPDX-License-Identifier: GPL-3.0-or-later
//! The proprietary NVIDIA driver's usage and temperature come from one
//! long-running `nvidia-smi … -lms N` stream (§4.7). It runs only while the
//! plan needs GPU kinds, and restarts with a 1, 2, 4 … 60 s back-off.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gio::prelude::*;
use ubikit_core::monitor::gpu::{parse_nvidia_csv, NvidiaReading};

pub const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// 1, 2, 4 … 60 s.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.min(6)).min(MAX_BACKOFF)
}

pub struct NvidiaSmi {
    me: Weak<NvidiaSmi>,
    program: Option<std::path::PathBuf>,
    /// Bumped on every start/stop; a stale reader stops itself.
    generation: Cell<u64>,
    interval_ms: Cell<u32>,
    child: RefCell<Option<gio::Subprocess>>,
    readings: RefCell<BTreeMap<String, NvidiaReading>>,
    attempts: Cell<u32>,
}

impl NvidiaSmi {
    pub fn new() -> Rc<NvidiaSmi> {
        Rc::new_cyclic(|me| NvidiaSmi {
            me: me.clone(),
            program: glib::find_program_in_path("nvidia-smi"),
            generation: Cell::new(0),
            interval_ms: Cell::new(0),
            child: RefCell::new(None),
            readings: RefCell::new(BTreeMap::new()),
            attempts: Cell::new(0),
        })
    }

    pub fn available(&self) -> bool {
        self.program.is_some()
    }

    pub fn readings(&self) -> Vec<NvidiaReading> {
        self.readings.borrow().values().cloned().collect()
    }

    pub fn start(&self, interval_ms: u32) {
        if self.program.is_none() {
            return;
        }
        if self.child.borrow().is_some() && self.interval_ms.get() == interval_ms {
            return;
        }
        self.stop();
        self.interval_ms.set(interval_ms);
        self.spawn_child(self.generation.get());
    }

    pub fn stop(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(child) = self.child.borrow_mut().take() {
            child.force_exit();
        }
        self.readings.borrow_mut().clear();
        self.attempts.set(0);
    }

    fn spawn_child(&self, generation: u64) {
        let Some(program) = &self.program else { return };
        let interval = self.interval_ms.get().max(100).to_string();
        let argv = [
            program.as_os_str(),
            OsStr::new("--query-gpu=pci.bus_id,utilization.gpu,temperature.gpu"),
            OsStr::new("--format=csv,noheader,nounits"),
            OsStr::new("-lms"),
            OsStr::new(&interval),
        ];
        let child = match gio::Subprocess::newv(
            &argv,
            gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
        ) {
            Ok(c) => c,
            Err(e) => {
                tracing::debug!("cannot start nvidia-smi: {e}");
                self.retry(generation);
                return;
            }
        };
        let stdout = child.stdout_pipe().expect("STDOUT_PIPE was requested");
        *self.child.borrow_mut() = Some(child);
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let lines = gio::DataInputStream::new(&stdout);
            while let Ok(Some(line)) = lines.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let Some(me) = weak.upgrade() else { return };
                if me.generation.get() != generation {
                    return;
                }
                if let Some(r) = parse_nvidia_csv(&line) {
                    me.attempts.set(0);
                    me.readings.borrow_mut().insert(r.pci.clone(), r);
                }
            }
            if let Some(me) = weak.upgrade() {
                if me.generation.get() == generation {
                    me.child.borrow_mut().take();
                    me.readings.borrow_mut().clear();
                    me.retry(generation);
                }
            }
        });
    }

    fn retry(&self, generation: u64) {
        let attempt = self.attempts.get();
        self.attempts.set(attempt + 1);
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(backoff(attempt)).await;
            if let Some(me) = weak.upgrade() {
                if me.generation.get() == generation && me.child.borrow().is_none() {
                    me.spawn_child(generation);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_off_doubles_up_to_a_minute() {
        let secs: Vec<u64> = (0..8).map(|a| backoff(a).as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 32, 60, 60]);
    }
}

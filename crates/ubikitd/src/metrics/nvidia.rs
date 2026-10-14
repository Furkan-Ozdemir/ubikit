// SPDX-License-Identifier: GPL-3.0-or-later
//! The proprietary NVIDIA driver's usage and temperature come from one
//! long-running `nvidia-smi … -lms N` stream (§4.7). It runs only while the
//! plan needs GPU kinds and a card is bound to the `nvidia` driver, and
//! restarts with a 1, 2, 4 … 60 s back-off; after several starts in a row
//! without a single reading it is taken as not working until the next start.
//!
//! nvidia-smi keeps the card powered while it runs, so it never starts while
//! a card is runtime-suspended (D14). A card that may runtime-suspend (an
//! offload dGPU with `power/control = auto`) is let go after it idles at 0 %,
//! so it can fall asleep; streaming resumes when it wakes again.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gio::prelude::*;
use ubikit_core::monitor::gpu::{parse_nvidia_csv, NvidiaReading};

pub const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// Starts in a row that end without one reading before nvidia-smi is taken
/// as not working (driver missing or mismatched) until the next start.
pub const MAX_FAILED_STARTS: u32 = 5;
/// A card that may sleep is let go after idling this long.
pub const IDLE_BEFORE_PARK: Duration = Duration::from_secs(10);
/// A let-go card still awake after this long is kept awake by someone else.
pub const SLEEP_GRACE: Duration = Duration::from_secs(15);
/// After such a failed attempt, the card is not let go again for this long.
pub const PARK_RETRY: Duration = Duration::from_secs(300);

/// 1, 2, 4 … 60 s.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.min(6)).min(MAX_BACKOFF)
}

/// Runtime power state of the cards bound to `nvidia`, read from sysfs
/// without waking them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardPower {
    /// Some card's `power/runtime_status` is `suspended`.
    pub suspended: bool,
    /// Every card may runtime-suspend when idle (`power/control = auto`
    /// and not the boot GPU).
    pub may_sleep: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Keep,
    Spawn,
    Kill,
}

/// The stream was stopped to let the card sleep.
#[derive(Clone, Copy, Debug)]
struct Park {
    at: Instant,
    /// The card has been seen suspended since.
    slept: bool,
}

/// When the stream should run; no processes, so it is tested on its own.
#[derive(Debug, Default)]
struct Gate {
    /// The `-lms` period while the hub wants the stream.
    want: Option<u32>,
    /// No respawn before this (back-off after an exit).
    retry_at: Option<Instant>,
    attempts: u32,
    /// Starts in a row that ended without a reading.
    failures: u32,
    broken: bool,
    idle_since: Option<Instant>,
    parked: Option<Park>,
    no_park_until: Option<Instant>,
}

impl Gate {
    /// What to do with the stream given the cards' power state, whether a
    /// child runs and whether its last readings are all 0 %.
    fn decide(
        &mut self,
        power: Option<CardPower>,
        running: bool,
        idle: bool,
        now: Instant,
    ) -> Action {
        let off = if running { Action::Kill } else { Action::Keep };
        if self.want.is_none() || self.broken {
            return off;
        }
        let Some(power) = power else {
            self.parked = None;
            self.idle_since = None;
            return off;
        };
        if running {
            self.idle_since = if idle {
                Some(self.idle_since.unwrap_or(now))
            } else {
                None
            };
            let may_park = power.may_sleep && self.no_park_until.is_none_or(|t| now >= t);
            let idle_long = self
                .idle_since
                .is_some_and(|t| now.duration_since(t) >= IDLE_BEFORE_PARK);
            if power.suspended || (may_park && idle_long) {
                self.parked = Some(Park {
                    at: now,
                    slept: power.suspended,
                });
                self.idle_since = None;
                return Action::Kill;
            }
            return Action::Keep;
        }
        if power.suspended {
            // Asleep: starting nvidia-smi would wake it (D14).
            match &mut self.parked {
                Some(p) => p.slept = true,
                None => {
                    self.parked = Some(Park {
                        at: now,
                        slept: true,
                    })
                }
            }
            return Action::Keep;
        }
        if let Some(p) = self.parked {
            if !p.slept {
                if now.duration_since(p.at) < SLEEP_GRACE {
                    return Action::Keep;
                }
                // Something else keeps the card awake: stream again.
                self.no_park_until = Some(now + PARK_RETRY);
            }
            self.parked = None;
            self.retry_at = None;
        }
        if self.retry_at.is_some_and(|t| now < t) {
            return Action::Keep;
        }
        Action::Spawn
    }

    /// A child exited (or could not start) on its own.
    fn exited(&mut self, had_reading: bool, now: Instant) {
        if had_reading {
            self.attempts = 0;
            self.failures = 0;
        } else {
            self.failures += 1;
            self.broken = self.failures >= MAX_FAILED_STARTS;
        }
        self.retry_at = Some(now + backoff(self.attempts));
        self.attempts += 1;
    }
}

pub struct NvidiaSmi {
    me: Weak<NvidiaSmi>,
    program: Option<PathBuf>,
    /// Bumped on every spawn and kill; a stale reader stops itself.
    generation: Cell<u64>,
    child: RefCell<Option<gio::Subprocess>>,
    readings: RefCell<BTreeMap<String, NvidiaReading>>,
    gate: RefCell<Gate>,
}

impl NvidiaSmi {
    pub fn new() -> Rc<NvidiaSmi> {
        Self::with_program(glib::find_program_in_path("nvidia-smi"))
    }

    pub fn with_program(program: Option<PathBuf>) -> Rc<NvidiaSmi> {
        Rc::new_cyclic(|me| NvidiaSmi {
            me: me.clone(),
            program,
            generation: Cell::new(0),
            child: RefCell::new(None),
            readings: RefCell::new(BTreeMap::new()),
            gate: RefCell::new(Gate::default()),
        })
    }

    /// The tool is installed and has not been given up on.
    pub fn available(&self) -> bool {
        self.program.is_some() && !self.gate.borrow().broken
    }

    pub fn readings(&self) -> Vec<NvidiaReading> {
        self.readings.borrow().values().cloned().collect()
    }

    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.child.borrow().is_some()
    }

    /// The hub wants the stream with this `-lms` period.
    pub fn start(&self, interval_ms: u32, power: Option<CardPower>) {
        if self.program.is_none() {
            return;
        }
        if self.gate.borrow().want != Some(interval_ms) {
            // A running stream restarts with the new period.
            self.kill();
            let mut gate = self.gate.borrow_mut();
            gate.want = Some(interval_ms);
            gate.retry_at = None;
        }
        self.poll(power);
    }

    pub fn stop(&self) {
        self.kill();
        *self.gate.borrow_mut() = Gate::default();
    }

    /// Starts, keeps or stops the child for the cards' current power state;
    /// called on every GPU read.
    pub fn poll(&self, power: Option<CardPower>) {
        let running = self.child.borrow().is_some();
        let idle = {
            let r = self.readings.borrow();
            !r.is_empty() && r.values().all(|x| x.usage.is_some_and(|u| u <= 0.0))
        };
        let action = self
            .gate
            .borrow_mut()
            .decide(power, running, idle, Instant::now());
        match action {
            Action::Keep => {}
            Action::Kill => self.kill(),
            Action::Spawn => self.spawn_child(),
        }
    }

    fn kill(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(child) = self.child.borrow_mut().take() {
            child.force_exit();
        }
        self.readings.borrow_mut().clear();
    }

    fn spawn_child(&self) {
        let (Some(program), Some(interval)) = (&self.program, self.gate.borrow().want) else {
            return;
        };
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let interval = interval.max(100).to_string();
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
                self.gate.borrow_mut().exited(false, Instant::now());
                return;
            }
        };
        let stdout = child.stdout_pipe().expect("STDOUT_PIPE was requested");
        *self.child.borrow_mut() = Some(child);
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let lines = gio::DataInputStream::new(&stdout);
            let mut had_reading = false;
            while let Ok(Some(line)) = lines.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let Some(me) = weak.upgrade() else { return };
                if me.generation.get() != generation {
                    return;
                }
                if let Some(r) = parse_nvidia_csv(&line) {
                    had_reading = true;
                    me.readings.borrow_mut().insert(r.pci.clone(), r);
                }
            }
            if let Some(me) = weak.upgrade() {
                if me.generation.get() == generation {
                    me.child.borrow_mut().take();
                    me.readings.borrow_mut().clear();
                    me.gate.borrow_mut().exited(had_reading, Instant::now());
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AWAKE: Option<CardPower> = Some(CardPower {
        suspended: false,
        may_sleep: true,
    });
    const ASLEEP: Option<CardPower> = Some(CardPower {
        suspended: true,
        may_sleep: true,
    });
    const BOOT_GPU: Option<CardPower> = Some(CardPower {
        suspended: false,
        may_sleep: false,
    });

    fn wanted() -> Gate {
        Gate {
            want: Some(1000),
            ..Default::default()
        }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn back_off_doubles_up_to_a_minute() {
        let secs: Vec<u64> = (0..8).map(|a| backoff(a).as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 32, 60, 60]);
    }

    #[test]
    fn nothing_runs_unless_wanted_and_a_card_is_bound_to_nvidia() {
        let t = Instant::now();
        let mut g = Gate::default();
        assert_eq!(g.decide(AWAKE, false, false, t), Action::Keep);
        assert_eq!(g.decide(AWAKE, true, false, t), Action::Kill);
        let mut g = wanted();
        assert_eq!(g.decide(None, false, false, t), Action::Keep);
        assert_eq!(g.decide(None, true, false, t), Action::Kill);
        assert_eq!(g.decide(AWAKE, false, false, t), Action::Spawn);
    }

    #[test]
    fn a_suspended_card_is_not_woken_until_something_else_wakes_it() {
        let t = Instant::now();
        let mut g = wanted();
        for s in 0..100 {
            assert_eq!(g.decide(ASLEEP, false, false, t + secs(s)), Action::Keep);
        }
        assert_eq!(g.decide(AWAKE, false, false, t + secs(100)), Action::Spawn);
    }

    #[test]
    fn an_idle_card_that_may_sleep_is_let_go_and_resumed_when_it_wakes() {
        let t = Instant::now();
        let mut g = wanted();
        assert_eq!(g.decide(AWAKE, false, false, t), Action::Spawn);
        assert_eq!(g.decide(AWAKE, true, false, t + secs(1)), Action::Keep);
        // Busy readings never let it go.
        assert_eq!(g.decide(AWAKE, true, false, t + secs(30)), Action::Keep);
        assert_eq!(g.decide(AWAKE, true, true, t + secs(31)), Action::Keep);
        assert_eq!(g.decide(AWAKE, true, true, t + secs(40)), Action::Keep);
        assert_eq!(g.decide(AWAKE, true, true, t + secs(41)), Action::Kill);
        // Not respawned while it settles, nor once it sleeps.
        assert_eq!(g.decide(AWAKE, false, false, t + secs(45)), Action::Keep);
        assert_eq!(g.decide(ASLEEP, false, false, t + secs(48)), Action::Keep);
        assert_eq!(g.decide(ASLEEP, false, false, t + secs(500)), Action::Keep);
        // Woken by an application: streamed again at once.
        assert_eq!(g.decide(AWAKE, false, false, t + secs(501)), Action::Spawn);
    }

    #[test]
    fn a_card_kept_awake_by_others_is_streamed_again_and_not_let_go_for_a_while() {
        let t = Instant::now();
        let mut g = wanted();
        assert_eq!(g.decide(AWAKE, false, false, t), Action::Spawn);
        assert_eq!(g.decide(AWAKE, true, true, t), Action::Keep);
        assert_eq!(g.decide(AWAKE, true, true, t + secs(10)), Action::Kill);
        assert_eq!(g.decide(AWAKE, false, false, t + secs(24)), Action::Keep);
        assert_eq!(g.decide(AWAKE, false, false, t + secs(25)), Action::Spawn);
        assert_eq!(g.decide(AWAKE, true, true, t + secs(26)), Action::Keep);
        assert_eq!(g.decide(AWAKE, true, true, t + secs(300)), Action::Keep);
        assert_eq!(g.decide(AWAKE, true, true, t + secs(325)), Action::Kill);
    }

    #[test]
    fn the_boot_gpu_is_streamed_even_when_idle() {
        let t = Instant::now();
        let mut g = wanted();
        assert_eq!(g.decide(BOOT_GPU, false, false, t), Action::Spawn);
        for s in 0..100 {
            assert_eq!(g.decide(BOOT_GPU, true, true, t + secs(s)), Action::Keep);
        }
    }

    #[test]
    fn exits_back_off_and_a_tool_that_never_reads_is_given_up() {
        let t = Instant::now();
        let mut g = wanted();
        g.exited(true, t);
        assert_eq!(g.decide(AWAKE, false, false, t), Action::Keep);
        assert_eq!(g.decide(AWAKE, false, false, t + secs(1)), Action::Spawn);
        let mut now = t + secs(1);
        for n in 1..MAX_FAILED_STARTS {
            g.exited(false, now);
            assert!(!g.broken, "given up after {n} failures");
            now += backoff(n);
            assert_eq!(g.decide(AWAKE, false, false, now), Action::Spawn);
        }
        g.exited(false, now);
        assert!(g.broken);
        assert_eq!(
            g.decide(AWAKE, false, false, now + secs(3600)),
            Action::Keep
        );
    }

    fn stub(name: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ubikit-smi-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("nvidia-smi");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Iterates `ctx` until `done` or about 10 s pass.
    fn run_until(ctx: &glib::MainContext, done: impl Fn() -> bool) -> bool {
        let end = Instant::now() + secs(10);
        while !done() && Instant::now() < end {
            ctx.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        done()
    }

    #[test]
    fn the_stream_reads_lines_and_a_sleeping_card_stops_it() {
        let program = stub(
            "stream",
            "#!/bin/sh\necho '00000000:01:00.0, 37, 51'\nexec sleep 30\n",
        );
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            let smi = NvidiaSmi::with_program(Some(program.clone()));
            assert!(smi.available());
            smi.start(1000, AWAKE);
            // Polled like the hub does, which also respawns after a failed
            // start (a freshly written script can be briefly busy).
            assert!(run_until(&ctx, || {
                smi.poll(AWAKE);
                !smi.readings().is_empty()
            }));
            assert!(smi.running());
            let r = &smi.readings()[0];
            assert_eq!(r.pci, "0000:01:00.0");
            assert_eq!((r.usage, r.temperature), (Some(0.37), Some(51.0)));
            smi.poll(ASLEEP);
            assert!(!smi.running() && smi.readings().is_empty());
            smi.stop();
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(program.parent().unwrap());
    }
}

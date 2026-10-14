// SPDX-License-Identifier: GPL-3.0-or-later
//! Speed test phases (§4.10, D5): latency → download → upload → done |
//! failed. Each run has a token; callbacks with an older token are ignored,
//! so a cancelled or timed-out step can never publish. Results are shown
//! only when the whole test finished.

use std::time::Duration;

use serde_json::{json, Value};

use super::num1;

pub const HOST: &str = "speed.cloudflare.com";
pub const PORT: u16 = 443;
pub const LATENCY_PINGS: usize = 5;
pub const DOWNLOAD_WINDOW: Duration = Duration::from_secs(5);
pub const UPLOAD_WINDOW: Duration = Duration::from_secs(5);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
pub const DOWNLOAD_BYTES: u64 = 90_000_000;
pub const UPLOAD_BYTES: u64 = 100_000_000;
pub const UPLOAD_CHUNK: usize = 64 * 1024;
pub const UP_PATH: &str = "/__up";

pub fn down_path(bytes: u64) -> String {
    format!("/__down?bytes={bytes}")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Latency,
    Download,
    Upload,
    Done,
    Failed,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Latency => "latency",
            Phase::Download => "download",
            Phase::Upload => "upload",
            Phase::Done => "done",
            Phase::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpeedResult {
    pub latency_ms: Option<u32>,
    pub down_mbps: Option<f64>,
    pub up_mbps: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpeedEvent {
    Latency(u32),
    Downloaded(f64),
    Uploaded(f64),
    /// Reason for the debug log; never shown.
    Failed(String),
}

#[derive(Clone, Debug, Default)]
pub struct SpeedTestMachine {
    phase: Phase,
    token: u64,
    partial: SpeedResult,
    result: SpeedResult,
}

impl SpeedTestMachine {
    /// Starts a run; `None` while one is running (the click is ignored).
    pub fn start(&mut self) -> Option<u64> {
        if self.running() {
            return None;
        }
        self.token += 1;
        self.phase = Phase::Latency;
        self.partial = SpeedResult::default();
        self.result = SpeedResult::default();
        Some(self.token)
    }

    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Latency | Phase::Download | Phase::Upload)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn token(&self) -> u64 {
        self.token
    }

    /// Back to idle with no result; late callbacks of the run are ignored.
    pub fn cancel(&mut self) {
        self.token += 1;
        self.phase = Phase::Idle;
        self.partial = SpeedResult::default();
        self.result = SpeedResult::default();
    }

    /// Applies a step's outcome; `false` when stale or out of order.
    pub fn report(&mut self, token: u64, ev: SpeedEvent) -> bool {
        if token != self.token || !self.running() {
            return false;
        }
        match (self.phase, ev) {
            (Phase::Latency, SpeedEvent::Latency(ms)) => {
                self.partial.latency_ms = Some(ms);
                self.phase = Phase::Download;
            }
            (Phase::Download, SpeedEvent::Downloaded(m)) => {
                self.partial.down_mbps = Some(m);
                self.phase = Phase::Upload;
            }
            (Phase::Upload, SpeedEvent::Uploaded(m)) => {
                self.partial.up_mbps = Some(m);
                self.result = std::mem::take(&mut self.partial);
                self.phase = Phase::Done;
            }
            (_, SpeedEvent::Failed(_)) => {
                self.partial = SpeedResult::default();
                self.result = SpeedResult::default();
                self.phase = Phase::Failed;
            }
            _ => return false,
        }
        true
    }

    pub fn result(&self) -> &SpeedResult {
        &self.result
    }

    /// `speed_test` object of the network state (§7.4).
    pub fn to_json(&self) -> Value {
        json!({
            "phase": self.phase.as_str(),
            "down_mbps": num1(self.result.down_mbps),
            "up_mbps": num1(self.result.up_mbps),
            "latency_ms": self.result.latency_ms,
            "endpoint": HOST,
        })
    }
}

pub fn mbps(bytes: u64, elapsed: Duration) -> Option<f64> {
    let secs = elapsed.as_secs_f64();
    (secs > 0.0).then(|| bytes as f64 * 8.0 / secs / 1e6)
}

/// Written bytes minus what still waits in the kernel send queue (D6).
pub fn upload_sent(written: u64, unsent: u64) -> u64 {
    written.saturating_sub(unsent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_run_reaches_done_and_shows_results() {
        let mut m = SpeedTestMachine::default();
        assert_eq!(m.to_json()["phase"], "idle");
        let t = m.start().unwrap();
        assert!(m.start().is_none());
        assert!(m.report(t, SpeedEvent::Latency(12)));
        // Partial results are never published.
        assert_eq!(m.to_json()["latency_ms"], Value::Null);
        assert!(m.report(t, SpeedEvent::Downloaded(93.43)));
        assert!(m.report(t, SpeedEvent::Uploaded(41.2)));
        let j = m.to_json();
        assert_eq!(
            j,
            json!({"phase": "done", "down_mbps": 93.4, "up_mbps": 41.2, "latency_ms": 12, "endpoint": "speed.cloudflare.com"})
        );
        assert!(m.start().is_some()); // "Test again"
    }

    #[test]
    fn a_failure_in_any_phase_fails_without_partial_results() {
        for steps in 0..3 {
            let mut m = SpeedTestMachine::default();
            let t = m.start().unwrap();
            let events = [SpeedEvent::Latency(10), SpeedEvent::Downloaded(50.0)];
            for e in events.iter().take(steps) {
                assert!(m.report(t, e.clone()));
            }
            assert!(m.report(t, SpeedEvent::Failed("HTTP status 503".into())));
            assert_eq!(m.phase(), Phase::Failed);
            assert_eq!(m.result(), &SpeedResult::default());
        }
    }

    #[test]
    fn stale_tokens_and_out_of_order_events_are_ignored() {
        let mut m = SpeedTestMachine::default();
        let t = m.start().unwrap();
        m.cancel();
        assert_eq!(m.phase(), Phase::Idle);
        assert!(!m.report(t, SpeedEvent::Latency(5)));
        let t2 = m.start().unwrap();
        assert_ne!(t, t2);
        assert!(!m.report(t2, SpeedEvent::Uploaded(1.0)));
        assert!(!m.report(t, SpeedEvent::Failed("late".into())));
        assert_eq!(m.phase(), Phase::Latency);
    }

    #[test]
    fn throughput_and_send_queue() {
        assert_eq!(mbps(12_500_000, Duration::from_secs(1)), Some(100.0));
        assert_eq!(mbps(1, Duration::ZERO), None);
        assert_eq!(upload_sent(10_000_000, 2_500_000), 7_500_000);
        assert_eq!(upload_sent(10, 20), 0);
        assert_eq!(down_path(DOWNLOAD_BYTES), "/__down?bytes=90000000");
    }
}

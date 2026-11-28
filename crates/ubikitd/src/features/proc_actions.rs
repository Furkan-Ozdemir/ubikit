// SPDX-License-Identifier: GPL-3.0-or-later
//! The kill flow `port_manager` and `kill_process` share (§3.3, D10, D27),
//! and the "Stop service" / "Open in System Monitor" steps both offer.
//!
//! "Kill" is SIGTERM, then SIGKILL for whatever identity is still alive
//! after `KILL_GRACE_MS`; "Force kill" is SIGKILL at once. Callers check
//! `procs_kill::protected_reason` before `start`: the signal port itself
//! does not refuse pid 1 or the service's own pid. While a TERM batch waits,
//! a one-shot timer polls every `POLL_MS` (chained `Ticker::once`, which
//! keeps milliseconds; `every` rounds to whole seconds); nothing runs while
//! no batch waits. Each batch ends in one `_killed` post carrying the
//! caller's `gen` and `token`; `cancel_all` (the feature stopping) drops
//! every timer, so nothing is signalled or posted afterwards.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::feature::InvokeError;
use ubikit_core::procs_kill::{unit_allowed, Identity, UnitOp, KILL_GRACE_MS};

use super::shared::Env;
use crate::desktop::{Delivery, Desktop, Post, Sig, Signals, UnitBus, UnitError, Units};
use crate::metrics::{Spawner, TickHandle, Ticker};

/// Plan decision: how often a waiting TERM batch checks for exits.
pub const POLL_MS: u64 = 250;
/// Polls until the grace ends.
const POLLS: u64 = KILL_GRACE_MS / POLL_MS;

/// What a signal that was not sent means to the user.
fn failure(d: Delivery) -> String {
    match d {
        Delivery::NotOwned => {
            gettext("The process may have already exited or require additional privileges.")
        }
        // D16: the reason reaches the state signal; the OS text stays in
        // the journal.
        Delivery::Failed(e) => {
            tracing::warn!("cannot signal a process: {e}");
            gettext("Could not stop the process.")
        }
        Delivery::Sent | Delivery::Gone => unreachable!("only undelivered signals fail"),
    }
}

#[derive(Default)]
struct Outcome {
    done: Vec<Identity>,
    gone: Vec<Identity>,
    failed: Vec<(u32, String)>,
    escalated: Vec<Identity>,
}

/// A TERM batch in its grace.
struct Batch {
    gen: u64,
    token: u64,
    action: &'static str,
    waiting: Vec<Identity>,
    out: Outcome,
    polls: u64,
    _timer: TickHandle,
}

pub struct ProcActions {
    signals: Rc<dyn Signals>,
    timers: Rc<dyn Ticker>,
    post: Rc<dyn Post>,
    batches: RefCell<BTreeMap<u64, Batch>>,
    next: Cell<u64>,
    me: Weak<ProcActions>,
}

impl ProcActions {
    pub fn new(
        signals: Rc<dyn Signals>,
        timers: Rc<dyn Ticker>,
        post: Rc<dyn Post>,
    ) -> Rc<ProcActions> {
        Rc::new_cyclic(|me| ProcActions {
            signals,
            timers,
            post,
            batches: RefCell::new(BTreeMap::new()),
            next: Cell::new(0),
            me: me.clone(),
        })
    }

    /// Sends `sig` to every id now; for Term, ids still alive at
    /// KILL_GRACE_MS get Kill. Posts `_killed {gen, token, action, done,
    /// gone, failed: [{pid, reason}], escalated}` (identities as
    /// `[pid, start]`) once every id settled.
    pub fn start(&self, gen: u64, token: u64, action: &'static str, ids: Vec<Identity>, sig: Sig) {
        let mut out = Outcome::default();
        let mut waiting = Vec::new();
        for id in ids {
            match self.signals.send(id, sig) {
                Delivery::Sent if sig == Sig::Term => waiting.push(id),
                Delivery::Sent => out.done.push(id),
                Delivery::Gone => out.gone.push(id),
                d => out.failed.push((id.pid, failure(d))),
            }
        }
        if waiting.is_empty() {
            self.report(gen, token, action, &out);
            return;
        }
        let key = self.next.get();
        self.next.set(key + 1);
        let batch = Batch {
            gen,
            token,
            action,
            waiting,
            out,
            polls: 0,
            _timer: self.arm(key),
        };
        self.batches.borrow_mut().insert(key, batch);
    }

    /// Identities waiting for their grace to end.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 16
    pub fn pending(&self) -> u32 {
        self.batches
            .borrow()
            .values()
            .map(|b| b.waiting.len() as u32)
            .sum()
    }

    /// stop(): the timers go, nothing is sent or posted afterwards.
    pub fn cancel_all(&self) {
        let batches = std::mem::take(&mut *self.batches.borrow_mut());
        drop(batches);
    }

    fn arm(&self, key: u64) -> TickHandle {
        let me = self.me.clone();
        self.timers.once(
            Duration::from_millis(POLL_MS),
            Box::new(move || {
                if let Some(me) = me.upgrade() {
                    me.poll(key);
                }
            }),
        )
    }

    fn poll(&self, key: u64) {
        // Cancelled batches are gone from the map.
        let Some(mut batch) = self.batches.borrow_mut().remove(&key) else {
            return;
        };
        batch.polls += 1;
        // Only a confirmed exit leaves the wait; an identity that cannot be
        // checked now keeps waiting and gets its KILL when the grace ends.
        let (alive, exited): (Vec<Identity>, Vec<Identity>) =
            batch
                .waiting
                .drain(..)
                .partition(|id| match self.signals.alive(*id) {
                    Ok(alive) => alive,
                    Err(e) => {
                        tracing::warn!("cannot tell whether a process exited: {e}");
                        true
                    }
                });
        batch.out.done.extend(exited);
        batch.waiting = alive;
        if batch.polls >= POLLS {
            for id in std::mem::take(&mut batch.waiting) {
                match self.signals.send(id, Sig::Kill) {
                    Delivery::Sent => {
                        batch.out.done.push(id);
                        batch.out.escalated.push(id);
                    }
                    // It exited on TERM just now.
                    Delivery::Gone => batch.out.done.push(id),
                    d => batch.out.failed.push((id.pid, failure(d))),
                }
            }
        }
        if batch.waiting.is_empty() {
            self.report(batch.gen, batch.token, batch.action, &batch.out);
        } else {
            batch._timer = self.arm(key);
            self.batches.borrow_mut().insert(key, batch);
        }
    }

    fn report(&self, gen: u64, token: u64, action: &'static str, out: &Outcome) {
        let failed: Vec<Value> = out
            .failed
            .iter()
            .map(|(pid, reason)| json!({"pid": pid, "reason": reason}))
            .collect();
        self.post.post(
            "_killed",
            json!({"gen": gen, "token": token, "action": action, "done": out.done,
                   "gone": out.gone, "failed": failed, "escalated": out.escalated}),
        );
    }
}

/// Whether "Stop service" may stop `unit` on the system manager: a
/// `.service` or `.socket` that is neither D28 protected nor refused.
pub fn unit_stoppable(unit: &str) -> bool {
    unit_allowed(UnitOp::StopSystem, unit)
}

/// `Failed` when one of `units` may not be stopped (`unit_stoppable`).
pub fn refuse_protected_units(units: &[String]) -> Result<(), InvokeError> {
    if !units.iter().all(|u| unit_stoppable(u)) {
        return Err(InvokeError::Failed(gettext(
            "This service can't be stopped.",
        )));
    }
    Ok(())
}

/// What a failed `StopUnit` tells the user. The message reaches the state
/// signal, so systemd's own text (which names units) never does (D16); the
/// callers log it.
pub fn unit_message(e: &UnitError) -> String {
    match e {
        UnitError::Denied => gettext("Authorization was not given; nothing changed."),
        UnitError::Failed(_) => gettext("Could not stop the service."),
    }
}

/// The one `_unit` post of a stop request; a request dropped before it
/// finished (the future was dropped, or panicked) reports a failure, so no
/// feature stays busy.
struct UnitReply {
    post: Rc<dyn Post>,
    gen: u64,
    token: u64,
    unit: String,
    sent: bool,
}

impl UnitReply {
    fn send(&mut self, message: Option<String>) {
        self.sent = true;
        let outcome = if message.is_some() { "failed" } else { "done" };
        let mut args = json!({"gen": self.gen, "token": self.token, "unit": self.unit,
                              "outcome": outcome});
        if let Some(m) = message {
            args["message"] = json!(m);
        }
        self.post.post("_unit", args);
    }
}

impl Drop for UnitReply {
    fn drop(&mut self) {
        if !self.sent {
            tracing::warn!("a request to stop {} was interrupted", self.unit);
            self.send(Some(gettext("Could not stop the service.")));
        }
    }
}

/// Stops `order` one after another on the system manager (the triggered
/// services, then the socket: D31), each through systemd's own polkit
/// prompt, and posts `_unit {gen, token, unit, outcome: "done"|"failed",
/// message?}`. The first failure ends the request.
pub fn stop_units(
    units: Rc<dyn Units>,
    spawner: Rc<dyn Spawner>,
    post: Rc<dyn Post>,
    gen: u64,
    token: u64,
    unit: String,
    order: Vec<String>,
) {
    let mut reply = UnitReply {
        post,
        gen,
        token,
        unit,
        sent: false,
    };
    spawner.spawn(Box::pin(async move {
        for u in &order {
            if let Err(e) = units.stop_unit(UnitBus::System, u).await {
                tracing::warn!("stopping the system unit {u} failed: {e:?}");
                reply.send(Some(unit_message(&e)));
                return;
            }
        }
        reply.send(None);
    }));
}

/// `gnome-system-monitor -p` (§3.3); `Failed` when it is not installed.
pub fn open_system_monitor(desktop: &Desktop, env: &Env) -> Result<(), InvokeError> {
    if !env.system_monitor {
        return Err(InvokeError::Failed(gettext(
            "System Monitor is not installed.",
        )));
    }
    desktop
        .launcher
        .spawn_app("gnome-system-monitor", &["-p"])
        .map_err(|e| {
            tracing::warn!("cannot open System Monitor: {e}");
            InvokeError::Failed(gettext("System Monitor could not be opened."))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::fake::FakeDesktop;
    use crate::desktop::signals::PidfdSignals;
    use crate::desktop::RecordingPost;
    use crate::features::test_support::{MgmtHarness, MGMT_OWN_UID};
    use crate::metrics::QueueSpawner;
    use serde_json::json;
    use ubikit_core::procs_kill::Identity;

    fn id(pid: u32, start: u64) -> Identity {
        Identity { pid, start }
    }

    /// Own processes 7 and 8 (starts 70, 80) on the fake system and desktop.
    fn procs(h: &MgmtHarness, term_ignored: &[u32], eperm: &[u32]) {
        h.system
            .apply_mgmt(
                &json!({"op": "desk_procs", "rows": [
                    {"pid": 7, "start": 70, "uid": MGMT_OWN_UID, "comm": "python3"},
                    {"pid": 8, "start": 80, "uid": MGMT_OWN_UID, "comm": "node"},
                ], "term_ignored": term_ignored, "eperm": eperm}),
                Some(&h.desk),
            )
            .unwrap();
    }

    fn actions(h: &MgmtHarness) -> Rc<ProcActions> {
        ProcActions::new(
            h.desktop.signals.clone(),
            h.desktop.timers.clone(),
            h.post.clone(),
        )
    }

    /// `(pid, "TERM"|"KILL")` of the signals sent since the last call.
    fn sent(h: &MgmtHarness) -> Vec<(u64, String)> {
        h.desk
            .calls()
            .into_iter()
            .filter(|c| c["call"] == "signal")
            .map(|c| {
                (
                    c["pid"].as_u64().unwrap(),
                    c["sig"].as_str().unwrap().into(),
                )
            })
            .collect()
    }

    /// The `_killed` posts since the last call.
    fn killed(post: &RecordingPost) -> Vec<Value> {
        post.take()
            .into_iter()
            .filter(|(a, _)| *a == "_killed")
            .map(|(_, v)| v)
            .collect()
    }

    #[test]
    fn term_then_exit_reports_done() {
        let h = MgmtHarness::new();
        procs(&h, &[], &[]);
        let a = actions(&h);
        a.start(3, 9, "kill", vec![id(7, 70)], Sig::Term);
        assert_eq!(sent(&h), vec![(7, "TERM".into())]);
        assert_eq!(a.pending(), 1);
        h.advance(POLL_MS - 1);
        assert!(killed(&h.post).is_empty(), "nothing before the first poll");
        h.advance(1);
        assert_eq!(
            killed(&h.post),
            vec![
                json!({"gen": 3, "token": 9, "action": "kill", "done": [[7, 70]],
                        "gone": [], "failed": [], "escalated": []})
            ]
        );
        assert_eq!(a.pending(), 0);
        h.advance(10_000);
        assert!(sent(&h).is_empty() && killed(&h.post).is_empty());
    }

    #[test]
    fn term_ignored_escalates_after_grace() {
        let h = MgmtHarness::new();
        procs(&h, &[7], &[]);
        let a = actions(&h);
        a.start(1, 2, "kill", vec![id(7, 70), id(8, 80)], Sig::Term);
        assert_eq!(sent(&h), vec![(7, "TERM".into()), (8, "TERM".into())]);
        assert_eq!(a.pending(), 2);
        h.advance(KILL_GRACE_MS - 1);
        assert!(sent(&h).is_empty(), "no KILL before the grace ends");
        assert!(killed(&h.post).is_empty(), "7 is still settling");
        assert_eq!(a.pending(), 1, "8 exited on TERM");
        h.advance(1);
        assert_eq!(sent(&h), vec![(7, "KILL".into())]);
        assert_eq!(
            killed(&h.post),
            vec![
                json!({"gen": 1, "token": 2, "action": "kill", "done": [[8, 80], [7, 70]],
                        "gone": [], "failed": [], "escalated": [[7, 70]]})
            ]
        );
        assert_eq!(a.pending(), 0);
        h.advance(10_000);
        assert!(sent(&h).is_empty() && killed(&h.post).is_empty());
    }

    #[test]
    fn force_kill_is_immediate() {
        let h = MgmtHarness::new();
        procs(&h, &[7], &[]);
        let a = actions(&h);
        a.start(1, 5, "kill", vec![id(7, 70)], Sig::Kill);
        assert_eq!(sent(&h), vec![(7, "KILL".into())]);
        assert_eq!(
            killed(&h.post),
            vec![
                json!({"gen": 1, "token": 5, "action": "kill", "done": [[7, 70]],
                        "gone": [], "failed": [], "escalated": []})
            ]
        );
        assert_eq!(a.pending(), 0);
        h.advance(10_000);
        assert!(sent(&h).is_empty() && killed(&h.post).is_empty());
    }

    #[test]
    fn eperm_is_failed_and_gone_is_gone() {
        let h = MgmtHarness::new();
        procs(&h, &[], &[7]);
        let a = actions(&h);
        // 9 does not exist; 8 has another start now (a reused pid).
        a.start(
            1,
            1,
            "kill",
            vec![id(7, 70), id(9, 90), id(8, 81)],
            Sig::Term,
        );
        let out = killed(&h.post);
        assert_eq!(out.len(), 1, "nothing to wait for");
        assert_eq!(out[0]["done"], json!([]));
        assert_eq!(out[0]["gone"], json!([[9, 90], [8, 81]]));
        assert_eq!(out[0]["escalated"], json!([]));
        assert_eq!(
            out[0]["failed"],
            json!([{"pid": 7, "reason":
                "The process may have already exited or require additional privileges."}])
        );
        assert_eq!(a.pending(), 0);
    }

    #[test]
    fn an_unknown_liveness_is_not_an_exit() {
        // Follow-up EMFILE: a pidfd_open that fails for another reason than
        // ESRCH says nothing about the process. 7 (TERM ignored) cannot be
        // checked during the grace: it is not counted as exited, its KILL is
        // tried and the failure is reported. 8 (TERM ignored, checkable) is
        // escalated as usual.
        let h = MgmtHarness::new();
        procs(&h, &[7, 8], &[]);
        let a = actions(&h);
        a.start(1, 4, "kill", vec![id(7, 70), id(8, 80)], Sig::Term);
        assert_eq!(sent(&h), vec![(7, "TERM".into()), (8, "TERM".into())]);
        h.desk
            .apply(&json!({"op": "desk_signals", "emfile": [7]}))
            .unwrap();
        h.advance(KILL_GRACE_MS - 1);
        assert!(killed(&h.post).is_empty());
        assert_eq!(a.pending(), 2, "7 is not confirmed gone");
        h.advance(1);
        assert_eq!(sent(&h), vec![(7, "KILL".into()), (8, "KILL".into())]);
        // D16: the OS text goes to the journal, the reason is fixed.
        assert_eq!(
            killed(&h.post),
            vec![
                json!({"gen": 1, "token": 4, "action": "kill", "done": [[8, 80]], "gone": [],
                "failed": [{"pid": 7, "reason": "Could not stop the process."}],
                "escalated": [[8, 80]]})
            ]
        );
        assert_eq!(a.pending(), 0);
    }

    #[test]
    fn grace_timer_is_dropped_on_stop() {
        // Review Focus 3: after `cancel_all` a pending grace never sends a
        // KILL to an identity that may be dead (or reused) by then.
        let h = MgmtHarness::new();
        procs(&h, &[7], &[]);
        let a = actions(&h);
        a.start(1, 1, "kill", vec![id(7, 70)], Sig::Term);
        assert_eq!(sent(&h), vec![(7, "TERM".into())]);
        a.cancel_all();
        assert_eq!(a.pending(), 0);
        h.advance(10_000);
        assert!(sent(&h).is_empty(), "no KILL after cancel_all");
        assert!(killed(&h.post).is_empty(), "no _killed after cancel_all");
        // The flow still works afterwards.
        a.start(2, 2, "kill", vec![id(7, 70)], Sig::Kill);
        assert_eq!(killed(&h.post)[0]["gen"], 2);
    }

    #[test]
    fn a_dropped_stop_request_still_reports() {
        // A request whose future never finishes (dropped, or a panic) must
        // not leave the feature busy: the drop posts a failure.
        let h = MgmtHarness::new();
        let spawner = Rc::new(QueueSpawner::default());
        stop_units(
            h.desktop.units.clone(),
            spawner.clone(),
            h.post.clone(),
            4,
            6,
            "cups.socket".into(),
            vec!["cups.service".into(), "cups.socket".into()],
        );
        drop(spawner);
        let posts = h.post.take();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].0, "_unit");
        assert_eq!(posts[0].1["gen"], 4);
        assert_eq!(posts[0].1["token"], 6);
        assert_eq!(posts[0].1["unit"], "cups.socket");
        assert_eq!(posts[0].1["outcome"], "failed");
        assert_eq!(posts[0].1["message"], "Could not stop the service.");
        assert!(h.desk.calls().is_empty(), "nothing was stopped");
    }

    #[test]
    fn unit_failures_name_no_unit() {
        // D16: systemd's text ("Unit cups.service not loaded.") stays in the
        // journal; the state gets a fixed sentence.
        assert_eq!(
            unit_message(&UnitError::Failed("Unit cups.service not loaded.".into())),
            "Could not stop the service."
        );
        assert_eq!(
            unit_message(&UnitError::Denied),
            "Authorization was not given; nothing changed."
        );
    }

    /// A child of this test in its own process group (a shell's `sleep` is
    /// swept with `killpg` while the leader is still unreaped); killed and
    /// reaped on drop.
    struct Kid {
        child: std::process::Child,
        reaped: bool,
    }

    impl Kid {
        fn spawn_trap() -> Kid {
            use std::os::unix::process::CommandExt;
            let child = std::process::Command::new("sh")
                .args(["-c", "trap \"\" TERM; sleep 60"])
                .process_group(0)
                .spawn()
                .expect("spawn the test child");
            Kid {
                child,
                reaped: false,
            }
        }

        fn pid(&self) -> u32 {
            self.child.id()
        }

        fn id(&self) -> Identity {
            let text = std::fs::read_to_string(format!("/proc/{}/stat", self.pid())).unwrap();
            let stat = ubikit_core::monitor::procs::parse_pid_stat(&text).unwrap();
            id(self.pid(), stat.start)
        }

        fn ignores_term(&self) -> bool {
            std::fs::read_to_string(format!("/proc/{}/status", self.pid()))
                .ok()
                .and_then(|t| {
                    let mask = t.lines().find_map(|l| l.strip_prefix("SigIgn:"))?;
                    u64::from_str_radix(mask.trim(), 16).ok()
                })
                .is_some_and(|mask| mask & (1 << (libc::SIGTERM - 1)) != 0)
        }

        fn sweep_group(&self) {
            if !self.reaped {
                // SAFETY: the group is the unreaped child's own (pgid = its
                // pid), so it holds only this test's processes.
                unsafe { libc::killpg(self.pid() as libc::pid_t, libc::SIGKILL) };
            }
        }

        fn wait(&mut self) -> std::process::ExitStatus {
            self.sweep_group();
            let status = self.child.wait().expect("reap the test child");
            self.reaped = true;
            status
        }
    }

    impl Drop for Kid {
        fn drop(&mut self) {
            if !self.reaped {
                self.sweep_group();
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
    }

    #[test]
    fn real_child_ignoring_term_gets_killed_after_grace() {
        use std::os::unix::process::ExitStatusExt;
        use std::time::{Duration, Instant};
        // Real signals reach only this test's own child; the grace runs on
        // the fake desktop's clock.
        let mut kid = Kid::spawn_trap();
        let end = Instant::now() + Duration::from_secs(5);
        while !kid.ignores_term() {
            assert!(Instant::now() < end, "timed out waiting for the trap");
            std::thread::sleep(Duration::from_millis(10));
        }
        let child = kid.id();
        let signals: Rc<dyn Signals> = Rc::new(PidfdSignals::new("/"));
        let timers = FakeDesktop::new();
        let post = Rc::new(RecordingPost::default());
        let a = ProcActions::new(signals.clone(), timers.clone(), post.clone());
        a.start(1, 1, "kill", vec![child], Sig::Term);
        timers.advance_ms(KILL_GRACE_MS - 1);
        assert_eq!(signals.alive(child), Ok(true), "TERM was ignored");
        assert!(killed(&post).is_empty());
        timers.advance_ms(1);
        let out = killed(&post);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["escalated"], json!([[child.pid, child.start]]));
        assert_eq!(out[0]["done"], json!([[child.pid, child.start]]));
        assert_eq!(kid.wait().signal(), Some(libc::SIGKILL));
    }
}

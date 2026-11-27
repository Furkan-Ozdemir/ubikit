// SPDX-License-Identifier: GPL-3.0-or-later
//! JSON-driven fake of every desktop port (spec §15.8, D36). The Testing
//! object applies `desk_*` ops; `calls()` returns (and forgets) what the
//! features asked the desktop to do.
//!
//! The fake trash holds `item-1`…`item-N` (`desk_trash`); `show-hidden` is a
//! value that `desk_show_hidden` changes from outside (like Ctrl+H in
//! Nautilus) and `desk_show_hidden_fail` makes the next write fail.
//!
//! Two clocks, like the real desktop: timers run on a fake monotonic clock
//! that only `desk_advance` moves (GLib timers ignore suspend and wall
//! changes), while `desk_wall` sets just the wall clock (`WallClock::now`).
//! `desk_advance` moves both by the same amount. Within one advance step
//! each due timer fires at most once, in due order; an `every` timer drops
//! the beats it missed (no catch-up), like a GLib timeout after a stall.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::filechooser::{GTK3_SCHEMA, GTK4_SCHEMA};
use super::{
    ActionNotifier, AppActivator, DesktopLauncher, EnvProbe, FileChooserPrefs, ForeignKeybindings,
    PackageKit, PkEvent, ServiceUnit, SessionEvent, SessionEvents, SessionWants, Trash,
    TrashEmptied, TrashError, WallClock, WatchHandle,
};
use crate::metrics::{TickHandle, Ticker};

/// A fixed, recent start so `copied_at` values look real.
pub const START_WALL: f64 = 1_760_000_000.0;

enum Run {
    Once(Box<dyn FnOnce()>),
    Every(Rc<dyn Fn()>, f64),
}

struct Timer {
    due: f64,
    run: Run,
}

type Timers = Rc<RefCell<BTreeMap<u64, Timer>>>;
type SessionSinks = Rc<RefCell<BTreeMap<u64, (SessionWants, Rc<dyn Fn(SessionEvent)>)>>>;
type ActionSinks = Rc<RefCell<BTreeMap<u64, Rc<dyn Fn(u32, String)>>>>;
type HiddenSinks = Rc<RefCell<BTreeMap<u64, Rc<dyn Fn(bool)>>>>;

/// The fake trash: items named `item-1`…`item-N`, the names that cannot be
/// deleted, and whether trash:/// exists at all.
#[derive(Default)]
struct FakeTrash {
    items: Vec<String>,
    fail: BTreeSet<String>,
    unavailable: bool,
}

#[derive(Clone, Copy)]
struct Env {
    fuse2: bool,
    userns_restricted: bool,
    unsquashfs: bool,
    python_nautilus: bool,
}

pub struct FakeDesktop {
    wall: Cell<f64>,
    /// Seconds on the fake monotonic clock; timers are due on it.
    mono: Cell<f64>,
    next_id: Cell<u64>,
    timers: Timers,
    sessions: SessionSinks,
    actions: ActionSinks,
    keybindings: RefCell<Vec<String>>,
    pk_script: RefCell<Vec<Value>>,
    pk_available: Cell<bool>,
    next_notification: Cell<u32>,
    env: Cell<Env>,
    trash: RefCell<FakeTrash>,
    show_hidden: Cell<bool>,
    /// The error the next `set_show_hidden` fails with.
    show_hidden_fail: RefCell<Option<String>>,
    hidden_sinks: HiddenSinks,
    calls: RefCell<Vec<Value>>,
    unit_stoppable: Cell<bool>,
    quit_refused: RefCell<Vec<String>>,
}

impl FakeDesktop {
    pub fn new() -> Rc<FakeDesktop> {
        Rc::new(FakeDesktop {
            wall: Cell::new(START_WALL),
            mono: Cell::new(0.0),
            next_id: Cell::new(1),
            timers: Rc::default(),
            sessions: Rc::default(),
            actions: Rc::default(),
            keybindings: RefCell::new(vec!["<Super>v".into(), "<Super>m".into()]),
            pk_script: RefCell::new(Vec::new()),
            pk_available: Cell::new(true),
            next_notification: Cell::new(0),
            // The acceptance machine (spec header): no libfuse2, userns
            // restricted, squashfs-tools and no python3-nautilus.
            env: Cell::new(Env {
                fuse2: false,
                userns_restricted: true,
                unsquashfs: true,
                python_nautilus: false,
            }),
            trash: RefCell::default(),
            show_hidden: Cell::new(false),
            show_hidden_fail: RefCell::new(None),
            hidden_sinks: Rc::default(),
            calls: RefCell::new(Vec::new()),
            unit_stoppable: Cell::new(false),
            quit_refused: RefCell::new(Vec::new()),
        })
    }

    /// `quit(app_id)` fails, as for a scratchpad that keeps unsaved notes.
    #[cfg(test)]
    pub fn fail_quit(&self, app_id: &str) {
        self.quit_refused.borrow_mut().push(app_id.to_string());
    }

    /// Whether `stop_own_unit` finds the process running as its unit.
    #[cfg(test)]
    pub fn set_unit_stoppable(&self, stoppable: bool) {
        self.unit_stoppable.set(stoppable);
    }

    fn id(&self) -> u64 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        id
    }

    fn record(&self, call: Value) {
        self.calls.borrow_mut().push(call);
    }

    /// Every call recorded since the last time, oldest first.
    pub fn calls(&self) -> Vec<Value> {
        self.calls.take()
    }

    pub fn snapshot_json(&self) -> Value {
        json!({
            "wall": self.wall.get(),
            "keybindings": *self.keybindings.borrow(),
            "pk_available": self.pk_available.get(),
            "trash": {
                "count": self.trash.borrow().items.len(),
                "available": !self.trash.borrow().unavailable,
            },
            "show_hidden": self.show_hidden.get(),
        })
    }

    /// Moves both clocks forward by `ms`, running due timers in due order,
    /// each at most once. While a callback runs, both clocks read the time
    /// it was due.
    pub fn advance_ms(&self, ms: u64) {
        let (start_mono, start_wall) = (self.mono.get(), self.wall.get());
        let target = start_mono + ms as f64 / 1000.0;
        let mut fired = BTreeSet::new();
        loop {
            let next = self
                .timers
                .borrow()
                .iter()
                .filter(|(id, t)| t.due <= target && !fired.contains(*id))
                .min_by(|(ia, a), (ib, b)| a.due.total_cmp(&b.due).then(ia.cmp(ib)))
                .map(|(id, _)| *id);
            let Some(id) = next else { break };
            let Some(timer) = self.timers.borrow_mut().remove(&id) else {
                break;
            };
            fired.insert(id);
            let now = self.mono.get().max(timer.due);
            self.mono.set(now);
            self.wall.set(start_wall + (now - start_mono));
            match timer.run {
                Run::Once(f) => f(),
                Run::Every(f, period) => {
                    // The first beat after this step; missed ones are dropped.
                    let missed = ((target - timer.due) / period).floor().max(0.0);
                    self.timers.borrow_mut().insert(
                        id,
                        Timer {
                            due: timer.due + (missed + 1.0) * period,
                            run: Run::Every(f.clone(), period),
                        },
                    );
                    f();
                }
            }
        }
        self.mono.set(target);
        self.wall.set(start_wall + ms as f64 / 1000.0);
    }

    fn emit_session(&self, event: SessionEvent) {
        let sinks: Vec<_> = self
            .sessions
            .borrow()
            .values()
            .filter(|(wants, _)| event.wanted_by(*wants))
            .map(|(_, sink)| sink.clone())
            .collect();
        for sink in sinks {
            sink(event);
        }
    }

    fn emit_action(&self, id: u32, action: &str) {
        let sinks: Vec<_> = self.actions.borrow().values().cloned().collect();
        for sink in sinks {
            sink(id, action.to_string());
        }
    }

    /// Sets `show-hidden` and tells every watcher, like GSettings `changed`.
    fn put_show_hidden(&self, value: bool) {
        self.show_hidden.set(value);
        let sinks: Vec<_> = self.hidden_sinks.borrow().values().cloned().collect();
        for sink in sinks {
            sink(value);
        }
    }

    pub fn apply(&self, op: &Value) -> Result<(), String> {
        let name = op["op"].as_str().unwrap_or_default();
        let missing = |field: &str| format!("{name} needs {field}");
        match name {
            "desk_wall" => self
                .wall
                .set(op["unix"].as_f64().ok_or_else(|| missing("unix"))?),
            "desk_advance" => self.advance_ms(op["ms"].as_u64().ok_or_else(|| missing("ms"))?),
            "desk_session" => {
                let event = op["event"]
                    .as_str()
                    .and_then(SessionEvent::parse)
                    .ok_or_else(|| missing("a known event"))?;
                self.emit_session(event);
            }
            "desk_keybindings" => {
                let value = op["value"]
                    .as_array()
                    .and_then(|a| {
                        a.iter()
                            .map(|v| v.as_str().map(str::to_string))
                            .collect::<Option<Vec<_>>>()
                    })
                    .ok_or_else(|| missing("a string list value"))?;
                *self.keybindings.borrow_mut() = value;
            }
            "desk_pk" => {
                let script = op["script"]
                    .as_array()
                    .ok_or_else(|| missing("a script array"))?;
                *self.pk_script.borrow_mut() = script.clone();
            }
            "desk_pk_available" => self.pk_available.set(
                op["value"]
                    .as_bool()
                    .ok_or_else(|| missing("a boolean value"))?,
            ),
            "desk_notify_action" => {
                let id = op["id"]
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or_else(|| missing("id"))?;
                let action = op["action"].as_str().ok_or_else(|| missing("action"))?;
                self.emit_action(id, action);
            }
            "desk_env" => {
                let mut env = self.env.get();
                let flag = |field: &str, slot: &mut bool| {
                    if let Some(v) = op[field].as_bool() {
                        *slot = v;
                    }
                };
                flag("fuse2", &mut env.fuse2);
                flag("userns_restricted", &mut env.userns_restricted);
                flag("unsquashfs", &mut env.unsquashfs);
                flag("python_nautilus", &mut env.python_nautilus);
                self.env.set(env);
            }
            "desk_trash" => {
                let count = match &op["count"] {
                    Value::Null => None,
                    v => Some(v.as_u64().ok_or_else(|| missing("a count"))?),
                };
                let fail = match &op["fail"] {
                    Value::Null => None,
                    v => Some(
                        v.as_array()
                            .and_then(|a| {
                                a.iter()
                                    .map(|n| n.as_str().map(str::to_string))
                                    .collect::<Option<BTreeSet<_>>>()
                            })
                            .ok_or_else(|| missing("a string list fail"))?,
                    ),
                };
                let available = match &op["available"] {
                    Value::Null => None,
                    v => Some(v.as_bool().ok_or_else(|| missing("a boolean available"))?),
                };
                let mut trash = self.trash.borrow_mut();
                if let Some(n) = count {
                    trash.items = (1..=n).map(|i| format!("item-{i}")).collect();
                }
                if let Some(fail) = fail {
                    trash.fail = fail;
                }
                if let Some(available) = available {
                    trash.unavailable = !available;
                }
            }
            "desk_show_hidden" => self.put_show_hidden(
                op["value"]
                    .as_bool()
                    .ok_or_else(|| missing("a boolean value"))?,
            ),
            "desk_show_hidden_fail" => {
                let error = match &op["error"] {
                    Value::Null => None,
                    v => Some(
                        v.as_str()
                            .ok_or_else(|| missing("a string or null error"))?
                            .to_string(),
                    ),
                };
                *self.show_hidden_fail.borrow_mut() = error;
            }
            other => return Err(format!("unknown desktop op {other:?}")),
        }
        Ok(())
    }
}

impl WallClock for FakeDesktop {
    fn now(&self) -> f64 {
        self.wall.get()
    }
}

impl Ticker for FakeDesktop {
    fn every(&self, period: Duration, f: Box<dyn Fn()>) -> TickHandle {
        let id = self.id();
        let period = period.as_secs_f64().max(0.001);
        self.timers.borrow_mut().insert(
            id,
            Timer {
                due: self.mono.get() + period,
                run: Run::Every(Rc::from(f), period),
            },
        );
        let timers = self.timers.clone();
        TickHandle::new(move || {
            timers.borrow_mut().remove(&id);
        })
    }

    fn once(&self, after: Duration, f: Box<dyn FnOnce()>) -> TickHandle {
        let id = self.id();
        self.timers.borrow_mut().insert(
            id,
            Timer {
                due: self.mono.get() + after.as_secs_f64(),
                run: Run::Once(f),
            },
        );
        let timers = self.timers.clone();
        TickHandle::new(move || {
            timers.borrow_mut().remove(&id);
        })
    }
}

impl SessionEvents for FakeDesktop {
    fn watch(&self, wants: SessionWants, sink: Rc<dyn Fn(SessionEvent)>) -> WatchHandle {
        let id = self.id();
        self.sessions.borrow_mut().insert(id, (wants, sink));
        let sessions = self.sessions.clone();
        WatchHandle::new(move || {
            sessions.borrow_mut().remove(&id);
        })
    }
}

impl ForeignKeybindings for FakeDesktop {
    fn get(&self) -> Result<Vec<String>, String> {
        Ok(self.keybindings.borrow().clone())
    }

    fn set(&self, value: &[String]) -> Result<(), String> {
        self.record(json!({"call": "keybindings_set", "value": value}));
        *self.keybindings.borrow_mut() = value.to_vec();
        Ok(())
    }
}

fn pk_event(step: &Value) -> Option<PkEvent> {
    if let Some(p) = step["percent"].as_u64() {
        return Some(PkEvent::Percentage(p.min(100) as u32));
    }
    if step["authorizing"] == true {
        return Some(PkEvent::Authorizing);
    }
    if let Some(code) = step["error"].as_str() {
        return Some(PkEvent::Error {
            code: code.to_string(),
            details: step["details"].as_str().unwrap_or_default().to_string(),
        });
    }
    step["finished"].as_str().map(|f| PkEvent::Finished {
        success: f == "success",
    })
}

#[async_trait(?Send)]
impl PackageKit for FakeDesktop {
    async fn install_file(
        &self,
        path: &Path,
        hints: &[String],
        events: Rc<dyn Fn(PkEvent)>,
    ) -> Result<(), String> {
        self.record(json!({"call": "pk_install", "path": path.to_string_lossy(), "hints": hints}));
        if !self.pk_available.get() {
            return Err("PackageKit is not available".into());
        }
        let mut script = self.pk_script.take();
        if script.is_empty() {
            script.push(json!({"finished": "success"}));
        }
        for step in &script {
            if let Some(event) = pk_event(step) {
                events(event);
            }
        }
        Ok(())
    }

    fn cancel(&self) {
        self.record(json!({"call": "pk_cancel"}));
    }
}

#[async_trait(?Send)]
impl ActionNotifier for FakeDesktop {
    async fn notify_actions(
        &self,
        title: &str,
        body: &str,
        actions: &[(&str, &str)],
    ) -> Result<u32, String> {
        let id = self.next_notification.get() + 1;
        self.next_notification.set(id);
        let actions: Vec<Value> = actions.iter().map(|(a, l)| json!([a, l])).collect();
        self.record(
            json!({"call": "notify", "id": id, "title": title, "body": body, "actions": actions}),
        );
        Ok(id)
    }

    fn on_action(&self, sink: Rc<dyn Fn(u32, String)>) -> WatchHandle {
        let id = self.id();
        self.actions.borrow_mut().insert(id, sink);
        let actions = self.actions.clone();
        WatchHandle::new(move || {
            actions.borrow_mut().remove(&id);
        })
    }
}

impl DesktopLauncher for FakeDesktop {
    fn install_package_window(&self, path: &Path) -> Result<(), String> {
        self.record(json!({"call": "install_package_window", "path": path.to_string_lossy()}));
        Ok(())
    }

    fn trash(&self, path: &Path) -> Result<(), String> {
        self.record(json!({"call": "trash", "path": path.to_string_lossy()}));
        Ok(())
    }

    fn launch_desktop_file(&self, path: &Path) -> Result<(), String> {
        self.record(json!({"call": "launch_desktop_file", "path": path.to_string_lossy()}));
        Ok(())
    }
}

#[async_trait(?Send)]
impl Trash for FakeDesktop {
    async fn item_count(&self) -> Result<u64, TrashError> {
        let trash = self.trash.borrow();
        if trash.unavailable {
            return Err(TrashError::Unavailable);
        }
        Ok(trash.items.len() as u64)
    }

    async fn empty(&self) -> Result<TrashEmptied, TrashError> {
        let (removed, failed): (Vec<String>, Vec<String>) = {
            let mut trash = self.trash.borrow_mut();
            if trash.unavailable {
                return Err(TrashError::Unavailable);
            }
            let items = std::mem::take(&mut trash.items);
            let (failed, removed) = items.into_iter().partition(|n| trash.fail.contains(n));
            trash.items = failed;
            (removed, trash.items.clone())
        };
        self.record(json!({"call": "trash_empty", "removed": removed, "failed": failed}));
        Ok(TrashEmptied {
            removed: removed.len() as u32,
            failed: failed.len() as u32,
        })
    }
}

impl FileChooserPrefs for FakeDesktop {
    fn show_hidden(&self) -> Result<bool, String> {
        Ok(self.show_hidden.get())
    }

    fn set_show_hidden(&self, value: bool) -> Result<(), String> {
        if let Some(error) = self.show_hidden_fail.take() {
            return Err(error);
        }
        for schema in [GTK4_SCHEMA, GTK3_SCHEMA] {
            self.record(json!({"call": "show_hidden_write", "schema": schema, "value": value}));
        }
        self.put_show_hidden(value);
        Ok(())
    }

    fn watch(&self, sink: Rc<dyn Fn(bool)>) -> WatchHandle {
        let id = self.id();
        self.hidden_sinks.borrow_mut().insert(id, sink);
        let sinks = self.hidden_sinks.clone();
        WatchHandle::new(move || {
            sinks.borrow_mut().remove(&id);
        })
    }
}

#[async_trait(?Send)]
impl AppActivator for FakeDesktop {
    async fn activate(
        &self,
        app_id: &str,
        action: &str,
        param: Option<(String, i32, i32)>,
    ) -> Result<(), String> {
        let param = param.map(|(reason, x, y)| json!([reason, x, y]));
        self.record(
            json!({"call": "app_activate", "app": app_id, "action": action, "param": param}),
        );
        Ok(())
    }

    async fn quit(&self, app_id: &str) -> Result<bool, String> {
        self.record(json!({"call": "app_quit", "app": app_id}));
        if self.quit_refused.borrow().iter().any(|a| a == app_id) {
            return Err(format!("{app_id} did not quit"));
        }
        Ok(true)
    }
}

#[async_trait(?Send)]
impl ServiceUnit for FakeDesktop {
    async fn stop_own_unit(&self) -> Result<bool, String> {
        self.record(json!({"call": "unit_stop"}));
        Ok(self.unit_stoppable.get())
    }
}

impl EnvProbe for FakeDesktop {
    fn packagekit(&self) -> bool {
        self.pk_available.get()
    }

    fn unsquashfs(&self) -> bool {
        self.env.get().unsquashfs
    }

    fn fuse2(&self) -> bool {
        self.env.get().fuse2
    }

    fn userns_restricted(&self) -> bool {
        self.env.get().userns_restricted
    }

    fn python_nautilus(&self) -> bool {
        self.env.get().python_nautilus
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{SCRATCHPAD_APP_ID, SHELF_APP_ID};
    use futures_executor::block_on;
    use serde_json::json;
    use std::cell::RefCell;
    use std::time::Duration;

    #[test]
    fn wall_clock_and_timers_follow_desk_ops() {
        let d = FakeDesktop::new();
        d.apply(&json!({"op": "desk_wall", "unix": 1000})).unwrap();
        assert_eq!(WallClock::now(&*d), 1000.0);
        let fired = Rc::new(RefCell::new(Vec::new()));
        let f = fired.clone();
        let _once = d.once(
            Duration::from_millis(1500),
            Box::new(move || f.borrow_mut().push("once")),
        );
        let f = fired.clone();
        let every = d.every(
            Duration::from_secs(1),
            Box::new(move || f.borrow_mut().push("tick")),
        );
        d.apply(&json!({"op": "desk_advance", "ms": 999})).unwrap();
        assert!(fired.borrow().is_empty());
        // One step fires each due timer once: the beat at 2.0 s is dropped
        // (no catch-up), so the next one is at 3.0 s.
        d.apply(&json!({"op": "desk_advance", "ms": 1001})).unwrap();
        assert_eq!(*fired.borrow(), vec!["tick", "once"]);
        assert_eq!(WallClock::now(&*d), 1002.0);
        d.apply(&json!({"op": "desk_advance", "ms": 1000})).unwrap();
        assert_eq!(*fired.borrow(), vec!["tick", "once", "tick"]);
        drop(every);
        d.apply(&json!({"op": "desk_advance", "ms": 5000})).unwrap();
        assert_eq!(fired.borrow().len(), 3);
    }

    #[test]
    fn timers_follow_the_monotonic_clock_not_wall_jumps() {
        let d = FakeDesktop::new();
        let fired = Rc::new(RefCell::new(Vec::new()));
        let f = fired.clone();
        let _every = d.every(
            Duration::from_secs(1),
            Box::new(move || f.borrow_mut().push("tick")),
        );
        let f = fired.clone();
        let _once = d.once(
            Duration::from_secs(20),
            Box::new(move || f.borrow_mut().push("once")),
        );
        // Sleeping an hour moves the wall clock only (like suspend).
        d.apply(&json!({"op": "desk_wall", "unix": START_WALL + 3600.0}))
            .unwrap();
        d.apply(&json!({"op": "desk_advance", "ms": 1})).unwrap();
        assert!(fired.borrow().is_empty(), "a wall jump fires nothing");
        // A backwards wall jump does not stall the timers.
        d.apply(&json!({"op": "desk_wall", "unix": 1000})).unwrap();
        d.apply(&json!({"op": "desk_advance", "ms": 999})).unwrap();
        assert_eq!(*fired.borrow(), vec!["tick"]);
        assert_eq!(WallClock::now(&*d), 1000.999);
        // A long step fires each timer at most once, in due order.
        d.apply(&json!({"op": "desk_advance", "ms": 60_000}))
            .unwrap();
        assert_eq!(*fired.borrow(), vec!["tick", "tick", "once"]);
        d.apply(&json!({"op": "desk_advance", "ms": 1000})).unwrap();
        assert_eq!(fired.borrow().len(), 4);
    }

    #[test]
    fn a_callback_reads_the_time_it_was_due() {
        let d = FakeDesktop::new();
        let seen = Rc::new(Cell::new(0.0));
        let (s, clock) = (seen.clone(), d.clone());
        let _once = d.once(
            Duration::from_millis(1500),
            Box::new(move || s.set(WallClock::now(&*clock))),
        );
        d.advance_ms(5000);
        assert_eq!(seen.get(), START_WALL + 1.5);
        assert_eq!(WallClock::now(&*d), START_WALL + 5.0);
    }

    #[test]
    fn a_dropped_once_timer_never_fires() {
        let d = FakeDesktop::new();
        let fired = Rc::new(Cell::new(false));
        let f = fired.clone();
        let handle = d.once(Duration::from_secs(1), Box::new(move || f.set(true)));
        drop(handle);
        d.advance_ms(2000);
        assert!(!fired.get());
    }

    #[test]
    fn session_events_reach_matching_watchers_until_dropped() {
        let d = FakeDesktop::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        let handle = SessionEvents::watch(
            &*d,
            SessionWants {
                lock: true,
                ..SessionWants::default()
            },
            Rc::new(move |e: SessionEvent| s.borrow_mut().push(e.as_str())),
        );
        d.apply(&json!({"op": "desk_session", "event": "sleep"}))
            .unwrap();
        d.apply(&json!({"op": "desk_session", "event": "lock"}))
            .unwrap();
        assert_eq!(*seen.borrow(), vec!["lock"]);
        drop(handle);
        d.apply(&json!({"op": "desk_session", "event": "lock"}))
            .unwrap();
        assert_eq!(seen.borrow().len(), 1);
        assert!(d
            .apply(&json!({"op": "desk_session", "event": "hibernate"}))
            .is_err());
    }

    #[test]
    fn keybindings_are_read_written_and_recorded() {
        let d = FakeDesktop::new();
        assert_eq!(
            ForeignKeybindings::get(&*d).unwrap(),
            vec!["<Super>v", "<Super>m"]
        );
        ForeignKeybindings::set(&*d, &["<Super>m".to_string()]).unwrap();
        assert_eq!(ForeignKeybindings::get(&*d).unwrap(), vec!["<Super>m"]);
        d.apply(&json!({"op": "desk_keybindings", "value": ["<Super>n"]}))
            .unwrap();
        assert_eq!(ForeignKeybindings::get(&*d).unwrap(), vec!["<Super>n"]);
        assert_eq!(
            d.calls(),
            vec![json!({"call": "keybindings_set", "value": ["<Super>m"]})]
        );
        assert!(d.calls().is_empty(), "calls are taken");
    }

    #[test]
    fn packagekit_plays_its_script() {
        let d = FakeDesktop::new();
        d.apply(&json!({"op": "desk_pk", "script": [
            {"percent": 40}, {"authorizing": true},
            {"error": "not-authorized", "details": "no"}, {"finished": "failed"}
        ]}))
        .unwrap();
        let events = Rc::new(RefCell::new(Vec::new()));
        let e = events.clone();
        block_on(d.install_file(
            Path::new("/tmp/x.deb"),
            &["interactive=true".to_string()],
            Rc::new(move |ev| e.borrow_mut().push(ev)),
        ))
        .unwrap();
        assert_eq!(
            *events.borrow(),
            vec![
                PkEvent::Percentage(40),
                PkEvent::Authorizing,
                PkEvent::Error {
                    code: "not-authorized".into(),
                    details: "no".into()
                },
                PkEvent::Finished { success: false },
            ]
        );
        d.cancel();
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "pk_install", "path": "/tmp/x.deb", "hints": ["interactive=true"]}),
                json!({"call": "pk_cancel"}),
            ]
        );
        // Without a script the install succeeds.
        let ok = Rc::new(RefCell::new(Vec::new()));
        let o = ok.clone();
        block_on(d.install_file(
            Path::new("/a"),
            &[],
            Rc::new(move |ev| o.borrow_mut().push(ev)),
        ))
        .unwrap();
        assert_eq!(*ok.borrow(), vec![PkEvent::Finished { success: true }]);
        d.apply(&json!({"op": "desk_pk_available", "value": false}))
            .unwrap();
        assert!(!EnvProbe::packagekit(&*d));
        assert!(block_on(d.install_file(Path::new("/a"), &[], Rc::new(|_| {}))).is_err());
    }

    #[test]
    fn notifications_record_and_actions_reach_sinks() {
        let d = FakeDesktop::new();
        let id = block_on(d.notify_actions(
            "Package downloaded",
            "x.deb — install it?",
            &[("install", "Install"), ("dismiss", "Ignore")],
        ))
        .unwrap();
        assert_eq!(id, 1);
        let got = Rc::new(RefCell::new(Vec::new()));
        let g = got.clone();
        let handle = d.on_action(Rc::new(move |id, action| g.borrow_mut().push((id, action))));
        d.apply(&json!({"op": "desk_notify_action", "id": 1, "action": "install"}))
            .unwrap();
        assert_eq!(*got.borrow(), vec![(1, "install".to_string())]);
        drop(handle);
        d.apply(&json!({"op": "desk_notify_action", "id": 1, "action": "dismiss"}))
            .unwrap();
        assert_eq!(got.borrow().len(), 1);
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "notify", "id": 1, "title": "Package downloaded",
                "body": "x.deb — install it?", "actions": [["install", "Install"], ["dismiss", "Ignore"]]})
            ]
        );
    }

    #[test]
    fn launcher_shelf_and_env_are_recorded_or_scripted() {
        let d = FakeDesktop::new();
        d.install_package_window(Path::new("/d/a.deb")).unwrap();
        d.trash(Path::new("/d/a.deb")).unwrap();
        d.launch_desktop_file(Path::new("/h/x.desktop")).unwrap();
        block_on(d.activate(SHELF_APP_ID, "show", Some(("shortcut".into(), 10, 20)))).unwrap();
        block_on(d.activate(SHELF_APP_ID, "hide", None)).unwrap();
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "install_package_window", "path": "/d/a.deb"}),
                json!({"call": "trash", "path": "/d/a.deb"}),
                json!({"call": "launch_desktop_file", "path": "/h/x.desktop"}),
                json!({"call": "app_activate", "app": SHELF_APP_ID, "action": "show", "param": ["shortcut", 10, 20]}),
                json!({"call": "app_activate", "app": SHELF_APP_ID, "action": "hide", "param": null}),
            ]
        );
        assert!(!d.fuse2() && d.userns_restricted() && d.unsquashfs() && !d.python_nautilus());
        d.apply(&json!({"op": "desk_env", "fuse2": true, "python_nautilus": true}))
            .unwrap();
        assert!(d.fuse2() && d.python_nautilus() && d.userns_restricted());
    }

    #[test]
    fn fake_trash_counts_empties_and_keeps_what_fails() {
        let d = FakeDesktop::new();
        d.apply(&json!({"op": "desk_trash", "count": 3, "fail": ["item-2"]}))
            .unwrap();
        assert_eq!(block_on(d.item_count()), Ok(3));
        assert_eq!(
            block_on(d.empty()),
            Ok(TrashEmptied {
                removed: 2,
                failed: 1
            })
        );
        assert_eq!(block_on(d.item_count()), Ok(1));
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "trash_empty", "removed": ["item-1", "item-3"], "failed": ["item-2"]})
            ]
        );
        d.apply(&json!({"op": "desk_trash", "available": false}))
            .unwrap();
        assert_eq!(block_on(d.item_count()), Err(TrashError::Unavailable));
        assert_eq!(block_on(d.empty()), Err(TrashError::Unavailable));
    }

    #[test]
    fn fake_show_hidden_writes_both_schemas_and_reports_changes() {
        let d = FakeDesktop::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        let _watch = FileChooserPrefs::watch(&*d, Rc::new(move |v| sink.borrow_mut().push(v)));
        assert_eq!(d.show_hidden(), Ok(false));
        d.set_show_hidden(true).unwrap();
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "show_hidden_write", "schema": "org.gtk.gtk4.Settings.FileChooser", "value": true}),
                json!({"call": "show_hidden_write", "schema": "org.gtk.Settings.FileChooser", "value": true}),
            ]
        );
        d.apply(&json!({"op": "desk_show_hidden", "value": false}))
            .unwrap();
        assert_eq!(*seen.borrow(), vec![true, false]);
        d.apply(&json!({"op": "desk_show_hidden_fail", "error": "read-only"}))
            .unwrap();
        assert_eq!(d.set_show_hidden(true), Err("read-only".to_string()));
        assert_eq!(d.set_show_hidden(true), Ok(()));
    }

    #[test]
    fn fake_app_activator_records_the_app() {
        let d = FakeDesktop::new();
        block_on(d.activate(SCRATCHPAD_APP_ID, "toggle", None)).unwrap();
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "app_activate", "app": SCRATCHPAD_APP_ID, "action": "toggle", "param": null})
            ]
        );
    }

    #[test]
    fn unknown_ops_are_errors() {
        let d = FakeDesktop::new();
        assert!(d.apply(&json!({"op": "desk_nope"})).is_err());
        assert!(d.apply(&json!({"op": "desk_wall"})).is_err());
    }
}

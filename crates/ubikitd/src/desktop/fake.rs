// SPDX-License-Identifier: GPL-3.0-or-later
//! JSON-driven fake of every desktop port (spec §15.8, D36). The Testing
//! object applies `desk_*` ops; `calls()` returns (and forgets) what the
//! features asked the desktop to do.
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

use super::{
    ActionNotifier, DesktopLauncher, EnvProbe, ForeignKeybindings, PackageKit, PkEvent,
    SessionEvent, SessionEvents, SessionWants, ShelfApp, WallClock, WatchHandle,
};
use crate::metrics::{TickHandle, Ticker};

pub const DESKTOP_OPS: &[&str] = &[
    "desk_wall",
    "desk_advance",
    "desk_session",
    "desk_keybindings",
    "desk_pk",
    "desk_pk_available",
    "desk_notify_action",
    "desk_env",
];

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
    calls: RefCell<Vec<Value>>,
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
            calls: RefCell::new(Vec::new()),
        })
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
    async fn available(&self) -> bool {
        self.pk_available.get()
    }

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
impl ShelfApp for FakeDesktop {
    async fn activate(
        &self,
        action: &str,
        param: Option<(String, i32, i32)>,
    ) -> Result<(), String> {
        let param = param.map(|(reason, x, y)| json!([reason, x, y]));
        self.record(json!({"call": "shelf_activate", "action": action, "param": param}));
        Ok(())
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
        let handle = d.watch(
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
        assert!(!block_on(PackageKit::available(&*d)));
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
        block_on(d.activate("show", Some(("shortcut".into(), 10, 20)))).unwrap();
        block_on(d.activate("hide", None)).unwrap();
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "install_package_window", "path": "/d/a.deb"}),
                json!({"call": "trash", "path": "/d/a.deb"}),
                json!({"call": "launch_desktop_file", "path": "/h/x.desktop"}),
                json!({"call": "shelf_activate", "action": "show", "param": ["shortcut", 10, 20]}),
                json!({"call": "shelf_activate", "action": "hide", "param": null}),
            ]
        );
        assert!(!d.fuse2() && d.userns_restricted() && d.unsquashfs() && !d.python_nautilus());
        d.apply(&json!({"op": "desk_env", "fuse2": true, "python_nautilus": true}))
            .unwrap();
        assert!(d.fuse2() && d.python_nautilus() && d.userns_restricted());
    }

    #[test]
    fn unknown_ops_are_errors() {
        let d = FakeDesktop::new();
        assert!(d.apply(&json!({"op": "desk_nope"})).is_err());
        assert!(d.apply(&json!({"op": "desk_wall"})).is_err());
        assert!(DESKTOP_OPS.contains(&"desk_advance"));
    }
}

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
//!
//! App management (Phase 8 §15.8): `desk_signals` is a table of live process
//! identities (TERM kills all but `term_ignored`, KILL all but `eperm`, which
//! refuses both; a `zombie` is not alive and takes nothing); every send is
//! recorded, and the ones that killed reach `set_signal_sink`. `desk_units`
//! holds the user units (`{unit, cgroup, active?}`), the system units
//! (`{unit, active}`), the socket units, the result of the next stop jobs and
//! whether `kill_unit` unloads a unit (`remove_on_kill`, default true). A
//! user unit that is killed (with `remove_on_kill`), stopped or disabled
//! leaves the list and its `UnitRemoved` reaches the watchers; a stopped
//! system unit turns `inactive`. `desk_apps` replaces the app source's desktop
//! files and tells its watchers.
//!
//! Package backends (Phase 8 §15.8): `desk_apt` holds PackageKit's tables
//! (`packages`, `updates`, `details`, the `seconds` of `TimeSinceAction`),
//! the `script` every write plays (kept for the next write; an `error` step
//! fails the write with its code), a `fail` that fails every call until it
//! is set to null, and `available` (the same flag as `desk_pk_available`).
//! Filters are not applied. Writes are recorded, reads are not. A
//! `RemovePackages` with autoremove also emits the `autoremove` table's
//! packages before `Finished`, so the two D52 previews differ.
//! `desk_snap` answers snapd's GET paths from `snaps`, `revisions`
//! (`?select=all`), `refresh`, `find` (`?q=` gives all of it, `?name=` the
//! exact name); a store GET (`store`) and a POST are recorded, and a POST
//! starts change "1", "2", …, whose
//! polls take the statuses of `changes[id]` one by one (the last stays; an
//! unknown change is Done). `fail` maps a path (with or without its query)
//! to a SnapError; `auth: "cancel"` refuses every POST with 401.
//! `desk_flatpak` (no Flatpak by default, like the acceptance machine)
//! answers each command from `outputs[key]` or `fail[key]` and feeds
//! `script` to the line sink. `desk_tools` outputs and `desk_sysfiles`
//! entries merge (null removes one); `desk_unattended` sets `apt_config_dump`
//! and `os_release`; `desk_timezone` calls the timezone watchers. In every
//! other op a given field replaces the old value.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use ubikit_core::procs_kill::Identity;

use super::filechooser::{GTK3_SCHEMA, GTK4_SCHEMA};
use ubikit_core::packages::flatpak::FlatpakCmd;

use super::{
    ActionNotifier, AppActivator, AppFile, AppSource, Apt, Delivery, DesktopLauncher, EnvProbe,
    FileChooserPrefs, Flatpaks, ForeignKeybindings, PackageKit, PkDetails, PkEvent, PkFailure,
    PkPackage, PkQuery, PkReply, PkWrite, ServiceUnit, SessionEvent, SessionEvents, SessionWants,
    Sig, Signals, SnapError, SnapReply, Snaps, SocketUnit, SysFile, SysFiles, SysGlob, Tool, Tools,
    Trash, TrashEmptied, TrashError, UnitBus, UnitError, Units, WallClock, WatchHandle,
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
type RemovedSinks = Rc<RefCell<BTreeMap<u64, Rc<dyn Fn(String)>>>>;
type ChangeSinks = Rc<RefCell<BTreeMap<u64, Rc<dyn Fn()>>>>;
type SignalSink = Rc<dyn Fn(u32, Sig)>;

/// The fake trash: items named `item-1`…`item-N`, the names that cannot be
/// deleted, and whether trash:/// exists at all.
#[derive(Default)]
struct FakeTrash {
    items: Vec<String>,
    fail: BTreeSet<String>,
    unavailable: bool,
    /// The `standard::allocated-size` of each item (`desk_trash item_bytes`).
    item_bytes: u64,
}

/// The process table behind `Signals`.
#[derive(Default)]
struct FakeSignals {
    alive: Vec<Identity>,
    term_ignored: BTreeSet<u32>,
    eperm: BTreeSet<u32>,
    zombie: BTreeSet<u32>,
    /// pidfd_open fails with EMFILE: nothing is known about these pids.
    emfile: BTreeSet<u32>,
}

/// What the real port reports when pidfd_open hits the fd limit.
fn emfile_text() -> String {
    std::io::Error::from_raw_os_error(libc::EMFILE).to_string()
}

#[derive(Clone, Deserialize)]
struct FakeUnit {
    unit: String,
    #[serde(default)]
    cgroup: String,
    #[serde(default = "active")]
    active: String,
}

fn active() -> String {
    "active".into()
}

struct FakeUnits {
    user: Vec<FakeUnit>,
    system: Vec<FakeUnit>,
    sockets: Vec<SocketUnit>,
    /// `done`, `auth-cancelled` or `failed`: how the next stop jobs end.
    stop_result: String,
    remove_on_kill: bool,
}

impl Default for FakeUnits {
    fn default() -> Self {
        FakeUnits {
            user: Vec::new(),
            system: Vec::new(),
            sockets: Vec::new(),
            stop_result: "done".into(),
            remove_on_kill: true,
        }
    }
}

const STOP_RESULTS: [&str; 3] = ["done", "auth-cancelled", "failed"];

/// PackageKit's tables and the script of its writes.
#[derive(Default)]
struct FakeApt {
    packages: Vec<PkPackage>,
    updates: Vec<PkPackage>,
    details: Vec<PkDetails>,
    seconds: Option<u32>,
    /// What autoremove would also take (`RemovePackages(…, autoremove=true)`).
    autoremove: Vec<PkPackage>,
    script: Vec<Value>,
    fail: Option<PkFailure>,
}

struct FakeSnap {
    available: bool,
    snaps: Vec<Value>,
    revisions: Vec<Value>,
    refresh: Vec<Value>,
    find: Vec<Value>,
    /// The statuses (or whole change objects) the next polls return.
    changes: BTreeMap<String, Vec<Value>>,
    auth_cancel: bool,
    fail: BTreeMap<String, SnapError>,
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 25
    next_change: u64,
}

impl Default for FakeSnap {
    fn default() -> Self {
        FakeSnap {
            available: true,
            snaps: Vec::new(),
            revisions: Vec::new(),
            refresh: Vec::new(),
            find: Vec::new(),
            changes: BTreeMap::new(),
            auth_cancel: false,
            fail: BTreeMap::new(),
            next_change: 1,
        }
    }
}

#[derive(Default)]
struct FakeFlatpak {
    available: bool,
    outputs: BTreeMap<String, String>,
    script: Vec<String>,
    fail: BTreeMap<String, String>,
}

/// `desk_sysfiles` names of the files and globs.
const SYS_FILES: [(&str, SysFile); 4] = [
    ("extended_states", SysFile::ExtendedStates),
    ("os_release", SysFile::OsRelease),
    ("reboot_required", SysFile::RebootRequired),
    ("passwd", SysFile::Passwd),
];
const SYS_GLOBS: [(&str, SysGlob); 2] = [
    ("apt_archives", SysGlob::AptArchives),
    ("crash", SysGlob::Crash),
];

#[derive(Default)]
struct FakeSysFiles {
    files: BTreeMap<String, String>,
    globs: BTreeMap<String, (u64, u32)>,
}

/// `op[field]` told apart: absent (`None`), null (`Some(None)`) or a value.
fn nullable<T: DeserializeOwned>(op: &Value, field: &str) -> Result<Option<Option<T>>, String> {
    match op.get(field) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => serde_json::from_value(v.clone())
            .map(|v| Some(Some(v)))
            .map_err(|e| format!("{}: {field}: {e}", op["op"].as_str().unwrap_or_default())),
    }
}

/// `{status, kind?, message?}` as a SnapError.
fn snap_error(v: &Value) -> Result<SnapError, String> {
    let status = v["status"]
        .as_u64()
        .and_then(|s| u16::try_from(s).ok())
        .ok_or("desk_snap: a SnapError needs a status")?;
    Ok(SnapError {
        status,
        kind: v["kind"].as_str().map(str::to_string),
        message: v["message"].as_str().unwrap_or_default().to_string(),
    })
}

#[cfg_attr(not(test), allow(dead_code))] // used by Task 26
fn snap_not_found() -> SnapError {
    SnapError {
        status: 404,
        kind: Some("snap-not-found".into()),
        message: "snap not found".into(),
    }
}

/// snapd's `Status.Ready()`.
#[cfg_attr(not(test), allow(dead_code))] // used by Task 26
fn change_ready(status: &str) -> bool {
    matches!(status, "Done" | "Error" | "Undone" | "Hold")
}

/// The package name of a `name;version;arch;data` id.
#[cfg_attr(not(test), allow(dead_code))] // used by Task 25
fn pk_name(id: &str) -> &str {
    id.split(';').next().unwrap_or_default()
}

/// The `Calls()` record of one PackageKit write.
#[cfg_attr(not(test), allow(dead_code))] // used by Task 25
fn pk_write_call(w: &PkWrite, simulate: bool) -> Value {
    let (method, ids, trusted) = match w {
        PkWrite::Install(ids) => ("InstallPackages", ids.clone(), true),
        PkWrite::Remove { ids, .. } => ("RemovePackages", ids.clone(), true),
        PkWrite::Update(ids) => ("UpdatePackages", ids.clone(), true),
        PkWrite::RefreshCache => ("RefreshCache", Vec::new(), false),
    };
    let mut flags = Vec::new();
    if trusted {
        flags.push("only-trusted");
        if simulate {
            flags.push("simulate");
        }
    }
    let mut call = json!({"call": "pk", "method": method, "flags": flags, "ids": ids,
        "simulate": simulate, "interactive": trusted && !simulate});
    if let PkWrite::Remove {
        allow_deps,
        autoremove,
        ..
    } = w
    {
        call["allow_deps"] = json!(allow_deps);
        call["autoremove"] = json!(autoremove);
    }
    call
}

#[cfg_attr(not(test), allow(dead_code))] // used by Task 25
fn not_available() -> PkFailure {
    PkFailure {
        code: "not-available".into(),
        details: String::new(),
    }
}

fn not_loaded(unit: &str) -> String {
    format!("Unit {unit} not loaded.")
}

/// The units `ListUnitsByPatterns([], ["app-*.scope", "snap.*.scope",
/// "vte-spawn-*.scope"])` lists.
fn app_scope(unit: &str) -> bool {
    (unit.starts_with("app-") || unit.starts_with("snap.") || unit.starts_with("vte-spawn-"))
        && unit.ends_with(".scope")
}

fn sig_name(sig: Sig) -> &'static str {
    match sig {
        Sig::Term => "TERM",
        Sig::Kill => "KILL",
    }
}

/// `op[field]` as a `T`, or `None` when the field is absent.
fn optional<T: DeserializeOwned>(op: &Value, field: &str) -> Result<Option<T>, String> {
    match &op[field] {
        Value::Null => Ok(None),
        v => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|e| format!("{}: {field}: {e}", op["op"].as_str().unwrap_or_default())),
    }
}

#[derive(Clone, Copy)]
struct Env {
    fuse2: bool,
    userns_restricted: bool,
    unsquashfs: bool,
    python_nautilus: bool,
    system_monitor: bool,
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
    quit_absent: RefCell<Vec<String>>,
    signals: RefCell<FakeSignals>,
    signal_sink: RefCell<Option<SignalSink>>,
    units: RefCell<FakeUnits>,
    removed_sinks: RemovedSinks,
    apps: RefCell<Vec<AppFile>>,
    app_sinks: ChangeSinks,
    apt: RefCell<FakeApt>,
    snap: RefCell<FakeSnap>,
    flatpak: RefCell<FakeFlatpak>,
    tools: RefCell<BTreeMap<String, Result<String, String>>>,
    sysfiles: RefCell<FakeSysFiles>,
    timezone_sinks: ChangeSinks,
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
                system_monitor: true,
            }),
            trash: RefCell::default(),
            show_hidden: Cell::new(false),
            show_hidden_fail: RefCell::new(None),
            hidden_sinks: Rc::default(),
            calls: RefCell::new(Vec::new()),
            unit_stoppable: Cell::new(false),
            quit_refused: RefCell::new(Vec::new()),
            quit_absent: RefCell::new(Vec::new()),
            signals: RefCell::default(),
            signal_sink: RefCell::new(None),
            units: RefCell::default(),
            removed_sinks: Rc::default(),
            apps: RefCell::new(Vec::new()),
            app_sinks: Rc::default(),
            apt: RefCell::default(),
            snap: RefCell::default(),
            flatpak: RefCell::default(),
            tools: RefCell::default(),
            sysfiles: RefCell::default(),
            timezone_sinks: Rc::default(),
        })
    }

    /// `sink(pid, sig)` for every signal that killed a process (a TERM that
    /// was not ignored, a KILL), after the table forgot it.
    pub fn set_signal_sink(&self, sink: Rc<dyn Fn(u32, Sig)>) {
        *self.signal_sink.borrow_mut() = Some(sink);
    }

    /// `quit(app_id)` fails, as for a scratchpad that keeps unsaved notes.
    #[cfg(test)]
    pub fn fail_quit(&self, app_id: &str) {
        self.quit_refused.borrow_mut().push(app_id.to_string());
    }

    /// `quit(app_id)` finds no such app on the bus (`Ok(false)`), as for
    /// an app that is not a GApplication.
    #[cfg(test)]
    pub fn quit_not_on_bus(&self, app_id: &str) {
        self.quit_absent.borrow_mut().push(app_id.to_string());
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

    /// Unloads a user unit and tells the `UnitRemoved` watchers.
    fn remove_user_unit(&self, unit: &str) {
        let removed = {
            let mut units = self.units.borrow_mut();
            let before = units.user.len();
            units.user.retain(|u| u.unit != unit);
            units.user.len() != before
        };
        if removed {
            let sinks: Vec<_> = self.removed_sinks.borrow().values().cloned().collect();
            for sink in sinks {
                sink(unit.to_string());
            }
        }
    }

    fn apply_signals(&self, op: &Value) -> Result<(), String> {
        let alive: Option<Vec<(u32, u64)>> = optional(op, "alive")?;
        let term_ignored: Option<BTreeSet<u32>> = optional(op, "term_ignored")?;
        let eperm: Option<BTreeSet<u32>> = optional(op, "eperm")?;
        let zombie: Option<BTreeSet<u32>> = optional(op, "zombie")?;
        let emfile: Option<BTreeSet<u32>> = optional(op, "emfile")?;
        let mut signals = self.signals.borrow_mut();
        if let Some(alive) = alive {
            signals.alive = alive.into_iter().map(Identity::from).collect();
        }
        if let Some(v) = term_ignored {
            signals.term_ignored = v;
        }
        if let Some(v) = eperm {
            signals.eperm = v;
        }
        if let Some(v) = zombie {
            signals.zombie = v;
        }
        if let Some(v) = emfile {
            signals.emfile = v;
        }
        Ok(())
    }

    fn apply_units(&self, op: &Value) -> Result<(), String> {
        let user: Option<Vec<FakeUnit>> = optional(op, "user")?;
        let system: Option<Vec<FakeUnit>> = optional(op, "system")?;
        let sockets: Option<Vec<SocketUnit>> = optional(op, "sockets")?;
        let stop_result: Option<String> = optional(op, "stop_result")?;
        let remove_on_kill: Option<bool> = optional(op, "remove_on_kill")?;
        if let Some(r) = &stop_result {
            if !STOP_RESULTS.contains(&r.as_str()) {
                return Err(format!("desk_units: unknown stop_result {r:?}"));
            }
        }
        let mut units = self.units.borrow_mut();
        if let Some(v) = user {
            units.user = v;
        }
        if let Some(v) = system {
            units.system = v;
        }
        if let Some(v) = sockets {
            units.sockets = v;
        }
        if let Some(v) = stop_result {
            units.stop_result = v;
        }
        if let Some(v) = remove_on_kill {
            units.remove_on_kill = v;
        }
        Ok(())
    }

    fn apply_apps(&self, op: &Value) -> Result<(), String> {
        let entries: Vec<AppFile> = optional(op, "entries")?.unwrap_or_default();
        *self.apps.borrow_mut() = entries;
        let sinks: Vec<_> = self.app_sinks.borrow().values().cloned().collect();
        for sink in sinks {
            sink();
        }
        Ok(())
    }

    fn apply_apt(&self, op: &Value) -> Result<(), String> {
        let packages: Option<Vec<PkPackage>> = optional(op, "packages")?;
        let updates: Option<Vec<PkPackage>> = optional(op, "updates")?;
        let details: Option<Vec<PkDetails>> = optional(op, "details")?;
        let seconds: Option<Option<u32>> = nullable(op, "seconds")?;
        let autoremove: Option<Vec<PkPackage>> = optional(op, "autoremove")?;
        let script: Option<Vec<Value>> = optional(op, "script")?;
        let fail = match nullable::<Value>(op, "fail")? {
            None => None,
            Some(None) => Some(None),
            Some(Some(v)) => Some(Some(PkFailure {
                code: v["code"]
                    .as_str()
                    .ok_or("desk_apt: fail needs a code")?
                    .to_string(),
                details: v["details"].as_str().unwrap_or_default().to_string(),
            })),
        };
        let available: Option<bool> = optional(op, "available")?;
        let mut apt = self.apt.borrow_mut();
        if let Some(v) = packages {
            apt.packages = v;
        }
        if let Some(v) = updates {
            apt.updates = v;
        }
        if let Some(v) = details {
            apt.details = v;
        }
        if let Some(v) = seconds {
            apt.seconds = v;
        }
        if let Some(v) = autoremove {
            apt.autoremove = v;
        }
        if let Some(v) = script {
            apt.script = v;
        }
        if let Some(v) = fail {
            apt.fail = v;
        }
        if let Some(v) = available {
            self.pk_available.set(v);
        }
        Ok(())
    }

    fn apply_snap(&self, op: &Value) -> Result<(), String> {
        let available: Option<bool> = optional(op, "available")?;
        let snaps: Option<Vec<Value>> = optional(op, "snaps")?;
        let revisions: Option<Vec<Value>> = optional(op, "revisions")?;
        let refresh: Option<Vec<Value>> = optional(op, "refresh")?;
        let find: Option<Vec<Value>> = optional(op, "find")?;
        let changes: Option<BTreeMap<String, Vec<Value>>> = optional(op, "changes")?;
        let auth = match optional::<String>(op, "auth")?.as_deref() {
            None => None,
            Some("ok") => Some(false),
            Some("cancel") => Some(true),
            Some(other) => return Err(format!("desk_snap: unknown auth {other:?}")),
        };
        let fail = match optional::<BTreeMap<String, Value>>(op, "fail")? {
            None => None,
            Some(map) => Some(
                map.iter()
                    .map(|(path, e)| Ok((path.clone(), snap_error(e)?)))
                    .collect::<Result<BTreeMap<_, _>, String>>()?,
            ),
        };
        let mut snap = self.snap.borrow_mut();
        if let Some(v) = available {
            snap.available = v;
        }
        if let Some(v) = snaps {
            snap.snaps = v;
        }
        if let Some(v) = revisions {
            snap.revisions = v;
        }
        if let Some(v) = refresh {
            snap.refresh = v;
        }
        if let Some(v) = find {
            snap.find = v;
        }
        if let Some(v) = changes {
            snap.changes = v;
        }
        if let Some(v) = auth {
            snap.auth_cancel = v;
        }
        if let Some(v) = fail {
            snap.fail = v;
        }
        Ok(())
    }

    fn apply_flatpak(&self, op: &Value) -> Result<(), String> {
        let available: Option<bool> = optional(op, "available")?;
        let outputs: Option<BTreeMap<String, String>> = optional(op, "outputs")?;
        let script: Option<Vec<String>> = optional(op, "script")?;
        let fail: Option<BTreeMap<String, String>> = optional(op, "fail")?;
        let mut flatpak = self.flatpak.borrow_mut();
        if let Some(v) = available {
            flatpak.available = v;
        }
        if let Some(v) = outputs {
            flatpak.outputs = v;
        }
        if let Some(v) = script {
            flatpak.script = v;
        }
        if let Some(v) = fail {
            flatpak.fail = v;
        }
        Ok(())
    }

    fn apply_tools(&self, op: &Value) -> Result<(), String> {
        let outputs: BTreeMap<String, Value> = optional(op, "outputs")?.unwrap_or_default();
        let mut parsed = Vec::new();
        for (key, v) in outputs {
            let output = match &v {
                Value::Null => None,
                Value::String(text) => Some(Ok(text.clone())),
                _ => match v["error"].as_str() {
                    Some(e) => Some(Err(e.to_string())),
                    None => return Err(format!("desk_tools: {key} needs a text or {{error}}")),
                },
            };
            parsed.push((key, output));
        }
        let mut tools = self.tools.borrow_mut();
        for (key, output) in parsed {
            match output {
                Some(o) => tools.insert(key, o),
                None => tools.remove(&key),
            };
        }
        Ok(())
    }

    fn apply_sysfiles(&self, op: &Value) -> Result<(), String> {
        let files: BTreeMap<String, Option<String>> = optional(op, "files")?.unwrap_or_default();
        let globs: BTreeMap<String, Option<(u64, u32)>> =
            optional(op, "globs")?.unwrap_or_default();
        if let Some(name) = files
            .keys()
            .find(|f| !SYS_FILES.iter().any(|(n, _)| n == f))
        {
            return Err(format!("desk_sysfiles: unknown file {name:?}"));
        }
        if let Some(name) = globs
            .keys()
            .find(|g| !SYS_GLOBS.iter().any(|(n, _)| n == g))
        {
            return Err(format!("desk_sysfiles: unknown glob {name:?}"));
        }
        let mut sys = self.sysfiles.borrow_mut();
        for (name, text) in files {
            match text {
                Some(t) => sys.files.insert(name, t),
                None => sys.files.remove(&name),
            };
        }
        for (name, size) in globs {
            match size {
                Some(v) => sys.globs.insert(name, v),
                None => sys.globs.remove(&name),
            };
        }
        Ok(())
    }

    fn apply_unattended(&self, op: &Value) -> Result<(), String> {
        let dump: Option<Option<String>> = nullable(op, "dump")?;
        let os_release: Option<Option<String>> = nullable(op, "os_release")?;
        if let Some(dump) = dump {
            let mut tools = self.tools.borrow_mut();
            match dump {
                Some(t) => tools.insert("apt_config_dump".into(), Ok(t)),
                None => tools.remove("apt_config_dump"),
            };
        }
        if let Some(text) = os_release {
            let mut sys = self.sysfiles.borrow_mut();
            match text {
                Some(t) => sys.files.insert("os_release".into(), t),
                None => sys.files.remove("os_release"),
            };
        }
        Ok(())
    }

    fn emit_timezone(&self) {
        let sinks: Vec<_> = self.timezone_sinks.borrow().values().cloned().collect();
        for sink in sinks {
            sink();
        }
    }

    /// The next status of a change (the last one stays), as snapd's change.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 26
    fn poll_change(&self, id: &str) -> Value {
        let step = {
            let mut snap = self.snap.borrow_mut();
            match snap.changes.get_mut(id) {
                Some(steps) if steps.len() > 1 => steps.remove(0),
                Some(steps) if !steps.is_empty() => steps[0].clone(),
                _ => json!("Done"),
            }
        };
        let mut change = match step {
            Value::String(status) => json!({ "status": status }),
            other => other,
        };
        let ready = change_ready(change["status"].as_str().unwrap_or_default());
        change["id"] = json!(id);
        if change.get("ready").is_none() {
            change["ready"] = json!(ready);
        }
        change
    }

    /// Fails when snapd is gone or `fail` names this path (with or without
    /// its query).
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 26
    fn snap_fail(&self, path_and_query: &str) -> Result<(), SnapError> {
        let snap = self.snap.borrow();
        if !snap.available {
            return Err(SnapError {
                status: 0,
                kind: None,
                message: "snapd is not available".into(),
            });
        }
        let path = path_and_query.split('?').next().unwrap_or_default();
        match snap
            .fail
            .get(path_and_query)
            .or_else(|| snap.fail.get(path))
        {
            Some(e) => Err(e.clone()),
            None => Ok(()),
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
                flag("system_monitor", &mut env.system_monitor);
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
                let item_bytes = match &op["item_bytes"] {
                    Value::Null => None,
                    v => Some(
                        v.as_u64()
                            .ok_or_else(|| missing("a byte count item_bytes"))?,
                    ),
                };
                let mut trash = self.trash.borrow_mut();
                if let Some(bytes) = item_bytes {
                    trash.item_bytes = bytes;
                }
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
            "desk_signals" => self.apply_signals(op)?,
            "desk_units" => self.apply_units(op)?,
            "desk_apps" => self.apply_apps(op)?,
            "desk_apt" => self.apply_apt(op)?,
            "desk_snap" => self.apply_snap(op)?,
            "desk_flatpak" => self.apply_flatpak(op)?,
            "desk_tools" => self.apply_tools(op)?,
            "desk_sysfiles" => self.apply_sysfiles(op)?,
            "desk_unattended" => self.apply_unattended(op)?,
            "desk_timezone" => self.emit_timezone(),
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
    let u32_of = |field: &str| step[field].as_u64().map(|v| v.min(u32::MAX as u64) as u32);
    if let Some(id) = step["package"].as_str() {
        return Some(PkEvent::Package {
            info: u32_of("info").unwrap_or(0),
            id: id.to_string(),
            summary: step["summary"].as_str().unwrap_or_default().to_string(),
        });
    }
    if let Some(status) = u32_of("status") {
        return Some(PkEvent::Status(status));
    }
    if let Some(kind) = u32_of("require_restart") {
        return Some(PkEvent::RequireRestart(kind));
    }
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

    fn open_settings(&self, page: &str) -> Result<(), String> {
        self.record(json!({"call": "open_settings", "page": page}));
        Ok(())
    }

    fn spawn_app(&self, program: &str, args: &[&str]) -> Result<(), String> {
        self.record(json!({"call": "spawn_app", "program": program, "args": args}));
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

    async fn allocated_size(&self) -> Result<u64, TrashError> {
        let trash = self.trash.borrow();
        if trash.unavailable {
            return Err(TrashError::Unavailable);
        }
        Ok(trash.items.len() as u64 * trash.item_bytes)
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
        if self.quit_absent.borrow().iter().any(|a| a == app_id) {
            return Ok(false);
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

    fn system_monitor(&self) -> bool {
        self.env.get().system_monitor
    }
}

impl Signals for FakeDesktop {
    fn send(&self, id: Identity, sig: Sig) -> Delivery {
        self.record(
            json!({"call": "signal", "pid": id.pid, "start": id.start, "sig": sig_name(sig)}),
        );
        let killed = {
            let mut table = self.signals.borrow_mut();
            if table.emfile.contains(&id.pid) {
                return Delivery::Failed(emfile_text());
            }
            if table.zombie.contains(&id.pid) || !table.alive.contains(&id) {
                return Delivery::Gone;
            }
            if table.eperm.contains(&id.pid) {
                return Delivery::NotOwned;
            }
            let dies = sig == Sig::Kill || !table.term_ignored.contains(&id.pid);
            if dies {
                table.alive.retain(|a| *a != id);
            }
            dies
        };
        if killed {
            let sink = self.signal_sink.borrow().clone();
            if let Some(sink) = sink {
                sink(id.pid, sig);
            }
        }
        Delivery::Sent
    }

    fn alive(&self, id: Identity) -> Result<bool, String> {
        let table = self.signals.borrow();
        if table.emfile.contains(&id.pid) {
            return Err(emfile_text());
        }
        Ok(table.alive.contains(&id) && !table.zombie.contains(&id.pid))
    }
}

#[async_trait(?Send)]
impl Units for FakeDesktop {
    async fn kill_unit(&self, unit: &str, signal: i32) -> Result<(), String> {
        self.record(json!({"call": "kill_unit", "bus": "user", "unit": unit, "signal": signal}));
        let remove = {
            let units = self.units.borrow();
            if !units.user.iter().any(|u| u.unit == unit) {
                return Err(not_loaded(unit));
            }
            units.remove_on_kill
        };
        if remove {
            self.remove_user_unit(unit);
        }
        Ok(())
    }

    async fn stop_unit(&self, bus: UnitBus, unit: &str) -> Result<(), UnitError> {
        self.record(
            json!({"call": "stop_unit", "bus": bus.as_str(), "unit": unit,
            "interactive": bus == UnitBus::System}),
        );
        let result = {
            let units = self.units.borrow();
            let list = match bus {
                UnitBus::User => &units.user,
                UnitBus::System => &units.system,
            };
            if !list.iter().any(|u| u.unit == unit) {
                return Err(UnitError::Failed(not_loaded(unit)));
            }
            units.stop_result.clone()
        };
        match result.as_str() {
            "done" => {
                match bus {
                    UnitBus::User => self.remove_user_unit(unit),
                    UnitBus::System => {
                        for u in self.units.borrow_mut().system.iter_mut() {
                            if u.unit == unit {
                                u.active = "inactive".into();
                            }
                        }
                    }
                }
                Ok(())
            }
            "auth-cancelled" => Err(UnitError::Denied),
            other => Err(UnitError::Failed(other.to_string())),
        }
    }

    async fn scopes(&self) -> Result<Vec<(String, String)>, String> {
        Ok(self
            .units
            .borrow()
            .user
            .iter()
            .filter(|u| app_scope(&u.unit))
            .map(|u| (u.unit.clone(), u.cgroup.clone()))
            .collect())
    }

    async fn active_state(&self, bus: UnitBus, unit: &str) -> Result<Option<String>, String> {
        let units = self.units.borrow();
        let list = match bus {
            UnitBus::User => &units.user,
            UnitBus::System => &units.system,
        };
        Ok(list
            .iter()
            .find(|u| u.unit == unit)
            .map(|u| u.active.clone()))
    }

    async fn system_sockets(&self) -> Result<Vec<SocketUnit>, String> {
        Ok(self.units.borrow().sockets.clone())
    }

    async fn disable_user_unit(&self, unit: &str) -> Result<(), String> {
        self.record(json!({"call": "disable_user_unit", "bus": "user", "unit": unit}));
        self.remove_user_unit(unit);
        Ok(())
    }

    fn watch_removed(&self, sink: Rc<dyn Fn(String)>) -> WatchHandle {
        let id = self.id();
        self.removed_sinks.borrow_mut().insert(id, sink);
        let sinks = self.removed_sinks.clone();
        WatchHandle::new(move || {
            sinks.borrow_mut().remove(&id);
        })
    }
}

#[async_trait(?Send)]
impl AppSource for FakeDesktop {
    async fn scan(&self) -> Vec<AppFile> {
        self.apps.borrow().clone()
    }

    fn watch(&self, sink: Rc<dyn Fn()>) -> WatchHandle {
        let id = self.id();
        self.app_sinks.borrow_mut().insert(id, sink);
        let sinks = self.app_sinks.clone();
        WatchHandle::new(move || {
            sinks.borrow_mut().remove(&id);
        })
    }
}

#[async_trait(?Send)]
impl Apt for FakeDesktop {
    async fn available(&self) -> bool {
        self.pk_available.get()
    }

    async fn query(&self, q: PkQuery) -> Result<PkReply, PkFailure> {
        if !self.pk_available.get() {
            return Err(not_available());
        }
        let apt = self.apt.borrow();
        if let Some(fail) = &apt.fail {
            return Err(fail.clone());
        }
        let packages = |keep: &dyn Fn(&PkPackage) -> bool| PkReply {
            packages: apt.packages.iter().filter(|p| keep(p)).cloned().collect(),
            ..PkReply::default()
        };
        Ok(match q {
            PkQuery::Packages(_) => packages(&|_| true),
            PkQuery::SearchNames(_, terms) => packages(&|p| {
                let name = pk_name(&p.id).to_lowercase();
                terms.iter().any(|t| name.contains(&t.to_lowercase()))
            }),
            PkQuery::Resolve(_, names) => packages(&|p| names.iter().any(|n| n == pk_name(&p.id))),
            PkQuery::Details(ids) => PkReply {
                details: apt
                    .details
                    .iter()
                    .filter(|d| ids.contains(&d.id))
                    .cloned()
                    .collect(),
                ..PkReply::default()
            },
            PkQuery::Updates(_) => PkReply {
                packages: apt.updates.clone(),
                ..PkReply::default()
            },
            PkQuery::TimeSinceAction(_) => PkReply {
                seconds: apt.seconds,
                ..PkReply::default()
            },
        })
    }

    async fn write(
        &self,
        w: PkWrite,
        simulate: bool,
        events: Rc<dyn Fn(PkEvent)>,
    ) -> Result<(), PkFailure> {
        self.record(pk_write_call(&w, simulate));
        if !self.pk_available.get() {
            return Err(not_available());
        }
        let (mut script, orphans) = {
            let apt = self.apt.borrow();
            if let Some(fail) = &apt.fail {
                return Err(fail.clone());
            }
            let orphans = match w {
                PkWrite::Remove {
                    autoremove: true, ..
                } => apt.autoremove.clone(),
                _ => Vec::new(),
            };
            (apt.script.clone(), orphans)
        };
        if script.is_empty() {
            script.push(json!({"finished": "success"}));
        }
        // The autoremoved packages come before `Finished`, as PackageKit sends them.
        let at = script
            .iter()
            .position(|step| step.get("finished").is_some())
            .unwrap_or(script.len());
        let orphans = orphans
            .into_iter()
            .map(|p| json!({"package": p.id, "info": p.info, "summary": p.summary}));
        script.splice(at..at, orphans);
        let mut failure = None;
        for step in &script {
            if let Some(event) = pk_event(step) {
                if let PkEvent::Error { code, details } = &event {
                    failure.get_or_insert_with(|| PkFailure {
                        code: code.clone(),
                        details: details.clone(),
                    });
                }
                events(event);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    fn cancel(&self) {
        self.record(json!({"call": "pk_cancel"}));
    }
}

#[async_trait(?Send)]
impl Snaps for FakeDesktop {
    async fn available(&self) -> bool {
        self.snap.borrow().available
    }

    async fn get(&self, path_and_query: &str, store: bool) -> Result<Value, SnapError> {
        // Store requests reach the network (D53); local reads are not recorded.
        if store {
            self.record(
                json!({"call": "snapd", "method": "GET", "path": path_and_query, "store": true}),
            );
        }
        self.snap_fail(path_and_query)?;
        let (path, query) = match path_and_query.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (path_and_query, None),
        };
        if let Some(id) = path.strip_prefix("/v2/changes/") {
            return Ok(self.poll_change(id));
        }
        let snap = self.snap.borrow();
        let named = |list: &[Value], name: &str| -> Vec<Value> {
            list.iter().filter(|s| s["name"] == name).cloned().collect()
        };
        match (path, query) {
            ("/v2/snaps", None) => Ok(json!(snap.snaps)),
            ("/v2/snaps", Some("select=all")) => Ok(json!(snap.revisions)),
            ("/v2/find", Some("select=refresh")) => Ok(json!(snap.refresh)),
            ("/v2/find", Some(q)) if q.starts_with("q=") => Ok(json!(snap.find)),
            ("/v2/find", Some(q)) if q.starts_with("name=") => {
                let found = named(&snap.find, &q["name=".len()..]);
                if found.is_empty() {
                    Err(snap_not_found())
                } else {
                    Ok(json!(found))
                }
            }
            (p, None) if p.starts_with("/v2/snaps/") => {
                named(&snap.snaps, &p["/v2/snaps/".len()..])
                    .into_iter()
                    .next()
                    .ok_or_else(snap_not_found)
            }
            _ => Err(SnapError {
                status: 404,
                kind: None,
                message: "not found".into(),
            }),
        }
    }

    async fn post(&self, path: &str, body: Value) -> Result<SnapReply, SnapError> {
        self.record(
            json!({"call": "snapd", "method": "POST", "path": path, "body": body, "interaction": true}),
        );
        self.snap_fail(path)?;
        let mut snap = self.snap.borrow_mut();
        if snap.auth_cancel {
            return Err(SnapError {
                status: 401,
                kind: Some("auth-cancelled".into()),
                message: "authorization was cancelled".into(),
            });
        }
        // An abort answers at once (200) instead of starting a change.
        if let Some(id) = path.strip_prefix("/v2/changes/") {
            return Ok(SnapReply {
                status: 200,
                change: None,
                result: json!({ "id": id }),
            });
        }
        let id = snap.next_change.to_string();
        snap.next_change += 1;
        Ok(SnapReply {
            status: 202,
            change: Some(id),
            result: Value::Null,
        })
    }

    async fn change(&self, id: &str) -> Result<Value, SnapError> {
        self.snap_fail(&format!("/v2/changes/{id}"))?;
        Ok(self.poll_change(id))
    }
}

#[async_trait(?Send)]
impl Flatpaks for FakeDesktop {
    fn available(&self) -> bool {
        self.flatpak.borrow().available
    }

    fn probe(&self) -> bool {
        self.flatpak.borrow().available
    }

    async fn run(
        &self,
        cmd: FlatpakCmd,
        lines: Option<Rc<dyn Fn(String)>>,
    ) -> Result<String, String> {
        // Until Task 24's `packages::flatpak::argv`, the command's Debug form.
        self.record(json!({"call": "flatpak", "argv": format!("{cmd:?}")}));
        let (output, script) = {
            let flatpak = self.flatpak.borrow();
            if !flatpak.available {
                return Err("flatpak is not installed".into());
            }
            if let Some(e) = flatpak.fail.get(cmd.key()) {
                return Err(e.clone());
            }
            let output = flatpak.outputs.get(cmd.key()).cloned().unwrap_or_default();
            (output, flatpak.script.clone())
        };
        if let Some(sink) = lines {
            for line in script {
                sink(line);
            }
        }
        Ok(output)
    }

    fn cancel(&self) {
        self.record(json!({"call": "flatpak_cancel"}));
    }
}

#[async_trait(?Send)]
impl Tools for FakeDesktop {
    async fn run(&self, tool: &Tool) -> Result<String, String> {
        self.record(json!({"call": "tool", "key": tool.key()}));
        self.tools
            .borrow()
            .get(tool.key())
            .cloned()
            .unwrap_or_else(|| Ok(String::new()))
    }
}

impl SysFiles for FakeDesktop {
    fn read(&self, f: SysFile) -> Option<String> {
        let name = SYS_FILES.iter().find(|(_, v)| *v == f)?.0;
        self.sysfiles.borrow().files.get(name).cloned()
    }

    fn exists(&self, f: SysFile) -> bool {
        self.read(f).is_some()
    }

    fn glob_size(&self, g: SysGlob) -> Option<(u64, u32)> {
        let name = SYS_GLOBS.iter().find(|(_, v)| *v == g)?.0;
        self.sysfiles.borrow().globs.get(name).copied()
    }

    fn watch_timezone(&self, sink: Rc<dyn Fn()>) -> WatchHandle {
        let id = self.id();
        self.timezone_sinks.borrow_mut().insert(id, sink);
        let sinks = self.timezone_sinks.clone();
        WatchHandle::new(move || {
            sinks.borrow_mut().remove(&id);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{
        Apt, Flatpaks, PkDetails, PkFailure, PkPackage, PkQuery, PkReply, PkWrite, SimAction,
        SnapError, SnapReply, Snaps, SysFile, SysFiles, SysGlob, Tool, Tools, SCRATCHPAD_APP_ID,
        SHELF_APP_ID,
    };
    use futures_executor::block_on;
    use serde_json::json;
    use std::cell::RefCell;
    use std::time::Duration;
    use ubikit_core::apps::desktop::DesktopKeys;
    use ubikit_core::packages::flatpak::FlatpakCmd;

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
        PackageKit::cancel(&*d);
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

    fn id(pid: u32, start: u64) -> Identity {
        Identity { pid, start }
    }

    #[test]
    fn signals_follow_the_table() {
        let d = FakeDesktop::new();
        d.apply(&json!({"op": "desk_signals",
            "alive": [[10, 100], [11, 110], [12, 120], [13, 130], [14, 140]],
            "term_ignored": [11], "eperm": [12], "zombie": [13]}))
            .unwrap();
        let killed = Rc::new(RefCell::new(Vec::new()));
        let k = killed.clone();
        d.set_signal_sink(Rc::new(move |pid, sig| k.borrow_mut().push((pid, sig))));
        // TERM kills an ordinary process; it is gone afterwards.
        assert_eq!(d.alive(id(10, 100)), Ok(true));
        assert_eq!(d.send(id(10, 100), Sig::Term), Delivery::Sent);
        assert_eq!(d.alive(id(10, 100)), Ok(false));
        assert_eq!(d.send(id(10, 100), Sig::Kill), Delivery::Gone);
        // A process ignoring TERM survives it; KILL kills it.
        assert_eq!(d.send(id(11, 110), Sig::Term), Delivery::Sent);
        assert_eq!(d.alive(id(11, 110)), Ok(true));
        assert_eq!(d.send(id(11, 110), Sig::Kill), Delivery::Sent);
        assert_eq!(d.alive(id(11, 110)), Ok(false));
        // EPERM: neither signal reaches it.
        assert_eq!(d.send(id(12, 120), Sig::Term), Delivery::NotOwned);
        assert_eq!(d.send(id(12, 120), Sig::Kill), Delivery::NotOwned);
        assert_eq!(d.alive(id(12, 120)), Ok(true));
        // A zombie is not alive and takes no signal.
        assert_eq!(d.alive(id(13, 130)), Ok(false));
        assert_eq!(d.send(id(13, 130), Sig::Kill), Delivery::Gone);
        // A reused pid (another start) is another process.
        assert_eq!(d.alive(id(14, 999)), Ok(false));
        assert_eq!(d.send(id(14, 999), Sig::Term), Delivery::Gone);
        assert_eq!(d.alive(id(14, 140)), Ok(true));
        // Only the signals that killed reach the sink.
        assert_eq!(*killed.borrow(), vec![(10, Sig::Term), (11, Sig::Kill)]);
        let calls = d.calls();
        assert_eq!(calls.len(), 8, "every send is recorded");
        assert_eq!(
            calls[0],
            json!({"call": "signal", "pid": 10, "start": 100, "sig": "TERM"})
        );
        assert_eq!(
            calls[3],
            json!({"call": "signal", "pid": 11, "start": 110, "sig": "KILL"})
        );
        assert!(d
            .apply(&json!({"op": "desk_signals", "alive": [[1]]}))
            .is_err());
    }

    #[test]
    fn units_record_calls_and_stop_result() {
        let d = FakeDesktop::new();
        let app = "app-gnome-org.gnome.Terminal-4242.scope";
        let snap = "snap.firefox.firefox-1a2b.scope";
        let tab = "vte-spawn-1a2b.scope";
        let tab_cgroup = format!("/user.slice/app.slice/app-org.gnome.Terminal.slice/{tab}");
        d.apply(&json!({"op": "desk_units",
            "user": [
                {"unit": app, "cgroup": format!("/user.slice/app.slice/{app}")},
                {"unit": snap, "cgroup": format!("/user.slice/app.slice/{snap}")},
                {"unit": tab, "cgroup": tab_cgroup},
                {"unit": "orphan.service", "cgroup": "/user.slice/app.slice/orphan.service"}
            ],
            "system": [{"unit": "cups.socket", "active": "active"}, {"unit": "cups.service", "active": "inactive"}],
            "sockets": [{"id": "cups.socket", "listen": [["Stream", "/run/cups/cups.sock"]], "triggers": ["cups.service"]}]
        }))
        .unwrap();
        let removed = Rc::new(RefCell::new(Vec::new()));
        let r = removed.clone();
        let watch = d.watch_removed(Rc::new(move |u| r.borrow_mut().push(u)));
        assert_eq!(
            block_on(d.scopes()).unwrap(),
            vec![
                (app.to_string(), format!("/user.slice/app.slice/{app}")),
                (snap.to_string(), format!("/user.slice/app.slice/{snap}")),
                (tab.to_string(), tab_cgroup.clone()),
            ]
        );
        assert_eq!(
            block_on(d.active_state(UnitBus::System, "cups.service")),
            Ok(Some("inactive".to_string()))
        );
        assert_eq!(
            block_on(d.active_state(UnitBus::User, "orphan.service")),
            Ok(Some("active".to_string()))
        );
        assert_eq!(
            block_on(d.active_state(UnitBus::System, "nope.service")),
            Ok(None)
        );
        assert_eq!(
            block_on(d.system_sockets()).unwrap(),
            vec![SocketUnit {
                id: "cups.socket".into(),
                listen: vec![("Stream".into(), "/run/cups/cups.sock".into())],
                triggers: vec!["cups.service".into()],
            }]
        );
        // remove_on_kill is on by default: the scope goes and UnitRemoved fires.
        block_on(d.kill_unit(app, 15)).unwrap();
        assert_eq!(*removed.borrow(), vec![app.to_string()]);
        assert!(block_on(d.kill_unit(app, 15)).is_err(), "no longer loaded");
        assert_eq!(
            block_on(d.stop_unit(UnitBus::System, "cups.socket")),
            Ok(())
        );
        assert_eq!(
            block_on(d.active_state(UnitBus::System, "cups.socket")),
            Ok(Some("inactive".to_string()))
        );
        d.apply(
            &json!({"op": "desk_units", "stop_result": "auth-cancelled", "remove_on_kill": false}),
        )
        .unwrap();
        assert_eq!(
            block_on(d.stop_unit(UnitBus::System, "cups.service")),
            Err(UnitError::Denied)
        );
        block_on(d.kill_unit(snap, 9)).unwrap();
        assert_eq!(block_on(d.scopes()).unwrap().len(), 2, "the scope stays");
        d.apply(&json!({"op": "desk_units", "stop_result": "failed"}))
            .unwrap();
        assert_eq!(
            block_on(d.stop_unit(UnitBus::User, snap)),
            Err(UnitError::Failed("failed".into()))
        );
        block_on(d.disable_user_unit("orphan.service")).unwrap();
        assert_eq!(
            *removed.borrow(),
            vec![app.to_string(), "orphan.service".to_string()]
        );
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "kill_unit", "bus": "user", "unit": app, "signal": 15}),
                json!({"call": "kill_unit", "bus": "user", "unit": app, "signal": 15}),
                json!({"call": "stop_unit", "bus": "system", "unit": "cups.socket", "interactive": true}),
                json!({"call": "stop_unit", "bus": "system", "unit": "cups.service", "interactive": true}),
                json!({"call": "kill_unit", "bus": "user", "unit": snap, "signal": 9}),
                json!({"call": "stop_unit", "bus": "user", "unit": snap, "interactive": false}),
                json!({"call": "disable_user_unit", "bus": "user", "unit": "orphan.service"}),
            ]
        );
        drop(watch);
        d.apply(&json!({"op": "desk_units", "stop_result": "done"}))
            .unwrap();
        block_on(d.stop_unit(UnitBus::User, snap)).unwrap();
        assert_eq!(removed.borrow().len(), 2, "a dropped watch hears nothing");
        assert!(d
            .apply(&json!({"op": "desk_units", "stop_result": "maybe"}))
            .is_err());
    }

    #[test]
    fn apps_source_returns_entries() {
        let d = FakeDesktop::new();
        assert!(block_on(d.scan()).is_empty());
        let changed = Rc::new(Cell::new(0));
        let c = changed.clone();
        let watch = AppSource::watch(&*d, Rc::new(move || c.set(c.get() + 1)));
        let calculator = json!({
            "id": "org.gnome.Calculator.desktop",
            "path": "/usr/share/applications/org.gnome.Calculator.desktop",
            "keys": {"name": "Calculator", "exec": "gnome-calculator", "no_display": false, "hidden": false},
            "owner": "gnome-calculator"
        });
        d.apply(&json!({"op": "desk_apps", "entries": [calculator]}))
            .unwrap();
        assert_eq!(changed.get(), 1, "a new listing is a change");
        assert_eq!(
            block_on(d.scan()),
            vec![AppFile {
                id: "org.gnome.Calculator.desktop".into(),
                path: "/usr/share/applications/org.gnome.Calculator.desktop".into(),
                keys: DesktopKeys {
                    name: "Calculator".into(),
                    exec: Some("gnome-calculator".into()),
                    ..DesktopKeys::default()
                },
                owner: Some("gnome-calculator".into()),
            }]
        );
        drop(watch);
        d.apply(&json!({"op": "desk_apps", "entries": []})).unwrap();
        assert_eq!(changed.get(), 1);
        assert!(block_on(d.scan()).is_empty());
        assert!(d
            .apply(&json!({"op": "desk_apps", "entries": [{"id": 1}]}))
            .is_err());
    }

    #[test]
    fn settings_pages_apps_system_monitor_and_trash_size() {
        let d = FakeDesktop::new();
        d.open_settings("kill-process").unwrap();
        d.spawn_app("gnome-system-monitor", &["-p"]).unwrap();
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "open_settings", "page": "kill-process"}),
                json!({"call": "spawn_app", "program": "gnome-system-monitor", "args": ["-p"]}),
            ]
        );
        assert!(d.system_monitor());
        d.apply(&json!({"op": "desk_env", "system_monitor": false}))
            .unwrap();
        assert!(!d.system_monitor());
        assert_eq!(block_on(d.allocated_size()), Ok(0));
        d.apply(&json!({"op": "desk_trash", "count": 3, "item_bytes": 4096, "fail": ["item-1"]}))
            .unwrap();
        assert_eq!(block_on(d.allocated_size()), Ok(3 * 4096));
        block_on(d.empty()).unwrap();
        assert_eq!(block_on(d.allocated_size()), Ok(4096));
        d.apply(&json!({"op": "desk_trash", "available": false}))
            .unwrap();
        assert_eq!(block_on(d.allocated_size()), Err(TrashError::Unavailable));
    }

    fn pk(id: &str, info: u32, summary: &str) -> PkPackage {
        PkPackage {
            info,
            id: id.into(),
            summary: summary.into(),
        }
    }

    const GIMP: &str = "gimp;2.10.36-3build1;amd64;installed:ubuntu-noble-main";
    const GIMP_NEW: &str = "gimp;2.10.38-1;amd64;ubuntu-noble-updates-main";
    const VLC: &str = "vlc;3.0.20-3build6;amd64;installed:ubuntu-noble-universe";

    #[test]
    fn apt_fake_scripts_writes_and_records_flags() {
        let d = FakeDesktop::new();
        d.apply(&json!({"op": "desk_apt",
            "packages": [
                {"info": 1, "id": GIMP, "summary": "GNU Image Manipulation Program"},
                {"info": 1, "id": VLC, "summary": "multimedia player"}
            ],
            "updates": [{"info": 8, "id": GIMP_NEW, "summary": "GNU Image Manipulation Program"}],
            "details": [{"id": GIMP, "summary": "GNU Image Manipulation Program",
                "description": "An image editor", "license": "GPL-3.0+", "url": "https://www.gimp.org",
                "size": 20_000_000}],
            "seconds": 3600,
            "script": [
                {"status": 8}, {"authorizing": true}, {"percent": 40},
                {"package": GIMP_NEW, "info": 12, "summary": "GNU Image Manipulation Program"},
                {"require_restart": 2}, {"finished": "success"}
            ]
        }))
        .unwrap();
        assert!(block_on(Apt::available(&*d)));
        // Queries read the tables; none is recorded.
        let ids = |r: PkReply| r.packages.into_iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(
            ids(block_on(d.query(PkQuery::Packages(4))).unwrap()),
            [GIMP, VLC]
        );
        assert_eq!(
            ids(block_on(d.query(PkQuery::SearchNames(0, vec!["GIM".into()]))).unwrap()),
            [GIMP]
        );
        assert_eq!(
            ids(block_on(d.query(PkQuery::Resolve(4, vec!["vlc".into(), "nope".into()]))).unwrap()),
            [VLC]
        );
        assert_eq!(
            block_on(d.query(PkQuery::Updates(0))).unwrap().packages,
            vec![pk(GIMP_NEW, 8, "GNU Image Manipulation Program")]
        );
        let details = block_on(d.query(PkQuery::Details(vec![GIMP.into(), VLC.into()]))).unwrap();
        assert_eq!(
            details.details,
            vec![PkDetails {
                id: GIMP.into(),
                summary: "GNU Image Manipulation Program".into(),
                description: "An image editor".into(),
                license: "GPL-3.0+".into(),
                url: "https://www.gimp.org".into(),
                size: 20_000_000,
            }]
        );
        assert_eq!(
            block_on(d.query(PkQuery::TimeSinceAction(15))).unwrap(),
            PkReply {
                seconds: Some(3600),
                ..PkReply::default()
            }
        );
        assert!(d.calls().is_empty());
        // A write plays the script, in order.
        let events = Rc::new(RefCell::new(Vec::new()));
        let e = events.clone();
        let sink: Rc<dyn Fn(PkEvent)> = Rc::new(move |ev| e.borrow_mut().push(ev));
        block_on(d.write(PkWrite::Install(vec![GIMP_NEW.into()]), false, sink.clone())).unwrap();
        assert_eq!(
            *events.borrow(),
            vec![
                PkEvent::Status(8),
                PkEvent::Authorizing,
                PkEvent::Percentage(40),
                PkEvent::Package {
                    info: 12,
                    id: GIMP_NEW.into(),
                    summary: "GNU Image Manipulation Program".into()
                },
                PkEvent::RequireRestart(2),
                PkEvent::Finished { success: true },
            ]
        );
        // The script stays for the next write (a preview, then the real one).
        block_on(d.write(PkWrite::Install(vec![GIMP_NEW.into()]), true, sink.clone())).unwrap();
        assert_eq!(events.borrow().len(), 12);
        let remove = PkWrite::Remove {
            ids: vec![VLC.into()],
            allow_deps: true,
            autoremove: false,
        };
        block_on(d.write(remove, true, sink.clone())).unwrap();
        block_on(d.write(PkWrite::Update(vec![GIMP_NEW.into()]), false, sink.clone())).unwrap();
        block_on(d.write(PkWrite::RefreshCache, false, sink.clone())).unwrap();
        Apt::cancel(&*d);
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "pk", "method": "InstallPackages", "flags": ["only-trusted"],
                    "ids": [GIMP_NEW], "simulate": false, "interactive": true}),
                json!({"call": "pk", "method": "InstallPackages", "flags": ["only-trusted", "simulate"],
                    "ids": [GIMP_NEW], "simulate": true, "interactive": false}),
                json!({"call": "pk", "method": "RemovePackages", "flags": ["only-trusted", "simulate"],
                    "ids": [VLC], "allow_deps": true, "autoremove": false,
                    "simulate": true, "interactive": false}),
                json!({"call": "pk", "method": "UpdatePackages", "flags": ["only-trusted"],
                    "ids": [GIMP_NEW], "simulate": false, "interactive": true}),
                json!({"call": "pk", "method": "RefreshCache", "flags": [], "ids": [],
                    "simulate": false, "interactive": false}),
                json!({"call": "pk_cancel"}),
            ]
        );
        // An error event in the script fails the write with its code.
        d.apply(&json!({"op": "desk_apt", "script": [
            {"error": "not-authorized", "details": "no"}, {"finished": "failed"}
        ]}))
        .unwrap();
        let failure = PkFailure {
            code: "not-authorized".into(),
            details: "no".into(),
        };
        assert_eq!(
            block_on(d.write(PkWrite::Update(vec![]), false, sink.clone())),
            Err(failure)
        );
        // `fail` fails every call until it is cleared.
        d.apply(&json!({"op": "desk_apt", "fail": {"code": "no-network", "details": "offline"}}))
            .unwrap();
        let offline = PkFailure {
            code: "no-network".into(),
            details: "offline".into(),
        };
        assert_eq!(block_on(d.query(PkQuery::Updates(0))), Err(offline.clone()));
        assert_eq!(
            block_on(d.write(PkWrite::RefreshCache, false, sink.clone())),
            Err(offline)
        );
        d.apply(&json!({"op": "desk_apt", "fail": null})).unwrap();
        assert!(block_on(d.query(PkQuery::Updates(0))).is_ok());
        // Without PackageKit nothing is answered (and the installer's probe agrees).
        d.apply(&json!({"op": "desk_apt", "available": false}))
            .unwrap();
        assert!(!block_on(Apt::available(&*d)) && !EnvProbe::packagekit(&*d));
        let missing = PkFailure {
            code: "not-available".into(),
            details: String::new(),
        };
        assert_eq!(
            block_on(d.query(PkQuery::Packages(0))),
            Err(missing.clone())
        );
        assert_eq!(
            block_on(d.write(PkWrite::RefreshCache, false, sink)),
            Err(missing)
        );
        assert!(d
            .apply(&json!({"op": "desk_apt", "packages": [{"id": 1}]}))
            .is_err());
    }

    #[test]
    fn apt_fake_autoremove_adds_the_orphans() {
        let d = FakeDesktop::new();
        let lib = "libvlc5;3.0.20-3build6;amd64;installed:ubuntu-noble-universe";
        d.apply(&json!({"op": "desk_apt",
            "script": [{"package": VLC, "info": 13, "summary": "multimedia player"}, {"finished": "success"}],
            "autoremove": [{"info": 13, "id": lib, "summary": "multimedia library"}]}))
            .unwrap();
        let ids = |autoremove| {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let s = seen.clone();
            let remove = PkWrite::Remove {
                ids: vec![VLC.into()],
                allow_deps: false,
                autoremove,
            };
            block_on(d.write(remove, true, Rc::new(move |ev| s.borrow_mut().push(ev)))).unwrap();
            let events = seen.take();
            assert_eq!(events.last(), Some(&PkEvent::Finished { success: true }));
            events
                .into_iter()
                .filter_map(|ev| match ev {
                    PkEvent::Package { id, .. } => Some(id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        // D52: sim(autoremove) − sim(no autoremove) = the new orphans.
        assert_eq!(ids(true), [VLC, lib]);
        assert_eq!(ids(false), [VLC]);
        // Other writes never take them.
        let seen = Rc::new(RefCell::new(0));
        let s = seen.clone();
        block_on(d.write(
            PkWrite::Install(vec![VLC.into()]),
            true,
            Rc::new(move |ev| {
                if matches!(ev, PkEvent::Package { .. }) {
                    *s.borrow_mut() += 1
                }
            }),
        ))
        .unwrap();
        assert_eq!(*seen.borrow(), 1);
        assert_eq!(d.calls().len(), 3);
    }

    #[test]
    fn snap_fake_auth_cancel() {
        let d = FakeDesktop::new();
        let firefox = json!({"name": "firefox", "revision": "5091", "version": "133.0"});
        d.apply(&json!({"op": "desk_snap",
            "snaps": [firefox],
            "revisions": [firefox, {"name": "firefox", "revision": "5020", "status": "disabled"}],
            "refresh": [{"name": "firefox", "revision": "5120"}],
            "find": [{"name": "vlc"}, {"name": "vlc-remote"}],
            "changes": {"1": ["Doing", {"status": "Done", "tasks": []}]}
        }))
        .unwrap();
        assert!(block_on(Snaps::available(&*d)));
        let get = |path: &str, store: bool| block_on(Snaps::get(&*d, path, store));
        assert_eq!(get("/v2/snaps", false), Ok(json!([firefox])));
        assert_eq!(
            get("/v2/snaps?select=all", false)
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(get("/v2/snaps/firefox", false), Ok(firefox.clone()));
        assert_eq!(
            get("/v2/snaps/vlc", false),
            Err(SnapError {
                status: 404,
                kind: Some("snap-not-found".into()),
                message: "snap not found".into(),
            })
        );
        assert_eq!(
            get("/v2/find?select=refresh", true),
            Ok(json!([{"name": "firefox", "revision": "5120"}]))
        );
        assert_eq!(
            get("/v2/find?q=vlc", true)
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(get("/v2/find?name=vlc", true), Ok(json!([{"name": "vlc"}])));
        assert_eq!(get("/v2/find?name=nope", true).unwrap_err().status, 404);
        // Only the store requests are recorded, in order.
        let store_gets: Vec<Value> = d.calls();
        assert_eq!(
            store_gets,
            [
                "/v2/find?select=refresh",
                "/v2/find?q=vlc",
                "/v2/find?name=vlc",
                "/v2/find?name=nope"
            ]
            .map(|p| json!({"call": "snapd", "method": "GET", "path": p, "store": true}))
            .to_vec()
        );
        // A write starts a change; its statuses come one per poll, the last stays.
        let body = json!({"action": "install", "channel": "stable"});
        assert_eq!(
            block_on(d.post("/v2/snaps/vlc", body.clone())),
            Ok(SnapReply {
                status: 202,
                change: Some("1".into()),
                result: Value::Null,
            })
        );
        assert_eq!(
            block_on(d.change("1")),
            Ok(json!({"id": "1", "status": "Doing", "ready": false}))
        );
        let done = json!({"id": "1", "status": "Done", "ready": true, "tasks": []});
        assert_eq!(block_on(d.change("1")), Ok(done.clone()));
        assert_eq!(block_on(d.change("1")), Ok(done));
        assert_eq!(block_on(d.change("9")).unwrap()["status"], "Done");
        // A cancelled polkit prompt is snapd's 401 auth-cancelled.
        d.apply(&json!({"op": "desk_snap", "auth": "cancel"}))
            .unwrap();
        let refresh = json!({"action": "refresh", "snaps": ["firefox"]});
        assert_eq!(
            block_on(d.post("/v2/snaps", refresh.clone())),
            Err(SnapError {
                status: 401,
                kind: Some("auth-cancelled".into()),
                message: "authorization was cancelled".into(),
            })
        );
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "snapd", "method": "POST", "path": "/v2/snaps/vlc", "body": body,
                    "interaction": true}),
                json!({"call": "snapd", "method": "POST", "path": "/v2/snaps", "body": refresh,
                    "interaction": true}),
            ]
        );
        d.apply(&json!({"op": "desk_snap", "auth": "ok",
            "fail": {"/v2/snaps": {"status": 500, "kind": "internal", "message": "boom"}}}))
            .unwrap();
        let boom = SnapError {
            status: 500,
            kind: Some("internal".into()),
            message: "boom".into(),
        };
        assert_eq!(get("/v2/snaps", false), Err(boom.clone()));
        assert_eq!(block_on(d.post("/v2/snaps", json!({}))), Err(boom));
        assert!(get("/v2/snaps/firefox", false).is_ok(), "fail is per path");
        d.apply(&json!({"op": "desk_snap", "available": false}))
            .unwrap();
        assert!(!block_on(Snaps::available(&*d)));
        assert!(get("/v2/snaps/firefox", false).is_err());
        assert!(d
            .apply(&json!({"op": "desk_snap", "auth": "maybe"}))
            .is_err());
    }

    #[test]
    fn flatpak_fake_unavailable_hides() {
        let d = FakeDesktop::new();
        // The acceptance machine has no Flatpak.
        assert!(!Flatpaks::available(&*d));
        assert!(!d.probe());
        assert!(block_on(Flatpaks::run(&*d, FlatpakCmd::ListApps, None)).is_err());
        let list = "org.gimp.GIMP\tGIMP\t2.10.38\tstable\tflathub\tsystem\t312.0 MB\n";
        d.apply(&json!({"op": "desk_flatpak", "available": true,
            "outputs": {"list_apps": list},
            "script": ["Installing 1/1… 40%", "Installing 1/1… 100%"],
            "fail": {"uninstall": "error: org.gimp.GIMP/*unspecified*/* not installed"}}))
            .unwrap();
        assert!(Flatpaks::available(&*d) && d.probe());
        assert_eq!(
            block_on(Flatpaks::run(&*d, FlatpakCmd::ListApps, None)),
            Ok(list.to_string())
        );
        let lines = Rc::new(RefCell::new(Vec::new()));
        let l = lines.clone();
        let install = FlatpakCmd::Install {
            installation: "system".into(),
            remote: "flathub".into(),
            id: "org.gimp.GIMP".into(),
        };
        assert_eq!(
            block_on(Flatpaks::run(
                &*d,
                install.clone(),
                Some(Rc::new(move |s| l.borrow_mut().push(s)))
            )),
            Ok(String::new())
        );
        assert_eq!(
            *lines.borrow(),
            ["Installing 1/1… 40%", "Installing 1/1… 100%"]
        );
        let uninstall = FlatpakCmd::Uninstall {
            installation: "system".into(),
            id: "org.gimp.GIMP".into(),
        };
        assert_eq!(
            block_on(Flatpaks::run(&*d, uninstall, None)),
            Err("error: org.gimp.GIMP/*unspecified*/* not installed".to_string())
        );
        Flatpaks::cancel(&*d);
        let calls = d.calls();
        assert_eq!(calls[0], json!({"call": "flatpak", "argv": "ListApps"}));
        assert_eq!(
            calls[2],
            json!({"call": "flatpak", "argv": format!("{install:?}")})
        );
        assert_eq!(calls.len(), 5);
        assert_eq!(calls[4], json!({"call": "flatpak_cancel"}));
        // Flatpak removed: the next probe finds nothing.
        d.apply(&json!({"op": "desk_flatpak", "available": false}))
            .unwrap();
        assert!(!d.probe() && !Flatpaks::available(&*d));
        assert!(block_on(Flatpaks::run(&*d, FlatpakCmd::Search("gimp".into()), None)).is_err());
    }

    #[test]
    fn tools_fake_outputs_and_errors() {
        let d = FakeDesktop::new();
        let s = |v: &str| v.to_string();
        let policy = "gimp:\n  Installed: 2.10.36-3build1\n  Candidate: 2.10.38-1\n";
        d.apply(&json!({"op": "desk_tools", "outputs": {
            "apt_cache_policy": policy,
            "dpkg_owners": {"error": "dpkg-query: no path found matching pattern"}
        }}))
        .unwrap();
        assert_eq!(
            block_on(Tools::run(&*d, &Tool::AptCachePolicy(vec![s("gimp")]))),
            Ok(policy.to_string())
        );
        assert_eq!(
            block_on(Tools::run(&*d, &Tool::DpkgOwners(vec!["/opt/x".into()]))),
            Err(s("dpkg-query: no path found matching pattern"))
        );
        // A tool without a scripted output prints nothing.
        assert_eq!(
            block_on(Tools::run(&*d, &Tool::JournalDiskUsage)),
            Ok(String::new())
        );
        // desk_unattended is desk_tools apt_config_dump + desk_sysfiles os_release.
        let dump = "APT::Periodic::Unattended-Upgrade \"1\";\n";
        d.apply(&json!({"op": "desk_unattended", "dump": dump, "os_release": "ID=ubuntu\n"}))
            .unwrap();
        assert_eq!(
            block_on(Tools::run(&*d, &Tool::AptConfigDump)),
            Ok(dump.to_string())
        );
        assert_eq!(d.read(SysFile::OsRelease), Some(s("ID=ubuntu\n")));
        // Outputs merge; the policy is still there.
        assert_eq!(
            block_on(Tools::run(&*d, &Tool::AptCachePolicy(vec![]))),
            Ok(policy.to_string())
        );
        assert_eq!(
            d.calls(),
            vec![
                json!({"call": "tool", "key": "apt_cache_policy"}),
                json!({"call": "tool", "key": "dpkg_owners"}),
                json!({"call": "tool", "key": "journal_disk_usage"}),
                json!({"call": "tool", "key": "apt_config_dump"}),
                json!({"call": "tool", "key": "apt_cache_policy"}),
            ]
        );
        let sim = |action| Tool::AptGetSimulate {
            action,
            packages: vec![s("gimp")],
        };
        let keys = [
            (sim(SimAction::Install), "apt_get_simulate_install"),
            (
                sim(SimAction::RemoveAutoremove),
                "apt_get_simulate_remove_autoremove",
            ),
            (sim(SimAction::Remove), "apt_get_simulate_remove"),
            (sim(SimAction::Upgrade), "apt_get_simulate_upgrade"),
            (sim(SimAction::Autoremove), "apt_get_simulate_autoremove"),
            (Tool::AptCachePolicy(vec![]), "apt_cache_policy"),
            (Tool::AptConfigDump, "apt_config_dump"),
            (Tool::DpkgOwners(vec![]), "dpkg_owners"),
            (Tool::DpkgFields(vec![s("gimp")]), "dpkg_fields"),
            (Tool::DpkgStatusAbbrev, "dpkg_status_abbrev"),
            (Tool::JournalDiskUsage, "journal_disk_usage"),
        ];
        for (tool, key) in &keys {
            assert_eq!(tool.key(), *key, "{tool:?}");
        }
        assert!(d
            .apply(&json!({"op": "desk_tools", "outputs": {"apt_config_dump": 1}}))
            .is_err());
    }

    #[test]
    fn sysfiles_fake_and_timezone_event() {
        let d = FakeDesktop::new();
        assert_eq!(d.read(SysFile::Passwd), None);
        assert!(!d.exists(SysFile::RebootRequired));
        assert_eq!(d.glob_size(SysGlob::Crash), None);
        let passwd =
            "root:x:0:0:root:/root:/bin/bash\nfurkan:x:1000:1000::/home/furkan:/bin/bash\n";
        d.apply(&json!({"op": "desk_sysfiles",
            "files": {"reboot_required": "*** System restart required ***\n", "passwd": passwd,
                "extended_states": "Package: gimp\nArchitecture: amd64\nAuto-Installed: 0\n"},
            "globs": {"apt_archives": [1_048_576, 3], "crash": [0, 0]}}))
            .unwrap();
        assert!(d.exists(SysFile::RebootRequired));
        assert_eq!(d.read(SysFile::Passwd).as_deref(), Some(passwd));
        assert!(d
            .read(SysFile::ExtendedStates)
            .unwrap()
            .contains("Auto-Installed: 0"));
        assert!(!d.exists(SysFile::OsRelease));
        assert_eq!(d.glob_size(SysGlob::AptArchives), Some((1_048_576, 3)));
        assert_eq!(d.glob_size(SysGlob::Crash), Some((0, 0)));
        // Given entries replace, null removes, the rest stay.
        d.apply(
            &json!({"op": "desk_sysfiles", "files": {"reboot_required": null},
            "globs": {"crash": null}}),
        )
        .unwrap();
        assert!(!d.exists(SysFile::RebootRequired));
        assert_eq!(d.read(SysFile::RebootRequired), None);
        assert!(d.exists(SysFile::Passwd));
        assert_eq!(d.glob_size(SysGlob::Crash), None);
        assert_eq!(d.glob_size(SysGlob::AptArchives), Some((1_048_576, 3)));
        let changes = Rc::new(Cell::new(0));
        let c = changes.clone();
        let watch = d.watch_timezone(Rc::new(move || c.set(c.get() + 1)));
        d.apply(&json!({"op": "desk_timezone"})).unwrap();
        assert_eq!(changes.get(), 1);
        drop(watch);
        d.apply(&json!({"op": "desk_timezone"})).unwrap();
        assert_eq!(changes.get(), 1, "a dropped watch hears nothing");
        assert!(d
            .apply(&json!({"op": "desk_sysfiles", "files": {"shadow": "x"}}))
            .is_err());
        assert!(d
            .apply(&json!({"op": "desk_sysfiles", "globs": {"crash": [1]}}))
            .is_err());
        assert!(d.calls().is_empty(), "reads are not recorded");
    }

    #[test]
    fn unknown_ops_are_errors() {
        let d = FakeDesktop::new();
        assert!(d.apply(&json!({"op": "desk_nope"})).is_err());
        assert!(d.apply(&json!({"op": "desk_wall"})).is_err());
    }
}

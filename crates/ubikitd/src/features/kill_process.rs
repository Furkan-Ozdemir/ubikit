// SPDX-License-Identifier: GPL-3.0-or-later
//! Kill Process (Phase 8 §8, §15.3): every process, grouped by app, and
//! stopping one, a tree, all of one name, a whole app or a system service.
//!
//! The rows come back only in `list`'s reply (D16); the state carries the
//! settings, `rev`, `busy`, `pending` and the last result as counts and
//! fixed sentences, never a process, unit or app name. A list is reused
//! for `LIST_CACHE_MS`; when no list came for three times that, the page
//! stopped asking and the process table is released, unless the monitor
//! plans an apps list (the hub releases it then). Every confirmation names
//! the `rev` of the list it was shown and a row of that list (D17); the
//! identity is checked again in the current table, and a second request
//! for the same target while the first runs is refused (Review Focus 5).
//! Kills settle through `ProcActions` (`_killed`); scope kills, restarts,
//! the quit of a Ubikit window and service stops run on the spawner and
//! come back as `_` actions with the generation (`gen`, bumped by `start`
//! and `stop`) and their token, so nothing from before a restart applies;
//! a request whose future is dropped half-way still ends (`Once`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::procs::{app_of, ProcSample, ProcessMeter};
use ubikit_core::monitor::Mono;
use ubikit_core::procs_kill::{
    app_scopes, protected_reason, service_unit, tree, ubikit_app, unit_allowed, warn_reason,
    Identity, UnitOp, Warn, KILL_GRACE_MS, LIST_CACHE_MS, RESTART_WAIT_MS,
};
use ubikit_core::procs_list::{self, passwd, same_name, Row, SortColumn, ROW_LIMIT};
use ubikit_core::settings::{get_bool, get_str, KP_GROUP_RELATED, KP_ONLY_MINE, KP_SORT_COLUMN};

use super::args::{invalid, str_arg, token_arg};
use super::proc_actions::{open_system_monitor, refuse_protected_units, stop_units, ProcActions};
use super::shared::{spawn_env_probe, Env, MgmtDeps};
use crate::desktop::{Post, Sig, SysFile, WatchHandle};
use crate::metrics::{ProcWant, TickHandle};

pub const ID: &str = "kill_process";
/// The page lists every 3 s: the CPU meter's interval (§8.2).
const LIST_INTERVAL_S: u32 = 3;
/// No `list` for this long: the page stopped asking (§8.2).
const IDLE_MS: u64 = 3 * LIST_CACHE_MS;
/// At most this many failures in `last`, so the state stays small (§3.5).
const LAST_FAILED_MAX: usize = 5;

fn gen_of(args: &Value) -> Option<u64> {
    args.get("gen").and_then(Value::as_u64)
}

fn u64_arg(args: &Value, name: &str) -> Result<u64, InvokeError> {
    args.get(name)
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid(name))
}

fn identity_arg(args: &Value) -> Result<Identity, InvokeError> {
    let pid = u32::try_from(u64_arg(args, "pid")?).map_err(|_| invalid("pid"))?;
    Ok(Identity {
        pid,
        start: u64_arg(args, "start")?,
    })
}

fn is_confirmed(args: &Value) -> bool {
    args.get("confirmed").and_then(Value::as_bool) == Some(true)
}

/// Destructive actions need `confirmed: true` (the dialog is the client's).
fn confirmed(args: &Value) -> Result<(), InvokeError> {
    if !is_confirmed(args) {
        return Err(invalid("confirmed"));
    }
    Ok(())
}

fn needed() -> InvokeError {
    InvokeError::Failed(gettext("This process is needed for your session."))
}

fn stale() -> InvokeError {
    InvokeError::Failed(gettext(
        "This confirmation is no longer valid. Review the current items and confirm again.",
    ))
}

fn in_progress() -> InvokeError {
    InvokeError::Failed(gettext("This is already in progress."))
}

/// Ubikit's windows quit through their own quit action (they save first,
/// §3.3), never by a signal to a group, a name or a tree.
fn ubikit_windows() -> InvokeError {
    InvokeError::Failed(gettext("Ubikit's windows close one at a time."))
}

fn app_failed() -> String {
    gettext("Could not close the app.")
}

/// An app group without a scope (an autostarted service, say) can't be
/// closed as a whole: `KillUnit` only takes scopes (D29).
fn no_scope() -> InvokeError {
    InvokeError::Failed(gettext(
        "This app can't be closed as a whole. Close its processes one by one.",
    ))
}

fn warn_text(w: Warn) -> String {
    match w {
        Warn::Audio => gettext("Sound stops for a few seconds."),
        Warn::GnomeRestarts => gettext("GNOME restarts this service by itself."),
        Warn::Portal => gettext("File dialogs and screen sharing stop until it starts again."),
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// The last list, and the `rev` it was shown under.
struct Listed {
    rev: u64,
    rows: Vec<Row>,
    index: HashMap<Identity, usize>,
}

impl Listed {
    fn row(&self, id: &Identity) -> Option<&Row> {
        self.index.get(id).map(|i| &self.rows[*i])
    }
}

/// Where a restart is (§8.3).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Reading the app's scopes.
    Scopes,
    /// Asked the app to quit; waiting for its scopes to go.
    Quitting,
    /// Sent TERM to the scopes left; waiting for them to go.
    Killing,
}

struct AppKill {
    key: String,
    /// The group's processes in the list.
    count: u32,
    /// The scopes the TERM went to.
    scopes: Vec<String>,
    /// The ones whose TERM failed.
    term_failed: Vec<String>,
    _timer: Option<TickHandle>,
}

struct Restart {
    key: String,
    app_id: String,
    path: PathBuf,
    count: u32,
    /// The app's scopes still loaded.
    left: BTreeSet<String>,
    stage: Stage,
    quit: bool,
    _timer: Option<TickHandle>,
    _watch: Option<WatchHandle>,
}

/// A request in flight, by token.
enum Work {
    /// Signals through `ProcActions`; `gone` counts the identities that
    /// had already exited (or turned zombie) and were not signalled.
    Signal {
        ids: Vec<Identity>,
        gone: u32,
    },
    /// A Ubikit window asked to quit.
    Quit(Identity),
    App(AppKill),
    Restart(Restart),
    Stop(String),
}

impl Work {
    fn conflicts(&self, ids: &[Identity], key: Option<&str>, unit: Option<&str>) -> bool {
        match self {
            Work::Signal { ids: running, .. } => running.iter().any(|i| ids.contains(i)),
            Work::Quit(id) => ids.contains(id),
            Work::App(run) => key == Some(run.key.as_str()),
            Work::Restart(run) => key == Some(run.key.as_str()),
            Work::Stop(u) => unit == Some(u.as_str()),
        }
    }
}

/// The one post of a request running on the spawner. Dropped before it was
/// sent (the future was dropped, or panicked), it posts `{gen, token,
/// failed: true}`, so the request ends and nothing stays busy.
struct Once {
    post: Rc<dyn Post>,
    action: &'static str,
    gen: u64,
    token: u64,
    sent: bool,
}

impl Once {
    fn new(post: Rc<dyn Post>, action: &'static str, gen: u64, token: u64) -> Once {
        Once {
            post,
            action,
            gen,
            token,
            sent: false,
        }
    }

    fn send(&mut self, mut args: Value) {
        self.sent = true;
        args["gen"] = json!(self.gen);
        args["token"] = json!(self.token);
        self.post.post(self.action, args);
    }
}

impl Drop for Once {
    fn drop(&mut self) {
        if !self.sent {
            tracing::warn!("a {} request was interrupted", self.action);
            self.send(json!({"failed": true}));
        }
    }
}

/// The scopes of `key` `KillUnit` may take, from `(unit, control group)`.
fn targets(scopes: &[(String, String)], key: &str) -> Vec<String> {
    app_scopes(scopes, key)
        .into_iter()
        .filter(|u| unit_allowed(UnitOp::Kill, u))
        .collect()
}

pub struct KillProcess {
    deps: MgmtDeps,
    post: Rc<dyn Post>,
    actions: Rc<ProcActions>,
    gen: u64,
    next_token: u64,
    group_related: bool,
    sort_column: SortColumn,
    only_mine: bool,
    env: Env,
    rev: u64,
    working: BTreeMap<u64, Work>,
    last: Option<Value>,
    meter: ProcessMeter,
    /// The reply fields of the last fresh list, and when it was read.
    cache: Option<(Mono, Map<String, Value>)>,
    listed: Option<Listed>,
    /// The user manager's scopes `(unit, control group)` as last read.
    scopes: Vec<(String, String)>,
    scopes_asked: bool,
    idle: Option<TickHandle>,
    app_watch: Option<WatchHandle>,
}

impl KillProcess {
    pub fn new(deps: &MgmtDeps, post: Rc<dyn Post>) -> Self {
        let actions = ProcActions::new(
            deps.desktop.signals.clone(),
            deps.desktop.timers.clone(),
            post.clone(),
        );
        KillProcess {
            deps: deps.clone(),
            post,
            actions,
            gen: 0,
            next_token: 0,
            group_related: true,
            sort_column: SortColumn::Cpu,
            only_mine: false,
            env: Env::default(),
            rev: 0,
            working: BTreeMap::new(),
            last: None,
            meter: ProcessMeter::default(),
            cache: None,
            listed: None,
            scopes: Vec::new(),
            scopes_asked: false,
            idle: None,
            app_watch: None,
        }
    }

    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        let schema = schema_id(ID);
        self.group_related = get_bool(ctx.settings, &schema, KP_GROUP_RELATED).unwrap_or(true);
        self.sort_column =
            SortColumn::parse(&get_str(ctx.settings, &schema, KP_SORT_COLUMN).unwrap_or_default());
        let mine = get_bool(ctx.settings, &schema, KP_ONLY_MINE).unwrap_or(false);
        if mine != self.only_mine {
            // The list changes with it: the surfaces list again.
            self.rev += 1;
            self.cache = None;
        }
        self.only_mine = mine;
    }

    fn token(&mut self, work: Work) -> u64 {
        self.next_token += 1;
        self.working.insert(self.next_token, work);
        self.next_token
    }

    fn refuse_busy(
        &self,
        ids: &[Identity],
        key: Option<&str>,
        unit: Option<&str>,
    ) -> Result<(), InvokeError> {
        if self.working.values().any(|w| w.conflicts(ids, key, unit)) {
            return Err(in_progress());
        }
        Ok(())
    }

    /// The last list, when `args.rev` is the `rev` it was shown under and
    /// nothing changed since (D17).
    fn listed(&self, args: &Value) -> Result<&Listed, InvokeError> {
        let rev = u64_arg(args, "rev")?;
        match &self.listed {
            Some(l) if l.rev == rev && rev == self.rev => Ok(l),
            _ => Err(stale()),
        }
    }

    fn listed_row(&self, args: &Value, id: &Identity) -> Result<Row, InvokeError> {
        self.listed(args)?.row(id).cloned().ok_or_else(stale)
    }

    /// The rows of the app group `key` of the last list.
    fn group_rows(&self, args: &Value, key: &str) -> Result<Vec<Row>, InvokeError> {
        let listed = self.listed(args)?;
        let rows: Vec<Row> = listed
            .rows
            .iter()
            .filter(|r| r.app_key == key)
            .cloned()
            .collect();
        if !key.starts_with("app:") || rows.is_empty() {
            return Err(stale());
        }
        Ok(rows)
    }

    fn refuse_group(rows: &[Row]) -> Result<(), InvokeError> {
        if rows.iter().any(|r| r.ubikit) {
            return Err(ubikit_windows());
        }
        if rows.iter().any(|r| r.protected || !r.own) {
            return Err(needed());
        }
        Ok(())
    }

    fn finish(
        &mut self,
        action: &str,
        done: u32,
        gone: u32,
        mut failed: Vec<Value>,
        message: Option<String>,
    ) {
        failed.truncate(LAST_FAILED_MAX);
        let mut last = json!({"action": action, "done": done, "gone": gone, "failed": failed,
                              "at": self.deps.desktop.clock.now()});
        if let Some(m) = message {
            last["message"] = json!(m);
        }
        self.last = Some(last);
        self.rev += 1;
        // The reconcile list after a result reads the table again.
        self.cache = None;
    }

    fn system(&self) -> Rc<dyn crate::metrics::SystemSource> {
        self.deps.hub.sources().system.clone()
    }

    /// The process table now, without CPU or memory.
    fn current(&self) -> Vec<ProcSample> {
        self.system().processes(ProcWant::default())
    }

    /// `comm`; for the user's own processes argv[0]'s base name when it
    /// starts with `comm` and is longer (the 15-byte cut, §8.2).
    fn name_of(&self, s: &ProcSample, own: bool) -> String {
        if own {
            if let Some(first) = self.system().cmdline_first(s.pid) {
                let base = first.rsplit('/').next().unwrap_or_default();
                if base.len() > s.comm.len() && base.starts_with(&s.comm) {
                    return base.to_string();
                }
            }
        }
        s.comm.clone()
    }

    /// The app id of a Ubikit window, from its executable.
    fn ubikit_window(&self, pid: u32) -> Option<&'static str> {
        let exe = self.system().exe_path(pid)?;
        ubikit_app(exe.file_name()?.to_str()?)
    }

    fn arm(&self, ms: u64, action: &'static str, token: u64) -> TickHandle {
        let (post, gen) = (self.post.clone(), self.gen);
        self.deps.desktop.timers.once(
            Duration::from_millis(ms),
            Box::new(move || post.post(action, json!({"gen": gen, "token": token}))),
        )
    }

    fn list(&mut self) -> Map<String, Value> {
        self.idle = Some(self.arm(IDLE_MS, "_idle", 0));
        let now = self.deps.hub.now();
        if let Some((at, reply)) = &self.cache {
            if now.saturating_sub(*at) < Duration::from_millis(LIST_CACHE_MS) {
                return reply.clone();
            }
        }
        let system = self.system();
        let samples: Vec<ProcSample> = system
            .processes(ProcWant {
                cpu: true,
                memory: true,
            })
            .into_iter()
            .filter(|s| !s.zombie)
            .collect();
        let cpu = self.meter.update(
            &samples,
            now,
            system.clk_tck(),
            system.ncpu(),
            LIST_INTERVAL_S,
        );
        let users = passwd(
            &self
                .deps
                .desktop
                .sysfiles
                .read(SysFile::Passwd)
                .unwrap_or_default(),
        );
        let (own_uid, own_pid) = (self.deps.own_uid, self.deps.own_pid);
        let mut paths: BTreeMap<u32, String> = BTreeMap::new();
        let mut rows: Vec<Row> = samples
            .iter()
            .filter(|s| !self.only_mine || s.uid == own_uid)
            .map(|s| {
                let own = s.uid == own_uid;
                let exe = if own { system.exe_path(s.pid) } else { None };
                let ubikit = exe
                    .as_deref()
                    .and_then(Path::file_name)
                    .and_then(|n| n.to_str())
                    .and_then(ubikit_app)
                    .is_some();
                if let Some(p) = exe {
                    paths.insert(s.pid, p.to_string_lossy().into_owned());
                }
                let key = app_of(s.cgroup.as_deref(), &s.comm, s.pid, s.ppid);
                Row {
                    pid: s.pid,
                    start: s.start.unwrap_or(0),
                    ppid: s.ppid,
                    uid: s.uid,
                    user: users
                        .get(&s.uid)
                        .cloned()
                        .unwrap_or_else(|| format!("uid {}", s.uid)),
                    name: self.name_of(s, own),
                    cpu: cpu
                        .as_ref()
                        .map(|c| round1(c.get(&s.pid).copied().unwrap_or(0.0))),
                    rss: s.rss,
                    app_key: key.key(),
                    app_name: self.deps.hub.app_name(&key, &s.comm),
                    own,
                    ubikit: own && ubikit,
                    protected: protected_reason(s, own_pid).is_some(),
                    warn: warn_reason(&s.comm).map(warn_text),
                    // "Stop service" is for other users' processes (§8.3).
                    service: if own {
                        None
                    } else {
                        s.cgroup.as_deref().and_then(service_unit)
                    },
                }
            })
            .collect();
        let count = rows.len();
        if count > ROW_LIMIT {
            procs_list::sort(&mut rows, SortColumn::Cpu);
            rows.truncate(ROW_LIMIT);
            rows.sort_by_key(|r| r.pid);
        }
        let mut groups = procs_list::group(&rows);
        for g in &mut groups {
            let app_id = g.key.strip_prefix("app:").unwrap_or_default();
            g.desktop = self.deps.apps.by_app_id(app_id).is_some();
            g.scopes = targets(&self.scopes, &g.key).len() as u32;
        }
        let shown: BTreeSet<u32> = rows.iter().map(|r| r.pid).collect();
        paths.retain(|pid, _| shown.contains(pid));
        let mut reply = Map::new();
        reply.insert("measured".into(), json!(cpu.is_some()));
        reply.insert("count".into(), json!(count));
        reply.insert("truncated".into(), json!(count - rows.len()));
        reply.insert("rows".into(), json!(rows));
        reply.insert("groups".into(), json!(groups));
        reply.insert(
            "paths".into(),
            Value::Object(
                paths
                    .into_iter()
                    .map(|(pid, p)| (pid.to_string(), json!(p)))
                    .collect(),
            ),
        );
        let index = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    Identity {
                        pid: r.pid,
                        start: r.start,
                    },
                    i,
                )
            })
            .collect();
        self.listed = Some(Listed {
            rev: self.rev,
            rows,
            index,
        });
        self.cache = Some((now, reply.clone()));
        self.refresh_scopes();
        let apps = self.deps.apps.clone();
        self.deps.spawner.spawn(Box::pin(async move {
            apps.apps().await;
        }));
        reply
    }

    /// Reads the user manager's scopes again (`_scopes`), one read at a time.
    fn refresh_scopes(&mut self) {
        if self.scopes_asked {
            return;
        }
        self.scopes_asked = true;
        let units = self.deps.desktop.units.clone();
        let mut once = Once::new(self.post.clone(), "_scopes", self.gen, 0);
        self.deps.spawner.spawn(Box::pin(async move {
            match units.scopes().await {
                Ok(list) => once.send(json!({"scopes": list})),
                Err(e) => {
                    tracing::debug!("cannot read the app scopes: {e}");
                    once.send(json!({"failed": true}));
                }
            }
        }));
    }

    fn on_scopes(&mut self, args: &Value) {
        if gen_of(args) != Some(self.gen) {
            return;
        }
        self.scopes_asked = false;
        if let Ok(scopes) = serde_json::from_value(args["scopes"].clone()) {
            self.scopes = scopes;
        }
    }

    /// No list for `IDLE_MS`: the page stopped asking.
    fn on_idle(&mut self, args: &Value) {
        if gen_of(args) != Some(self.gen) {
            return;
        }
        self.idle = None;
        self.release();
    }

    fn release(&mut self) {
        self.meter.reset();
        self.cache = None;
        if !self.deps.hub.plans_processes() {
            self.system().release_processes();
        }
    }

    /// Splits `ids` by the current table: the ones to signal, and how many
    /// already exited or turned zombie (gone, not signalled). `Failed` when
    /// one is no longer the user's or is protected now.
    fn reverify(&self, ids: &[Identity]) -> Result<(Vec<Identity>, u32), InvokeError> {
        let table = self.current();
        let by_pid: BTreeMap<u32, &ProcSample> = table.iter().map(|s| (s.pid, s)).collect();
        let (mut live, mut gone) = (Vec::new(), 0);
        for id in ids {
            match by_pid.get(&id.pid) {
                Some(s) if s.start == Some(id.start) && !s.zombie => {
                    if s.uid != self.deps.own_uid
                        || protected_reason(s, self.deps.own_pid).is_some()
                    {
                        return Err(needed());
                    }
                    live.push(*id);
                }
                _ => gone += 1,
            }
        }
        Ok((live, gone))
    }

    /// Signals `ids` (`refuse_busy` and `protected_reason` already ran).
    fn signal(
        &mut self,
        action: &'static str,
        ids: Vec<Identity>,
        sig: Sig,
    ) -> Result<(), InvokeError> {
        let (live, gone) = self.reverify(&ids)?;
        self.cache = None;
        if live.is_empty() {
            self.finish(action, 0, gone, Vec::new(), None);
            return Ok(());
        }
        let token = self.token(Work::Signal {
            ids: live.clone(),
            gone,
        });
        self.actions.start(self.gen, token, action, live, sig);
        Ok(())
    }

    fn kill(&mut self, args: &Value) -> Result<(), InvokeError> {
        let id = identity_arg(args)?;
        let sig = match str_arg(args, "signal")? {
            "term" => Sig::Term,
            "kill" => Sig::Kill,
            _ => return Err(invalid("signal")),
        };
        let row = match self.listed_row(args, &id) {
            Ok(row) => row,
            Err(e) if is_confirmed(args) => return Err(e),
            Err(_) => return Err(invalid("confirmed")),
        };
        // Ubikit's windows quit and save, without a confirmation (§3.3).
        if row.ubikit {
            return self.quit_window(id);
        }
        confirmed(args)?;
        if !row.own || row.protected {
            return Err(needed());
        }
        self.refuse_busy(&[id], None, None)?;
        self.signal("kill", vec![id], sig)
    }

    fn quit_window(&mut self, id: Identity) -> Result<(), InvokeError> {
        self.refuse_busy(&[id], None, None)?;
        let (live, gone) = self.reverify(&[id])?;
        if live.is_empty() {
            self.finish("kill", 0, gone, Vec::new(), None);
            return Ok(());
        }
        let Some(app) = self.ubikit_window(id.pid) else {
            return Err(stale());
        };
        let token = self.token(Work::Quit(id));
        let apps = self.deps.desktop.apps.clone();
        let mut once = Once::new(self.post.clone(), "_quit", self.gen, token);
        self.deps.spawner.spawn(Box::pin(async move {
            let outcome = match apps.quit(app).await {
                Ok(true) => "done",
                // Not on the bus: closed, or alive without answering
                // (`on_quit` tells the two apart).
                Ok(false) => "absent",
                Err(_) => {
                    tracing::warn!("kill: a Ubikit window did not quit");
                    "failed"
                }
            };
            once.send(json!({"outcome": outcome}));
        }));
        Ok(())
    }

    fn kill_name(&mut self, args: &Value) -> Result<(), InvokeError> {
        confirmed(args)?;
        let name = str_arg(args, "name")?;
        let given: Vec<Identity> = args
            .get("pids")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .ok_or_else(|| invalid("pids"))?;
        let mut ids: Vec<Identity> = Vec::new();
        for id in given {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.is_empty() || ids.len() > ROW_LIMIT {
            return Err(invalid("pids"));
        }
        let listed = self.listed(args)?;
        for id in &ids {
            if listed.row(id).ok_or_else(stale)?.name != name {
                return Err(invalid("pids"));
            }
        }
        // Only the given identities, each one of that name's (§15.3).
        let allowed = same_name(&listed.rows, name);
        if let Some(id) = ids.iter().find(|id| !allowed.contains(id)) {
            return Err(match listed.row(id) {
                Some(r) if r.ubikit => ubikit_windows(),
                _ => needed(),
            });
        }
        self.refuse_busy(&ids, None, None)?;
        self.signal("kill_name", ids, Sig::Term)
    }

    fn kill_tree(&mut self, args: &Value) -> Result<(), InvokeError> {
        confirmed(args)?;
        let id = identity_arg(args)?;
        let row = self.listed_row(args, &id)?;
        if row.ubikit {
            return Err(ubikit_windows());
        }
        if !row.own || row.protected {
            return Err(needed());
        }
        // The tree as it is now (§15.3), deepest first.
        let table = self.current();
        let by_pid: BTreeMap<u32, &ProcSample> = table.iter().map(|s| (s.pid, s)).collect();
        let mut ids = vec![id];
        if by_pid
            .get(&id.pid)
            .is_some_and(|s| s.start == Some(id.start))
        {
            let ppids: Vec<(u32, u32)> = table.iter().map(|s| (s.pid, s.ppid)).collect();
            ids.clear();
            for pid in tree(id.pid, &ppids) {
                let Some(s) = by_pid.get(&pid) else { continue };
                if s.uid != self.deps.own_uid {
                    return Err(needed());
                }
                let Some(start) = s.start else {
                    return Err(needed());
                };
                if protected_reason(s, self.deps.own_pid).is_some() {
                    return Err(needed());
                }
                if self.ubikit_window(pid).is_some() {
                    return Err(ubikit_windows());
                }
                ids.push(Identity { pid, start });
            }
        }
        self.refuse_busy(&ids, None, None)?;
        self.signal("kill_tree", ids, Sig::Term)
    }

    fn kill_app(&mut self, args: &Value) -> Result<(), InvokeError> {
        confirmed(args)?;
        let key = str_arg(args, "app_key")?.to_string();
        let rows = self.group_rows(args, &key)?;
        Self::refuse_group(&rows)?;
        if targets(&self.scopes, &key).is_empty() {
            return Err(no_scope());
        }
        self.refuse_busy(&[], Some(&key), None)?;
        let token = self.token(Work::App(AppKill {
            key: key.clone(),
            count: rows.len() as u32,
            scopes: Vec::new(),
            term_failed: Vec::new(),
            _timer: None,
        }));
        let units = self.deps.desktop.units.clone();
        let mut once = Once::new(self.post.clone(), "_app_termed", self.gen, token);
        self.deps.spawner.spawn(Box::pin(async move {
            let all = match units.scopes().await {
                Ok(all) => all,
                Err(e) => {
                    tracing::warn!("cannot read the app scopes: {e}");
                    return once.send(json!({"failed": true}));
                }
            };
            let targets = targets(&all, &key);
            let mut term_failed = Vec::new();
            for unit in &targets {
                if units.kill_unit(unit, libc::SIGTERM).await.is_err() {
                    term_failed.push(unit.clone());
                }
            }
            if !term_failed.is_empty() {
                tracing::warn!(
                    "kill_app: {} of {} scopes did not take TERM",
                    term_failed.len(),
                    targets.len()
                );
            }
            once.send(json!({"scopes": targets, "term_failed": term_failed}));
        }));
        Ok(())
    }

    fn on_app_termed(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        let scopes: Vec<String> =
            serde_json::from_value(args["scopes"].clone()).unwrap_or_default();
        let term_failed: Vec<String> =
            serde_json::from_value(args["term_failed"].clone()).unwrap_or_default();
        if args["failed"] == true || scopes.is_empty() {
            // The read failed, or the scopes went before the TERM.
            self.working.remove(&token);
            let message = if args["failed"] == true {
                app_failed()
            } else {
                gettext("The process may have already exited or require additional privileges.")
            };
            self.finish("kill_app", 0, 0, Vec::new(), Some(message));
            return;
        }
        let timer = self.arm(KILL_GRACE_MS, "_app_grace", token);
        if let Some(Work::App(run)) = self.working.get_mut(&token) {
            run.scopes = scopes;
            run.term_failed = term_failed;
            run._timer = Some(timer);
        }
    }

    /// The grace ended: every target is checked again and the ones still
    /// loaded get KILL; a target whose TERM failed and that is still loaded
    /// makes the result a failure.
    fn on_app_grace(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        let Some(Work::App(run)) = self.working.get(&token) else {
            return;
        };
        let (targets, term_failed) = (run.scopes.clone(), run.term_failed.clone());
        let units = self.deps.desktop.units.clone();
        let mut once = Once::new(self.post.clone(), "_app_killed", self.gen, token);
        self.deps.spawner.spawn(Box::pin(async move {
            let loaded = match units.scopes().await {
                Ok(all) => all,
                Err(e) => {
                    tracing::warn!("cannot read the app scopes: {e}");
                    return once.send(json!({"failed": true}));
                }
            };
            let left: Vec<&String> = targets
                .iter()
                .filter(|u| loaded.iter().any(|(l, _)| l == *u))
                .collect();
            let mut failed = 0;
            for unit in &left {
                if units.kill_unit(unit, libc::SIGKILL).await.is_err() {
                    failed += 1;
                }
            }
            if failed > 0 {
                tracing::warn!(
                    "kill_app: {failed} of {} scopes did not take KILL",
                    left.len()
                );
            }
            let stuck = left.iter().filter(|u| term_failed.contains(u)).count();
            once.send(json!({"escalated": !left.is_empty(), "errors": failed + stuck}));
        }));
    }

    fn on_app_killed(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        let Some(Work::App(run)) = self.working.remove(&token) else {
            return;
        };
        if args["failed"] == true || args["errors"].as_u64().unwrap_or(0) > 0 {
            self.finish("kill_app", 0, 0, Vec::new(), Some(app_failed()));
        } else {
            let message = (args["escalated"] == true).then(|| gettext("Force killed"));
            self.finish("kill_app", run.count, 0, Vec::new(), message);
        }
    }

    fn restart(&mut self, args: &Value) -> Result<(), InvokeError> {
        confirmed(args)?;
        let key = str_arg(args, "app_key")?.to_string();
        let rows = self.group_rows(args, &key)?;
        Self::refuse_group(&rows)?;
        if targets(&self.scopes, &key).is_empty() {
            return Err(no_scope());
        }
        let app_id = key.strip_prefix("app:").unwrap_or_default();
        let Some(app) = self.deps.apps.by_app_id(app_id) else {
            return Err(InvokeError::Failed(gettext("This app can't be restarted.")));
        };
        self.refuse_busy(&[], Some(&key), None)?;
        let token = self.token(Work::Restart(Restart {
            key: key.clone(),
            app_id: app.app_id.clone(),
            path: app.path.clone(),
            count: rows.len() as u32,
            left: BTreeSet::new(),
            stage: Stage::Scopes,
            quit: false,
            _timer: None,
            _watch: None,
        }));
        let units = self.deps.desktop.units.clone();
        let mut once = Once::new(self.post.clone(), "_restart_scopes", self.gen, token);
        self.deps.spawner.spawn(Box::pin(async move {
            match units.scopes().await {
                Ok(all) => once.send(json!({"scopes": targets(&all, &key)})),
                Err(e) => {
                    tracing::warn!("cannot read the app scopes: {e}");
                    once.send(json!({"failed": true}));
                }
            }
        }));
        Ok(())
    }

    fn restart_run(&mut self, token: u64) -> Option<&mut Restart> {
        match self.working.get_mut(&token) {
            Some(Work::Restart(run)) => Some(run),
            _ => None,
        }
    }

    /// The scopes are known: watch them go, ask the app to quit (it saves
    /// first) and give it `RESTART_WAIT_MS`.
    fn on_restart_scopes(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        if args["failed"] == true {
            return self.restart_failed(token, app_failed());
        }
        let left: BTreeSet<String> =
            serde_json::from_value(args["scopes"].clone()).unwrap_or_default();
        let watch = (!left.is_empty()).then(|| {
            let (post, gen, wanted) = (self.post.clone(), self.gen, left.clone());
            self.deps
                .desktop
                .units
                .watch_removed(Rc::new(move |unit: String| {
                    if wanted.contains(&unit) {
                        post.post(
                            "_restart_removed",
                            json!({"gen": gen, "token": token, "unit": unit}),
                        );
                    }
                }))
        });
        let timer = self.arm(RESTART_WAIT_MS, "_restart_timeout", token);
        let apps = self.deps.desktop.apps.clone();
        let mut once = Once::new(self.post.clone(), "_restart_quit", self.gen, token);
        let Some(run) = self.restart_run(token) else {
            return;
        };
        run.left = left;
        run.stage = Stage::Quitting;
        run._watch = watch;
        run._timer = Some(timer);
        let app_id = run.app_id.clone();
        self.deps.spawner.spawn(Box::pin(async move {
            let quit = match apps.quit(&app_id).await {
                Ok(quit) => quit,
                Err(_) => {
                    tracing::warn!("restart: the app did not quit");
                    false
                }
            };
            once.send(json!({"quit": quit}));
        }));
    }

    fn on_restart_quit(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        let Some(run) = self.restart_run(token) else {
            return;
        };
        if run.stage != Stage::Quitting {
            return;
        }
        if args["quit"] == true {
            run.quit = true;
            if run.left.is_empty() {
                self.launch(token);
            }
        } else if run.left.is_empty() {
            // Not running as a GApplication and no scope to stop.
            self.restart_failed(token, app_failed());
        } else {
            self.term_left(token);
        }
    }

    fn on_restart_removed(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        let Some(run) = self.restart_run(token) else {
            return;
        };
        if let Some(unit) = args["unit"].as_str() {
            run.left.remove(unit);
        }
        if run.left.is_empty() && (run.quit || run.stage == Stage::Killing) {
            self.launch(token);
        }
    }

    /// The wait ended: read the scopes again (a `UnitRemoved` can be
    /// missed, §6.5).
    fn on_restart_timeout(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        let units = self.deps.desktop.units.clone();
        let mut once = Once::new(self.post.clone(), "_restart_check", self.gen, token);
        let Some(run) = self.restart_run(token) else {
            return;
        };
        let left = run.left.clone();
        self.deps.spawner.spawn(Box::pin(async move {
            let still: Vec<String> = match units.scopes().await {
                Ok(all) => left
                    .into_iter()
                    .filter(|u| all.iter().any(|(l, _)| l == u))
                    .collect(),
                Err(e) => {
                    tracing::warn!("cannot read the app scopes: {e}");
                    left.into_iter().collect()
                }
            };
            once.send(json!({"left": still}));
        }));
    }

    fn on_restart_check(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        let still: BTreeSet<String> =
            serde_json::from_value(args["left"].clone()).unwrap_or_default();
        let failed = args["failed"] == true;
        let Some(run) = self.restart_run(token) else {
            return;
        };
        if !failed {
            run.left.retain(|u| still.contains(u));
        }
        if run.left.is_empty() && !failed {
            self.launch(token);
        } else if run.stage == Stage::Quitting {
            self.term_left(token);
        } else {
            self.restart_failed(
                token,
                gettext("The app didn't close in 10 seconds; it was not reopened."),
            );
        }
    }

    /// TERM to the scopes left, and another `RESTART_WAIT_MS`.
    fn term_left(&mut self, token: u64) {
        let timer = self.arm(RESTART_WAIT_MS, "_restart_timeout", token);
        let units = self.deps.desktop.units.clone();
        let Some(run) = self.restart_run(token) else {
            return;
        };
        run.stage = Stage::Killing;
        run._timer = Some(timer);
        let left = run.left.clone();
        self.deps.spawner.spawn(Box::pin(async move {
            let mut failed = 0;
            for unit in &left {
                if units.kill_unit(unit, libc::SIGTERM).await.is_err() {
                    failed += 1;
                }
            }
            if failed > 0 {
                tracing::warn!(
                    "restart: {failed} of {} scopes did not take TERM",
                    left.len()
                );
            }
        }));
    }

    fn restart_failed(&mut self, token: u64, message: String) {
        self.working.remove(&token);
        self.finish("restart", 0, 0, Vec::new(), Some(message));
    }

    /// Every scope went: open the app again from its desktop file.
    fn launch(&mut self, token: u64) {
        let Some(Work::Restart(run)) = self.working.remove(&token) else {
            return;
        };
        match self.deps.desktop.launcher.launch_desktop_file(&run.path) {
            Ok(()) => self.finish("restart", run.count, 0, Vec::new(), None),
            Err(_) => {
                tracing::warn!("restart: the desktop file could not be launched");
                let message = gettext("The app was closed but could not be reopened.");
                self.finish("restart", 0, 0, Vec::new(), Some(message));
            }
        }
    }

    fn stop_service(&mut self, args: &Value) -> Result<(), InvokeError> {
        confirmed(args)?;
        let unit = str_arg(args, "unit")?.to_string();
        // Only a service a row of someone else's in the last list names.
        let listed = self.listed(args)?;
        if !listed
            .rows
            .iter()
            .any(|r| !r.own && r.service.as_deref() == Some(unit.as_str()))
        {
            return Err(invalid("unit"));
        }
        refuse_protected_units(std::slice::from_ref(&unit))?;
        self.refuse_busy(&[], None, Some(&unit))?;
        let token = self.token(Work::Stop(unit.clone()));
        stop_units(
            self.deps.desktop.units.clone(),
            self.deps.spawner.clone(),
            self.post.clone(),
            self.gen,
            token,
            unit.clone(),
            vec![unit],
        );
        Ok(())
    }

    /// The token of a result of this generation whose request still runs.
    fn current_token(&self, args: &Value) -> Option<u64> {
        let token = token_arg(args)?;
        (gen_of(args) == Some(self.gen) && self.working.contains_key(&token)).then_some(token)
    }

    fn on_killed(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        let Some(Work::Signal { gone, .. }) = self.working.remove(&token) else {
            return;
        };
        let action = match args["action"].as_str() {
            Some("kill_name") => "kill_name",
            Some("kill_tree") => "kill_tree",
            _ => "kill",
        };
        let len = |k: &str| args[k].as_array().map_or(0, |a| a.len() as u32);
        let failed = args["failed"].as_array().cloned().unwrap_or_default();
        let message = (len("escalated") > 0).then(|| gettext("Force killed"));
        self.finish(action, len("done"), len("gone") + gone, failed, message);
    }

    fn on_quit(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        let Some(Work::Quit(id)) = self.working.remove(&token) else {
            return;
        };
        // Gone only when the window really exited; otherwise it still runs
        // and nothing else is tried (it saves only through its quit).
        let exited = || matches!(self.reverify(&[id]), Ok((live, _)) if live.is_empty());
        match args["outcome"].as_str() {
            Some("done") => self.finish("kill", 1, 0, Vec::new(), None),
            Some("absent") if exited() => self.finish("kill", 0, 1, Vec::new(), None),
            _ => {
                let reason = gettext("Could not stop the process.");
                let failed = vec![json!({"pid": id.pid, "reason": reason})];
                self.finish("kill", 0, 0, failed, None);
            }
        }
    }

    fn on_unit(&mut self, args: &Value) {
        let Some(token) = self.current_token(args) else {
            return;
        };
        self.working.remove(&token);
        if args["outcome"] == "done" {
            self.finish("stop_service", 1, 0, Vec::new(), None);
        } else {
            let message = args["message"].as_str().map(str::to_string);
            self.finish("stop_service", 0, 0, Vec::new(), message);
        }
    }
}

#[async_trait(?Send)]
impl Feature for KillProcess {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.gen += 1;
        self.read(ctx);
        self.env = Env::quick(&self.deps.desktop);
        spawn_env_probe(&self.deps, self.post.clone(), self.gen);
        // A changed applications/ directory refreshes the index.
        self.app_watch = Some(self.deps.apps.watch());
        // The first list already knows the desktop files and the scopes.
        self.refresh_scopes();
        let apps = self.deps.apps.clone();
        self.deps.spawner.spawn(Box::pin(async move {
            apps.apps().await;
        }));
        Ok(())
    }

    async fn stop(&mut self) {
        self.actions.cancel_all();
        self.gen += 1;
        // Timers, watches and pending requests go with their work.
        self.working.clear();
        self.last = None;
        self.listed = None;
        self.scopes.clear();
        self.scopes_asked = false;
        self.idle = None;
        self.app_watch = None;
        self.release();
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read(ctx);
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let mut reply = None;
        match action {
            "list" => reply = Some(self.list()),
            "kill" => self.kill(&args)?,
            "kill_name" => self.kill_name(&args)?,
            "kill_tree" => self.kill_tree(&args)?,
            "kill_app" => self.kill_app(&args)?,
            "restart" => self.restart(&args)?,
            "stop_service" => self.stop_service(&args)?,
            "open_system_monitor" => open_system_monitor(&self.deps.desktop, &self.env)?,
            "refresh_env" | "retry" => spawn_env_probe(&self.deps, self.post.clone(), self.gen),
            "_killed" => self.on_killed(&args),
            "_quit" => self.on_quit(&args),
            "_unit" => self.on_unit(&args),
            "_scopes" => self.on_scopes(&args),
            "_idle" => self.on_idle(&args),
            "_app_termed" => self.on_app_termed(&args),
            "_app_grace" => self.on_app_grace(&args),
            "_app_killed" => self.on_app_killed(&args),
            "_restart_scopes" => self.on_restart_scopes(&args),
            "_restart_quit" => self.on_restart_quit(&args),
            "_restart_removed" => self.on_restart_removed(&args),
            "_restart_timeout" => self.on_restart_timeout(&args),
            "_restart_check" => self.on_restart_check(&args),
            "_env" => {
                if gen_of(&args) == Some(self.gen) {
                    self.env = Env::from_json(&args["env"]);
                }
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        let mut state = self.state();
        if let Some(reply) = reply {
            state.extend(reply);
        }
        Ok(Value::Object(state))
    }

    fn state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("group_related".into(), json!(self.group_related));
        m.insert("sort_column".into(), json!(self.sort_column.as_str()));
        m.insert("only_mine".into(), json!(self.only_mine));
        m.insert("env".into(), json!(self.env));
        m.insert("rev".into(), json!(self.rev));
        m.insert("busy".into(), json!(!self.working.is_empty()));
        m.insert("pending".into(), json!(self.actions.pending()));
        m.insert("last".into(), self.last.clone().unwrap_or(Value::Null));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::UnitBus;
    use crate::features::proc_actions::POLL_MS;
    use crate::features::test_support::{MgmtHarness, MGMT_OWN_PID, MGMT_OWN_UID};
    use crate::metrics::{ProcWant, SystemSource};
    use futures_executor::block_on;
    use serde_json::json;
    use ubikit_core::catalog::schema_id;
    use ubikit_core::feature::{Feature, InvokeError};
    use ubikit_core::procs_kill::{KILL_GRACE_MS, LIST_CACHE_MS, RESTART_WAIT_MS};
    use ubikit_core::settings::{SettingValue, SettingsBackend, KP_ONLY_MINE};

    const USER: &str = "/user.slice/user-1000.slice/user@1000.service";
    const EDITOR_SCOPE: &str = "app-gnome-org.example.Editor-77.scope";
    const TAB_A: &str = "vte-spawn-1b2c3d4e-0000-1111-2222-333344445555.scope";
    const TAB_B: &str = "vte-spawn-2b2c3d4e-0000-1111-2222-333344445555.scope";
    const PAD_SCOPE: &str = "app-io.github.furkan.Ubikit.Scratchpad-3.scope";
    const EDITOR: &str = "app:org.example.Editor";
    const TERM: &str = "app:org.example.Term";
    const STALE: &str =
        "This confirmation is no longer valid. Review the current items and confirm again.";
    const NEEDED: &str = "This process is needed for your session.";

    fn editor_cgroup() -> String {
        format!("{USER}/app.slice/{EDITOR_SCOPE}")
    }

    fn tab_cgroup(tab: &str) -> String {
        format!("{USER}/app.slice/app-org.example.Term.slice/{tab}")
    }

    /// The process table: the session's protected processes, root's and
    /// postgres' services, and the user's editor (two processes, one
    /// scope), two python3 (one with a child), a terminal with two tab
    /// scopes, the scratchpad window, pipewire and a zombie.
    fn procs() -> Value {
        json!([
            {"pid": 1, "start": 1, "ppid": 0, "uid": 0, "comm": "systemd", "ticks": 0},
            {"pid": 2, "start": 1, "ppid": 0, "uid": 0, "comm": "kthreadd"},
            {"pid": 30, "start": 2, "ppid": 2, "uid": 0, "comm": "kworker/0:1"},
            {"pid": 600, "start": 50, "ppid": 1, "uid": 0, "comm": "cupsd",
             "cgroup": "/system.slice/cups.service", "rss": 9000, "ticks": 0},
            {"pid": 610, "start": 51, "ppid": 1, "uid": 120, "comm": "postgres",
             "cgroup": "/system.slice/system-postgresql.slice/postgresql@16-main.service"},
            {"pid": 900, "start": 80, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "gnome-shell",
             "cgroup": format!("{USER}/session.slice/org.gnome.Shell@wayland.service")},
            {"pid": 901, "start": 81, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "gnome-session-b"},
            {"pid": 950, "start": 85, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "pipewire"},
            {"pid": MGMT_OWN_PID, "start": 90, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "ubikitd",
             "exe": "/usr/libexec/ubikitd"},
            {"pid": 5000, "start": 100, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "gnome-text-edit",
             "cgroup": editor_cgroup(), "rss": 4000, "ticks": 0,
             "exe": "/usr/bin/gnome-text-editor", "cmdline0": "/usr/bin/gnome-text-editor"},
            {"pid": 5010, "start": 101, "ppid": 5000, "uid": MGMT_OWN_UID, "comm": "editor-helper",
             "cgroup": editor_cgroup(), "rss": 1000, "ticks": 0, "cmdline0": "editor-helper"},
            {"pid": 5001, "start": 110, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "python3",
             "rss": 300, "ticks": 0, "exe": "/usr/bin/python3.12", "cmdline0": "python3"},
            {"pid": 5002, "start": 111, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "python3",
             "ticks": 0},
            {"pid": 5003, "start": 112, "ppid": 5001, "uid": MGMT_OWN_UID, "comm": "sleep",
             "ticks": 0},
            {"pid": 5004, "start": 113, "ppid": 5003, "uid": MGMT_OWN_UID, "comm": "sleep"},
            {"pid": 5100, "start": 120, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "bash",
             "cgroup": tab_cgroup(TAB_A), "rss": 50},
            {"pid": 5101, "start": 121, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "bash",
             "cgroup": tab_cgroup(TAB_B), "rss": 60},
            {"pid": 5200, "start": 130, "ppid": 1, "uid": MGMT_OWN_UID, "comm": "ubikit-scratchp",
             "cgroup": format!("{USER}/app.slice/{PAD_SCOPE}"),
             "exe": "/usr/bin/ubikit-scratchpad", "cmdline0": "/usr/bin/ubikit-scratchpad"},
            {"pid": 5300, "start": 140, "ppid": 5001, "uid": MGMT_OWN_UID, "comm": "defunct",
             "state": "Z"},
        ])
    }

    fn set_procs(h: &MgmtHarness, rows: Value, term_ignored: &[u32]) {
        h.system
            .apply_mgmt(
                &json!({"op": "desk_procs", "rows": rows, "term_ignored": term_ignored}),
                Some(&h.desk),
            )
            .unwrap();
    }

    /// `procs()`, /etc/passwd, the user's scopes, the system services and
    /// the editor's desktop file.
    fn fixture(h: &MgmtHarness) {
        set_procs(h, procs(), &[]);
        h.desk
            .apply(&json!({"op": "desk_sysfiles", "files": {"passwd":
                "root:x:0:0:root:/root:/bin/bash\npostgres:x:120:130::/var/lib/postgresql:/bin/bash\nfurkan:x:1000:1000::/home/furkan:/bin/bash\n"}}))
            .unwrap();
        h.desk
            .apply(&json!({"op": "desk_units",
                "user": [{"unit": EDITOR_SCOPE, "cgroup": editor_cgroup()},
                         {"unit": TAB_A, "cgroup": tab_cgroup(TAB_A)},
                         {"unit": TAB_B, "cgroup": tab_cgroup(TAB_B)},
                         {"unit": PAD_SCOPE, "cgroup": format!("{USER}/app.slice/{PAD_SCOPE}")}],
                "system": [{"unit": "cups.service"}, {"unit": "dbus.service"}]}))
            .unwrap();
        h.desk
            .apply(&json!({"op": "desk_apps", "entries": [
                {"id": "org.example.Editor.desktop",
                 "path": "/usr/share/applications/org.example.Editor.desktop",
                 "keys": {"name": "Editor", "no_display": false, "hidden": false},
                 "owner": null}]}))
            .unwrap();
    }

    fn started(h: &mut MgmtHarness) -> KillProcess {
        let mut f = KillProcess::new(&h.deps(), h.post.clone());
        block_on(f.start(&h.ctx())).unwrap();
        h.commit();
        h.deliver(&mut f);
        h.desk.calls();
        f
    }

    fn call(
        h: &MgmtHarness,
        f: &mut KillProcess,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        block_on(f.invoke(&h.ctx(), action, args))
    }

    fn list(h: &MgmtHarness, f: &mut KillProcess) -> Value {
        call(h, f, "list", json!({})).unwrap()
    }

    /// Lists, takes in the scopes and the app index that list asked for and
    /// lists again (a fresh table); returns that reply.
    fn listed(h: &mut MgmtHarness, f: &mut KillProcess) -> Value {
        list(h, f);
        h.deliver(f);
        h.advance(LIST_CACHE_MS);
        let out = list(h, f);
        h.deliver(f);
        out
    }

    fn row(out: &Value, pid: u32) -> &Value {
        out["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["pid"] == pid)
            .unwrap_or_else(|| panic!("no row {pid} in {out}"))
    }

    fn has_row(out: &Value, pid: u32) -> bool {
        out["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["pid"] == pid)
    }

    fn group<'a>(out: &'a Value, key: &str) -> &'a Value {
        out["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["key"] == key)
            .unwrap_or_else(|| panic!("no group {key} in {out}"))
    }

    /// The calls of the fake desktop named `call`.
    fn calls(h: &MgmtHarness, call: &str) -> Vec<Value> {
        h.desk
            .calls()
            .into_iter()
            .filter(|c| c["call"] == call)
            .collect()
    }

    fn sent(h: &MgmtHarness) -> Vec<(u64, String)> {
        calls(h, "signal")
            .iter()
            .map(|c| {
                (
                    c["pid"].as_u64().unwrap(),
                    c["sig"].as_str().unwrap().into(),
                )
            })
            .collect()
    }

    fn kill_args(rev: &Value, pid: u32, start: u64, signal: &str) -> Value {
        json!({"rev": rev, "pid": pid, "start": start, "signal": signal, "confirmed": true})
    }

    fn failed(text: &str) -> Result<Value, InvokeError> {
        Err(InvokeError::Failed(text.into()))
    }

    #[test]
    fn state_has_every_field() {
        let mut h = MgmtHarness::new();
        let f = started(&mut h);
        let s = Value::Object(f.state());
        let mut keys: Vec<&str> = s.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "busy",
                "env",
                "group_related",
                "last",
                "only_mine",
                "pending",
                "rev",
                "sort_column"
            ]
        );
        assert_eq!(s["group_related"], true);
        assert_eq!(s["sort_column"], "cpu");
        assert_eq!(s["only_mine"], false);
        assert_eq!(s["pending"], 0);
        assert_eq!(s["busy"], false);
        assert_eq!(s["last"], Value::Null);
        assert_eq!(s["env"]["system_monitor"], true);
    }

    #[test]
    fn first_list_is_measuring_then_cpu() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let first = list(&h, &mut f);
        assert_eq!(first["measured"], false);
        assert!(first["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["cpu"].is_null()));
        // 3 s later the editor used 36 ticks of 3 s × 100 ticks × 12 CPUs.
        let mut rows = procs();
        rows[9]["ticks"] = json!(36);
        set_procs(&h, rows, &[]);
        h.advance(LIST_CACHE_MS);
        let second = list(&h, &mut f);
        assert_eq!(second["measured"], true);
        assert_eq!(row(&second, 5000)["cpu"], 1.0);
        assert_eq!(row(&second, 5001)["cpu"], 0.0);
        // The fields of one row (§8.2): an own app process named by its
        // longer argv[0], a system service of root's, a warned one.
        assert_eq!(
            row(&second, 5000),
            &json!({"pid": 5000, "start": 100, "ppid": 1, "uid": MGMT_OWN_UID, "user": "furkan",
                    "name": "gnome-text-editor", "cpu": 1.0, "rss": 4000, "app_key": EDITOR,
                    "app_name": "gnome-text-edit", "own": true, "ubikit": false,
                    "protected": false, "warn": null, "service": null})
        );
        let cups = row(&second, 600);
        assert_eq!(
            (
                &cups["user"],
                &cups["own"],
                &cups["service"],
                &cups["app_key"]
            ),
            (
                &json!("root"),
                &json!(false),
                &json!("cups.service"),
                &json!("exe:cupsd")
            )
        );
        assert_eq!(row(&second, 610)["service"], "postgresql@16-main.service");
        assert_eq!(row(&second, 950)["warn"], "Sound stops for a few seconds.");
        assert_eq!(row(&second, 30)["app_key"], "kernel");
        assert_eq!(row(&second, 5200)["ubikit"], true);
        assert_eq!(row(&second, 5001)["name"], "python3");
        // Paths only of own processes (for "Copy path").
        assert_eq!(second["paths"]["5000"], "/usr/bin/gnome-text-editor");
        assert!(second["paths"].get("600").is_none());
        assert_eq!(second["count"], second["rows"].as_array().unwrap().len());
        assert_eq!(second["truncated"], 0);
    }

    #[test]
    fn groups_sum_cpu_and_rss() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let out = listed(&mut h, &mut f);
        let editor = group(&out, EDITOR);
        assert_eq!(editor["count"], 2);
        assert_eq!(editor["rss"], 5000);
        assert_eq!(editor["cpu"], 0.0);
        assert_eq!(editor["pids"], json!([5000, 5010]));
        assert_eq!(editor["desktop"], true, "the index knows its desktop file");
        assert_eq!(editor["scopes"], 1);
        let term = group(&out, TERM);
        assert_eq!(
            (
                &term["count"],
                &term["rss"],
                &term["desktop"],
                &term["scopes"]
            ),
            (&json!(2), &json!(110), &json!(false), &json!(2))
        );
        // exe: and kernel rows are not grouped.
        assert!(out["groups"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["key"].as_str().unwrap().starts_with("app:")));
    }

    #[test]
    fn list_is_cached_for_3_s() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        h.system.take_scans();
        let first = list(&h, &mut f);
        let both = ProcWant {
            cpu: true,
            memory: true,
        };
        assert_eq!(h.system.take_scans(), [both]);
        h.advance(LIST_CACHE_MS - 1);
        let again = list(&h, &mut f);
        assert!(h.system.take_scans().is_empty(), "from the cache");
        assert_eq!(again["rows"], first["rows"]);
        h.advance(1);
        list(&h, &mut f);
        assert_eq!(h.system.take_scans(), [both]);
    }

    #[test]
    fn an_idle_page_releases_the_process_table() {
        use ubikit_core::monitor::{Client, Family, Need};
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        list(&h, &mut f);
        h.deliver(&mut f);
        h.system.take_releases();
        h.advance(3 * LIST_CACHE_MS - 1);
        h.deliver(&mut f);
        assert_eq!(h.system.take_releases(), 0);
        h.advance(1);
        h.deliver(&mut f);
        assert_eq!(h.system.take_releases(), 1, "the page stopped asking");
        // The next list measures again.
        assert_eq!(list(&h, &mut f)["measured"], false);
        // While the monitor plans an apps list, the hub keeps the table.
        h.hub.attach(Family::Cpu);
        h.hub.watch(
            Family::Cpu,
            Client::Panel,
            [Need::Apps].into_iter().collect(),
        );
        h.system.take_releases();
        h.deliver(&mut f);
        h.advance(3 * LIST_CACHE_MS);
        h.deliver(&mut f);
        assert_eq!(h.system.take_releases(), 0);
    }

    #[test]
    fn zombies_are_not_listed() {
        // Review Focus 1: a zombie is not listed, and a kill of a row that
        // became one is `gone`, never "Waiting for it to close…".
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let out = listed(&mut h, &mut f);
        assert!(!has_row(&out, 5300));
        let rev = out["rev"].clone();
        let mut rows = procs();
        rows[12]["state"] = json!("Z");
        set_procs(&h, rows, &[]);
        let s = call(&h, &mut f, "kill", kill_args(&rev, 5002, 111, "term")).unwrap();
        assert_eq!(s["pending"], 0, "nothing waits for a zombie");
        h.deliver(&mut f);
        let last = &f.state()["last"];
        assert_eq!((&last["done"], &last["gone"]), (&json!(0), &json!(1)));
        assert!(sent(&h).is_empty(), "no signal to a zombie");
        h.advance(LIST_CACHE_MS);
        assert!(!has_row(&list(&h, &mut f), 5002));
    }

    #[test]
    fn only_mine_hides_others() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        assert!(has_row(&list(&h, &mut f), 600));
        let rev = f.state()["rev"].as_u64().unwrap();
        h.settings
            .set(&schema_id(ID), KP_ONLY_MINE, SettingValue::Bool(true))
            .unwrap();
        block_on(f.settings_changed(&h.ctx()));
        assert_eq!(f.state()["only_mine"], true);
        assert_eq!(f.state()["rev"], rev + 1, "the surfaces list again");
        let out = list(&h, &mut f);
        assert!(out["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["uid"] == MGMT_OWN_UID));
        assert!(has_row(&out, 5000));
    }

    #[test]
    fn rows_over_5000_are_truncated_by_cpu() {
        let mut h = MgmtHarness::new();
        let rows: Vec<Value> = (0..5003u32)
            .map(|i| {
                json!({"pid": 10_000 + i, "start": 1, "ppid": 1, "uid": MGMT_OWN_UID,
                       "comm": "worker", "ticks": 0})
            })
            .collect();
        set_procs(&h, json!(rows), &[]);
        let mut f = started(&mut h);
        list(&h, &mut f);
        // Three busy processes at the end of the table.
        let mut busy = rows.clone();
        for (i, ticks) in [(5000, 36), (5001, 72), (5002, 360)] {
            busy[i]["ticks"] = json!(ticks);
        }
        busy[0]["ticks"] = json!(1);
        set_procs(&h, json!(busy), &[]);
        h.advance(LIST_CACHE_MS);
        let out = list(&h, &mut f);
        assert_eq!(out["rows"].as_array().unwrap().len(), 5000);
        assert_eq!(out["count"], 5003);
        assert_eq!(out["truncated"], 3);
        for pid in [15_000, 15_001, 15_002, 10_000] {
            assert!(has_row(&out, pid), "{pid} uses CPU");
        }
    }

    #[test]
    fn kill_escalates_when_term_is_ignored() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        set_procs(&h, procs(), &[5001]);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let s = call(&h, &mut f, "kill", kill_args(&rev, 5001, 110, "term")).unwrap();
        assert_eq!((&s["pending"], &s["busy"]), (&json!(1), &json!(true)));
        assert_eq!(sent(&h), [(5001, "TERM".into())]);
        h.advance(KILL_GRACE_MS - POLL_MS);
        assert!(sent(&h).is_empty() && h.deliver(&mut f).is_empty());
        h.advance(POLL_MS);
        assert_eq!(sent(&h), [(5001, "KILL".into())]);
        h.deliver(&mut f);
        let s = f.state();
        assert_eq!((&s["pending"], &s["busy"]), (&json!(0), &json!(false)));
        assert_eq!(s["rev"], rev.as_u64().unwrap() + 1);
        let last = &s["last"];
        assert_eq!(last["action"], "kill");
        assert_eq!((&last["done"], &last["gone"]), (&json!(1), &json!(0)));
        assert_eq!(last["failed"], json!([]));
        assert_eq!(last["message"], "Force killed");
        assert!(last["at"].as_f64().is_some());
        // The result drops the cache: the reconcile list is fresh.
        assert!(!has_row(&list(&h, &mut f), 5001));
        // "Force kill" is KILL at once.
        let rev = f.state()["rev"].clone();
        call(&h, &mut f, "kill", kill_args(&rev, 5002, 111, "kill")).unwrap();
        assert_eq!(sent(&h), [(5002, "KILL".into())]);
        h.deliver(&mut f);
        assert_eq!(f.state()["last"]["done"], 1);
        assert!(f.state()["last"].get("message").is_none());
    }

    #[test]
    fn kill_is_bound_to_a_row_of_the_last_list() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        // Nothing listed yet.
        assert_eq!(
            call(&h, &mut f, "kill", kill_args(&json!(0), 5001, 110, "term")),
            failed(STALE)
        );
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let next = json!(rev.as_u64().unwrap() + 1);
        assert_eq!(
            call(&h, &mut f, "kill", kill_args(&next, 5001, 110, "term")),
            failed(STALE)
        );
        // A reused pid (another start) and an unlisted process.
        assert_eq!(
            call(&h, &mut f, "kill", kill_args(&rev, 5001, 999, "term")),
            failed(STALE)
        );
        assert_eq!(
            call(&h, &mut f, "kill", kill_args(&rev, 7777, 1, "term")),
            failed(STALE)
        );
        // Another user's process is read-only.
        assert_eq!(
            call(&h, &mut f, "kill", kill_args(&rev, 600, 50, "kill")),
            failed(NEEDED)
        );
        // The table changed under the list: the process is someone else's
        // now (re-checked when the action runs).
        let mut rows = procs();
        rows[11]["uid"] = json!(0);
        set_procs(&h, rows, &[]);
        assert_eq!(
            call(&h, &mut f, "kill", kill_args(&rev, 5001, 110, "kill")),
            failed(NEEDED)
        );
        assert!(sent(&h).is_empty(), "nothing was signalled");
        assert_eq!(f.state()["busy"], false);
    }

    #[test]
    fn a_second_confirmation_runs_once() {
        // Review Focus 5: the same confirmation twice sends one TERM and
        // gives one result; afterwards the old `rev` is no longer valid.
        let mut h = MgmtHarness::new();
        fixture(&h);
        set_procs(&h, procs(), &[5001]);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(&h, &mut f, "kill", kill_args(&rev, 5001, 110, "term")).unwrap();
        for sig in ["term", "kill"] {
            assert_eq!(
                call(&h, &mut f, "kill", kill_args(&rev, 5001, 110, sig)),
                failed("This is already in progress.")
            );
        }
        let name = json!({"rev": rev, "name": "python3", "pids": [[5001, 110], [5002, 111]],
                          "confirmed": true});
        assert_eq!(
            call(&h, &mut f, "kill_name", name.clone()),
            failed("This is already in progress.")
        );
        assert_eq!(sent(&h).len(), 1, "one TERM");
        h.advance(KILL_GRACE_MS);
        let out = h.deliver(&mut f);
        assert_eq!(out.iter().filter(|(a, _)| *a == "_killed").count(), 1);
        assert_eq!(
            call(&h, &mut f, "kill", kill_args(&rev, 5002, 111, "term")),
            failed(STALE)
        );
    }

    #[test]
    fn kill_name_targets_only_given_ids() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let args = |name: &str, pids: Value| json!({"rev": rev, "name": name, "pids": pids, "confirmed": true});
        // Every id must be a listed own row of that name.
        assert!(matches!(
            call(
                &h,
                &mut f,
                "kill_name",
                args("python3", json!([[5001, 110], [5003, 112]]))
            ),
            Err(InvokeError::InvalidArgs(_))
        ));
        for pids in [json!([]), json!("5001"), json!([[5001]])] {
            assert!(matches!(
                call(&h, &mut f, "kill_name", args("python3", pids)),
                Err(InvokeError::InvalidArgs(_))
            ));
        }
        assert_eq!(
            call(
                &h,
                &mut f,
                "kill_name",
                args("python3", json!([[5001, 110], [7777, 1]]))
            ),
            failed(STALE)
        );
        assert!(sent(&h).is_empty());
        // One of the two python3: no new search by name.
        call(
            &h,
            &mut f,
            "kill_name",
            args("python3", json!([[5002, 111]])),
        )
        .unwrap();
        assert_eq!(sent(&h), [(5002, "TERM".into())]);
        h.advance(POLL_MS);
        h.deliver(&mut f);
        let last = &f.state()["last"];
        assert_eq!(
            (&last["action"], &last["done"]),
            (&json!("kill_name"), &json!(1))
        );
        assert!(h
            .system
            .processes(ProcWant::default())
            .iter()
            .any(|p| p.pid == 5001));
    }

    #[test]
    fn kill_tree_deepest_first_and_refuses_protected() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let args = |rev: &Value, pid: u32, start: u64| json!({"rev": rev, "pid": pid, "start": start, "confirmed": true});
        // A tree with a protected process in it: nothing is sent.
        let mut rows = procs();
        rows[7]["ppid"] = json!(5000); // pipewire is fine (warned)
        rows[6]["ppid"] = json!(5010); // gnome-session-b under the editor
        set_procs(&h, rows, &[]);
        assert_eq!(
            call(&h, &mut f, "kill_tree", args(&rev, 5000, 100)),
            failed(NEEDED)
        );
        assert!(sent(&h).is_empty());
        // The tree is read when the action runs: deepest first, root last;
        // the zombie child is gone without a signal.
        set_procs(&h, procs(), &[]);
        call(&h, &mut f, "kill_tree", args(&rev, 5001, 110)).unwrap();
        assert_eq!(
            sent(&h),
            [
                (5004, "TERM".into()),
                (5003, "TERM".into()),
                (5001, "TERM".into())
            ]
        );
        h.advance(POLL_MS);
        h.deliver(&mut f);
        let last = &f.state()["last"];
        assert_eq!(last["action"], "kill_tree");
        assert_eq!((&last["done"], &last["gone"]), (&json!(3), &json!(1)));
    }

    #[test]
    fn kill_app_kills_every_scope_then_escalates() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        h.desk
            .apply(&json!({"op": "desk_units", "remove_on_kill": false}))
            .unwrap();
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let args = json!({"rev": rev, "app_key": TERM, "confirmed": true});
        let s = call(&h, &mut f, "kill_app", args.clone()).unwrap();
        assert_eq!(s["busy"], true);
        assert_eq!(
            call(&h, &mut f, "kill_app", args),
            failed("This is already in progress.")
        );
        h.deliver(&mut f);
        let term: Vec<Value> = calls(&h, "kill_unit");
        assert_eq!(
            term,
            [
                json!({"call": "kill_unit", "bus": "user", "unit": TAB_A, "signal": 15}),
                json!({"call": "kill_unit", "bus": "user", "unit": TAB_B, "signal": 15}),
            ]
        );
        h.advance(KILL_GRACE_MS - 1);
        h.deliver(&mut f);
        assert!(calls(&h, "kill_unit").is_empty());
        h.advance(1);
        h.deliver(&mut f);
        assert_eq!(
            calls(&h, "kill_unit"),
            [
                json!({"call": "kill_unit", "bus": "user", "unit": TAB_A, "signal": 9}),
                json!({"call": "kill_unit", "bus": "user", "unit": TAB_B, "signal": 9}),
            ]
        );
        let s = f.state();
        assert_eq!(s["busy"], false);
        let last = &s["last"];
        assert_eq!(last["action"], "kill_app");
        assert_eq!(last["done"], 2);
        assert_eq!(last["message"], "Force killed");
        // Scopes that went on TERM get no KILL.
        h.desk
            .apply(&json!({"op": "desk_units", "remove_on_kill": true}))
            .unwrap();
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "kill_app",
            json!({"rev": rev, "app_key": EDITOR, "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        h.advance(KILL_GRACE_MS);
        h.deliver(&mut f);
        assert_eq!(
            calls(&h, "kill_unit"),
            [json!({"call": "kill_unit", "bus": "user", "unit": EDITOR_SCOPE, "signal": 15})]
        );
        assert!(f.state()["last"].get("message").is_none());
        // Only an app group of the last list.
        let rev = f.state()["rev"].clone();
        for key in ["exe:python3", "app:org.example.Nothing"] {
            assert_eq!(
                call(
                    &h,
                    &mut f,
                    "kill_app",
                    json!({"rev": rev, "app_key": key, "confirmed": true})
                ),
                failed(STALE),
                "{key}"
            );
        }
    }

    #[test]
    fn stopping_mid_grace_drops_late_results() {
        // Review Focus 3: a restart of the feature during the grace sends
        // no KILL later and leaves nothing busy.
        let mut h = MgmtHarness::new();
        fixture(&h);
        h.desk
            .apply(&json!({"op": "desk_units", "remove_on_kill": false}))
            .unwrap();
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "kill_app",
            json!({"rev": rev, "app_key": TERM, "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        assert_eq!(calls(&h, "kill_unit").len(), 2);
        call(
            &h,
            &mut f,
            "restart",
            json!({"rev": rev, "app_key": EDITOR, "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        assert_eq!(calls(&h, "app_quit").len(), 1);
        block_on(f.stop());
        assert_eq!(f.state()["busy"], false);
        block_on(f.start(&h.ctx())).unwrap();
        h.deliver(&mut f);
        h.advance(2 * RESTART_WAIT_MS);
        h.deliver(&mut f);
        let late: Vec<Value> = h
            .desk
            .calls()
            .into_iter()
            .filter(|c| c["call"] != "signal")
            .collect();
        assert!(
            late.is_empty(),
            "no KILL, TERM or reopening later: {late:?}"
        );
        let s = f.state();
        assert_eq!((&s["busy"], &s["last"]), (&json!(false), &Value::Null));
    }

    #[test]
    fn restart_quits_waits_and_launches() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let s = call(
            &h,
            &mut f,
            "restart",
            json!({"rev": rev, "app_key": EDITOR, "confirmed": true}),
        )
        .unwrap();
        assert_eq!(s["busy"], true);
        h.deliver(&mut f);
        assert_eq!(
            calls(&h, "app_quit"),
            [json!({"call": "app_quit", "app": "org.example.Editor"})]
        );
        assert!(
            calls(&h, "launch_desktop_file").is_empty(),
            "the scope is still there"
        );
        // The app's scope goes: UnitRemoved.
        block_on(h.desktop.units.stop_unit(UnitBus::User, EDITOR_SCOPE)).unwrap();
        assert_eq!(calls(&h, "stop_unit").len(), 1, "the test's own stop");
        h.deliver(&mut f);
        // It quit by itself: no signal, no KillUnit.
        assert_eq!(
            h.desk.calls(),
            [json!({"call": "launch_desktop_file",
                    "path": "/usr/share/applications/org.example.Editor.desktop"})]
        );
        let s = f.state();
        assert_eq!(s["busy"], false);
        assert_eq!(s["last"]["action"], "restart");
        assert_eq!(s["last"]["done"], 2);
        // A group without a desktop file is not restarted.
        let rev = listed(&mut h, &mut f)["rev"].clone();
        assert_eq!(
            call(
                &h,
                &mut f,
                "restart",
                json!({"rev": rev, "app_key": TERM, "confirmed": true})
            ),
            failed("This app can't be restarted.")
        );
    }

    #[test]
    fn restart_kills_an_app_that_does_not_quit() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        h.desk.fail_quit("org.example.Editor");
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "restart",
            json!({"rev": rev, "app_key": EDITOR, "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        // The quit failed: TERM to the scope, which goes (UnitRemoved), and
        // the app opens again.
        let all: Vec<Value> = h
            .desk
            .calls()
            .into_iter()
            .filter(|c| c["call"] != "app_quit")
            .collect();
        assert_eq!(
            all,
            [
                json!({"call": "kill_unit", "bus": "user", "unit": EDITOR_SCOPE, "signal": 15}),
                json!({"call": "launch_desktop_file",
                       "path": "/usr/share/applications/org.example.Editor.desktop"}),
            ]
        );
        let last = &f.state()["last"];
        assert_eq!(
            (&last["action"], &last["done"]),
            (&json!("restart"), &json!(2))
        );
    }

    #[test]
    fn restart_gives_up_after_10_s() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        h.desk
            .apply(&json!({"op": "desk_units", "remove_on_kill": false}))
            .unwrap();
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "restart",
            json!({"rev": rev, "app_key": EDITOR, "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        assert_eq!(calls(&h, "app_quit").len(), 1);
        // It said it quit, but its scope stays: TERM after 10 s.
        h.advance(RESTART_WAIT_MS);
        h.deliver(&mut f);
        assert_eq!(
            calls(&h, "kill_unit"),
            [json!({"call": "kill_unit", "bus": "user", "unit": EDITOR_SCOPE, "signal": 15})]
        );
        assert_eq!(f.state()["busy"], true);
        h.advance(RESTART_WAIT_MS);
        h.deliver(&mut f);
        assert!(calls(&h, "launch_desktop_file").is_empty(), "not reopened");
        let s = f.state();
        assert_eq!(s["busy"], false);
        assert_eq!(s["last"]["action"], "restart");
        assert_eq!(
            s["last"]["message"],
            "The app didn't close in 10 seconds; it was not reopened."
        );
    }

    #[test]
    fn ubikit_window_quits_without_confirmation() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "kill",
            json!({"rev": rev, "pid": 5200, "start": 130, "signal": "term"}),
        )
        .unwrap();
        h.deliver(&mut f);
        assert_eq!(
            calls(&h, "app_quit"),
            [json!({"call": "app_quit", "app": "io.github.furkan.Ubikit.Scratchpad"})]
        );
        assert!(sent(&h).is_empty(), "no signal: it saves and quits");
        let last = &f.state()["last"];
        assert_eq!(
            (&last["action"], &last["done"]),
            (&json!("kill"), &json!(1))
        );
        // Not as part of a group, a name or a tree (those signal).
        let rev = listed(&mut h, &mut f)["rev"].clone();
        assert_eq!(
            call(
                &h,
                &mut f,
                "kill_app",
                json!({"rev": rev, "app_key": "app:io.github.furkan.Ubikit.Scratchpad",
                       "confirmed": true})
            ),
            failed("Ubikit's windows close one at a time.")
        );
        assert!(calls(&h, "kill_unit").is_empty());
    }

    #[test]
    fn protected_rows_refuse_every_action() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let out = listed(&mut h, &mut f);
        let rev = out["rev"].clone();
        for (pid, start) in [(1, 1), (900, 80), (901, 81), (MGMT_OWN_PID, 90), (30, 2)] {
            assert_eq!(row(&out, pid)["protected"], true, "{pid}");
            for signal in ["term", "kill"] {
                assert_eq!(
                    call(&h, &mut f, "kill", kill_args(&rev, pid, start, signal)),
                    failed(NEEDED),
                    "{pid}"
                );
            }
            assert_eq!(
                call(
                    &h,
                    &mut f,
                    "kill_tree",
                    json!({"rev": rev, "pid": pid, "start": start, "confirmed": true})
                ),
                failed(NEEDED),
                "{pid}"
            );
        }
        assert_eq!(
            call(
                &h,
                &mut f,
                "kill_name",
                json!({"rev": rev, "name": "gnome-shell", "pids": [[900, 80]], "confirmed": true})
            ),
            failed(NEEDED)
        );
        assert!(sent(&h).is_empty());
        // A protected unit has no "Stop service".
        let mut rows = procs();
        rows[3]["cgroup"] = json!("/system.slice/dbus.service");
        set_procs(&h, rows, &[]);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        assert_eq!(
            call(
                &h,
                &mut f,
                "stop_service",
                json!({"rev": rev, "unit": "dbus.service", "confirmed": true})
            ),
            failed("This service can't be stopped.")
        );
        assert!(calls(&h, "stop_unit").is_empty());
    }

    #[test]
    fn stop_service_on_system_bus_with_prompt() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        // Only a service a listed row of someone else names.
        for unit in ["ssh.service", "gnome-shell.service"] {
            assert!(matches!(
                call(
                    &h,
                    &mut f,
                    "stop_service",
                    json!({"rev": rev, "unit": unit, "confirmed": true})
                ),
                Err(InvokeError::InvalidArgs(_))
            ));
        }
        let args = json!({"rev": rev, "unit": "cups.service", "confirmed": true});
        let s = call(&h, &mut f, "stop_service", args.clone()).unwrap();
        assert_eq!(s["busy"], true);
        assert_eq!(
            call(&h, &mut f, "stop_service", args),
            failed("This is already in progress.")
        );
        h.deliver(&mut f);
        assert_eq!(
            calls(&h, "stop_unit"),
            [
                json!({"call": "stop_unit", "bus": "system", "unit": "cups.service", "interactive": true})
            ]
        );
        let s = f.state();
        assert_eq!(s["busy"], false);
        assert_eq!(s["last"]["action"], "stop_service");
        assert_eq!(s["last"]["done"], 1);
        // A denied prompt.
        h.desk
            .apply(&json!({"op": "desk_units", "stop_result": "auth-cancelled"}))
            .unwrap();
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "stop_service",
            json!({"rev": rev, "unit": "postgresql@16-main.service", "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        let last = &f.state()["last"];
        assert_eq!(last["done"], 0);
        assert_eq!(last["message"], "Could not stop the service.");
    }

    #[test]
    fn destructive_actions_need_confirmation() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        for (action, args) in [
            ("kill", json!({})),
            (
                "kill",
                json!({"rev": rev, "pid": 5001, "start": 110, "signal": "term"}),
            ),
            (
                "kill",
                json!({"rev": rev, "pid": 5001, "start": 110, "signal": "term", "confirmed": false}),
            ),
            ("kill", kill_args(&rev, 5001, 110, "hup")),
            (
                "kill",
                json!({"pid": 5001, "start": 110, "signal": "term", "confirmed": true}),
            ),
            (
                "kill_name",
                json!({"rev": rev, "name": "python3", "pids": [[5001, 110]]}),
            ),
            ("kill_tree", json!({"rev": rev, "pid": 5001, "start": 110})),
            ("kill_app", json!({"rev": rev, "app_key": TERM})),
            ("restart", json!({"rev": rev, "app_key": EDITOR})),
            ("stop_service", json!({"rev": rev, "unit": "cups.service"})),
        ] {
            assert!(
                matches!(
                    call(&h, &mut f, action, args.clone()),
                    Err(InvokeError::InvalidArgs(_))
                ),
                "{action} {args}"
            );
        }
        assert!(h.desk.calls().is_empty(), "nothing was done");
        assert_eq!(f.state()["busy"], false);
    }

    #[test]
    fn system_monitor_and_env() {
        let mut h = MgmtHarness::new();
        let mut f = started(&mut h);
        call(&h, &mut f, "open_system_monitor", json!({})).unwrap();
        assert_eq!(
            calls(&h, "spawn_app"),
            [json!({"call": "spawn_app", "program": "gnome-system-monitor", "args": ["-p"]})]
        );
        h.desk
            .apply(&json!({"op": "desk_env", "system_monitor": false}))
            .unwrap();
        for action in ["refresh_env", "retry"] {
            call(&h, &mut f, action, json!({})).unwrap();
            assert_eq!(h.deliver(&mut f)[0].0, "_env");
        }
        assert_eq!(f.state()["env"]["system_monitor"], false);
        assert_eq!(
            call(&h, &mut f, "open_system_monitor", json!({})),
            failed("System Monitor is not installed.")
        );
    }

    #[test]
    fn internal_results_without_their_generation_are_ignored() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = f.state()["rev"].clone();
        for (action, args) in [
            (
                "_killed",
                json!({"gen": 99, "token": 1, "action": "kill", "done": [], "gone": [],
                       "failed": [], "escalated": []}),
            ),
            (
                "_unit",
                json!({"gen": 99, "token": 1, "unit": "cups.service", "outcome": "done"}),
            ),
            ("_quit", json!({"gen": 99, "token": 1, "outcome": "done"})),
            (
                "_app_termed",
                json!({"gen": 99, "token": 1, "scopes": [TAB_A]}),
            ),
            (
                "_restart_quit",
                json!({"gen": 99, "token": 1, "quit": true}),
            ),
            (
                "_scopes",
                json!({"gen": 99, "scopes": [[TAB_A, tab_cgroup(TAB_A)]]}),
            ),
            ("_env", json!({"gen": 99, "env": {"system_monitor": false}})),
        ] {
            call(&h, &mut f, action, args).unwrap();
        }
        let s = f.state();
        assert_eq!(s["rev"], rev);
        assert_eq!(s["last"], Value::Null);
        assert_eq!(s["env"]["system_monitor"], true);
        assert!(h.desk.calls().is_empty());
    }

    #[test]
    fn a_dropped_request_clears_busy() {
        // A future that is dropped (or panics) before it posts still ends
        // its request, so the feature never stays busy.
        struct Dropping;
        impl crate::metrics::Spawner for Dropping {
            fn spawn(&self, fut: futures_util::future::LocalBoxFuture<'static, ()>) {
                drop(fut);
            }
        }
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut deps = h.deps();
        deps.spawner = Rc::new(Dropping);
        let mut f = KillProcess::new(&deps, h.post.clone());
        block_on(f.start(&h.ctx())).unwrap();
        h.deliver(&mut f);
        // The scope read was dropped too: hand the scopes in by hand.
        let scopes = json!([[TAB_A, tab_cgroup(TAB_A)], [TAB_B, tab_cgroup(TAB_B)]]);
        let gen = f.gen;
        call(&h, &mut f, "_scopes", json!({"gen": gen, "scopes": scopes})).unwrap();
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "kill_app",
            json!({"rev": rev, "app_key": TERM, "confirmed": true}),
        )
        .unwrap();
        assert_eq!(f.state()["busy"], true);
        h.deliver(&mut f);
        let s = f.state();
        assert_eq!(s["busy"], false);
        assert_eq!(s["last"]["message"], "Could not close the app.");
        assert!(calls(&h, "kill_unit").is_empty());
    }

    #[test]
    fn scope_results_name_no_unit_in_the_state() {
        // D16: the state never carries a unit or process name.
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "kill_app",
            json!({"rev": rev, "app_key": TERM, "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        h.advance(KILL_GRACE_MS);
        h.deliver(&mut f);
        let text = Value::Object(f.state()).to_string();
        for name in ["vte-spawn", "bash", "Term", "python3", "editor"] {
            assert!(!text.contains(name), "{name} in {text}");
        }
    }

    #[test]
    fn the_first_list_knows_desktop_files_and_scopes() {
        // Primed at start: no flicker of Restart / Quit the whole app.
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let out = list(&h, &mut f);
        let editor = group(&out, EDITOR);
        assert_eq!(
            (&editor["desktop"], &editor["scopes"]),
            (&json!(true), &json!(1))
        );
        assert_eq!(group(&out, TERM)["scopes"], 2);
    }

    #[test]
    fn kill_app_reports_a_failed_term_of_a_scope_that_stays() {
        // M1: a scope that refused TERM and is still loaded at the grace
        // gets KILL, and the result is a failure, not "done".
        let mut h = MgmtHarness::new();
        fixture(&h);
        h.desk
            .apply(&json!({"op": "desk_units", "remove_on_kill": false}))
            .unwrap();
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "kill_app",
            json!({"rev": rev, "app_key": TERM, "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        assert_eq!(calls(&h, "kill_unit").len(), 2);
        // The TERM "failed" for TAB_B: fake it by answering for the run.
        if let Some(Work::App(run)) = f.working.values_mut().next() {
            run.term_failed = vec![TAB_B.to_string()];
        }
        h.advance(KILL_GRACE_MS);
        h.deliver(&mut f);
        assert_eq!(
            calls(&h, "kill_unit"),
            [
                json!({"call": "kill_unit", "bus": "user", "unit": TAB_A, "signal": 9}),
                json!({"call": "kill_unit", "bus": "user", "unit": TAB_B, "signal": 9}),
            ],
            "every target is checked again"
        );
        let last = &f.state()["last"];
        assert_eq!(
            (&last["done"], &last["message"]),
            (&json!(0), &json!("Could not close the app."))
        );
    }

    #[test]
    fn a_failed_term_of_a_scope_that_went_is_no_failure() {
        // A scope whose TERM failed but that is gone at the grace (it ended
        // by itself) gets no KILL, and the app closed: a success.
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "kill_app",
            json!({"rev": rev, "app_key": TERM, "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        if let Some(Work::App(run)) = f.working.values_mut().next() {
            run.term_failed = vec![TAB_B.to_string()];
        }
        h.advance(KILL_GRACE_MS);
        h.deliver(&mut f);
        assert_eq!(calls(&h, "kill_unit").len(), 2, "the two TERMs only");
        let last = &f.state()["last"];
        assert_eq!(last["done"], 2);
        assert!(last.get("message").is_none(), "{last}");
    }

    #[test]
    fn groups_without_a_scope_or_with_others_rows_are_refused() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut rows = procs();
        let rows_arr = rows.as_array_mut().unwrap();
        // An autostarted app: a service of its own, no scope (M7).
        rows_arr.push(
            json!({"pid": 5400, "start": 150, "ppid": 1, "uid": MGMT_OWN_UID,
            "comm": "autostarted",
            "cgroup": format!("{USER}/app.slice/app-gnome-org.example.Auto@autostart.service")}),
        );
        set_procs(&h, rows.clone(), &[]);
        h.desk
            .apply(&json!({"op": "desk_apps", "entries": [
                {"id": "org.example.Auto.desktop",
                 "path": "/usr/share/applications/org.example.Auto.desktop",
                 "keys": {"name": "Auto", "no_display": false, "hidden": false},
                 "owner": null}]}))
            .unwrap();
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let args = |key: &str| json!({"rev": rev, "app_key": key, "confirmed": true});
        for action in ["kill_app", "restart"] {
            assert_eq!(
                call(&h, &mut f, action, args("app:org.example.Auto")),
                failed("This app can't be closed as a whole. Close its processes one by one."),
                "{action}"
            );
            // A Ubikit group is refused with its own text.
            assert_eq!(
                call(
                    &h,
                    &mut f,
                    action,
                    args("app:io.github.furkan.Ubikit.Scratchpad")
                ),
                failed("Ubikit's windows close one at a time."),
                "{action}"
            );
        }
        // A protected or someone else's process in the editor's group.
        for extra in [
            json!({"pid": 5011, "start": 102, "ppid": 5000, "uid": MGMT_OWN_UID,
                   "comm": "Xwayland", "cgroup": editor_cgroup()}),
            json!({"pid": 5012, "start": 103, "ppid": 5000, "uid": 0,
                   "comm": "helper", "cgroup": editor_cgroup()}),
        ] {
            let mut rows = procs();
            rows.as_array_mut().unwrap().push(extra.clone());
            set_procs(&h, rows, &[]);
            let rev = listed(&mut h, &mut f)["rev"].clone();
            for action in ["kill_app", "restart"] {
                assert_eq!(
                    call(
                        &h,
                        &mut f,
                        action,
                        json!({"rev": rev, "app_key": EDITOR, "confirmed": true})
                    ),
                    failed(NEEDED),
                    "{action} {extra}"
                );
            }
        }
        assert!(calls(&h, "kill_unit").is_empty() && calls(&h, "app_quit").is_empty());
    }

    #[test]
    fn kill_tree_refuses_others_and_ubikit_windows_below() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let args = json!({"rev": rev, "pid": 5001, "start": 110, "confirmed": true});
        // Root's process under the user's python3.
        let mut rows = procs();
        rows.as_array_mut()
            .unwrap()
            .push(json!({"pid": 5500, "start": 160, "ppid": 5003, "uid": 0, "comm": "sudo"}));
        set_procs(&h, rows, &[]);
        assert_eq!(call(&h, &mut f, "kill_tree", args.clone()), failed(NEEDED));
        // The scratchpad started from it.
        let mut rows = procs();
        rows[17]["ppid"] = json!(5003);
        set_procs(&h, rows, &[]);
        assert_eq!(
            call(&h, &mut f, "kill_tree", args),
            failed("Ubikit's windows close one at a time.")
        );
        assert!(sent(&h).is_empty());
    }

    #[test]
    fn kill_name_of_a_ubikit_window_is_refused() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let out = listed(&mut h, &mut f);
        assert_eq!(row(&out, 5200)["name"], "ubikit-scratchpad");
        assert_eq!(
            call(
                &h,
                &mut f,
                "kill_name",
                json!({"rev": out["rev"], "name": "ubikit-scratchpad", "pids": [[5200, 130]],
                       "confirmed": true})
            ),
            failed("Ubikit's windows close one at a time.")
        );
        assert!(sent(&h).is_empty() && calls(&h, "app_quit").is_empty());
    }

    #[test]
    fn a_pid_reused_at_action_time_is_gone_and_not_signalled() {
        // Review Focus 1: the listed identity is gone; the new process with
        // the same pid is never signalled.
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let mut rows = procs();
        rows[12]["start"] = json!(999);
        set_procs(&h, rows, &[]);
        call(&h, &mut f, "kill", kill_args(&rev, 5002, 111, "kill")).unwrap();
        assert!(sent(&h).is_empty());
        let last = &f.state()["last"];
        assert_eq!((&last["done"], &last["gone"]), (&json!(0), &json!(1)));
        assert!(h
            .system
            .processes(ProcWant::default())
            .iter()
            .any(|p| p.pid == 5002 && p.start == Some(999)));
    }

    #[test]
    fn restart_of_an_app_not_on_the_bus_terms_its_scope() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        h.desk.quit_not_on_bus("org.example.Editor");
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "restart",
            json!({"rev": rev, "app_key": EDITOR, "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        let all: Vec<Value> = h
            .desk
            .calls()
            .into_iter()
            .filter(|c| c["call"] != "app_quit")
            .collect();
        assert_eq!(
            all,
            [
                json!({"call": "kill_unit", "bus": "user", "unit": EDITOR_SCOPE, "signal": 15}),
                json!({"call": "launch_desktop_file",
                       "path": "/usr/share/applications/org.example.Editor.desktop"}),
            ]
        );
        assert_eq!(f.state()["last"]["done"], 2);
    }

    #[test]
    fn a_ubikit_window_off_the_bus_is_gone_only_when_it_exited() {
        // M3: `quit` says it is not on the bus; the window still runs, so
        // it is a failure (no fallback kill); once it exited, `gone`.
        let mut h = MgmtHarness::new();
        fixture(&h);
        h.desk.quit_not_on_bus("io.github.furkan.Ubikit.Scratchpad");
        let mut f = started(&mut h);
        let rev = listed(&mut h, &mut f)["rev"].clone();
        let args = json!({"rev": rev, "pid": 5200, "start": 130, "signal": "term"});
        call(&h, &mut f, "kill", args).unwrap();
        h.deliver(&mut f);
        let last = f.state()["last"].clone();
        assert_eq!((&last["done"], &last["gone"]), (&json!(0), &json!(0)));
        assert_eq!(
            last["failed"],
            json!([{"pid": 5200, "reason": "Could not stop the process."}])
        );
        assert!(sent(&h).is_empty() && calls(&h, "kill_unit").is_empty());
        // It exits while the quit runs: `gone`.
        let rev = listed(&mut h, &mut f)["rev"].clone();
        call(
            &h,
            &mut f,
            "kill",
            json!({"rev": rev, "pid": 5200, "start": 130, "signal": "term"}),
        )
        .unwrap();
        let mut rows = procs();
        rows.as_array_mut().unwrap().remove(17);
        set_procs(&h, rows, &[]);
        h.deliver(&mut f);
        let last = &f.state()["last"];
        assert_eq!((&last["done"], &last["gone"]), (&json!(0), &json!(1)));
    }
}

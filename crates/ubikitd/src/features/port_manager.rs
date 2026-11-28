// SPDX-License-Identifier: GPL-3.0-or-later
//! Port Manager (Phase 8 §7, §15.2): the listening ports, and stopping the
//! process or the system service behind one.
//!
//! The rows come back only in `list`'s reply (D16); the state carries the
//! counts, `rev` (bumped whenever a re-list would show something else),
//! `busy` and the last result. Slow work (reading the system's socket
//! units, stopping units, probing the backends) runs on the spawner and
//! comes back as `_sockets`, `_unit` and `_env`; kills settle through
//! `ProcActions` as `_killed`. Every result carries the generation (`gen`,
//! bumped by `start` and `stop`) and, for kills and stops, its token, so a
//! result from before a restart never applies.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde::Serialize;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::procs::ProcSample;
use ubikit_core::monitor::Mono;
use ubikit_core::procs_kill::{protected_reason, Identity};
use ubikit_core::procs_list::passwd;
use ubikit_core::settings::{get_bool, APP_MGMT_SHOW_IN_PANEL, PM_SHOW_UDP};
use ubikit_core::sockets::{self, Listener, Proto};

use super::args::{invalid, str_arg, token_arg};
#[cfg(test)]
use super::proc_actions::POLL_MS;
use super::proc_actions::{
    open_system_monitor, refuse_protected_units, stop_units, unit_stoppable, ProcActions,
};
use super::shared::{spawn_env_probe, Env, MgmtDeps};
use crate::desktop::{Post, Sig, SocketUnit, SysFile};
use crate::metrics::{SocketOwner, SourceError};

pub const ID: &str = "port_manager";
/// Plan decision: how long the system's socket units are reused.
pub const SOCKET_UNITS_MAX_AGE_MS: u64 = 30_000;

fn gen_of(args: &Value) -> Option<u64> {
    args.get("gen").and_then(Value::as_u64)
}

fn u64_arg(args: &Value, name: &str) -> Result<u64, InvokeError> {
    args.get(name)
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid(name))
}

/// Destructive actions need `confirmed: true` (the dialog is the client's).
fn confirmed(args: &Value) -> Result<(), InvokeError> {
    if args.get("confirmed").and_then(Value::as_bool) != Some(true) {
        return Err(invalid("confirmed"));
    }
    Ok(())
}

fn needed() -> InvokeError {
    InvokeError::Failed(gettext("This process is needed for your session."))
}

fn moved() -> InvokeError {
    InvokeError::Failed(gettext("The port no longer belongs to this process."))
}

/// One `list` row (§15.2).
#[derive(Serialize)]
struct Row {
    proto: Proto,
    address: String,
    port: u16,
    all_interfaces: bool,
    inode: u64,
    uid: u32,
    user: String,
    own: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    also: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    /// With `unit`: whether "Stop service" is offered (`unit_stoppable`
    /// for the socket and every service it triggers).
    #[serde(skip_serializing_if = "Option::is_none")]
    stoppable: Option<bool>,
}

/// The socket unit listening where `l` listens: its `Listen` holds
/// `"<addr>:<port>"`, `"[::]:<port>"` or the bare port.
fn socket_unit<'a>(units: &'a [SocketUnit], l: &Listener) -> Option<&'a SocketUnit> {
    let exact = sockets::display(&l.addr, l.port);
    let any6 = format!("[::]:{}", l.port);
    let bare = l.port.to_string();
    units.iter().find(|u| {
        u.listen
            .iter()
            .any(|(_, a)| *a == exact || *a == any6 || *a == bare)
    })
}

/// The units "Stop service" stops, in order: the triggered services, then
/// the socket (D31).
fn stop_order(u: &SocketUnit) -> Vec<String> {
    let mut order = u.triggers.clone();
    order.push(u.id.clone());
    order
}

pub struct PortManager {
    deps: MgmtDeps,
    post: Rc<dyn Post>,
    actions: Rc<ProcActions>,
    gen: u64,
    next_token: u64,
    show_udp: bool,
    show_in_panel: bool,
    env: Env,
    count: Option<u32>,
    own: Option<u32>,
    rev: u64,
    /// Tokens of the kills and stops in flight.
    working: BTreeSet<u64>,
    last: Option<Value>,
    /// The system's active socket units, and when they were last asked for.
    units: Vec<SocketUnit>,
    units_asked: Option<Mono>,
    /// inode → `own` of the last list.
    listed: BTreeMap<u64, bool>,
}

impl PortManager {
    pub fn new(deps: &MgmtDeps, post: Rc<dyn Post>) -> Self {
        let actions = ProcActions::new(
            deps.desktop.signals.clone(),
            deps.desktop.timers.clone(),
            post.clone(),
        );
        PortManager {
            deps: deps.clone(),
            post,
            actions,
            gen: 0,
            next_token: 0,
            show_udp: false,
            show_in_panel: true,
            env: Env::default(),
            count: None,
            own: None,
            rev: 0,
            working: BTreeSet::new(),
            last: None,
            units: Vec::new(),
            units_asked: None,
            listed: BTreeMap::new(),
        }
    }

    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        let schema = schema_id(ID);
        let udp = get_bool(ctx.settings, &schema, PM_SHOW_UDP).unwrap_or(false);
        if udp != self.show_udp {
            // The list changes with it: the surfaces list again.
            self.rev += 1;
        }
        self.show_udp = udp;
        self.show_in_panel =
            get_bool(ctx.settings, &schema, APP_MGMT_SHOW_IN_PANEL).unwrap_or(true);
    }

    fn token(&mut self) -> u64 {
        self.next_token += 1;
        self.working.insert(self.next_token);
        self.next_token
    }

    fn finish(&mut self, action: &str, outcome: &str, message: Option<String>) {
        let mut last = json!({"action": action, "outcome": outcome,
                              "at": self.deps.desktop.clock.now()});
        if let Some(m) = message {
            last["message"] = json!(m);
        }
        self.last = Some(last);
        self.rev += 1;
    }

    /// Asks systemd for the socket units again when the last answer is older
    /// than `SOCKET_UNITS_MAX_AGE_MS` (`_sockets`).
    fn refresh_units(&mut self) {
        let now = self.deps.hub.now();
        let max = std::time::Duration::from_millis(SOCKET_UNITS_MAX_AGE_MS);
        if self
            .units_asked
            .is_some_and(|at| now.saturating_sub(at) < max)
        {
            return;
        }
        self.units_asked = Some(now);
        let (units, post, gen) = (self.deps.desktop.units.clone(), self.post.clone(), self.gen);
        self.deps.spawner.spawn(Box::pin(async move {
            match units.system_sockets().await {
                Ok(list) => post.post("_sockets", json!({"gen": gen, "units": list})),
                Err(e) => tracing::debug!("cannot read the system's socket units: {e}"),
            }
        }));
    }

    /// The `list` rows from the current tables and `owners` (the user's own
    /// socket fds), port then name.
    fn rows_with(&self, owners: Vec<SocketOwner>) -> Result<Vec<Value>, InvokeError> {
        let system = &self.deps.hub.sources().system;
        let mut protos = vec![Proto::Tcp, Proto::Tcp6];
        if self.show_udp {
            protos.extend([Proto::Udp, Proto::Udp6]);
        }
        let mut listeners = Vec::new();
        for proto in protos {
            match system.proc_net(proto) {
                Ok(text) => listeners.extend(sockets::parse(proto, &text)),
                // No IPv6 on this machine.
                Err(SourceError::NotFound) if matches!(proto, Proto::Tcp6 | Proto::Udp6) => {}
                Err(e) => {
                    tracing::warn!("cannot read /proc/net: {e}");
                    return Err(InvokeError::Failed(gettext(
                        "The listening ports could not be read.",
                    )));
                }
            }
        }
        let mut by_inode: BTreeMap<u64, Vec<SocketOwner>> = BTreeMap::new();
        for o in owners {
            by_inode.entry(o.inode).or_default().push(o);
        }
        let users = passwd(
            &self
                .deps
                .desktop
                .sysfiles
                .read(SysFile::Passwd)
                .unwrap_or_default(),
        );
        let mut rows: Vec<Row> = listeners
            .iter()
            .map(|l| {
                let mut holders = by_inode.get(&l.inode).cloned().unwrap_or_default();
                holders.sort_by_key(|o| o.pid);
                holders.dedup_by_key(|o| o.pid);
                let owner = holders.first();
                let unit = socket_unit(&self.units, l);
                Row {
                    proto: l.proto,
                    address: l.addr.to_string(),
                    port: l.port,
                    all_interfaces: sockets::all_interfaces(&l.addr),
                    inode: l.inode,
                    uid: l.uid,
                    user: users
                        .get(&l.uid)
                        .cloned()
                        .unwrap_or_else(|| format!("uid {}", l.uid)),
                    own: owner.is_some(),
                    pid: owner.map(|o| o.pid),
                    start: owner.map(|o| o.start),
                    name: owner.map(|o| o.comm.clone()),
                    also: holders.iter().skip(1).map(|o| o.pid).collect(),
                    unit: unit.map(|u| u.id.clone()),
                    service: unit.and_then(|u| u.triggers.first().cloned()),
                    stoppable: unit.map(|u| stop_order(u).iter().all(|n| unit_stoppable(n))),
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            (a.port, &a.name, a.inode, &a.address).cmp(&(b.port, &b.name, b.inode, &b.address))
        });
        Ok(rows
            .iter()
            .map(|r| serde_json::to_value(r).expect("a row serializes"))
            .collect())
    }

    fn list(&mut self) -> Result<Vec<Value>, InvokeError> {
        let owners = self.deps.hub.sources().system.own_socket_inodes();
        let rows = self.rows_with(owners)?;
        self.listed = rows
            .iter()
            .filter_map(|r| Some((r["inode"].as_u64()?, r["own"].as_bool()?)))
            .collect();
        self.count = Some(rows.len() as u32);
        self.own = Some(rows.iter().filter(|r| r["own"] == true).count() as u32);
        self.refresh_units();
        Ok(rows)
    }

    fn kill(&mut self, args: &Value) -> Result<(), InvokeError> {
        confirmed(args)?;
        let pid = u32::try_from(u64_arg(args, "pid")?).map_err(|_| invalid("pid"))?;
        let start = u64_arg(args, "start")?;
        let inode = u64_arg(args, "inode")?;
        let sig = match str_arg(args, "signal")? {
            "term" => Sig::Term,
            "kill" => Sig::Kill,
            _ => return Err(invalid("signal")),
        };
        let owners = self.deps.hub.sources().system.own_socket_inodes();
        let holder = owners
            .iter()
            .find(|o| o.inode == inode && o.pid == pid && o.start == start);
        // Whose port it is: a holder now, else what the last list showed.
        let Some(holder) = holder else {
            let held_by_us = owners.iter().any(|o| o.inode == inode);
            let listed = self.listed.get(&inode).copied();
            let ours_pid = owners.iter().any(|o| o.pid == pid && o.start == start);
            return Err(
                if held_by_us || (listed != Some(false) && (ours_pid || listed == Some(true))) {
                    moved()
                } else {
                    needed()
                },
            );
        };
        // F-31: the identity and name of the holder; an own process is
        // never a kernel thread, so the ppid does not matter.
        let sample = ProcSample {
            pid,
            uid: self.deps.own_uid,
            comm: holder.comm.clone(),
            start: Some(start),
            ..ProcSample::default()
        };
        if protected_reason(&sample, self.deps.own_pid).is_some() {
            return Err(needed());
        }
        let token = self.token();
        self.actions
            .start(self.gen, token, "kill", vec![Identity { pid, start }], sig);
        Ok(())
    }

    fn stop_service(&mut self, args: &Value) -> Result<(), InvokeError> {
        confirmed(args)?;
        let unit = str_arg(args, "unit")?;
        let Some(socket) = self.units.iter().find(|u| u.id == unit) else {
            return Err(invalid("unit"));
        };
        let order = stop_order(socket);
        refuse_protected_units(&order)?;
        let unit = socket.id.clone();
        let token = self.token();
        stop_units(
            self.deps.desktop.units.clone(),
            self.deps.spawner.clone(),
            self.post.clone(),
            self.gen,
            token,
            unit,
            order,
        );
        Ok(())
    }

    fn on_killed(&mut self, args: &Value) {
        let Some(token) = token_arg(args) else { return };
        if gen_of(args) != Some(self.gen) || !self.working.remove(&token) {
            return;
        }
        let nonempty = |k: &str| args[k].as_array().is_some_and(|a| !a.is_empty());
        if let Some(first) = args["failed"].as_array().and_then(|a| a.first()) {
            let reason = first["reason"].as_str().map(str::to_string);
            self.finish("kill", "failed", reason);
        } else if nonempty("done") {
            let message = nonempty("escalated").then(|| gettext("Force killed"));
            self.finish("kill", "done", message);
        } else {
            self.finish("kill", "gone", None);
        }
    }

    fn on_unit(&mut self, args: &Value) {
        let Some(token) = token_arg(args) else { return };
        if gen_of(args) != Some(self.gen) || !self.working.remove(&token) {
            return;
        }
        let outcome = if args["outcome"] == "done" {
            "done"
        } else {
            "failed"
        };
        let message = args["message"].as_str().map(str::to_string);
        // The stopped socket leaves the active units: read them again.
        self.units_asked = None;
        self.finish("stop_service", outcome, message);
    }

    fn on_sockets(&mut self, args: &Value) {
        if gen_of(args) != Some(self.gen) {
            return;
        }
        let Ok(units) = serde_json::from_value::<Vec<SocketUnit>>(args["units"].clone()) else {
            return;
        };
        if units != self.units {
            self.units = units;
            self.rev += 1;
        }
    }
}

#[async_trait(?Send)]
impl Feature for PortManager {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.gen += 1;
        self.read(ctx);
        self.env = Env::quick(&self.deps.desktop);
        spawn_env_probe(&self.deps, self.post.clone(), self.gen);
        Ok(())
    }

    async fn stop(&mut self) {
        self.actions.cancel_all();
        self.gen += 1;
        self.working.clear();
        self.last = None;
        self.units.clear();
        self.units_asked = None;
        self.listed.clear();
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
        let mut rows = None;
        match action {
            "list" => rows = Some(self.list()?),
            "kill" => self.kill(&args)?,
            "stop_service" => self.stop_service(&args)?,
            "open_system_monitor" => open_system_monitor(&self.deps.desktop, &self.env)?,
            "refresh_env" | "retry" => spawn_env_probe(&self.deps, self.post.clone(), self.gen),
            "_killed" => self.on_killed(&args),
            "_unit" => self.on_unit(&args),
            "_sockets" => self.on_sockets(&args),
            "_env" => {
                if gen_of(&args) == Some(self.gen) {
                    self.env = Env::from_json(&args["env"]);
                }
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        let mut state = self.state();
        if let Some(rows) = rows {
            state.insert("rows".into(), Value::Array(rows));
        }
        Ok(Value::Object(state))
    }

    fn state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("show_udp".into(), json!(self.show_udp));
        m.insert("show_in_panel".into(), json!(self.show_in_panel));
        m.insert("env".into(), json!(self.env));
        m.insert("count".into(), json!(self.count));
        m.insert("own".into(), json!(self.own));
        m.insert("rev".into(), json!(self.rev));
        m.insert("busy".into(), json!(!self.working.is_empty()));
        m.insert("last".into(), self.last.clone().unwrap_or(Value::Null));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{MgmtHarness, MGMT_OWN_PID, MGMT_OWN_UID};
    use futures_executor::block_on;
    use serde_json::json;
    use ubikit_core::catalog::schema_id;
    use ubikit_core::settings::{SettingValue, SettingsBackend, PM_SHOW_UDP};

    /// One /proc/net row: `local` and `remote` in the kernel's hex.
    fn line(local: &str, remote: &str, st: &str, uid: u32, inode: u64) -> String {
        format!(
            "   0: {local} {remote} {st} 00000000:00000000 00:00000000 00000000 {uid:>5}        0 {inode} 1 0000000000000000 100 0 0 10 0\n"
        )
    }

    const HEAD: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
    const ANY6: &str = "00000000000000000000000000000000";

    /// The socket tables: 8765 (0.0.0.0) is the user's own python3 (pid
    /// 4243); 631 (127.0.0.1) is root's cups.socket; 5432 (::) is postgres;
    /// 5353 is an own UDP socket; with `ubikitd`, 9000 (::) is held by the
    /// service itself.
    fn sockets_op(ubikitd: bool) -> Value {
        let tcp = format!(
            "{HEAD}{}{}{}",
            line("00000000:223D", "00000000:0000", "0A", MGMT_OWN_UID, 777),
            line("0100007F:0277", "00000000:0000", "0A", 0, 600),
            // A connected socket is not a listener.
            line("0100007F:9C40", "0100007F:0277", "01", MGMT_OWN_UID, 778),
        );
        let mut tcp6 = format!(
            "{HEAD}{}",
            line(
                &format!("{ANY6}:1538"),
                &format!("{ANY6}:0000"),
                "0A",
                120,
                500
            ),
        );
        if ubikitd {
            tcp6 += &line(
                &format!("{ANY6}:2328"),
                &format!("{ANY6}:0000"),
                "0A",
                MGMT_OWN_UID,
                900,
            );
        }
        let udp = format!(
            "{HEAD}{}",
            line("00000000:14E9", "00000000:0000", "07", MGMT_OWN_UID, 800)
        );
        json!({"op": "desk_sockets", "tcp": tcp, "tcp6": tcp6, "udp": udp, "udp6": HEAD,
               "own": {"777": [4243, 905, "python3"], "800": [4300, 950, "avahi-browse"],
                       "900": [MGMT_OWN_PID, 10, "ubikitd"]}})
    }

    /// Own processes, the tables of `sockets_op(false)`, /etc/passwd and
    /// the system's socket units (cups, and the protected dbus).
    fn fixture(h: &MgmtHarness) {
        h.system
            .apply_mgmt(
                &json!({"op": "desk_procs", "rows": [
                    {"pid": 4242, "start": 900, "uid": MGMT_OWN_UID, "comm": "python3"},
                    {"pid": 4243, "start": 905, "uid": MGMT_OWN_UID, "comm": "python3"},
                    {"pid": 4300, "start": 950, "uid": MGMT_OWN_UID, "comm": "avahi-browse"},
                    {"pid": MGMT_OWN_PID, "start": 10, "uid": MGMT_OWN_UID, "comm": "ubikitd"},
                    {"pid": 5000, "start": 990, "uid": MGMT_OWN_UID, "comm": "node"},
                ]}),
                Some(&h.desk),
            )
            .unwrap();
        h.system.apply_mgmt(&sockets_op(false), None).unwrap();
        h.desk
            .apply(&json!({"op": "desk_sysfiles", "files": {"passwd":
                "root:x:0:0:root:/root:/bin/bash\npostgres:x:120:130::/var/lib/postgresql:/bin/bash\nfurkan:x:1000:1000::/home/furkan:/bin/bash\n"}}))
            .unwrap();
        h.desk
            .apply(&json!({"op": "desk_units",
                "system": [{"unit": "cups.socket"}, {"unit": "cups.service"},
                           {"unit": "dbus.socket"}, {"unit": "dbus.service"}],
                "sockets": [
                    {"id": "cups.socket", "listen": [["Stream", "/run/cups/cups.sock"],
                                                     ["Stream", "127.0.0.1:631"]],
                     "triggers": ["cups.service"]},
                    {"id": "dbus.socket", "listen": [["Stream", "/run/dbus/system_bus_socket"]],
                     "triggers": ["dbus.service"]}]}))
            .unwrap();
    }

    fn started(h: &mut MgmtHarness) -> PortManager {
        let mut f = PortManager::new(&h.deps(), h.post.clone());
        block_on(f.start(&h.ctx())).unwrap();
        h.commit();
        h.deliver(&mut f);
        h.desk.calls();
        f
    }

    fn call(
        h: &MgmtHarness,
        f: &mut PortManager,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        block_on(f.invoke(&h.ctx(), action, args))
    }

    fn rows(h: &MgmtHarness, f: &mut PortManager) -> Vec<Value> {
        call(h, f, "list", json!({})).unwrap()["rows"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn port<'a>(rows: &'a [Value], port: u64, proto: &str) -> &'a Value {
        rows.iter()
            .find(|r| r["port"] == port && r["proto"] == proto)
            .unwrap_or_else(|| panic!("no {proto} row for {port}"))
    }

    /// The calls of the fake desktop named `call`.
    fn calls(h: &MgmtHarness, call: &str) -> Vec<Value> {
        h.desk
            .calls()
            .into_iter()
            .filter(|c| c["call"] == call)
            .collect()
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
                "count",
                "env",
                "last",
                "own",
                "rev",
                "show_in_panel",
                "show_udp"
            ]
        );
        assert_eq!(s["show_udp"], false);
        assert_eq!(s["show_in_panel"], true);
        assert_eq!(s["count"], Value::Null);
        assert_eq!(s["own"], Value::Null);
        assert_eq!(s["busy"], false);
        assert_eq!(s["last"], Value::Null);
        assert_eq!(
            s["env"],
            json!({"packagekit": true, "snapd": true, "flatpak": false,
                   "system_monitor": true, "snap_writes": "app_center"})
        );
    }

    #[test]
    fn list_rows_own_other_and_socket_unit() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let first = rows(&h, &mut f);
        assert!(
            port(&first, 631, "tcp").get("unit").is_none(),
            "no units read yet"
        );
        let rev = f.state()["rev"].clone();
        // The socket units arrive; the table changed, so `rev` moves.
        let out = h.deliver(&mut f);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].0, "_sockets");
        assert_eq!(f.state()["rev"], rev.as_u64().unwrap() + 1);
        let rows = rows(&h, &mut f);
        assert!(h.deliver(&mut f).is_empty(), "the units are fresh");
        let ports: Vec<(u64, &str)> = rows
            .iter()
            .map(|r| (r["port"].as_u64().unwrap(), r["proto"].as_str().unwrap()))
            .collect();
        assert_eq!(ports, [(631, "tcp"), (5432, "tcp6"), (8765, "tcp")]);
        assert_eq!(
            port(&rows, 8765, "tcp"),
            &json!({"proto": "tcp", "address": "0.0.0.0", "port": 8765, "all_interfaces": true,
                    "inode": 777, "uid": MGMT_OWN_UID, "user": "furkan", "own": true,
                    "pid": 4243, "start": 905, "name": "python3"})
        );
        assert_eq!(
            port(&rows, 631, "tcp"),
            &json!({"proto": "tcp", "address": "127.0.0.1", "port": 631, "all_interfaces": false,
                    "inode": 600, "uid": 0, "user": "root", "own": false,
                    "unit": "cups.socket", "service": "cups.service", "stoppable": true})
        );
        assert_eq!(
            port(&rows, 5432, "tcp6"),
            &json!({"proto": "tcp6", "address": "::", "port": 5432, "all_interfaces": true,
                    "inode": 500, "uid": 120, "user": "postgres", "own": false})
        );
        let s = f.state();
        assert_eq!((s["count"].clone(), s["own"].clone()), (json!(3), json!(1)));
        // A uid /etc/passwd does not name is shown as such.
        h.desk
            .apply(&json!({"op": "desk_sysfiles", "files": {"passwd": ""}}))
            .unwrap();
        assert_eq!(
            port(&self::tests::rows(&h, &mut f), 5432, "tcp6")["user"],
            "uid 120"
        );
    }

    #[test]
    fn a_shared_socket_names_its_lowest_pid_and_the_others() {
        use crate::metrics::SystemSource;
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        // Two own processes hold 777 after a fork.
        let mut owners = h.system.own_socket_inodes();
        owners.push(crate::metrics::SocketOwner {
            inode: 777,
            pid: 4242,
            start: 900,
            comm: "python3".into(),
        });
        let rows = f.rows_with(owners).unwrap();
        let r = port(&rows, 8765, "tcp");
        assert_eq!(
            (r["pid"].clone(), r["start"].clone()),
            (json!(4242), json!(900))
        );
        assert_eq!(r["also"], json!([4243]));
        // Either holder can be stopped; the fake knows only 4243.
        assert!(call(&h, &mut f, "list", json!({})).is_ok());
    }

    #[test]
    fn udp_only_when_asked() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        let rows = rows(&h, &mut f);
        assert!(rows
            .iter()
            .all(|r| r["proto"] == "tcp" || r["proto"] == "tcp6"));
        let rev = f.state()["rev"].as_u64().unwrap();
        h.settings
            .set(&schema_id(ID), PM_SHOW_UDP, SettingValue::Bool(true))
            .unwrap();
        block_on(f.settings_changed(&h.ctx()));
        assert_eq!(f.state()["show_udp"], true);
        assert_eq!(f.state()["rev"], rev + 1, "the surfaces list again");
        let rows = self::tests::rows(&h, &mut f);
        let udp = port(&rows, 5353, "udp");
        assert_eq!(udp["own"], true);
        assert_eq!(udp["name"], "avahi-browse");
        assert_eq!(f.state()["count"], 4);
    }

    #[test]
    fn unreadable_tables_fail_the_list() {
        let mut h = MgmtHarness::new();
        let mut f = started(&mut h);
        assert_eq!(
            call(&h, &mut f, "list", json!({})),
            Err(InvokeError::Failed(
                "The listening ports could not be read.".into()
            ))
        );
        // A machine without IPv6 has no tcp6 table: still a list.
        h.system
            .apply_mgmt(&json!({"op": "desk_sockets", "tcp": HEAD}), None)
            .unwrap();
        assert!(rows(&h, &mut f).is_empty());
        assert_eq!(f.state()["count"], 0);
    }

    #[test]
    fn kill_needs_confirmation() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        rows(&h, &mut f);
        for args in [
            json!({"pid": 4243, "start": 905, "inode": 777, "signal": "term"}),
            json!({"pid": 4243, "start": 905, "inode": 777, "signal": "term", "confirmed": false}),
        ] {
            assert!(matches!(
                call(&h, &mut f, "kill", args),
                Err(InvokeError::InvalidArgs(_))
            ));
        }
        assert!(matches!(
            call(
                &h,
                &mut f,
                "kill",
                json!({"pid": 4243, "start": 905, "inode": 777, "signal": "hup", "confirmed": true})
            ),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert!(calls(&h, "signal").is_empty());
        assert_eq!(f.state()["busy"], false);
    }

    #[test]
    fn kill_rechecks_identity_and_inode() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        rows(&h, &mut f);
        h.deliver(&mut f);
        let gone = || InvokeError::Failed("The port no longer belongs to this process.".into());
        // Another start: the pid was reused.
        assert_eq!(
            call(
                &h,
                &mut f,
                "kill",
                json!({"pid": 4243, "start": 906, "inode": 777, "signal": "term", "confirmed": true})
            ),
            Err(gone())
        );
        // The socket moved to another of the user's processes.
        h.system
            .apply_mgmt(
                &json!({"op": "desk_sockets", "tcp": format!("{HEAD}{}",
                    line("00000000:223D", "00000000:0000", "0A", MGMT_OWN_UID, 777)),
                    "own": {"777": [5000, 990, "node"]}}),
                None,
            )
            .unwrap();
        assert_eq!(
            call(
                &h,
                &mut f,
                "kill",
                json!({"pid": 4243, "start": 905, "inode": 777, "signal": "term", "confirmed": true})
            ),
            Err(gone())
        );
        assert!(calls(&h, "signal").is_empty(), "nothing was signalled");
        assert_eq!(f.state()["busy"], false);
        // The current holder can be stopped.
        let rev = f.state()["rev"].as_u64().unwrap();
        let s = call(
            &h,
            &mut f,
            "kill",
            json!({"pid": 5000, "start": 990, "inode": 777, "signal": "term", "confirmed": true}),
        )
        .unwrap();
        assert_eq!(s["busy"], true);
        assert_eq!(
            calls(&h, "signal"),
            [json!({"call": "signal", "pid": 5000, "start": 990, "sig": "TERM"})]
        );
        h.advance(POLL_MS);
        let out = h.deliver(&mut f);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "_killed");
        let s = f.state();
        assert_eq!(s["busy"], false);
        assert_eq!(s["rev"], rev + 1);
        assert_eq!(s["last"]["action"], "kill");
        assert_eq!(s["last"]["outcome"], "done");
        assert!(s["last"]["at"].as_f64().is_some());
        // The process went, and its port with it.
        assert!(self::tests::rows(&h, &mut f).is_empty());
    }

    #[test]
    fn force_kill_reports_done_at_once() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        rows(&h, &mut f);
        call(
            &h,
            &mut f,
            "kill",
            json!({"pid": 4243, "start": 905, "inode": 777, "signal": "kill", "confirmed": true}),
        )
        .unwrap();
        assert_eq!(calls(&h, "signal")[0]["sig"], "KILL");
        h.deliver(&mut f);
        assert_eq!(f.state()["last"]["outcome"], "done");
        assert_eq!(f.state()["busy"], false);
    }

    #[test]
    fn kill_other_users_port_is_refused() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        rows(&h, &mut f);
        let needed = || InvokeError::Failed("This process is needed for your session.".into());
        // Root's cups socket: no process of the user's holds it.
        for (pid, start, inode) in [(1, 1, 600), (2201, 50, 600), (4243, 905, 500)] {
            assert_eq!(
                call(
                    &h,
                    &mut f,
                    "kill",
                    json!({"pid": pid, "start": start, "inode": inode, "signal": "kill",
                            "confirmed": true})
                ),
                Err(needed()),
                "{pid} {inode}"
            );
        }
        // ubikitd's own port is protected (D28).
        h.system.apply_mgmt(&sockets_op(true), None).unwrap();
        assert_eq!(port(&rows(&h, &mut f), 9000, "tcp6")["own"], true);
        assert_eq!(
            call(
                &h,
                &mut f,
                "kill",
                json!({"pid": MGMT_OWN_PID, "start": 10, "inode": 900, "signal": "kill",
                        "confirmed": true})
            ),
            Err(needed())
        );
        assert!(calls(&h, "signal").is_empty());
    }

    #[test]
    fn stop_service_order_and_denial() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        rows(&h, &mut f);
        h.deliver(&mut f);
        assert!(matches!(
            call(&h, &mut f, "stop_service", json!({"unit": "cups.socket"})),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert!(h.desk.calls().is_empty());
        let s = call(
            &h,
            &mut f,
            "stop_service",
            json!({"unit": "cups.socket", "confirmed": true}),
        )
        .unwrap();
        assert_eq!(s["busy"], true);
        let rev = s["rev"].as_u64().unwrap();
        let out = h.deliver(&mut f);
        assert_eq!(out[0].0, "_unit");
        assert_eq!(
            calls(&h, "stop_unit"),
            [
                json!({"call": "stop_unit", "bus": "system", "unit": "cups.service", "interactive": true}),
                json!({"call": "stop_unit", "bus": "system", "unit": "cups.socket", "interactive": true}),
            ]
        );
        let s = f.state();
        assert_eq!(s["busy"], false);
        assert_eq!(s["rev"], rev + 1);
        assert_eq!(s["last"]["action"], "stop_service");
        assert_eq!(s["last"]["outcome"], "done");
        // The units are read again at the next list.
        rows(&h, &mut f);
        assert_eq!(h.deliver(&mut f)[0].0, "_sockets");
        h.desk
            .apply(&json!({"op": "desk_units", "stop_result": "auth-cancelled"}))
            .unwrap();
        call(
            &h,
            &mut f,
            "stop_service",
            json!({"unit": "cups.socket", "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        assert_eq!(
            calls(&h, "stop_unit"),
            [
                json!({"call": "stop_unit", "bus": "system", "unit": "cups.service", "interactive": true})
            ],
            "a denial ends the request"
        );
        let last = &f.state()["last"];
        assert_eq!(last["outcome"], "failed");
        assert_eq!(
            last["message"],
            "Authorization was not given; nothing changed."
        );
        h.desk
            .apply(&json!({"op": "desk_units", "stop_result": "failed"}))
            .unwrap();
        call(
            &h,
            &mut f,
            "stop_service",
            json!({"unit": "cups.socket", "confirmed": true}),
        )
        .unwrap();
        h.deliver(&mut f);
        assert_eq!(
            f.state()["last"]["message"],
            "Could not stop the service: failed"
        );
    }

    #[test]
    fn protected_unit_refused() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        rows(&h, &mut f);
        h.deliver(&mut f);
        assert_eq!(
            call(
                &h,
                &mut f,
                "stop_service",
                json!({"unit": "dbus.socket", "confirmed": true})
            ),
            Err(InvokeError::Failed("This service can't be stopped.".into()))
        );
        // Only the socket units read for the list can be stopped.
        assert!(matches!(
            call(
                &h,
                &mut f,
                "stop_service",
                json!({"unit": "ssh.service", "confirmed": true})
            ),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert!(calls(&h, "stop_unit").is_empty());
        assert_eq!(f.state()["busy"], false);
    }

    #[test]
    fn system_monitor_hidden_without_binary() {
        let mut h = MgmtHarness::new();
        h.desk
            .apply(&json!({"op": "desk_env", "system_monitor": false}))
            .unwrap();
        let mut f = started(&mut h);
        assert_eq!(f.state()["env"]["system_monitor"], false);
        assert_eq!(
            call(&h, &mut f, "open_system_monitor", json!({})),
            Err(InvokeError::Failed(
                "System Monitor is not installed.".into()
            ))
        );
        assert!(calls(&h, "spawn_app").is_empty());
        h.desk
            .apply(&json!({"op": "desk_env", "system_monitor": true}))
            .unwrap();
        for action in ["refresh_env", "retry"] {
            call(&h, &mut f, action, json!({})).unwrap();
            assert_eq!(h.deliver(&mut f)[0].0, "_env");
        }
        assert_eq!(f.state()["env"]["system_monitor"], true);
        call(&h, &mut f, "open_system_monitor", json!({})).unwrap();
        assert_eq!(
            calls(&h, "spawn_app"),
            [json!({"call": "spawn_app", "program": "gnome-system-monitor", "args": ["-p"]})]
        );
    }

    #[test]
    fn results_after_restart_are_dropped() {
        let mut h = MgmtHarness::new();
        fixture(&h);
        let mut f = started(&mut h);
        rows(&h, &mut f);
        h.deliver(&mut f);
        call(
            &h,
            &mut f,
            "kill",
            json!({"pid": 4243, "start": 905, "inode": 777, "signal": "kill", "confirmed": true}),
        )
        .unwrap();
        call(
            &h,
            &mut f,
            "stop_service",
            json!({"unit": "cups.socket", "confirmed": true}),
        )
        .unwrap();
        rows(&h, &mut f);
        h.spawner.run();
        block_on(f.stop());
        block_on(f.start(&h.ctx())).unwrap();
        let rev = f.state()["rev"].clone();
        let out: Vec<&str> = h.deliver(&mut f).iter().map(|(a, _)| *a).collect();
        assert!(
            out.contains(&"_killed") && out.contains(&"_unit"),
            "{out:?}"
        );
        let s = f.state();
        assert_eq!(s["busy"], false);
        assert_eq!(s["last"], Value::Null);
        assert_eq!(s["rev"], rev, "old results change nothing");
    }

    #[test]
    fn stopping_mid_grace_sends_nothing_later() {
        // Review Focus 3: a restart during the grace drops the KILL and the
        // result, and leaves nothing busy.
        let mut h = MgmtHarness::new();
        fixture(&h);
        h.system
            .apply_mgmt(
                &json!({"op": "desk_procs", "rows": [
                    {"pid": 4243, "start": 905, "uid": MGMT_OWN_UID, "comm": "python3"}],
                    "term_ignored": [4243]}),
                Some(&h.desk),
            )
            .unwrap();
        let mut f = started(&mut h);
        rows(&h, &mut f);
        h.deliver(&mut f);
        call(
            &h,
            &mut f,
            "kill",
            json!({"pid": 4243, "start": 905, "inode": 777, "signal": "term", "confirmed": true}),
        )
        .unwrap();
        assert_eq!(calls(&h, "signal").len(), 1);
        block_on(f.stop());
        assert_eq!(f.state()["busy"], false);
        block_on(f.start(&h.ctx())).unwrap();
        h.deliver(&mut f);
        h.advance(10_000);
        assert!(calls(&h, "signal").is_empty(), "no KILL after the restart");
        assert!(h.deliver(&mut f).is_empty(), "no late _killed");
        assert_eq!(f.state()["busy"], false);
        assert_eq!(f.state()["last"], Value::Null);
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
                json!({"token": 1, "action": "kill", "done": [], "gone": [], "failed": [], "escalated": []}),
            ),
            (
                "_unit",
                json!({"gen": 99, "token": 1, "unit": "cups.socket", "outcome": "done"}),
            ),
            (
                "_sockets",
                json!({"gen": 99, "units": [{"id": "x.socket", "listen": [], "triggers": []}]}),
            ),
            ("_env", json!({"gen": 99, "env": {"system_monitor": false}})),
        ] {
            call(&h, &mut f, action, args).unwrap();
        }
        let s = f.state();
        assert_eq!(s["rev"], rev);
        assert_eq!(s["last"], Value::Null);
        assert_eq!(s["env"]["system_monitor"], true);
    }
}

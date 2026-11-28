// SPDX-License-Identifier: GPL-3.0-or-later
//! The systemd managers through `org.freedesktop.systemd1` (§6.5, D29, D31):
//! the user manager on the session bus (every call `NO_AUTO_START`: a bus
//! without a user manager never starts one) and the system manager on the
//! system bus, opened at its first use. Only `StopUnit` on the system
//! manager carries ALLOW_INTERACTIVE_AUTHORIZATION, so systemd's own polkit
//! prompt does the authorization; reads need none. A stop waits for its
//! job's `JobRemoved` (subscribed before the call, at most `JOB_TIMEOUT`).
//! Each operation takes only its own unit types (D28a,
//! `procs_kill::unit_allowed`): `KillUnit` app scopes, a system stop
//! services and sockets (a socket only when none of its `Triggers` is
//! refused), a user stop or disable services; the D28 protected and the
//! refused units never. The client's name is checked before any call; then,
//! before the write, the loaded unit is looked up without authorization and
//! its `Id` and every one of its `Names` must pass too, so an alias
//! (`udev.service` → `systemd-udevd.service`) cannot reach a protected unit.
//! A unit that is not loaded is refused.
//! `watch_removed` subscribes asynchronously: a `UnitRemoved` sent before
//! its match rule is in place (one bus round trip) is missed, so a caller
//! that watches and then acts keeps its own fallback (§8.3: the processes
//! are gone). The user manager's `Subscribe` is held while any watcher
//! lives and released (`Unsubscribe`) with the last one.
// Tasks 12, 16 and 37 consume the port; the last of them removes this.
#![cfg_attr(not(test), allow(dead_code))] // used by Task 37

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::{select, Either};
use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use ubikit_core::procs_kill::{unit_allowed, unit_refused, UnitOp};
use zbus::proxy::{CacheProperties, MethodFlags};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Type};

use super::{SocketUnit, UnitBus, UnitError, Units, WatchHandle};

/// How long a stop waits for its job to end (§6.5).
pub const JOB_TIMEOUT: Duration = Duration::from_secs(30);

const DEST: &str = "org.freedesktop.systemd1";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// The error names systemd answers with when polkit refused, was cancelled
/// or could not ask (spec §20).
const DENIED: [&str; 2] = [
    "org.freedesktop.DBus.Error.AccessDenied",
    "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired",
];

/// systemd's unit types (`unit_type_from_string`).
const UNIT_TYPES: [&str; 11] = [
    "service",
    "socket",
    "target",
    "device",
    "mount",
    "automount",
    "swap",
    "timer",
    "path",
    "slice",
    "scope",
];

/// `ListUnitsByPatterns`' `a(ssssssouso)` row.
type ListRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    OwnedObjectPath,
    u32,
    String,
    OwnedObjectPath,
);

/// A systemd unit name: at most 255 bytes of `[A-Za-z0-9:_.\-@]`, a
/// non-empty prefix and a known unit type suffix.
fn valid_unit_name(unit: &str) -> bool {
    let Some((prefix, suffix)) = unit.rsplit_once('.') else {
        return false;
    };
    unit.len() <= 255
        && !prefix.is_empty()
        && !prefix.starts_with('.')
        && UNIT_TYPES.contains(&suffix)
        && unit
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":_.-@\\".contains(&b))
}

fn check_name(unit: &str) -> Result<(), String> {
    if valid_unit_name(unit) {
        Ok(())
    } else {
        Err(format!("{unit:?} is not a unit name"))
    }
}

/// A valid name of a unit type `op` may touch, and not a refused one.
fn check_target(op: UnitOp, unit: &str) -> Result<(), String> {
    check_name(unit)?;
    if !unit_allowed(op, unit) {
        return Err(format!("{unit} may not be changed"));
    }
    Ok(())
}

fn error_name(e: &zbus::Error) -> Option<String> {
    match e {
        zbus::Error::MethodError(name, _, _) => Some(name.as_str().to_string()),
        zbus::Error::FDO(e) => Some(zbus::DBusError::name(&**e).as_str().to_string()),
        _ => None,
    }
}

fn text(e: zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(_, Some(message), _) => message,
        other => other.to_string(),
    }
}

fn unit_error(e: zbus::Error) -> UnitError {
    match error_name(&e) {
        Some(name) if DENIED.contains(&name.as_str()) => UnitError::Denied,
        _ => UnitError::Failed(text(e)),
    }
}

async fn proxy(
    conn: &zbus::Connection,
    path: &str,
    interface: &str,
) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::proxy::Builder::<zbus::Proxy<'static>>::new(conn)
        .destination(DEST)?
        .path(path.to_string())?
        .interface(interface.to_string())?
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn manager(conn: &zbus::Connection) -> zbus::Result<zbus::Proxy<'static>> {
    proxy(conn, MANAGER_PATH, MANAGER).await
}

/// A call with `NO_AUTO_START`; `interactive` adds
/// ALLOW_INTERACTIVE_AUTHORIZATION (only StopUnit on the system manager,
/// where polkit may ask).
async fn call<B, R>(
    proxy: &zbus::Proxy<'_>,
    method: &str,
    interactive: bool,
    body: &B,
) -> zbus::Result<R>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: DeserializeOwned + Type,
{
    let flags = if interactive {
        MethodFlags::NoAutoStart | MethodFlags::AllowInteractiveAuth
    } else {
        MethodFlags::NoAutoStart.into()
    };
    proxy
        .call_with_flags::<_, B, R>(method, flags, body)
        .await?
        .ok_or_else(|| zbus::Error::Failure(format!("{method} gave no reply")))
}

/// A unit's property through `Properties.Get` (`NO_AUTO_START`).
async fn property<T>(
    conn: &zbus::Connection,
    path: &OwnedObjectPath,
    interface: &str,
    name: &str,
) -> zbus::Result<T>
where
    T: TryFrom<OwnedValue>,
    T::Error: Into<zbus::Error>,
{
    let props = proxy(conn, path.as_str(), PROPERTIES).await?;
    let value: OwnedValue = call(&props, "Get", false, &(interface, name)).await?;
    T::try_from(value).map_err(Into::into)
}

async fn list(
    conn: &zbus::Connection,
    states: &[&str],
    patterns: &[&str],
) -> zbus::Result<Vec<ListRow>> {
    let manager = manager(conn).await?;
    call(&manager, "ListUnitsByPatterns", false, &(states, patterns)).await
}

/// Calls `sink` with each `UnitRemoved` unit name of the user manager.
async fn removed_units(conn: zbus::Connection, sink: Rc<dyn Fn(String)>) -> zbus::Result<()> {
    let manager = manager(&conn).await?;
    let mut removed = manager.receive_signal("UnitRemoved").await?;
    while let Some(message) = removed.next().await {
        if let Ok((id, _)) = message.body().deserialize::<(String, OwnedObjectPath)>() {
            sink(id);
        }
    }
    Ok(())
}

/// `GetUnit(unit)`; `None` when it is not loaded.
async fn unit_path(manager: &zbus::Proxy<'_>, unit: &str) -> zbus::Result<Option<OwnedObjectPath>> {
    match call(manager, "GetUnit", false, &(unit,)).await {
        Ok(path) => Ok(Some(path)),
        Err(e) if error_name(&e).as_deref() == Some("org.freedesktop.systemd1.NoSuchUnit") => {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// The loaded unit `unit` names (it may be an alias), when its `Id` and
/// every one of its `Names` pass `unit_allowed` for each of `ops`, and a
/// socket only when none of its `Triggers` is refused (stopping a socket
/// stops what it triggers). A unit that is not loaded is refused: there is
/// nothing to stop, and its real names cannot be checked. Every read is
/// non-interactive; the name itself was checked before (`check_target`).
async fn resolve(
    manager: &zbus::Proxy<'_>,
    conn: &zbus::Connection,
    unit: &str,
    ops: &[UnitOp],
) -> Result<OwnedObjectPath, String> {
    const UNIT: &str = "org.freedesktop.systemd1.Unit";
    let path = unit_path(manager, unit)
        .await
        .map_err(text)?
        .ok_or_else(|| format!("Unit {unit} not loaded."))?;
    let id: String = property(conn, &path, UNIT, "Id").await.map_err(text)?;
    let names: Vec<String> = property(conn, &path, UNIT, "Names").await.map_err(text)?;
    for name in std::iter::once(&id).chain(&names) {
        if ops.iter().any(|op| !unit_allowed(*op, name)) {
            return Err(format!("{unit} is {name}, which may not be changed"));
        }
    }
    if id.ends_with(".socket") {
        let triggers: Vec<String> = property(conn, &path, UNIT, "Triggers")
            .await
            .map_err(text)?;
        if let Some(t) = triggers.iter().find(|t| unit_refused(t)) {
            return Err(format!("{unit} triggers {t}, which may not be stopped"));
        }
    }
    Ok(path)
}

/// `Subscribe` or `Unsubscribe` on the user manager, in the background.
fn spawn_subscription(conn: zbus::Connection, method: &'static str) {
    glib::spawn_future_local(async move {
        let sent = async {
            let manager = manager(&conn).await?;
            call::<_, ()>(&manager, method, false, &()).await
        };
        if let Err(e) = sent.await {
            tracing::debug!("systemd {method}: {e}");
        }
    });
}

/// The real `Units` port.
pub struct ZbusUnits {
    session: zbus::Connection,
    /// Opened at the first system manager call.
    system: RefCell<Option<zbus::Connection>>,
    job_timeout: Duration,
    /// Live `watch_removed` handles: the subscription follows 0 ↔ 1.
    watchers: Rc<Cell<usize>>,
}

impl ZbusUnits {
    /// The user manager on `session`; the system bus is opened lazily.
    pub fn new(session: zbus::Connection) -> Self {
        ZbusUnits {
            session,
            system: RefCell::new(None),
            job_timeout: JOB_TIMEOUT,
            watchers: Rc::new(Cell::new(0)),
        }
    }

    /// Both "buses" on one private bus (tests).
    #[cfg(test)]
    pub fn on_bus(address: &str, job_timeout: Duration) -> Self {
        let connect = || {
            futures_executor::block_on(
                zbus::connection::Builder::address(address)
                    .expect("a bus address")
                    .build(),
            )
            .expect("the private bus")
        };
        ZbusUnits {
            session: connect(),
            system: RefCell::new(Some(connect())),
            job_timeout,
            watchers: Rc::new(Cell::new(0)),
        }
    }

    async fn conn(&self, bus: UnitBus) -> zbus::Result<zbus::Connection> {
        if bus == UnitBus::User {
            return Ok(self.session.clone());
        }
        if let Some(conn) = self.system.borrow().clone() {
            return Ok(conn);
        }
        let conn = zbus::Connection::system().await?;
        Ok(self.system.borrow_mut().get_or_insert(conn).clone())
    }

    /// `StopUnit(unit, "replace")`, then the `result` of its job's
    /// `JobRemoved`.
    /// `also` are further operations the unit must allow (a disable).
    async fn stop(&self, bus: UnitBus, unit: &str, also: &[UnitOp]) -> Result<(), UnitError> {
        let mut ops = vec![match bus {
            UnitBus::System => UnitOp::StopSystem,
            UnitBus::User => UnitOp::StopUser,
        }];
        ops.extend_from_slice(also);
        for op in &ops {
            check_target(*op, unit).map_err(UnitError::Failed)?;
        }
        let failed = |e: zbus::Error| UnitError::Failed(text(e));
        let conn = self.conn(bus).await.map_err(failed)?;
        let manager = manager(&conn).await.map_err(failed)?;
        resolve(&manager, &conn, unit, &ops)
            .await
            .map_err(UnitError::Failed)?;
        // Before the call: the job may end before its reply arrives.
        let mut removed = manager.receive_signal("JobRemoved").await.map_err(failed)?;
        let job: OwnedObjectPath = call(
            &manager,
            "StopUnit",
            bus == UnitBus::System,
            &(unit, "replace"),
        )
        .await
        .map_err(unit_error)?;
        let result = async {
            while let Some(message) = removed.next().await {
                let body = message
                    .body()
                    .deserialize::<(u32, OwnedObjectPath, String, String)>();
                if let Ok((_, path, _, result)) = body {
                    if path == job {
                        return Some(result);
                    }
                }
            }
            None
        };
        let timeout = glib::timeout_future(self.job_timeout);
        futures_util::pin_mut!(result);
        match select(result, timeout).await {
            Either::Left((Some(result), _)) if result == "done" => Ok(()),
            Either::Left((Some(result), _)) => Err(UnitError::Failed(result)),
            Either::Left((None, _)) => Err(UnitError::Failed(
                "systemd left before the job ended".into(),
            )),
            Either::Right(_) => Err(UnitError::Failed("timeout".into())),
        }
    }
}

#[async_trait(?Send)]
impl Units for ZbusUnits {
    async fn kill_unit(&self, unit: &str, signal: i32) -> Result<(), String> {
        check_target(UnitOp::Kill, unit)?;
        let manager = manager(&self.session).await.map_err(text)?;
        resolve(&manager, &self.session, unit, &[UnitOp::Kill]).await?;
        call::<_, ()>(&manager, "KillUnit", false, &(unit, "all", signal))
            .await
            .map_err(text)
    }

    async fn stop_unit(&self, bus: UnitBus, unit: &str) -> Result<(), UnitError> {
        self.stop(bus, unit, &[]).await
    }

    async fn scopes(&self) -> Result<Vec<(String, String)>, String> {
        let rows = list(
            &self.session,
            &[],
            &["app-*.scope", "snap.*.scope", "vte-spawn-*.scope"],
        )
        .await
        .map_err(text)?;
        let mut scopes = Vec::with_capacity(rows.len());
        for row in rows {
            let (unit, path) = (row.0, row.6);
            // A scope that ended between the list and the read is skipped.
            match property::<String>(
                &self.session,
                &path,
                "org.freedesktop.systemd1.Scope",
                "ControlGroup",
            )
            .await
            {
                Ok(cgroup) => scopes.push((unit, cgroup)),
                Err(e) => tracing::debug!("cannot read a scope's control group: {e}"),
            }
        }
        Ok(scopes)
    }

    async fn active_state(&self, bus: UnitBus, unit: &str) -> Result<Option<String>, String> {
        check_name(unit)?;
        let conn = self.conn(bus).await.map_err(text)?;
        let manager = manager(&conn).await.map_err(text)?;
        let Some(path) = unit_path(&manager, unit).await.map_err(text)? else {
            return Ok(None);
        };
        property::<String>(&conn, &path, "org.freedesktop.systemd1.Unit", "ActiveState")
            .await
            .map(Some)
            .map_err(text)
    }

    async fn system_sockets(&self) -> Result<Vec<SocketUnit>, String> {
        let conn = self.conn(UnitBus::System).await.map_err(text)?;
        let rows = list(&conn, &["active"], &["*.socket"])
            .await
            .map_err(text)?;
        let mut sockets = Vec::with_capacity(rows.len());
        for row in rows {
            let (id, path) = (row.0, row.6);
            let listen = property::<Vec<(String, String)>>(
                &conn,
                &path,
                "org.freedesktop.systemd1.Socket",
                "Listen",
            );
            let triggers =
                property::<Vec<String>>(&conn, &path, "org.freedesktop.systemd1.Unit", "Triggers");
            match (listen.await, triggers.await) {
                (Ok(listen), Ok(triggers)) => sockets.push(SocketUnit {
                    id,
                    listen,
                    triggers,
                }),
                (Err(e), _) | (_, Err(e)) => {
                    tracing::debug!("cannot read a socket unit: {e}")
                }
            }
        }
        Ok(sockets)
    }

    async fn disable_user_unit(&self, unit: &str) -> Result<(), String> {
        self.stop(UnitBus::User, unit, &[UnitOp::DisableUser])
            .await
            .map_err(|e| match e {
                UnitError::Denied => "authorization was refused".to_string(),
                UnitError::Failed(text) => text,
            })?;
        let manager = manager(&self.session).await.map_err(text)?;
        call::<_, Vec<(String, String, String)>>(
            &manager,
            "DisableUnitFiles",
            false,
            &(&[unit][..], false),
        )
        .await
        .map_err(text)?;
        call::<_, ()>(&manager, "Reload", false, &())
            .await
            .map_err(text)
    }

    fn watch_removed(&self, sink: Rc<dyn Fn(String)>) -> WatchHandle {
        let session = self.session.clone();
        let task = glib::spawn_future_local(async move {
            if let Err(e) = removed_units(session, sink).await {
                tracing::debug!("cannot watch the user manager's units: {e}");
            }
        });
        // systemd sends unit signals to subscribed clients only, and the
        // subscription belongs to the shared connection: the first watcher
        // takes it, the last one gives it back.
        let watchers = self.watchers.clone();
        watchers.set(watchers.get() + 1);
        if watchers.get() == 1 {
            spawn_subscription(self.session.clone(), "Subscribe");
        }
        let session = self.session.clone();
        WatchHandle::new(move || {
            task.abort();
            watchers.set(watchers.get() - 1);
            if watchers.get() == 0 {
                spawn_subscription(session, "Unsubscribe");
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex};

    use zbus::message::{Flags, Header};
    use zbus::object_server::SignalEmitter;
    use zbus::zvariant::{ObjectPath, OwnedObjectPath};

    use crate::desktop::packagekit::tests::private_bus;
    use crate::desktop::UnitBus;

    const NAME: &str = "org.freedesktop.systemd1";
    const PATH: &str = "/org/freedesktop/systemd1";

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);

    impl Log {
        fn push(&self, line: String) {
            self.0.lock().unwrap().push(line);
        }

        fn lines(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    /// The header flags a call carried, as the log shows them.
    fn flag_text(header: &Header<'_>) -> String {
        let flags = header.primary().flags();
        let mut words = Vec::new();
        if flags.contains(Flags::NoAutoStart) {
            words.push("no-auto-start");
        }
        if flags.contains(Flags::AllowInteractiveAuth) {
            words.push("interactive");
        }
        format!("[{}]", words.join(","))
    }

    /// One unit the fake manager lists.
    #[derive(Clone)]
    struct Row {
        name: &'static str,
        active: &'static str,
    }

    /// The fake's alias symlinks, as on Ubuntu 24.04.
    fn aliases(name: &str) -> &'static [&'static str] {
        match name {
            "systemd-udevd.service" => &["udev.service"],
            "getty@tty3.service" => &["autovt@tty3.service"],
            _ => &[],
        }
    }

    impl Row {
        fn path(&self) -> OwnedObjectPath {
            let escaped: String = self
                .name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            OwnedObjectPath::try_from(format!("{PATH}/unit/{escaped}")).unwrap()
        }
    }

    type ListRow = (
        String,
        String,
        String,
        String,
        String,
        String,
        OwnedObjectPath,
        u32,
        String,
        OwnedObjectPath,
    );

    /// `*` matches any run of characters (one per pattern, as in the tests).
    fn glob(pattern: &str, name: &str) -> bool {
        match pattern.split_once('*') {
            Some((head, tail)) => {
                name.len() >= head.len() + tail.len()
                    && name.starts_with(head)
                    && name.ends_with(tail)
            }
            None => pattern == name,
        }
    }

    #[derive(zbus::DBusError, Debug)]
    #[zbus(prefix = "org.freedesktop.systemd1")]
    enum SdError {
        #[zbus(error)]
        ZBus(zbus::Error),
        NoSuchUnit(String),
    }

    /// A fake `org.freedesktop.systemd1.Manager` that logs every call with
    /// its header flags. `job_result` is the `JobRemoved` result a StopUnit
    /// job ends with (`None`: the job never ends); `deny` is the error name
    /// StopUnit fails with.
    struct FakeManager {
        log: Log,
        rows: Vec<Row>,
        job_result: Option<&'static str>,
        deny: Option<&'static str>,
        next_job: u32,
    }

    #[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
    impl FakeManager {
        fn kill_unit(
            &self,
            #[zbus(header)] header: Header<'_>,
            name: String,
            whom: String,
            signal: i32,
        ) {
            self.log.push(format!(
                "KillUnit {name} {whom} {signal} {}",
                flag_text(&header)
            ));
        }

        async fn stop_unit(
            &mut self,
            #[zbus(header)] header: Header<'_>,
            #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
            name: String,
            mode: String,
        ) -> zbus::fdo::Result<OwnedObjectPath> {
            self.log
                .push(format!("StopUnit {name} {mode} {}", flag_text(&header)));
            match self.deny {
                Some("org.freedesktop.DBus.Error.AccessDenied") => {
                    return Err(zbus::fdo::Error::AccessDenied("Access denied".into()));
                }
                Some(_) => {
                    return Err(zbus::fdo::Error::InteractiveAuthorizationRequired(
                        "Interactive authentication required.".into(),
                    ));
                }
                None => {}
            }
            self.next_job += 1;
            let id = self.next_job;
            let job = OwnedObjectPath::try_from(format!("{PATH}/job/{id}")).unwrap();
            // Another client's job ends first: only this call's job counts.
            let other = ObjectPath::try_from(format!("{PATH}/job/9{id}")).unwrap();
            Self::job_removed(&emitter, 900 + id, other, "other.service", "failed").await?;
            if let Some(result) = self.job_result {
                Self::job_removed(&emitter, id, job.as_ref(), &name, result).await?;
            }
            Ok(job)
        }

        fn list_units_by_patterns(
            &self,
            #[zbus(header)] header: Header<'_>,
            states: Vec<String>,
            patterns: Vec<String>,
        ) -> Vec<ListRow> {
            self.log.push(format!(
                "ListUnitsByPatterns [{}] [{}] {}",
                states.join(","),
                patterns.join(","),
                flag_text(&header)
            ));
            let none = OwnedObjectPath::try_from("/").unwrap();
            self.rows
                .iter()
                .filter(|r| states.is_empty() || states.iter().any(|s| s == r.active))
                .filter(|r| patterns.iter().any(|p| glob(p, r.name)))
                .map(|r| {
                    (
                        r.name.to_string(),
                        String::new(),
                        "loaded".to_string(),
                        r.active.to_string(),
                        "running".to_string(),
                        String::new(),
                        r.path(),
                        0,
                        String::new(),
                        none.clone(),
                    )
                })
                .collect()
        }

        fn get_unit(
            &self,
            #[zbus(header)] header: Header<'_>,
            name: String,
        ) -> Result<OwnedObjectPath, SdError> {
            self.log
                .push(format!("GetUnit {name} {}", flag_text(&header)));
            self.rows
                .iter()
                .find(|r| r.name == name || aliases(r.name).contains(&name.as_str()))
                .map(Row::path)
                .ok_or_else(|| SdError::NoSuchUnit(format!("Unit {name} not loaded.")))
        }

        fn disable_unit_files(
            &self,
            #[zbus(header)] header: Header<'_>,
            files: Vec<String>,
            runtime: bool,
        ) -> Vec<(String, String, String)> {
            self.log.push(format!(
                "DisableUnitFiles [{}] {runtime} {}",
                files.join(","),
                flag_text(&header)
            ));
            Vec::new()
        }

        fn reload(&self, #[zbus(header)] header: Header<'_>) {
            self.log.push(format!("Reload {}", flag_text(&header)));
        }

        fn subscribe(&self, #[zbus(header)] header: Header<'_>) {
            self.log.push(format!("Subscribe {}", flag_text(&header)));
        }

        fn unsubscribe(&self, #[zbus(header)] header: Header<'_>) {
            self.log.push(format!("Unsubscribe {}", flag_text(&header)));
        }

        #[zbus(signal)]
        async fn job_removed(
            emitter: &SignalEmitter<'_>,
            id: u32,
            job: ObjectPath<'_>,
            unit: &str,
            result: &str,
        ) -> zbus::Result<()>;

        #[zbus(signal)]
        async fn unit_removed(
            emitter: &SignalEmitter<'_>,
            id: &str,
            unit: ObjectPath<'_>,
        ) -> zbus::Result<()>;
    }

    struct FakeUnit {
        id: String,
        active: String,
        triggers: Vec<String>,
    }

    #[zbus::interface(name = "org.freedesktop.systemd1.Unit")]
    impl FakeUnit {
        #[zbus(property)]
        fn id(&self) -> String {
            self.id.clone()
        }

        /// The Id and every alias.
        #[zbus(property)]
        fn names(&self) -> Vec<String> {
            let mut names = vec![self.id.clone()];
            names.extend(aliases(&self.id).iter().map(|a| a.to_string()));
            names
        }

        #[zbus(property)]
        fn active_state(&self) -> String {
            self.active.clone()
        }

        #[zbus(property)]
        fn triggers(&self) -> Vec<String> {
            self.triggers.clone()
        }
    }

    struct FakeScope {
        cgroup: String,
    }

    #[zbus::interface(name = "org.freedesktop.systemd1.Scope")]
    impl FakeScope {
        #[zbus(property)]
        fn control_group(&self) -> String {
            self.cgroup.clone()
        }
    }

    struct FakeSocket {
        listen: Vec<(String, String)>,
    }

    #[zbus::interface(name = "org.freedesktop.systemd1.Socket")]
    impl FakeSocket {
        #[zbus(property)]
        fn listen(&self) -> Vec<(String, String)> {
            self.listen.clone()
        }
    }

    const SCOPES: [(&str, &str); 3] = [
        (
            "app-gnome-org.gnome.Terminal-4321.scope",
            "/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-org.gnome.Terminal-4321.scope",
        ),
        (
            "snap.firefox.firefox-1234.scope",
            "/user.slice/user-1000.slice/user@1000.service/app.slice/snap.firefox.firefox-1234.scope",
        ),
        // A Terminal tab: a scope of its own in the app's slice (R§10.7).
        (
            "vte-spawn-1b2c3d4e-0000-1111-2222-333344445555.scope",
            "/user.slice/user-1000.slice/user@1000.service/app.slice/app-org.gnome.Terminal.slice/vte-spawn-1b2c3d4e-0000-1111-2222-333344445555.scope",
        ),
    ];

    struct Setup {
        job_result: Option<&'static str>,
        deny: Option<&'static str>,
    }

    const DONE: Setup = Setup {
        job_result: Some("done"),
        deny: None,
    };

    /// The fake manager with two app scopes, an unrelated service, an
    /// active `cups.socket` and an inactive `avahi-daemon.socket`.
    fn serve(address: &str, setup: Setup) -> (zbus::blocking::Connection, Log) {
        let log = Log::default();
        let rows = vec![
            Row {
                name: SCOPES[0].0,
                active: "active",
            },
            Row {
                name: SCOPES[1].0,
                active: "active",
            },
            Row {
                name: SCOPES[2].0,
                active: "active",
            },
            Row {
                name: "pipewire.service",
                active: "active",
            },
            Row {
                name: "cups.socket",
                active: "active",
            },
            Row {
                name: "avahi-daemon.socket",
                active: "inactive",
            },
            Row {
                name: "helper.socket",
                active: "inactive",
            },
            Row {
                name: "cups.service",
                active: "active",
            },
            Row {
                name: "orphan.service",
                active: "active",
            },
            Row {
                name: "postgresql@16-main.service",
                active: "active",
            },
            Row {
                name: "systemd-udevd.service",
                active: "active",
            },
            Row {
                name: "getty@tty3.service",
                active: "active",
            },
        ];
        let manager = FakeManager {
            log: log.clone(),
            rows: rows.clone(),
            job_result: setup.job_result,
            deny: setup.deny,
            next_job: 0,
        };
        let mut builder = zbus::blocking::connection::Builder::address(address)
            .unwrap()
            .name(NAME)
            .unwrap()
            .serve_at(PATH, manager)
            .unwrap();
        for row in &rows {
            let triggers = match row.name {
                "cups.socket" => vec!["cups.service".to_string()],
                "helper.socket" => vec!["dbus.service".to_string()],
                _ => Vec::new(),
            };
            builder = builder
                .serve_at(
                    row.path(),
                    FakeUnit {
                        id: row.name.to_string(),
                        active: row.active.to_string(),
                        triggers,
                    },
                )
                .unwrap();
        }
        for (name, cgroup) in SCOPES {
            let path = Row {
                name,
                active: "active",
            }
            .path();
            builder = builder
                .serve_at(
                    path,
                    FakeScope {
                        cgroup: cgroup.to_string(),
                    },
                )
                .unwrap();
        }
        let cups = Row {
            name: "cups.socket",
            active: "active",
        }
        .path();
        builder = builder
            .serve_at(
                cups,
                FakeSocket {
                    listen: vec![
                        ("ListenStream".into(), "/run/cups/cups.sock".into()),
                        ("ListenStream".into(), "0.0.0.0:631".into()),
                    ],
                },
            )
            .unwrap();
        (builder.build().unwrap(), log)
    }

    /// Runs `f` on a fresh GLib context (the job timeout is a GLib timer).
    fn run<T>(f: impl std::future::Future<Output = T>) -> T {
        glib::MainContext::new().block_on(f)
    }

    fn units(address: &str) -> ZbusUnits {
        ZbusUnits::on_bus(address, Duration::from_secs(5))
    }

    #[test]
    fn kill_unit_targets_all_with_the_signal() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        run(units.kill_unit(SCOPES[0].0, 15)).unwrap();
        run(units.kill_unit(SCOPES[0].0, 9)).unwrap();
        assert_eq!(
            log.lines(),
            [
                format!("GetUnit {} [no-auto-start]", SCOPES[0].0),
                format!("KillUnit {} all 15 [no-auto-start]", SCOPES[0].0),
                format!("GetUnit {} [no-auto-start]", SCOPES[0].0),
                format!("KillUnit {} all 9 [no-auto-start]", SCOPES[0].0),
            ]
        );
    }

    #[test]
    fn stop_on_system_allows_interactive_auth() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        assert_eq!(
            run(units.stop_unit(UnitBus::System, "cups.service")),
            Ok(())
        );
        assert_eq!(
            run(units.stop_unit(UnitBus::User, "pipewire.service")),
            Ok(())
        );
        assert_eq!(
            log.lines(),
            [
                "GetUnit cups.service [no-auto-start]",
                "StopUnit cups.service replace [no-auto-start,interactive]",
                "GetUnit pipewire.service [no-auto-start]",
                "StopUnit pipewire.service replace [no-auto-start]",
            ]
        );
    }

    #[test]
    fn stop_waits_for_job_removed() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_done, _) = serve(&bus.1, DONE);
        assert_eq!(
            run(units(&bus.1).stop_unit(UnitBus::System, "cups.service")),
            Ok(())
        );
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let failing = Setup {
            job_result: Some("failed"),
            deny: None,
        };
        let (_failed, _) = serve(&bus.1, failing);
        assert_eq!(
            run(units(&bus.1).stop_unit(UnitBus::System, "cups.service")),
            Err(UnitError::Failed("failed".into()))
        );
    }

    #[test]
    fn access_denied_is_denied() {
        for name in [
            "org.freedesktop.DBus.Error.AccessDenied",
            "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired",
        ] {
            let Some(bus) = private_bus() else {
                return eprintln!("skipped: dbus-daemon not found");
            };
            let setup = Setup {
                job_result: Some("done"),
                deny: Some(name),
            };
            let (_server, _) = serve(&bus.1, setup);
            assert_eq!(
                run(units(&bus.1).stop_unit(UnitBus::System, "cups.service")),
                Err(UnitError::Denied),
                "{name}"
            );
        }
    }

    #[test]
    fn job_timeout_fails() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let never = Setup {
            job_result: None,
            deny: None,
        };
        let (_server, _) = serve(&bus.1, never);
        let units = ZbusUnits::on_bus(&bus.1, Duration::from_millis(200));
        let started = std::time::Instant::now();
        assert_eq!(
            run(units.stop_unit(UnitBus::System, "cups.service")),
            Err(UnitError::Failed("timeout".into()))
        );
        assert!(started.elapsed() >= Duration::from_millis(200));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn system_sockets_read_listen_and_triggers() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        assert_eq!(
            run(units(&bus.1).system_sockets()),
            Ok(vec![SocketUnit {
                id: "cups.socket".into(),
                listen: vec![
                    ("ListenStream".into(), "/run/cups/cups.sock".into()),
                    ("ListenStream".into(), "0.0.0.0:631".into()),
                ],
                triggers: vec!["cups.service".into()],
            }])
        );
        assert_eq!(
            log.lines(),
            ["ListUnitsByPatterns [active] [*.socket] [no-auto-start]"]
        );
    }

    #[test]
    fn disable_user_unit_order() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        run(units(&bus.1).disable_user_unit("orphan.service")).unwrap();
        assert_eq!(
            log.lines(),
            [
                "GetUnit orphan.service [no-auto-start]",
                "StopUnit orphan.service replace [no-auto-start]",
                "DisableUnitFiles [orphan.service] false [no-auto-start]",
                "Reload [no-auto-start]",
            ]
        );
    }

    #[test]
    fn scopes_return_control_groups() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        let want: Vec<(String, String)> = SCOPES
            .iter()
            .map(|(u, c)| (u.to_string(), c.to_string()))
            .collect();
        assert_eq!(run(units(&bus.1).scopes()), Ok(want));
        assert_eq!(
            log.lines(),
            ["ListUnitsByPatterns [] [app-*.scope,snap.*.scope,vte-spawn-*.scope] [no-auto-start]"]
        );
    }

    #[test]
    fn active_state_reads_loaded_units() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, _) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        assert_eq!(
            run(units.active_state(UnitBus::System, "avahi-daemon.socket")),
            Ok(Some("inactive".into()))
        );
        assert_eq!(
            run(units.active_state(UnitBus::User, "missing.service")),
            Ok(None)
        );
    }

    #[test]
    fn watch_removed_reports_unit_names() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (server, log) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        let other = Rc::new(RefCell::new(Vec::new()));
        let other_sink = other.clone();
        run(async {
            let handle = units.watch_removed(Rc::new(move |u| sink.borrow_mut().push(u)));
            let second = units.watch_removed(Rc::new(move |u| other_sink.borrow_mut().push(u)));
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !log.lines().iter().any(|l| l.starts_with("Subscribe"))
                && std::time::Instant::now() < deadline
            {
                glib::timeout_future(Duration::from_millis(10)).await;
            }
            // Both watchers' match rules are in place after one round trip.
            glib::timeout_future(Duration::from_millis(100)).await;
            let iface = server
                .object_server()
                .interface::<_, FakeManager>(PATH)
                .unwrap();
            let path = ObjectPath::try_from(format!("{PATH}/unit/x")).unwrap();
            FakeManager::unit_removed(iface.signal_emitter(), SCOPES[0].0, path)
                .await
                .unwrap();
            while (seen.borrow().is_empty() || other.borrow().is_empty())
                && std::time::Instant::now() < deadline
            {
                glib::timeout_future(Duration::from_millis(10)).await;
            }
            // One subscription for the connection; the last drop ends it.
            drop(handle);
            glib::timeout_future(Duration::from_millis(100)).await;
            assert_eq!(log.lines(), ["Subscribe [no-auto-start]"]);
            drop(second);
            while log.lines().len() < 2 && std::time::Instant::now() < deadline {
                glib::timeout_future(Duration::from_millis(10)).await;
            }
        });
        assert_eq!(*seen.borrow(), [SCOPES[0].0.to_string()]);
        assert_eq!(*other.borrow(), [SCOPES[0].0.to_string()]);
        assert_eq!(
            log.lines(),
            ["Subscribe [no-auto-start]", "Unsubscribe [no-auto-start]"]
        );
    }

    #[test]
    fn invalid_and_protected_units_are_refused_before_any_call() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        for unit in [
            "",
            "cups",
            "../cups.service",
            "a b.service",
            "cups.service\n",
        ] {
            assert!(
                run(units.stop_unit(UnitBus::System, unit)).is_err(),
                "{unit:?}"
            );
            assert!(run(units.kill_unit(unit, 15)).is_err(), "{unit:?}");
            assert!(
                run(units.active_state(UnitBus::User, unit)).is_err(),
                "{unit:?}"
            );
            assert!(
                run(units.active_state(UnitBus::System, unit)).is_err(),
                "{unit:?}"
            );
            assert!(run(units.disable_user_unit(unit)).is_err(), "{unit:?}");
        }
        for unit in [
            "dbus.service",
            "systemd-logind.service",
            "gdm.service",
            "user@1000.service",
            "ubikitd.service",
        ] {
            assert!(matches!(
                run(units.stop_unit(UnitBus::System, unit)),
                Err(UnitError::Failed(_))
            ));
            assert!(matches!(
                run(units.stop_unit(UnitBus::User, unit)),
                Err(UnitError::Failed(_))
            ));
            assert!(run(units.kill_unit(unit, 9)).is_err());
            assert!(run(units.disable_user_unit(unit)).is_err());
        }
        assert!(log.lines().is_empty(), "{:?}", log.lines());
    }

    #[test]
    fn kill_refuses_everything_but_app_scopes() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        for unit in [
            "org.gnome.Shell@wayland.service",
            "app.slice",
            "session.slice",
            "session-2.scope",
            "init.scope",
            "pipewire.service",
            "gnome-session-manager@ubuntu.service",
            "default.target",
        ] {
            assert!(run(units.kill_unit(unit, 15)).is_err(), "{unit}");
        }
        assert!(log.lines().is_empty(), "{:?}", log.lines());
        run(units.kill_unit(SCOPES[1].0, 15)).unwrap();
        // A Terminal tab goes with its app (D29).
        run(units.kill_unit(SCOPES[2].0, 15)).unwrap();
        assert_eq!(
            log.lines(),
            [
                format!("GetUnit {} [no-auto-start]", SCOPES[1].0),
                format!("KillUnit {} all 15 [no-auto-start]", SCOPES[1].0),
                format!("GetUnit {} [no-auto-start]", SCOPES[2].0),
                format!("KillUnit {} all 15 [no-auto-start]", SCOPES[2].0),
            ]
        );
    }

    #[test]
    fn system_stop_takes_services_and_sockets_only() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        for unit in [
            "dbus.socket",
            "systemd-journald.socket",
            "session-2.scope",
            "user.slice",
            "user-1000.slice",
            "graphical.target",
            "multi-user.target",
            "-.mount",
            "dev-sda.device",
            "swapfile.swap",
            "init.scope",
            "polkit.socket",
            "cups.timer",
        ] {
            assert!(
                matches!(
                    run(units.stop_unit(UnitBus::System, unit)),
                    Err(UnitError::Failed(_))
                ),
                "{unit}"
            );
        }
        assert!(log.lines().is_empty(), "{:?}", log.lines());
        // A template instance is a service; a socket's triggers are read
        // (never interactively) before it is stopped.
        assert_eq!(
            run(units.stop_unit(UnitBus::System, "postgresql@16-main.service")),
            Ok(())
        );
        assert_eq!(run(units.stop_unit(UnitBus::System, "cups.socket")), Ok(()));
        assert_eq!(
            log.lines(),
            [
                "GetUnit postgresql@16-main.service [no-auto-start]",
                "StopUnit postgresql@16-main.service replace [no-auto-start,interactive]",
                "GetUnit cups.socket [no-auto-start]",
                "StopUnit cups.socket replace [no-auto-start,interactive]",
            ]
        );
    }

    #[test]
    fn socket_triggering_a_protected_unit_is_refused() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        assert!(matches!(
            run(units.stop_unit(UnitBus::System, "helper.socket")),
            Err(UnitError::Failed(_))
        ));
        // Not loaded: its triggers cannot be checked, so it is not stopped.
        assert!(matches!(
            run(units.stop_unit(UnitBus::System, "missing.socket")),
            Err(UnitError::Failed(_))
        ));
        assert_eq!(
            log.lines(),
            [
                "GetUnit helper.socket [no-auto-start]",
                "GetUnit missing.socket [no-auto-start]",
            ]
        );
    }

    #[test]
    fn user_stop_and_disable_take_services_only() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        for unit in [
            "orphan.socket",
            SCOPES[0].0,
            "app.slice",
            "org.gnome.Shell@wayland.service",
            "gnome-session-manager@ubuntu.service",
            "default.target",
        ] {
            assert!(
                matches!(
                    run(units.stop_unit(UnitBus::User, unit)),
                    Err(UnitError::Failed(_))
                ),
                "{unit}"
            );
            assert!(run(units.disable_user_unit(unit)).is_err(), "{unit}");
        }
        assert!(log.lines().is_empty(), "{:?}", log.lines());
    }

    #[test]
    fn aliases_of_protected_units_and_unloaded_units_are_refused() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, DONE);
        let units = units(&bus.1);
        // udev.service → systemd-udevd.service, autovt@tty3 → getty@tty3.
        for unit in ["udev.service", "autovt@tty3.service", "missing.service"] {
            assert!(
                matches!(
                    run(units.stop_unit(UnitBus::System, unit)),
                    Err(UnitError::Failed(_))
                ),
                "{unit}"
            );
            assert!(run(units.disable_user_unit(unit)).is_err(), "{unit}");
        }
        assert!(run(units.kill_unit("app-gone-1.scope", 15)).is_err());
        let lookups: Vec<String> = ["udev.service", "autovt@tty3.service", "missing.service"]
            .iter()
            .flat_map(|u| vec![format!("GetUnit {u} [no-auto-start]"); 2])
            .chain(["GetUnit app-gone-1.scope [no-auto-start]".to_string()])
            .collect();
        assert_eq!(log.lines(), lookups);
    }
}

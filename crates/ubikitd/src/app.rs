// SPDX-License-Identifier: GPL-3.0-or-later
//! Service setup and the main-thread message loop that owns the runtime.

use std::cell::Cell;
use std::rc::Rc;

use futures_channel::oneshot;
use serde_json::Value;
use ubikit_core::runtime::{Event, Runtime, RuntimeError};

use crate::api::{self, Api};
use crate::features;
use crate::gio_backend::GioBackend;
use crate::launcher;

pub type Reply<T> = oneshot::Sender<Result<T, RuntimeError>>;
/// The answer to `Restart`/`Quit`: `Err` holds the translated reason it was given up.
pub type QuitReply = oneshot::Sender<Result<(), String>>;

pub enum Call {
    GetCatalog(Reply<String>),
    SetInstalled {
        id: String,
        installed: bool,
        reply: Reply<()>,
    },
    ApplyPreset {
        id: String,
        reply: Reply<()>,
    },
    Invoke {
        feature: String,
        action: String,
        args: Value,
        reply: Reply<String>,
    },
    GetState {
        feature: String,
        reply: Reply<String>,
    },
    Export(Reply<String>),
    Import {
        text: String,
        reply: Reply<String>,
    },
}

pub enum TestingCall {
    Apply {
        ops: String,
        reply: oneshot::Sender<Result<String, String>>,
    },
    Calls(oneshot::Sender<String>),
}

pub enum Msg {
    Call(Call),
    /// Drives the fake audio backend, the fake system sources and/or the fake
    /// desktop ports (only with UBIKIT_AUDIO_BACKEND=fake,
    /// UBIKIT_SYSTEM_SOURCE=fake or UBIKIT_DESKTOP_FAKE=1).
    Testing(TestingCall),
    SettingsChanged,
    /// Sent by a feature's own timers back to itself.
    Internal {
        feature: &'static str,
        action: &'static str,
        args: Value,
    },
    Shutdown,
    /// `Restart` (spec §27): quit the apps, then leave for systemd to restart.
    Restart(QuitReply),
    /// `Quit` (spec §28): quit the apps, then have systemd stop the unit.
    Quit(QuitReply),
    /// The apps quit (`Ok`: the service now leaves) or one did not (`Err`:
    /// given up, the service runs on); every waiting caller gets it.
    QuitDone(Result<(), String>),
}

const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

pub async fn run(main_loop: glib::MainLoop, exit_code: Rc<Cell<u8>>) {
    if let Err(e) = serve().await {
        tracing::error!("ubikitd stopped: {e:#}");
        exit_code.set(1);
    }
    main_loop.quit();
}

async fn serve() -> anyhow::Result<()> {
    let (tx, rx) = async_channel::unbounded::<Msg>();
    let settings_tx = tx.clone();
    let backend = GioBackend::new(move || {
        let _ = settings_tx.try_send(Msg::SettingsChanged);
    })
    .map_err(anyhow::Error::msg)?;
    let conn = zbus::connection::Builder::session()?
        .name(api::BUS_NAME)?
        .serve_at(api::OBJECT_PATH, Api::new(tx.clone()))?
        .build()
        .await?;
    tracing::info!("serving {} on the session bus", api::BUS_NAME);

    let built = features::all(&conn, &tx);
    let fake = built.fake.clone();
    let system_fake = built.system_fake.clone();
    let monitor = built.monitor.clone();
    let desktop_fake = built.desktop_fake.clone();
    if fake.is_some() || system_fake.is_some() || desktop_fake.is_some() {
        conn.object_server()
            .at(
                crate::testing::PATH,
                crate::testing::Testing::new(tx.clone()),
            )
            .await?;
    }
    let mut runtime = Runtime::new(backend, built.features);
    emit(&conn, runtime.reconcile().await).await;
    launcher::maybe_start_wizard(runtime.backend());
    for signum in [SIGINT, SIGTERM] {
        let tx = tx.clone();
        glib_unix::unix_signal_add_local(signum, move || {
            let _ = tx.try_send(Msg::Shutdown);
            glib::ControlFlow::Break
        });
    }

    let apps = built.apps.clone();
    let unit = built.unit.clone();
    let quitting = built.quitting.clone();
    // A second Restart or Quit while one is under way waits for its result.
    let mut waiters = QuitWaiters::default();
    while let Ok(msg) = rx.recv().await {
        match msg {
            Msg::Restart(reply) => {
                if waiters.join(reply) {
                    tracing::info!("restarting");
                    glib::spawn_future_local(restart(apps.clone(), tx.clone()));
                }
            }
            Msg::Quit(reply) => {
                if waiters.join(reply) {
                    tracing::info!("quitting");
                    glib::spawn_future_local(quit(
                        apps.clone(),
                        unit.clone(),
                        quitting.clone(),
                        tx.clone(),
                    ));
                }
            }
            Msg::QuitDone(result) => waiters.done(result),
            Msg::Call(call) => handle_call(&mut runtime, &conn, call).await,
            Msg::Testing(call) => handle_testing(
                fake.as_deref(),
                system_fake.as_deref(),
                desktop_fake.as_deref(),
                &monitor,
                call,
            ),
            Msg::SettingsChanged => {
                let events = runtime.settings_changed().await;
                emit(&conn, events).await;
            }
            Msg::Internal {
                feature,
                action,
                args,
            } => match runtime.invoke(feature, action, args).await {
                Ok((_, events)) => emit(&conn, events).await,
                Err(e) => tracing::debug!("{feature}/{action} ignored: {e}"),
            },
            Msg::Shutdown => {
                tracing::info!("shutting down");
                let events = runtime.stop_all().await;
                emit(&conn, events).await;
                gio::Settings::sync();
                break;
            }
        }
    }
    Ok(())
}

/// Asks the scratchpad and the shelf to quit (each saves first and keeps
/// talking to this service meanwhile), then shuts the service down. It exits
/// with status 0 and `Restart=always` brings it back (spec §27); the apps
/// start again, in the new language, the next time they are needed. An app
/// that does not quit (the scratchpad holds notes disk lacks) gives it up.
pub async fn restart(apps: Rc<dyn crate::desktop::AppActivator>, tx: async_channel::Sender<Msg>) {
    if let Err(reason) = quit_apps(apps).await {
        tracing::warn!("restart given up: {reason}");
        let _ = tx.send(Msg::QuitDone(Err(reason))).await;
        return;
    }
    let _ = tx.send(Msg::QuitDone(Ok(()))).await;
    let _ = tx.send(Msg::Shutdown).await;
}

/// The callers of a Restart or Quit under way; a later one waits for the
/// same result instead of starting another.
#[derive(Default)]
pub struct QuitWaiters {
    pending: Vec<QuitReply>,
    under_way: bool,
}

impl QuitWaiters {
    /// Adds a caller; true when the sequence must start now.
    pub fn join(&mut self, reply: QuitReply) -> bool {
        self.pending.push(reply);
        !std::mem::replace(&mut self.under_way, true)
    }

    /// Answers every caller. After `Ok` the service leaves, so it stays under way.
    pub fn done(&mut self, result: Result<(), String>) {
        for reply in self.pending.drain(..) {
            let _ = reply.send(result.clone());
        }
        if result.is_err() {
            self.under_way = false;
        }
    }
}

/// `Quit` (spec §28): the apps quit with their saves (or it is given up),
/// then systemd is asked to stop the unit, which sends SIGTERM (the usual
/// `Shutdown`: every feature stops, and `quitting` marks their stopped
/// states); an explicitly stopped unit is not restarted, and the next D-Bus
/// call or login starts it again. Not running as the unit, the service
/// shuts down by itself.
pub async fn quit(
    apps: Rc<dyn crate::desktop::AppActivator>,
    unit: Rc<dyn crate::desktop::ServiceUnit>,
    quitting: Rc<Cell<bool>>,
    tx: async_channel::Sender<Msg>,
) {
    if let Err(reason) = quit_apps(apps).await {
        tracing::warn!("quit given up: {reason}");
        let _ = tx.send(Msg::QuitDone(Err(reason))).await;
        return;
    }
    quitting.set(true);
    let _ = tx.send(Msg::QuitDone(Ok(()))).await;
    match unit.stop_own_unit().await {
        Ok(true) => tracing::info!("systemd stops the unit"),
        Ok(false) => {
            let _ = tx.send(Msg::Shutdown).await;
        }
        Err(e) => {
            // As the unit, Restart=always brings the service back after this.
            if std::env::var_os("INVOCATION_ID").is_some() {
                tracing::warn!("cannot stop the unit through systemd: {e}");
            } else {
                tracing::debug!("cannot stop the unit through systemd: {e}");
            }
            let _ = tx.send(Msg::Shutdown).await;
        }
    }
}

/// Asks the scratchpad and the shelf to quit, each saving first; `Err` with
/// a translated reason when one is still there (it refused, timed out or
/// the call failed).
async fn quit_apps(apps: Rc<dyn crate::desktop::AppActivator>) -> Result<(), String> {
    use crate::desktop::{SCRATCHPAD_APP_ID, SHELF_APP_ID};
    let leave = |app_id: &'static str| {
        let apps = apps.clone();
        async move {
            match apps.quit(app_id).await {
                Ok(true) => {
                    tracing::info!("{app_id} quit");
                    true
                }
                Ok(false) => true,
                Err(e) => {
                    tracing::warn!("cannot quit {app_id}: {e}");
                    false
                }
            }
        }
    };
    let (scratchpad, shelf) =
        futures_util::future::join(leave(SCRATCHPAD_APP_ID), leave(SHELF_APP_ID)).await;
    if !scratchpad {
        return Err(gettextrs::gettext("The scratchpad has unsaved notes"));
    }
    if !shelf {
        return Err(gettextrs::gettext("The shelf did not close"));
    }
    Ok(())
}

/// Applies Testing ops in order: `desk_procs`/`desk_sockets` to the fake
/// system (`testing::MGMT_OPS`), other `desk_*` to the fake desktop, audio
/// ops to the fake sound server, `sys_*`/`speed_script`/`notify_fail`/`helper` to
/// the fake system, and `sys_tick` to the hub. The reply is the system
/// snapshot when any system op was present, else the desktop snapshot when
/// only desktop ops were, otherwise the audio snapshot.
fn handle_testing(
    fake: Option<&crate::audio::fake::FakeBackend>,
    system: Option<&crate::metrics::fake::FakeSystem>,
    desktop: Option<&crate::desktop::fake::FakeDesktop>,
    monitor: &crate::metrics::hub::MetricsHub,
    call: TestingCall,
) {
    use crate::metrics::fake::SYSTEM_OPS;
    match call {
        TestingCall::Apply { ops, reply } => {
            let run = || -> Result<Value, String> {
                let ops: Value = serde_json::from_str(&ops).map_err(|e| e.to_string())?;
                let list = ops.as_array().ok_or("ops must be a JSON array")?;
                let mut touched_system = false;
                let mut touched_audio = false;
                let mut touched_desktop = false;
                for op in list {
                    let name = op["op"].as_str().unwrap_or_default();
                    if crate::testing::apply_mgmt_op(op, system, desktop)? {
                        touched_system = true;
                    } else if name.starts_with("desk_") {
                        let desktop = desktop.ok_or("the fake desktop is not enabled")?;
                        touched_desktop = true;
                        desktop.apply(op)?;
                    } else if name == "sys_tick" || SYSTEM_OPS.contains(&name) {
                        let system = system.ok_or("the fake system sources are not enabled")?;
                        touched_system = true;
                        if name == "sys_tick" {
                            monitor.tick_now();
                        } else {
                            system.apply_op(op)?;
                        }
                    } else {
                        let fake = fake.ok_or("the fake audio backend is not enabled")?;
                        touched_audio = true;
                        fake.apply_ops(&Value::Array(vec![op.clone()]))?;
                    }
                }
                let desktop_only = touched_desktop && !touched_audio && !touched_system;
                Ok(match (touched_system, system, fake) {
                    (true, Some(s), _) => s.snapshot_json(),
                    _ if desktop_only => desktop.map_or(Value::Null, |d| d.snapshot_json()),
                    (_, _, Some(a)) => a.snapshot_json(),
                    (_, Some(s), None) => s.snapshot_json(),
                    (_, None, None) => desktop.map_or(Value::Null, |d| d.snapshot_json()),
                })
            };
            let _ = reply.send(run().map(|v| v.to_string()));
        }
        TestingCall::Calls(reply) => {
            let mut calls: Vec<Value> = fake
                .map(|f| {
                    f.take_calls()
                        .into_iter()
                        .map(|c| serde_json::to_value(c).expect("call serializes"))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(s) = system {
                calls.extend(
                    s.take_calls()
                        .into_iter()
                        .map(|c| serde_json::to_value(c).expect("call serializes")),
                );
            }
            if let Some(d) = desktop {
                calls.extend(d.calls());
            }
            let _ = reply.send(Value::Array(calls).to_string());
        }
    }
}

async fn handle_call(rt: &mut Runtime<GioBackend>, conn: &zbus::Connection, call: Call) {
    match call {
        Call::GetCatalog(reply) => {
            let tr = |s: &str| gettextrs::gettext(s);
            let _ = reply.send(Ok(rt.catalog_json(&tr).to_string()));
        }
        Call::SetInstalled {
            id,
            installed,
            reply,
        } => {
            let result = rt.set_installed(&id, installed).await;
            let _ = reply.send(finish(conn, result).await);
        }
        Call::ApplyPreset { id, reply } => {
            let result = rt.apply_preset(&id).await;
            let _ = reply.send(finish(conn, result).await);
        }
        Call::Invoke {
            feature,
            action,
            args,
            reply,
        } => {
            let result = match rt.invoke(&feature, &action, args).await {
                Ok((value, events)) => {
                    emit(conn, events).await;
                    Ok(value.to_string())
                }
                Err(e) => Err(e),
            };
            let _ = reply.send(result);
        }
        Call::GetState { feature, reply } => {
            let _ = reply.send(rt.state(&feature).map(|v| v.to_string()));
        }
        Call::Export(reply) => {
            let _ = reply.send(Ok(rt.export().to_string()));
        }
        Call::Import { text, reply } => {
            let result = match rt.import(&text).await {
                Ok((report, events)) => {
                    emit(conn, events).await;
                    Ok(serde_json::to_string(&report).expect("report serializes"))
                }
                Err(e) => Err(e),
            };
            let _ = reply.send(result);
        }
    }
}

async fn finish(
    conn: &zbus::Connection,
    result: Result<Vec<Event>, RuntimeError>,
) -> Result<(), RuntimeError> {
    let events = result?;
    emit(conn, events).await;
    Ok(())
}

async fn emit(conn: &zbus::Connection, events: Vec<Event>) {
    for event in events {
        let sent = match &event {
            Event::StateChanged { feature, state } => {
                if state["status"] == "error" {
                    tracing::warn!("{feature} failed: {}", state["message"]);
                }
                conn.emit_signal(
                    None::<zbus::names::BusName<'_>>,
                    api::OBJECT_PATH,
                    api::INTERFACE,
                    "FeatureStateChanged",
                    &(feature.as_str(), state.to_string()),
                )
                .await
            }
            Event::CatalogChanged => {
                conn.emit_signal(
                    None::<zbus::names::BusName<'_>>,
                    api::OBJECT_PATH,
                    api::INTERFACE,
                    "CatalogChanged",
                    &(),
                )
                .await
            }
        };
        if let Err(e) = sent {
            tracing::warn!("cannot emit signal: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::fake::FakeDesktop;
    use crate::features::test_support::MonitorHarness;
    use serde_json::json;

    fn apply(
        desktop: Option<&FakeDesktop>,
        hub: &crate::metrics::hub::MetricsHub,
        ops: Value,
    ) -> Result<Value, String> {
        let (reply, mut rx) = oneshot::channel();
        handle_testing(
            None,
            None,
            desktop,
            hub,
            TestingCall::Apply {
                ops: ops.to_string(),
                reply,
            },
        );
        rx.try_recv()
            .unwrap()
            .unwrap()
            .map(|text| serde_json::from_str(&text).unwrap())
    }

    #[test]
    fn desk_ops_go_to_the_fake_desktop() {
        let h = MonitorHarness::new(json!({}));
        let desktop = FakeDesktop::new();
        let snapshot = apply(
            Some(&desktop),
            &h.hub,
            json!([{"op": "desk_wall", "unix": 1234}, {"op": "desk_keybindings", "value": ["<Super>m"]}]),
        )
        .unwrap();
        assert_eq!(snapshot["wall"], 1234.0);
        assert_eq!(snapshot["keybindings"], json!(["<Super>m"]));

        use crate::desktop::ForeignKeybindings;
        desktop.set(&["<Super>n".to_string()]).unwrap();
        let (reply, mut rx) = oneshot::channel();
        handle_testing(
            None,
            None,
            Some(&desktop),
            &h.hub,
            TestingCall::Calls(reply),
        );
        let calls: Value = serde_json::from_str(&rx.try_recv().unwrap().unwrap()).unwrap();
        assert_eq!(
            calls,
            json!([{"call": "keybindings_set", "value": ["<Super>n"]}])
        );
    }

    fn done(rx: &async_channel::Receiver<Msg>) -> Option<Result<(), String>> {
        match rx.try_recv() {
            Ok(Msg::QuitDone(result)) => Some(result),
            _ => None,
        }
    }

    #[test]
    fn restart_quits_the_apps_before_the_service_leaves() {
        use crate::desktop::{SCRATCHPAD_APP_ID, SHELF_APP_ID};
        let desktop = FakeDesktop::new();
        let (tx, rx) = async_channel::unbounded::<Msg>();
        futures_executor::block_on(restart(desktop.clone(), tx));
        assert_eq!(
            desktop.calls(),
            vec![
                json!({"call": "app_quit", "app": SCRATCHPAD_APP_ID}),
                json!({"call": "app_quit", "app": SHELF_APP_ID}),
            ]
        );
        assert_eq!(done(&rx), Some(Ok(())));
        assert!(matches!(rx.try_recv(), Ok(Msg::Shutdown)));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn quit_saves_the_apps_then_has_systemd_stop_the_unit() {
        use crate::desktop::{SCRATCHPAD_APP_ID, SHELF_APP_ID};
        let desktop = FakeDesktop::new();
        desktop.set_unit_stoppable(true);
        let (tx, rx) = async_channel::unbounded::<Msg>();
        let quitting = Rc::new(Cell::new(false));
        futures_executor::block_on(quit(desktop.clone(), desktop.clone(), quitting.clone(), tx));
        assert_eq!(
            desktop.calls(),
            vec![
                json!({"call": "app_quit", "app": SCRATCHPAD_APP_ID}),
                json!({"call": "app_quit", "app": SHELF_APP_ID}),
                json!({"call": "unit_stop"}),
            ]
        );
        assert_eq!(done(&rx), Some(Ok(())));
        // The features' stopped states say it was a Quit (cleaning lock, §28).
        assert!(quitting.get());
        // systemd stops the unit (SIGTERM → Shutdown); Restart=always does not apply.
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn quit_without_systemd_shuts_down_itself() {
        let desktop = FakeDesktop::new();
        let (tx, rx) = async_channel::unbounded::<Msg>();
        futures_executor::block_on(quit(
            desktop.clone(),
            desktop.clone(),
            Rc::new(Cell::new(false)),
            tx,
        ));
        assert_eq!(desktop.calls().last(), Some(&json!({"call": "unit_stop"})));
        assert_eq!(done(&rx), Some(Ok(())));
        assert!(matches!(rx.try_recv(), Ok(Msg::Shutdown)));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_scratchpad_that_keeps_unsaved_notes_aborts_quit_and_restart() {
        use crate::desktop::SCRATCHPAD_APP_ID;
        for restarting in [false, true] {
            let desktop = FakeDesktop::new();
            desktop.set_unit_stoppable(true);
            desktop.fail_quit(SCRATCHPAD_APP_ID);
            let (tx, rx) = async_channel::unbounded::<Msg>();
            let quitting = Rc::new(Cell::new(false));
            if restarting {
                futures_executor::block_on(restart(desktop.clone(), tx));
            } else {
                futures_executor::block_on(quit(
                    desktop.clone(),
                    desktop.clone(),
                    quitting.clone(),
                    tx,
                ));
            }
            assert_eq!(
                done(&rx),
                Some(Err("The scratchpad has unsaved notes".to_string()))
            );
            // The service keeps running: no stop, no shutdown.
            assert!(!desktop.calls().contains(&json!({"call": "unit_stop"})));
            assert!(!quitting.get());
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn a_second_caller_waits_for_the_same_result() {
        let mut waiters = QuitWaiters::default();
        let (first, mut first_answer) = oneshot::channel();
        let (second, mut second_answer) = oneshot::channel();
        assert!(waiters.join(first));
        assert!(!waiters.join(second), "no second sequence");
        assert_eq!(second_answer.try_recv().unwrap(), None, "no answer yet");
        let given_up = Err("The scratchpad has unsaved notes".to_string());
        waiters.done(given_up.clone());
        assert_eq!(first_answer.try_recv().unwrap(), Some(given_up.clone()));
        assert_eq!(second_answer.try_recv().unwrap(), Some(given_up));
        // Given up: the next one starts again.
        let (third, mut third_answer) = oneshot::channel();
        assert!(waiters.join(third));
        waiters.done(Ok(()));
        assert_eq!(third_answer.try_recv().unwrap(), Some(Ok(())));
        // The service leaves: a late caller waits for nothing new to start.
        let (late, _late_answer) = oneshot::channel();
        assert!(!waiters.join(late));
    }

    #[test]
    fn desk_ops_without_the_fake_are_refused() {
        let h = MonitorHarness::new(json!({}));
        assert_eq!(
            apply(None, &h.hub, json!([{"op": "desk_wall", "unix": 1}])).unwrap_err(),
            "the fake desktop is not enabled"
        );
    }
}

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
    /// Drives the fake audio backend (only with UBIKIT_AUDIO_BACKEND=fake).
    Testing(TestingCall),
    SettingsChanged,
    /// Sent by a feature's own timers back to itself.
    Internal {
        feature: &'static str,
        action: &'static str,
        args: Value,
    },
    Shutdown,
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
    if fake.is_some() {
        conn.object_server()
            .at(
                crate::audio::testing::PATH,
                crate::audio::testing::Testing::new(tx.clone()),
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

    while let Ok(msg) = rx.recv().await {
        match msg {
            Msg::Call(call) => handle_call(&mut runtime, &conn, call).await,
            Msg::Testing(call) => handle_testing(fake.as_deref(), call),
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

fn handle_testing(fake: Option<&crate::audio::fake::FakeBackend>, call: TestingCall) {
    let Some(fake) = fake else { return };
    match call {
        TestingCall::Apply { ops, reply } => {
            let result = serde_json::from_str::<Value>(&ops)
                .map_err(|e| e.to_string())
                .and_then(|ops| fake.apply_ops(&ops))
                .map(|()| fake.snapshot_json().to_string());
            let _ = reply.send(result);
        }
        TestingCall::Calls(reply) => {
            let _ = reply.send(serde_json::to_string(&fake.take_calls()).expect("calls serialize"));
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

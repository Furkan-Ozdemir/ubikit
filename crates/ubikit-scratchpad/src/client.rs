// SPDX-License-Identifier: GPL-3.0-or-later
//! The scratchpad's only link to ubikitd: Invoke, GetState, OpenSettings and
//! FeatureStateChanged (the shelf client's pattern, copied: no shared crate).

use futures_util::StreamExt;
use serde_json::Value;

#[zbus::proxy(
    interface = "io.github.furkan.Ubikit1",
    default_service = "io.github.furkan.Ubikit1",
    default_path = "/io/github/furkan/Ubikit"
)]
trait Ubikit {
    fn invoke(&self, feature: &str, action: &str, args_json: &str) -> zbus::Result<String>;
    fn get_state(&self, feature: &str) -> zbus::Result<String>;
    fn open_settings(&self, page: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn feature_state_changed(&self, feature: String, state: String) -> zbus::Result<()>;
}

const FAILED: &str = "io.github.furkan.Ubikit1.Error.Failed";

/// Why a call did not succeed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The service refused with `Failed`; the message is its own (translated there).
    Failed(String),
    /// Anything else: no service, the feature is not running, bad arguments.
    Other(String),
}

impl CallError {
    pub fn message(&self) -> &str {
        match self {
            CallError::Failed(m) | CallError::Other(m) => m,
        }
    }
}

/// The service's own message for D-Bus errors, without the error name.
fn error_text(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(_, Some(message), _) => message.clone(),
        other => other.to_string(),
    }
}

fn call_error(e: &zbus::Error) -> CallError {
    match e {
        zbus::Error::MethodError(name, _, _) if name.as_str() == FAILED => {
            CallError::Failed(error_text(e))
        }
        _ => CallError::Other(error_text(e)),
    }
}

#[derive(Clone)]
pub struct Client {
    proxy: UbikitProxy<'static>,
}

impl Client {
    pub async fn connect() -> Result<Client, String> {
        let conn = zbus::Connection::session()
            .await
            .map_err(|e| e.to_string())?;
        let proxy = UbikitProxy::new(&conn).await.map_err(|e| e.to_string())?;
        Ok(Client { proxy })
    }

    pub async fn invoke(&self, feature: &str, action: &str, args: Value) -> Result<Value, String> {
        self.call(feature, action, args)
            .await
            .map_err(|e| e.message().to_string())
    }

    /// `invoke` that tells the service's `Failed` apart from other errors.
    pub async fn call(&self, feature: &str, action: &str, args: Value) -> Result<Value, CallError> {
        let text = self
            .proxy
            .invoke(feature, action, &args.to_string())
            .await
            .map_err(|e| call_error(&e))?;
        serde_json::from_str(&text).map_err(|e| CallError::Other(e.to_string()))
    }

    /// Asks ubikitd to open the settings app on `page`.
    pub async fn open_settings(&self, page: &str) -> Result<(), String> {
        self.proxy
            .open_settings(page)
            .await
            .map_err(|e| error_text(&e))
    }

    pub async fn state(&self, feature: &str) -> Result<Value, String> {
        let text = self
            .proxy
            .get_state(feature)
            .await
            .map_err(|e| error_text(&e))?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    /// `state`, plus the unique bus name of the ubikitd process that answered
    /// (the same name its state signals carry).
    pub async fn state_from(&self, feature: &str) -> Result<(Value, Option<String>), String> {
        let reply = self
            .proxy
            .inner()
            .call_method("GetState", &(feature,))
            .await
            .map_err(|e| error_text(&e))?;
        let sender = reply.header().sender().map(|s| s.to_string());
        let text: String = reply.body().deserialize().map_err(|e| e.to_string())?;
        let state = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok((state, sender))
    }

    /// Calls `f` each time ubikitd (re)appears on the bus, for the life of the process.
    pub fn on_restart(&self, f: impl Fn() + 'static) {
        let proxy = self.proxy.clone();
        glib::spawn_future_local(async move {
            let mut owners = match proxy.inner().receive_owner_changed().await {
                Ok(owners) => owners,
                Err(e) => return eprintln!("ubikit-scratchpad: cannot follow ubikitd: {e}"),
            };
            while let Some(owner) = owners.next().await {
                if owner.is_some() {
                    f();
                }
            }
        });
    }

    /// Calls `f` with every new state of `feature` for the life of the
    /// process, and the unique bus name of the ubikitd process that sent it.
    pub fn on_state(&self, feature: &'static str, f: impl Fn(Value, Option<String>) + 'static) {
        let proxy = self.proxy.clone();
        glib::spawn_future_local(async move {
            let mut changes = match proxy.receive_feature_state_changed().await {
                Ok(changes) => changes,
                Err(e) => return eprintln!("ubikit-scratchpad: cannot follow state: {e}"),
            };
            while let Some(signal) = changes.next().await {
                let Ok(args) = signal.args() else { continue };
                if args.feature().as_str() != feature {
                    continue;
                }
                let sender = signal.message().header().sender().map(|s| s.to_string());
                if let Ok(state) = serde_json::from_str(args.state()) {
                    f(state, sender);
                }
            }
        });
    }
}

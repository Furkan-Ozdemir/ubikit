// SPDX-License-Identifier: GPL-3.0-or-later
//! The shelf's only link to ubikitd: Invoke, GetState and FeatureStateChanged.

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
    #[zbus(signal)]
    fn feature_state_changed(&self, feature: String, state: String) -> zbus::Result<()>;
}

/// The service's own message for D-Bus errors, without the error name.
fn error_text(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(_, Some(message), _) => message.clone(),
        other => other.to_string(),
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
        let text = self
            .proxy
            .invoke(feature, action, &args.to_string())
            .await
            .map_err(|e| error_text(&e))?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    pub async fn state(&self, feature: &str) -> Result<Value, String> {
        let text = self
            .proxy
            .get_state(feature)
            .await
            .map_err(|e| error_text(&e))?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    /// Calls `f` each time ubikitd (re)appears on the bus, for the life of the process.
    pub fn on_restart(&self, f: impl Fn() + 'static) {
        let proxy = self.proxy.clone();
        glib::spawn_future_local(async move {
            let mut owners = match proxy.inner().receive_owner_changed().await {
                Ok(owners) => owners,
                Err(e) => return eprintln!("ubikit-shelf: cannot follow ubikitd: {e}"),
            };
            while let Some(owner) = owners.next().await {
                if owner.is_some() {
                    f();
                }
            }
        });
    }

    /// Calls `f` with every new state of `feature` for the life of the process.
    pub fn on_state(&self, feature: &'static str, f: impl Fn(Value) + 'static) {
        let proxy = self.proxy.clone();
        glib::spawn_future_local(async move {
            let mut changes = match proxy.receive_feature_state_changed().await {
                Ok(changes) => changes,
                Err(e) => return eprintln!("ubikit-shelf: cannot follow state: {e}"),
            };
            while let Some(signal) = changes.next().await {
                let Ok(args) = signal.args() else { continue };
                if args.feature().as_str() != feature {
                    continue;
                }
                if let Ok(state) = serde_json::from_str(args.state()) {
                    f(state);
                }
            }
        });
    }
}

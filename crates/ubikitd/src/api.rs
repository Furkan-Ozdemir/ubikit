// SPDX-License-Identifier: GPL-3.0-or-later
//! The io.github.furkan.Ubikit1 D-Bus interface. Methods run on zbus's
//! executor thread and forward work to the main thread through `Msg`.

use futures_channel::oneshot;
use serde_json::Value;
use ubikit_core::runtime::RuntimeError;

use crate::app::{Call, Msg, Reply};
use crate::launcher;

pub const BUS_NAME: &str = "io.github.furkan.Ubikit1";
pub const INTERFACE: &str = "io.github.furkan.Ubikit1";
pub const OBJECT_PATH: &str = "/io/github/furkan/Ubikit";
pub const API_VERSION: u32 = 1;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "io.github.furkan.Ubikit1.Error")]
pub enum ApiError {
    #[zbus(error)]
    ZBus(zbus::Error),
    UnknownFeature(String),
    NotImplemented(String),
    NotRunning(String),
    InvalidArgs(String),
    InvalidImport(String),
    Failed(String),
}

impl From<RuntimeError> for ApiError {
    fn from(e: RuntimeError) -> Self {
        let message = e.to_string();
        match e {
            RuntimeError::UnknownFeature(_) => ApiError::UnknownFeature(message),
            RuntimeError::NotImplemented(_) => ApiError::NotImplemented(message),
            RuntimeError::NotRunning(_) => ApiError::NotRunning(message),
            RuntimeError::InvalidArgs(_) => ApiError::InvalidArgs(message),
            RuntimeError::InvalidImport(_) => ApiError::InvalidImport(message),
            RuntimeError::Failed(_) | RuntimeError::Settings(_) => ApiError::Failed(message),
        }
    }
}

pub struct Api {
    tx: async_channel::Sender<Msg>,
}

impl Api {
    pub fn new(tx: async_channel::Sender<Msg>) -> Self {
        Api { tx }
    }

    async fn call<T>(&self, make: impl FnOnce(Reply<T>) -> Call) -> Result<T, ApiError> {
        let (reply, response) = oneshot::channel();
        let closed = || ApiError::Failed("the service is shutting down".into());
        self.tx
            .send(Msg::Call(make(reply)))
            .await
            .map_err(|_| closed())?;
        response
            .await
            .map_err(|_| closed())?
            .map_err(ApiError::from)
    }
}

#[zbus::interface(name = "io.github.furkan.Ubikit1")]
impl Api {
    async fn get_catalog(&self) -> Result<String, ApiError> {
        self.call(Call::GetCatalog).await
    }

    async fn set_installed(&self, id: String, installed: bool) -> Result<(), ApiError> {
        self.call(|reply| Call::SetInstalled {
            id,
            installed,
            reply,
        })
        .await
    }

    async fn apply_preset(&self, preset: String) -> Result<(), ApiError> {
        self.call(|reply| Call::ApplyPreset { id: preset, reply })
            .await
    }

    async fn invoke(
        &self,
        feature: String,
        action: String,
        args_json: String,
    ) -> Result<String, ApiError> {
        let args = if args_json.trim().is_empty() {
            Value::Object(Default::default())
        } else {
            serde_json::from_str(&args_json)
                .map_err(|e| ApiError::InvalidArgs(format!("arguments are not valid JSON: {e}")))?
        };
        self.call(|reply| Call::Invoke {
            feature,
            action,
            args,
            reply,
        })
        .await
    }

    async fn get_state(&self, feature: String) -> Result<String, ApiError> {
        self.call(|reply| Call::GetState { feature, reply }).await
    }

    async fn open_settings(&self, page: String) -> Result<(), ApiError> {
        launcher::open_settings(&page)
            .map_err(|e| ApiError::Failed(format!("cannot open settings: {e}")))
    }

    async fn export_settings(&self) -> Result<String, ApiError> {
        self.call(Call::Export).await
    }

    async fn import_settings(&self, json: String) -> Result<String, ApiError> {
        self.call(|reply| Call::Import { text: json, reply }).await
    }

    #[zbus(property)]
    async fn api_version(&self) -> u32 {
        API_VERSION
    }
}

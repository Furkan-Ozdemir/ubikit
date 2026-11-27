// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract every daemon-side feature implements. Everything runs on the
//! daemon's main thread, so futures need not be `Send`.

use std::cell::RefCell;

use async_trait::async_trait;
use serde_json::{Map, Value};

use crate::settings::{SettingValue, SettingsBackend};

/// A setting write a feature asked for; applied after its call returns.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingWrite {
    pub schema: String,
    pub key: String,
    pub value: SettingValue,
}

/// What a feature may read, and the writes it stages, during one call.
pub struct FeatureCtx<'a> {
    pub settings: &'a dyn SettingsBackend,
    pub writes: &'a RefCell<Vec<SettingWrite>>,
}

impl FeatureCtx<'_> {
    /// Stages a write. Reads in the same call still see the old value; the
    /// runtime applies staged writes in order once the call returns.
    pub fn set(&self, schema: &str, key: &str, value: SettingValue) {
        self.writes.borrow_mut().push(SettingWrite {
            schema: schema.to_string(),
            key: key.to_string(),
            value,
        });
    }
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum InvokeError {
    #[error("unknown action: {0}")]
    UnknownAction(String),
    #[error("invalid arguments: {0}")]
    InvalidArgs(String),
    #[error("{0}")]
    Failed(String),
}

#[async_trait(?Send)]
pub trait Feature {
    /// Catalog id; must match an implemented catalog entry.
    fn id(&self) -> &'static str;
    /// Called when the feature becomes installed and enabled.
    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String>;
    /// Called when it is uninstalled, disabled or the daemon stops. Must release
    /// every system resource.
    async fn stop(&mut self);
    /// Called when the daemon itself stops. Defaults to `stop()`; features
    /// that should leave some effects in place across restarts override it.
    async fn shutdown(&mut self) {
        self.stop().await;
    }
    async fn invoke(
        &mut self,
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError>;
    /// Called for running features after any setting changes.
    async fn settings_changed(&mut self, _ctx: &FeatureCtx<'_>) {}
    /// Feature-specific state fields; the runtime adds `status` and `message`.
    fn state(&self) -> Map<String, Value>;
    /// Fields published while the feature is not running (stopped or in
    /// error), such as a final save that failed on the way down. Empty by
    /// default; `status` and `message` stay the runtime's.
    fn stopped_state(&self) -> Map<String, Value> {
        Map::new()
    }
}

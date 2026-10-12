// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract every daemon-side feature implements. Everything runs on the
//! daemon's main thread, so futures need not be `Send`.

use async_trait::async_trait;
use serde_json::{Map, Value};

use crate::settings::SettingsBackend;

/// What a feature may read while it runs.
pub struct FeatureCtx<'a> {
    pub settings: &'a dyn SettingsBackend,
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
}

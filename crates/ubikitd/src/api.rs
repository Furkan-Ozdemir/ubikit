// SPDX-License-Identifier: GPL-3.0-or-later
//! The io.github.furkan.Ubikit1 D-Bus interface. Methods run on zbus's
//! executor thread and forward work to the main thread through `Msg`.

use futures_channel::oneshot;
use gettextrs::gettext;
use serde_json::Value;
use ubikit_core::runtime::RuntimeError;
use ubikit_core::settings::KeyType;
use ubikit_core::transfer::ImportError;

use crate::app::{Call, Msg, Reply};
use crate::i18n::fill;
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

fn key_type_description(kind: KeyType) -> String {
    match kind {
        KeyType::Bool => gettext("a boolean"),
        KeyType::U32 => gettext("an unsigned integer"),
        KeyType::Str => gettext("a string"),
        KeyType::StrList => gettext("a list of strings"),
    }
}

fn import_message(e: &ImportError) -> String {
    match e {
        ImportError::NotJson(detail) => fill(&gettext("Not valid JSON: {}"), &[detail]),
        ImportError::NotUbikitFile => gettext("Not a Ubikit settings file"),
        ImportError::UnsupportedVersion => gettext("Unsupported settings file version"),
        ImportError::MissingKeys => gettext("The file has no \"keys\" section"),
        ImportError::WrongType { name, expected } => fill(
            &gettext("{}: expected {}"),
            &[name, &key_type_description(*expected)],
        ),
        ImportError::OutOfRange(name) => fill(&gettext("{}: value out of range"), &[name]),
        ImportError::InvalidValue(name) => fill(&gettext("{}: invalid value"), &[name]),
    }
}

/// Actions starting with `_` are sent by the service to itself (timers,
/// audio events) and are never accepted from D-Bus.
fn is_internal_action(action: &str) -> bool {
    action.starts_with('_')
}

/// The text users see for a runtime error.
fn runtime_message(e: &RuntimeError) -> String {
    match e {
        RuntimeError::UnknownFeature(id) => fill(&gettext("Unknown feature: {}"), &[id]),
        RuntimeError::NotImplemented(id) => {
            fill(&gettext("This feature is not available yet: {}"), &[id])
        }
        RuntimeError::NotRunning(id) => fill(&gettext("This feature is not turned on: {}"), &[id]),
        RuntimeError::UnknownAction(action) => fill(&gettext("Unknown action: {}"), &[action]),
        RuntimeError::UnknownPreset(id) => fill(&gettext("Unknown preset: {}"), &[id]),
        RuntimeError::InvalidImport(e) => import_message(e),
        RuntimeError::Settings(e) => fill(
            &gettext("Could not save the setting: {}"),
            &[&e.to_string()],
        ),
        // Features translate these where they create them.
        RuntimeError::InvalidArgs(m) | RuntimeError::Failed(m) => m.clone(),
    }
}

impl From<RuntimeError> for ApiError {
    fn from(e: RuntimeError) -> Self {
        let message = runtime_message(&e);
        match e {
            RuntimeError::UnknownFeature(_) => ApiError::UnknownFeature(message),
            RuntimeError::NotImplemented(_) => ApiError::NotImplemented(message),
            RuntimeError::NotRunning(_) => ApiError::NotRunning(message),
            RuntimeError::UnknownAction(_)
            | RuntimeError::UnknownPreset(_)
            | RuntimeError::InvalidArgs(_) => ApiError::InvalidArgs(message),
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

    /// Restart/Quit answer once the apps have quit (or it was given up).
    async fn quit_or_restart(
        &self,
        make: impl FnOnce(crate::app::QuitReply) -> Msg,
    ) -> Result<(), ApiError> {
        let (reply, answer) = oneshot::channel();
        let closed = || ApiError::Failed(gettext("The service is shutting down"));
        self.tx.send(make(reply)).await.map_err(|_| closed())?;
        answer
            .await
            .map_err(|_| closed())?
            .map_err(ApiError::Failed)
    }

    async fn call<T>(&self, make: impl FnOnce(Reply<T>) -> Call) -> Result<T, ApiError> {
        let (reply, response) = oneshot::channel();
        let closed = || ApiError::Failed(gettext("The service is shutting down"));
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
        if is_internal_action(&action) {
            return Err(ApiError::InvalidArgs(fill(
                &gettext("Unknown action: {}"),
                &[&action],
            )));
        }
        let args = if args_json.trim().is_empty() {
            Value::Object(Default::default())
        } else {
            serde_json::from_str(&args_json).map_err(|e| {
                ApiError::InvalidArgs(fill(
                    &gettext("Arguments are not valid JSON: {}"),
                    &[&e.to_string()],
                ))
            })?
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
        launcher::open_settings(&page).map_err(|e| {
            ApiError::Failed(fill(
                &gettext("Cannot open settings: {}"),
                &[&e.to_string()],
            ))
        })
    }

    async fn export_settings(&self) -> Result<String, ApiError> {
        self.call(Call::Export).await
    }

    async fn import_settings(&self, json: String) -> Result<String, ApiError> {
        self.call(|reply| Call::Import { text: json, reply }).await
    }

    /// Restarts the service after the scratchpad and the shelf have quit
    /// with their saves, so every Ubikit process picks up a new language
    /// (spec §27). Answers once they quit, then the service leaves; fails
    /// (and the service runs on) when one of them does not.
    async fn restart(&self) -> Result<(), ApiError> {
        self.quit_or_restart(Msg::Restart).await
    }

    /// Stops the service until it is started again (spec §28): the
    /// scratchpad and the shelf quit with their saves, every feature stops
    /// and systemd does not restart it. Answers once the apps quit; fails (and
    /// the service runs on) when one of them does not.
    async fn quit(&self) -> Result<(), ApiError> {
        self.quit_or_restart(Msg::Quit).await
    }

    #[zbus(property)]
    async fn api_version(&self) -> u32 {
        API_VERSION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_runtime_error_has_a_translated_message() {
        use ubikit_core::settings::SettingsError;
        let msg = |e| runtime_message(&e);
        assert_eq!(
            msg(RuntimeError::UnknownFeature("nope".into())),
            "Unknown feature: nope"
        );
        assert_eq!(
            msg(RuntimeError::NotImplemented("music_block".into())),
            "This feature is not available yet: music_block"
        );
        assert_eq!(
            msg(RuntimeError::NotRunning("keep_awake".into())),
            "This feature is not turned on: keep_awake"
        );
        assert_eq!(
            msg(RuntimeError::UnknownAction("dance".into())),
            "Unknown action: dance"
        );
        assert_eq!(
            msg(RuntimeError::UnknownPreset("nope".into())),
            "Unknown preset: nope"
        );
        assert_eq!(
            msg(RuntimeError::InvalidArgs("already translated".into())),
            "already translated"
        );
        assert_eq!(msg(RuntimeError::Failed("boom".into())), "boom");
        assert_eq!(
            msg(RuntimeError::InvalidImport(ImportError::NotUbikitFile)),
            "Not a Ubikit settings file"
        );
        assert_eq!(
            msg(RuntimeError::Settings(SettingsError::Backend(
                "disk full".into()
            ))),
            "Could not save the setting: settings backend: disk full"
        );
    }

    #[test]
    fn internal_actions_are_not_callable() {
        assert!(is_internal_action("_audio"));
        assert!(!is_internal_action("toggle"));
    }

    #[test]
    fn import_errors_name_the_key_and_type() {
        assert_eq!(
            import_message(&ImportError::WrongType {
                name: "s/k".into(),
                expected: KeyType::StrList
            }),
            "s/k: expected a list of strings"
        );
        assert_eq!(
            import_message(&ImportError::OutOfRange("s/k".into())),
            "s/k: value out of range"
        );
        assert_eq!(
            import_message(&ImportError::InvalidValue("s/k".into())),
            "s/k: invalid value"
        );
        assert_eq!(
            import_message(&ImportError::NotJson("eof".into())),
            "Not valid JSON: eof"
        );
    }
}

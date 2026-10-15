// SPDX-License-Identifier: GPL-3.0-or-later
//! io.github.furkan.Ubikit1.Testing: drives the fake audio backend, the fake system sources and the fake desktop ports from D-Bus tests. Registered only with UBIKIT_AUDIO_BACKEND=fake, UBIKIT_SYSTEM_SOURCE=fake or UBIKIT_DESKTOP_FAKE=1.

use futures_channel::oneshot;

use crate::api::ApiError;
use crate::app::{Msg, TestingCall};

pub const PATH: &str = "/io/github/furkan/Ubikit/Testing";

pub struct Testing {
    tx: async_channel::Sender<Msg>,
}

impl Testing {
    pub fn new(tx: async_channel::Sender<Msg>) -> Self {
        Testing { tx }
    }
}

fn gone() -> ApiError {
    ApiError::Failed("the service is shutting down".into())
}

#[zbus::interface(name = "io.github.furkan.Ubikit1.Testing")]
impl Testing {
    async fn apply(&self, ops_json: String) -> Result<String, ApiError> {
        let (reply, response) = oneshot::channel();
        self.tx
            .send(Msg::Testing(TestingCall::Apply {
                ops: ops_json,
                reply,
            }))
            .await
            .map_err(|_| gone())?;
        response
            .await
            .map_err(|_| gone())?
            .map_err(ApiError::InvalidArgs)
    }

    async fn calls(&self) -> Result<String, ApiError> {
        let (reply, response) = oneshot::channel();
        self.tx
            .send(Msg::Testing(TestingCall::Calls(reply)))
            .await
            .map_err(|_| gone())?;
        response.await.map_err(|_| gone())
    }
}

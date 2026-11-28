// SPDX-License-Identifier: GPL-3.0-or-later
//! io.github.furkan.Ubikit1.Testing: drives the fake audio backend, the fake system sources and the fake desktop ports from D-Bus tests. Registered only with UBIKIT_AUDIO_BACKEND=fake, UBIKIT_SYSTEM_SOURCE=fake or UBIKIT_DESKTOP_FAKE=1.

use futures_channel::oneshot;
use serde_json::Value;

use crate::api::ApiError;
use crate::app::{Msg, TestingCall};
use crate::desktop::fake::FakeDesktop;
use crate::metrics::fake::FakeSystem;

pub const PATH: &str = "/io/github/furkan/Ubikit/Testing";

/// The app management ops (Phase 8 §15.8) that drive the fake system:
/// `desk_procs` (processes, and the fake desktop's signal table) and
/// `desk_sockets` (the /proc/net tables and own socket fds).
pub const MGMT_OPS: &[&str] = &["desk_procs", "desk_sockets"];

/// Applies one of `MGMT_OPS`; `Ok(false)` when `op` is not one of them.
pub fn apply_mgmt_op(
    op: &Value,
    system: Option<&FakeSystem>,
    desktop: Option<&FakeDesktop>,
) -> Result<bool, String> {
    let name = op["op"].as_str().unwrap_or_default();
    if !MGMT_OPS.contains(&name) {
        return Ok(false);
    }
    let system = system.ok_or("the fake system sources are not enabled")?;
    system.apply_mgmt(op, desktop)?;
    Ok(true)
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::fake::FakeSnapshot;
    use crate::metrics::SystemSource;
    use serde_json::json;
    use ubikit_core::sockets::Proto;

    #[test]
    fn mgmt_ops_need_the_fake_system_and_desk_procs_the_fake_desktop() {
        let system = FakeSystem::new(FakeSnapshot::default());
        let desk = FakeDesktop::new();
        let sockets = json!({"op": "desk_sockets", "tcp": "head\n"});
        let procs = json!({"op": "desk_procs", "rows": [{"pid": 7, "start": 70, "uid": 1000}]});
        assert_eq!(
            apply_mgmt_op(&json!({"op": "desk_wall"}), None, None),
            Ok(false)
        );
        assert!(apply_mgmt_op(&sockets, None, Some(&desk)).is_err());
        assert!(apply_mgmt_op(&procs, Some(&system), None).is_err());
        assert_eq!(apply_mgmt_op(&sockets, Some(&system), None), Ok(true));
        assert_eq!(apply_mgmt_op(&procs, Some(&system), Some(&desk)), Ok(true));
        assert_eq!(system.proc_net(Proto::Tcp).as_deref(), Ok("head\n"));
        assert_eq!(system.processes(Default::default())[0].start, Some(70));
    }
}

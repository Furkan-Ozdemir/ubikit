// SPDX-License-Identifier: GPL-3.0-or-later
//! System bus connections whose method calls give up. udisksd, upowerd or
//! the helper can accept a call and never answer (a hung USB device, a
//! wedged smartctl); without a limit the pending call would keep its busy
//! flag set until the feature restarts. zbus has no default limit and
//! dbus-daemon applies none either.

use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;

/// Reads and status calls of udisksd and upowerd; the settings app waits
/// as long on the same bus.
pub const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Helper calls: a SMART read runs smartctl for up to 10 s, and a call can
/// queue behind another one in the single-threaded helper.
pub const HELPER_TIMEOUT: Duration = Duration::from_secs(30);
/// Unmount, Lock, Eject and PowerOff flush to slow media: a slow eject
/// that succeeds must not be reported as failed.
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(120);

type Open = Rc<dyn Fn(Duration) -> LocalBoxFuture<'static, zbus::Result<zbus::Connection>>>;

/// Opens system bus connections whose method calls fail with
/// `ErrorKind::TimedOut` after the given time. Tests open connections to a
/// peer that never answers instead.
#[derive(Clone)]
pub struct SystemBus {
    open: Open,
}

impl Default for SystemBus {
    fn default() -> Self {
        SystemBus {
            open: Rc::new(|timeout| {
                Box::pin(async move {
                    zbus::connection::Builder::system()?
                        .method_timeout(timeout)
                        .build()
                        .await
                })
            }),
        }
    }
}

impl SystemBus {
    /// A connection whose method calls give up after `timeout`. Calls made
    /// with `Proxy::call_with_flags` are not limited by it.
    pub async fn connect(&self, timeout: Duration) -> zbus::Result<zbus::Connection> {
        (self.open)(timeout).await
    }
}

/// Whether a call failed because the peer did not answer in time.
pub fn timed_out(e: &zbus::Error) -> bool {
    matches!(e, zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut)
}

#[cfg(test)]
pub mod testing {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use super::SystemBus;

    /// Connections to an in-process peer that reads every call and never
    /// answers. Timeouts are scaled down 1000× so a test takes
    /// milliseconds; `requested` records the unscaled ones asked for.
    pub struct Silent {
        pub bus: SystemBus,
        pub requested: Rc<RefCell<Vec<Duration>>>,
    }

    pub fn silent() -> Silent {
        let requested = Rc::new(RefCell::new(Vec::new()));
        let peers: Rc<RefCell<Vec<zbus::Connection>>> = Rc::default();
        let asked = requested.clone();
        let open = move |timeout: Duration| {
            asked.borrow_mut().push(timeout);
            let peers = peers.clone();
            Box::pin(async move {
                let (a, b) = std::os::unix::net::UnixStream::pair()
                    .map_err(|e| zbus::Error::InputOutput(Arc::new(e)))?;
                let server = zbus::connection::Builder::async_io_unix_stream(a)
                    .server(zbus::Guid::generate())?
                    .p2p()
                    .build();
                let client = zbus::connection::Builder::async_io_unix_stream(b)
                    .p2p()
                    .method_timeout(timeout / 1000)
                    .build();
                let (server, client) = futures_util::future::try_join(server, client).await?;
                // Kept open and never read by anyone: no call is answered.
                peers.borrow_mut().push(server);
                Ok(client)
            }) as futures_util::future::LocalBoxFuture<'static, _>
        };
        Silent {
            bus: SystemBus {
                open: Rc::new(open),
            },
            requested,
        }
    }

    #[test]
    fn a_silent_peer_makes_calls_time_out() {
        let s = silent();
        let result = futures_executor::block_on(async {
            let conn = s.bus.connect(Duration::from_secs(10)).await?;
            let proxy = zbus::Proxy::new(
                &conn,
                "org.example.Never",
                "/org/example",
                "org.example.Never",
            )
            .await?;
            proxy.call::<_, _, ()>("Hang", &()).await
        });
        assert!(super::timed_out(&result.unwrap_err()));
        assert_eq!(*s.requested.borrow(), [Duration::from_secs(10)]);
    }
}

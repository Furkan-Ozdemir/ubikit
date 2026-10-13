// SPDX-License-Identifier: GPL-3.0-or-later
//! The speed test's TLS transport (§4.10, D5, D6): GIO's SocketClient with
//! TLS (glib-networking, system CAs) on the main loop. No new crate, no
//! thread. `unsent()` reads the kernel send queue so upload throughput is
//! not inflated by socket buffers.

use std::os::fd::AsRawFd;

use async_trait::async_trait;
use gio::prelude::*;
use ubikit_core::monitor::http::HttpError;
use ubikit_core::monitor::speedtest::REQUEST_TIMEOUT;

use super::{HttpConn, SpeedTransport};

const READ_CHUNK: usize = 64 * 1024;

fn http_error(e: &glib::Error) -> HttpError {
    if e.matches(gio::IOErrorEnum::TimedOut) {
        HttpError::Timeout
    } else if e.matches(gio::IOErrorEnum::Cancelled) {
        HttpError::Cancelled
    } else if e.domain() == gio::TlsError::domain() {
        HttpError::Tls(e.message().to_string())
    } else {
        HttpError::Io(e.message().to_string())
    }
}

pub struct GioTransport;

pub struct GioConn {
    conn: gio::SocketConnection,
    buf: Vec<u8>,
}

#[async_trait(?Send)]
impl SpeedTransport for GioTransport {
    async fn connect(&self, host: &str, port: u16) -> Result<Box<dyn HttpConn>, HttpError> {
        let client = gio::SocketClient::new();
        client.set_tls(true);
        client.set_timeout(REQUEST_TIMEOUT.as_secs() as u32);
        let conn =
            client
                .connect_to_host_future(host, port)
                .await
                .map_err(|e| match http_error(&e) {
                    HttpError::Io(m) => HttpError::Connect(m),
                    other => other,
                })?;
        Ok(Box::new(GioConn {
            conn,
            buf: vec![0; READ_CHUNK],
        }))
    }
}

#[async_trait(?Send)]
impl HttpConn for GioConn {
    async fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        let out = self.conn.output_stream();
        let (_, _, partial) = out
            .write_all_future(data.to_vec(), glib::Priority::DEFAULT)
            .await
            .map_err(|(_, e)| http_error(&e))?;
        match partial {
            Some(e) => Err(http_error(&e)),
            None => Ok(()),
        }
    }

    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        let mut tmp = std::mem::take(&mut self.buf);
        tmp.resize(buf.len().clamp(1, READ_CHUNK), 0);
        let (tmp, n) = self
            .conn
            .input_stream()
            .read_future(tmp, glib::Priority::DEFAULT)
            .await
            .map_err(|(_, e)| http_error(&e))?;
        buf[..n].copy_from_slice(&tmp[..n]);
        self.buf = tmp;
        Ok(n)
    }

    /// TIOCOUTQ (= SIOCOUTQ): bytes still in the TCP send queue. With
    /// `set_tls(true)` the connection's socket is the TCP socket itself.
    fn unsent(&self) -> u64 {
        let fd = self.conn.socket().as_raw_fd();
        let mut queued: libc::c_int = 0;
        // SAFETY: TIOCOUTQ writes one int for a valid socket descriptor.
        let rc = unsafe { libc::ioctl(fd, libc::TIOCOUTQ, &mut queued) };
        if rc == 0 && queued > 0 {
            queued as u64
        } else {
            0
        }
    }

    async fn close(&mut self) {
        let _ = self.conn.close_future(glib::Priority::DEFAULT).await;
    }
}

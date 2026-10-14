// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs one speed test (§4.10, D5, D6): five latency pings on one TLS
//! connection, then 5 s of back-to-back 90 MB downloads on it, then one
//! 100 MB upload on a new connection cut at 5 s. Only response *bodies* of
//! 2xx answers count; any error fails the whole test. Timeboxes use the
//! injected clock, so the fake clock makes tests deterministic.

use std::future::Future;
use std::time::Duration;

use futures_util::future::{select, Either};
use ubikit_core::monitor::http::{request, HttpError, ResponseReader};
use ubikit_core::monitor::speedtest::{
    down_path, mbps, upload_sent, SpeedEvent, DOWNLOAD_BYTES, DOWNLOAD_WINDOW, HOST, LATENCY_PINGS,
    PORT, REQUEST_TIMEOUT, UPLOAD_BYTES, UPLOAD_CHUNK, UPLOAD_WINDOW, UP_PATH,
};

use super::{Clock, HttpConn, SpeedTransport};

const READ_BUF: usize = 64 * 1024;

pub fn user_agent() -> String {
    format!("Ubikit/{}", env!("CARGO_PKG_VERSION"))
}

/// `Ok(None)` when `limit` ran out first. The I/O future is polled first,
/// so a ready result always wins over an elapsed timer.
async fn within<T>(
    clock: &dyn Clock,
    limit: Duration,
    fut: impl Future<Output = Result<T, HttpError>>,
) -> Result<Option<T>, HttpError> {
    futures_util::pin_mut!(fut);
    match select(fut, clock.sleep(limit)).await {
        Either::Left((result, _)) => result.map(Some),
        Either::Right(_) => Ok(None),
    }
}

async fn timed<T>(
    clock: &dyn Clock,
    fut: impl Future<Output = Result<T, HttpError>>,
) -> Result<T, HttpError> {
    within(clock, REQUEST_TIMEOUT, fut)
        .await?
        .ok_or(HttpError::Timeout)
}

fn check_status(reader: &ResponseReader) -> Result<(), HttpError> {
    match reader.head() {
        Some(h) if !(200..300).contains(&h.status) => Err(HttpError::Status(h.status)),
        _ => Ok(()),
    }
}

/// Reads one whole response; returns the time to its first byte.
async fn read_response(
    clock: &dyn Clock,
    conn: &mut dyn HttpConn,
    sent_at: Duration,
) -> Result<Duration, HttpError> {
    let mut reader = ResponseReader::new();
    let mut buf = vec![0u8; READ_BUF];
    let mut first = None;
    loop {
        let n = timed(clock, conn.read(&mut buf)).await?;
        first.get_or_insert_with(|| clock.now().saturating_sub(sent_at));
        if n == 0 {
            reader.eof()?;
        } else {
            reader.feed(&buf[..n])?;
        }
        check_status(&reader)?;
        if reader.is_complete() {
            return Ok(first.unwrap_or_default());
        }
    }
}

async fn latency(clock: &dyn Clock, conn: &mut dyn HttpConn, ua: &str) -> Result<u32, HttpError> {
    let mut best = Duration::MAX;
    for _ in 0..LATENCY_PINGS {
        let sent_at = clock.now();
        timed(
            clock,
            conn.write_all(request("GET", &down_path(0), HOST, ua, None).as_bytes()),
        )
        .await?;
        best = best.min(read_response(clock, conn, sent_at).await?);
    }
    Ok(best.as_millis().min(u128::from(u32::MAX)) as u32)
}

/// Back-to-back downloads until the window closes; body bytes of 2xx only.
async fn download(clock: &dyn Clock, conn: &mut dyn HttpConn, ua: &str) -> Result<f64, HttpError> {
    let start = clock.now();
    let mut body: u64 = 0;
    let mut buf = vec![0u8; READ_BUF];
    let left =
        |clock: &dyn Clock| DOWNLOAD_WINDOW.saturating_sub(clock.now().saturating_sub(start));
    'window: while !left(clock).is_zero() {
        timed(
            clock,
            conn.write_all(request("GET", &down_path(DOWNLOAD_BYTES), HOST, ua, None).as_bytes()),
        )
        .await?;
        let mut reader = ResponseReader::new();
        loop {
            let remaining = left(clock);
            if remaining.is_zero() {
                break 'window;
            }
            let Some(n) =
                within(clock, remaining.min(REQUEST_TIMEOUT), conn.read(&mut buf)).await?
            else {
                break 'window;
            };
            let p = if n == 0 {
                reader.eof()?
            } else {
                reader.feed(&buf[..n])?
            };
            check_status(&reader)?;
            body += p.body;
            if p.complete {
                break;
            }
        }
    }
    let elapsed = clock.now().saturating_sub(start).min(DOWNLOAD_WINDOW);
    mbps(body, elapsed).ok_or(HttpError::Protocol("no time elapsed".into()))
}

/// One POST of zeros from a single 64 KiB buffer, cut at 5 s; bytes still
/// in the kernel send queue are not counted (D6).
async fn upload(clock: &dyn Clock, conn: &mut dyn HttpConn, ua: &str) -> Result<f64, HttpError> {
    let head = request(
        "POST",
        UP_PATH,
        HOST,
        ua,
        Some(("application/octet-stream", UPLOAD_BYTES)),
    );
    timed(clock, conn.write_all(head.as_bytes())).await?;
    let start = clock.now();
    let chunk = vec![0u8; UPLOAD_CHUNK];
    let mut written: u64 = 0;
    while written < UPLOAD_BYTES {
        let remaining = UPLOAD_WINDOW.saturating_sub(clock.now().saturating_sub(start));
        if remaining.is_zero() {
            break;
        }
        let n = (UPLOAD_BYTES - written).min(UPLOAD_CHUNK as u64) as usize;
        if within(
            clock,
            remaining.min(REQUEST_TIMEOUT),
            conn.write_all(&chunk[..n]),
        )
        .await?
        .is_none()
        {
            break;
        }
        written += n as u64;
    }
    let sent = upload_sent(written, conn.unsent());
    let elapsed = clock.now().saturating_sub(start).min(UPLOAD_WINDOW);
    if written == UPLOAD_BYTES {
        read_response(clock, conn, clock.now()).await?;
    }
    mbps(sent, elapsed).ok_or(HttpError::Protocol("no time elapsed".into()))
}

/// Runs the phases and reports each result; stops at the first failure.
pub async fn run(transport: &dyn SpeedTransport, clock: &dyn Clock, report: &dyn Fn(SpeedEvent)) {
    let ua = user_agent();
    let result: Result<(), HttpError> = async {
        let mut conn = timed(clock, transport.connect(HOST, PORT)).await?;
        report(SpeedEvent::Latency(
            latency(clock, conn.as_mut(), &ua).await?,
        ));
        let down = download(clock, conn.as_mut(), &ua).await;
        conn.close().await;
        report(SpeedEvent::Downloaded(down?));
        let mut conn = timed(clock, transport.connect(HOST, PORT)).await?;
        let up = upload(clock, conn.as_mut(), &ua).await;
        conn.close().await;
        report(SpeedEvent::Uploaded(up?));
        Ok(())
    }
    .await;
    if let Err(e) = result {
        tracing::debug!("speed test failed: {e}");
        report(SpeedEvent::Failed(e.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::fake::{FakeSnapshot, FakeSystem};
    use futures_executor::block_on;
    use serde_json::json;
    use std::cell::RefCell;

    fn pings(ms: u64) -> Vec<serde_json::Value> {
        (0..5)
            .map(|i| json!({"path": "/__down?bytes=0", "ms": ms + i}))
            .collect()
    }

    fn run_script(steps: Vec<serde_json::Value>) -> (Vec<SpeedEvent>, Vec<String>) {
        let f = FakeSystem::new(FakeSnapshot::default());
        f.apply_op(&json!({"op": "speed_script", "steps": steps}))
            .unwrap();
        let events = RefCell::new(Vec::new());
        block_on(run(&*f, &*f, &|e| events.borrow_mut().push(e)));
        let paths = f
            .take_calls()
            .into_iter()
            .filter(|c| c.op == "http")
            .map(|c| c.detail["path"].as_str().unwrap().to_string())
            .collect();
        (events.into_inner(), paths)
    }

    #[test]
    fn a_full_test_measures_all_three_phases() {
        let mut steps = pings(12);
        // 90 MB delivered over 6 s: the 5 s window cuts it at 75 MB.
        steps.push(json!({"path": "/__down?bytes=90000000", "bytes": 90_000_000, "ms": 6000}));
        // 100 MB accepted over 10 s: 5 s sends about half.
        steps.push(json!({"path": "/__up", "ms": 10_000}));
        let (events, paths) = run_script(steps);
        assert_eq!(events[0], SpeedEvent::Latency(12));
        let SpeedEvent::Downloaded(down) = events[1] else {
            panic!("{events:?}")
        };
        assert!((down - 120.0).abs() < 1.0, "{down}");
        let SpeedEvent::Uploaded(up) = events[2] else {
            panic!("{events:?}")
        };
        assert!((up - 80.0).abs() < 1.0, "{up}");
        assert_eq!(paths.len(), 7);
        assert_eq!(paths[6], "/__up");
    }

    #[test]
    fn an_error_status_in_any_phase_fails_the_test() {
        let mut latency = pings(10);
        latency[2] = json!({"path": "/__down?bytes=0", "status": 503});
        let (events, _) = run_script(latency);
        assert!(matches!(events.last(), Some(SpeedEvent::Failed(m)) if m.contains("503")));
        assert_eq!(events.len(), 1);

        let mut down = pings(10);
        down.push(
            json!({"path": "/__down?bytes=90000000", "status": 503, "bytes": 1000, "ms": 10}),
        );
        let (events, _) = run_script(down);
        assert_eq!(events[0], SpeedEvent::Latency(10));
        assert!(matches!(events[1], SpeedEvent::Failed(_)));

        let mut up = pings(10);
        up.push(json!({"path": "/__down?bytes=90000000", "bytes": 90_000_000, "ms": 6000}));
        up.push(json!({"path": "/__up", "status": 503, "ms": 100}));
        let (events, _) = run_script(up);
        assert!(matches!(events[2], SpeedEvent::Failed(_)));
    }

    #[test]
    fn timeouts_fail_and_partial_results_stay_unpublished() {
        let mut steps = pings(10);
        steps[0] = json!({"path": "/__down?bytes=0", "error": "timeout"});
        let (events, _) = run_script(steps);
        assert_eq!(events, [SpeedEvent::Failed("timed out".into())]);
    }
}

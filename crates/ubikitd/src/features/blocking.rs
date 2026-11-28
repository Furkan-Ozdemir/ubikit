// SPDX-License-Identifier: GPL-3.0-or-later
//! Blocking work (disk walks, large text parsing) off the main loop, on
//! GLib's shared thread pool (D23): no thread of Ubikit's own.
//!
//! One call runs one job and resolves to its one result. Work that reports
//! progress is split into several calls awaited one after another (one per
//! group, say), and the caller posts its progress between them. A job starts
//! when it is handed over, not when its future is first polled, so the next
//! call is made only after the previous one resolved. Dropping the future
//! does not stop a running job: a job that can be cancelled checks a shared
//! `Arc<AtomicBool>`.

use futures_util::future::LocalBoxFuture;

/// A job's result, type-erased so `Blocking` stays object-safe.
pub type AnyBox = Box<dyn std::any::Any + Send>;

pub trait Blocking {
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 15
    fn run(&self, job: Box<dyn FnOnce() -> AnyBox + Send>) -> LocalBoxFuture<'static, AnyBox>;
}

/// `gio::spawn_blocking`: the result comes back on the main context the
/// call was made on.
#[cfg_attr(not(test), allow(dead_code))] // used by Task 12
pub struct GioBlocking;

impl Blocking for GioBlocking {
    fn run(&self, job: Box<dyn FnOnce() -> AnyBox + Send>) -> LocalBoxFuture<'static, AnyBox> {
        let handle = gio::spawn_blocking(job);
        Box::pin(async move {
            match handle.await {
                Ok(out) => out,
                // A panicking job is a bug: carry it on here, as if the work
                // had run on the main thread.
                Err(panic) => {
                    tracing::error!("a blocking job panicked");
                    std::panic::resume_unwind(panic)
                }
            }
        })
    }
}

/// Runs `f` through `b` and resolves to its result.
#[cfg_attr(not(test), allow(dead_code))] // used by Task 15
pub fn blocking<T: Send + 'static>(
    b: &dyn Blocking,
    f: impl FnOnce() -> T + Send + 'static,
) -> LocalBoxFuture<'static, T> {
    let job = b.run(Box::new(move || Box::new(f()) as AnyBox));
    Box::pin(async move {
        match job.await.downcast::<T>() {
            Ok(out) => *out,
            Err(_) => unreachable!("a blocking job resolves to its own result"),
        }
    })
}

/// Runs each job at once on the calling thread (unit tests).
#[cfg(test)]
pub struct InlineBlocking;

#[cfg(test)]
impl Blocking for InlineBlocking {
    fn run(&self, job: Box<dyn FnOnce() -> AnyBox + Send>) -> LocalBoxFuture<'static, AnyBox> {
        let out = job();
        Box::pin(std::future::ready(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_executor::block_on;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn blocking_inline_runs_job() {
        let ran = Arc::new(AtomicBool::new(false));
        let r = ran.clone();
        let job = blocking(&InlineBlocking, move || {
            r.store(true, Ordering::SeqCst);
            vec![1u64, 2, 3]
        });
        assert!(ran.load(Ordering::SeqCst), "the job runs at once");
        assert_eq!(block_on(job), vec![1, 2, 3]);
    }

    #[test]
    fn gio_blocking_runs_on_the_pool_and_returns_one_result_per_call() {
        let ctx = glib::MainContext::new();
        let out = ctx
            .with_thread_default(|| {
                ctx.block_on(async {
                    let main = std::thread::current().id();
                    let first = blocking(&GioBlocking, move || std::thread::current().id() != main);
                    let elsewhere = first.await;
                    let second = blocking(&GioBlocking, || "two".to_string()).await;
                    (elsewhere, second)
                })
            })
            .unwrap();
        assert_eq!(out, (true, "two".to_string()));
    }
}

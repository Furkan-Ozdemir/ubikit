// SPDX-License-Identifier: GPL-3.0-or-later
//! The one sound connection shared by every sound feature (§7.2.4, D19):
//! connects on first acquire, disconnects on last release, and coalesces
//! server events for 50 ms before telling each subscriber via `_audio`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use super::{AudioBackend, AudioError, Change, Connection, Snapshot};
use crate::app::Msg;
use crate::features::timer::Timer;

pub const COALESCE: Duration = Duration::from_millis(50);

pub struct AudioHub {
    backend: Rc<dyn AudioBackend>,
    tx: async_channel::Sender<Msg>,
    timer: Rc<dyn Timer>,
    subscribers: RefCell<BTreeSet<&'static str>>,
    pending: RefCell<Option<Change>>,
    mic_muted: Cell<bool>,
}

impl AudioHub {
    pub fn new(
        backend: Rc<dyn AudioBackend>,
        tx: async_channel::Sender<Msg>,
        timer: Rc<dyn Timer>,
    ) -> Rc<AudioHub> {
        let hub = Rc::new(AudioHub {
            backend,
            tx,
            timer,
            subscribers: RefCell::new(BTreeSet::new()),
            pending: RefCell::new(None),
            mic_muted: Cell::new(false),
        });
        let weak = Rc::downgrade(&hub);
        hub.backend.set_listener(Box::new(move |change| {
            if let Some(hub) = weak.upgrade() {
                AudioHub::on_change(&hub, change);
            }
        }));
        hub
    }

    pub fn backend(&self) -> &dyn AudioBackend {
        &*self.backend
    }

    pub fn snapshot(&self) -> Snapshot {
        self.backend.snapshot()
    }

    /// `server` field of every sound feature's state.
    pub fn server(&self) -> &'static str {
        match self.backend.connection() {
            Connection::Connected => "connected",
            Connection::Reconnecting => "reconnecting",
        }
    }

    pub async fn acquire(&self, feature: &'static str) -> Result<(), AudioError> {
        let first = self.subscribers.borrow().is_empty();
        if first {
            self.backend.connect().await?;
        }
        self.subscribers.borrow_mut().insert(feature);
        Ok(())
    }

    pub fn release(&self, feature: &'static str) {
        let now_empty = {
            let mut subs = self.subscribers.borrow_mut();
            subs.remove(feature) && subs.is_empty()
        };
        if now_empty {
            self.pending.borrow_mut().take();
            self.backend.disconnect();
        }
    }

    pub fn mic_muted(&self) -> bool {
        self.mic_muted.get()
    }

    /// mic_mute reports its state; the mixer locks the input level on it.
    pub fn set_mic_muted(&self, muted: bool) {
        if self.mic_muted.replace(muted) != muted {
            self.deliver(Change {
                policy: true,
                ..Change::default()
            });
        }
    }

    fn on_change(hub: &Rc<AudioHub>, change: Change) {
        let arm = {
            let mut pending = hub.pending.borrow_mut();
            let arm = pending.is_none();
            pending.get_or_insert_with(Change::default).merge(change);
            arm
        };
        if arm {
            let weak = Rc::downgrade(hub);
            hub.timer.after(
                COALESCE,
                Box::new(move || {
                    if let Some(hub) = weak.upgrade() {
                        hub.flush();
                    }
                }),
            );
        }
    }

    /// Delivers the pending change now (the coalescing timer calls this).
    pub fn flush(&self) {
        let pending = self.pending.borrow_mut().take();
        if let Some(change) = pending {
            self.deliver(change);
        }
    }

    fn deliver(&self, change: Change) {
        let args = serde_json::to_value(change).expect("change serializes");
        for feature in self.subscribers.borrow().iter() {
            let _ = self.tx.try_send(Msg::Internal {
                feature,
                action: "_audio",
                args: args.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::fake::FakeBackend;
    use crate::features::test_support::sink;
    use crate::features::timer::ManualTimer;
    use futures_executor::block_on;
    use serde_json::json;

    fn hub() -> (
        Rc<FakeBackend>,
        Rc<AudioHub>,
        Rc<ManualTimer>,
        async_channel::Receiver<Msg>,
    ) {
        let fake = FakeBackend::new(Default::default());
        let timer = Rc::new(ManualTimer::default());
        let (tx, rx) = async_channel::unbounded();
        let hub = AudioHub::new(fake.clone(), tx, timer.clone());
        (fake, hub, timer, rx)
    }

    fn drain(rx: &async_channel::Receiver<Msg>) -> Vec<(&'static str, serde_json::Value)> {
        let mut out = Vec::new();
        while let Ok(Msg::Internal {
            feature,
            action,
            args,
        }) = rx.try_recv()
        {
            assert_eq!(action, "_audio");
            out.push((feature, args));
        }
        out
    }

    #[test]
    fn connects_once_and_disconnects_after_the_last_release() {
        let (fake, hub, _, _) = hub();
        block_on(hub.acquire("mixer")).unwrap();
        block_on(hub.acquire("mic_mute")).unwrap();
        hub.release("mixer");
        hub.release("mixer");
        let ops: Vec<String> = fake.take_calls().into_iter().map(|c| c.op).collect();
        assert_eq!(ops, ["connect"]);
        hub.release("mic_mute");
        let ops: Vec<String> = fake.take_calls().into_iter().map(|c| c.op).collect();
        assert_eq!(ops, ["disconnect"]);
    }

    #[test]
    fn a_failed_connect_subscribes_nobody() {
        let (fake, hub, _, _) = hub();
        fake.fail_next("connect", 1);
        assert!(block_on(hub.acquire("mixer")).is_err());
        // Drain calls from the failed connect attempt
        fake.take_calls();
        // Second acquire should succeed and call connect
        block_on(hub.acquire("mixer")).unwrap();
        // Verify that connect was actually called (not skipped)
        let ops: Vec<String> = fake.take_calls().into_iter().map(|c| c.op).collect();
        assert_eq!(ops, ["connect"]);
    }

    #[test]
    fn events_are_coalesced_into_one_delivery_per_subscriber() {
        let (fake, hub, timer, rx) = hub();
        block_on(hub.acquire("mixer")).unwrap();
        block_on(hub.acquire("audio_priority")).unwrap();
        fake.add_sink(sink("a", "A"));
        fake.set_default_external(crate::audio::Direction::Output, "a");
        assert_eq!(timer.armed(), 1);
        assert!(drain(&rx).is_empty());
        timer.fire_all();
        let got = drain(&rx);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, "audio_priority");
        assert_eq!(got[0].1["sinks"], json!(true));
        assert_eq!(got[0].1["defaults"], json!(true));
        assert_eq!(got[0].1["sources"], json!(false));
    }

    #[test]
    fn mic_policy_changes_are_delivered_at_once() {
        let (_, hub, _, rx) = hub();
        block_on(hub.acquire("mixer")).unwrap();
        hub.set_mic_muted(false);
        assert!(drain(&rx).is_empty());
        hub.set_mic_muted(true);
        assert!(hub.mic_muted());
        let got = drain(&rx);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1["policy"], json!(true));
    }
}

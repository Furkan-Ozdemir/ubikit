// SPDX-License-Identifier: GPL-3.0-or-later
//! Keep Awake: holds a GNOME session inhibitor while active. If the daemon
//! dies, GNOME drops the inhibitor with the D-Bus connection.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::i18n::fill;
use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::{n_, schema_id};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    get_bool, get_u32, KEEP_AWAKE_DURATION, KEEP_AWAKE_PREVENT_IDLE, KEEP_AWAKE_PREVENT_SUSPEND,
};

pub const ID: &str = "keep_awake";
/// org.gnome.SessionManager.Inhibit flags.
pub const FLAG_SUSPEND: u32 = 4;
pub const FLAG_IDLE: u32 = 8;
/// Longest timed activation: one day. The timer takes milliseconds in a u32
/// (about 49 days), so larger values would expire early.
const MAX_MINUTES: u64 = 24 * 60;
const MAX_SECONDS: u64 = 24 * 60 * 60;
const REASON: &str = n_("Keep Awake is on");

#[async_trait(?Send)]
pub trait Inhibitor {
    async fn inhibit(&self, reason: &str, flags: u32) -> Result<u32, String>;
    async fn uninhibit(&self, cookie: u32) -> Result<(), String>;
}

/// Delivers `expire {token}` back to this feature once `after` has passed.
pub trait Scheduler {
    fn schedule(&self, after: Duration, token: u64);
}

pub struct KeepAwake<I, S> {
    inhibitor: I,
    scheduler: S,
    now: fn() -> u64,
    cookie: Option<u32>,
    flags: u32,
    until: Option<u64>,
    /// Bumped on every (de)activation so stale timers are ignored.
    token: u64,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl<I: Inhibitor, S: Scheduler> KeepAwake<I, S> {
    pub fn new(inhibitor: I, scheduler: S) -> Self {
        Self::with_clock(inhibitor, scheduler, unix_now)
    }

    pub fn with_clock(inhibitor: I, scheduler: S, now: fn() -> u64) -> Self {
        KeepAwake {
            inhibitor,
            scheduler,
            now,
            cookie: None,
            flags: 0,
            until: None,
            token: 0,
        }
    }

    fn wanted_flags(ctx: &FeatureCtx<'_>) -> u32 {
        let schema = schema_id(ID);
        let mut flags = 0;
        if get_bool(ctx.settings, &schema, KEEP_AWAKE_PREVENT_SUSPEND).unwrap_or(true) {
            flags |= FLAG_SUSPEND;
        }
        if get_bool(ctx.settings, &schema, KEEP_AWAKE_PREVENT_IDLE).unwrap_or(true) {
            flags |= FLAG_IDLE;
        }
        flags
    }

    /// Seconds to stay awake, `None` for "until turned off". `seconds` wins
    /// over `minutes`; without either, the default-duration setting applies.
    fn duration(ctx: &FeatureCtx<'_>, args: &Value) -> Result<Option<u64>, InvokeError> {
        let read = |name: &str, limit: u64| -> Result<Option<u64>, InvokeError> {
            match args.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => {
                    let n = v.as_u64().ok_or_else(|| {
                        InvokeError::InvalidArgs(fill(
                            &gettext("{} must be a non-negative integer"),
                            &[name],
                        ))
                    })?;
                    if n > limit {
                        return Err(InvokeError::InvalidArgs(fill(
                            &gettext("{} must be at most {}"),
                            &[name, &limit.to_string()],
                        )));
                    }
                    Ok(Some(n))
                }
            }
        };
        let seconds = match (read("seconds", MAX_SECONDS)?, read("minutes", MAX_MINUTES)?) {
            (Some(s), _) => s,
            (None, Some(m)) => m.saturating_mul(60),
            (None, None) => {
                u64::from(get_u32(ctx.settings, &schema_id(ID), KEEP_AWAKE_DURATION).unwrap_or(0))
                    * 60
            }
        };
        Ok((seconds > 0).then_some(seconds))
    }

    async fn activate(
        &mut self,
        ctx: &FeatureCtx<'_>,
        duration: Option<u64>,
    ) -> Result<(), InvokeError> {
        if self.cookie.is_none() {
            let flags = Self::wanted_flags(ctx);
            if flags == 0 {
                return Err(InvokeError::Failed(gettext(
                    "Nothing to prevent: turn on screen or suspend prevention in Keep Awake settings.",
                )));
            }
            self.cookie = Some(
                self.inhibitor
                    .inhibit(&gettext(REASON), flags)
                    .await
                    .map_err(InvokeError::Failed)?,
            );
            self.flags = flags;
        }
        self.token += 1;
        self.until = duration.map(|d| (self.now)().saturating_add(d));
        if let Some(d) = duration {
            self.scheduler.schedule(Duration::from_secs(d), self.token);
        }
        Ok(())
    }

    async fn deactivate(&mut self) {
        self.token += 1;
        self.until = None;
        if let Some(cookie) = self.cookie.take() {
            if let Err(e) = self.inhibitor.uninhibit(cookie).await {
                tracing::warn!("cannot release inhibitor {cookie}: {e}");
            }
        }
    }
}

#[async_trait(?Send)]
impl<I: Inhibitor, S: Scheduler> Feature for KeepAwake<I, S> {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, _ctx: &FeatureCtx<'_>) -> Result<(), String> {
        // Nothing runs until the user turns it on.
        Ok(())
    }

    async fn stop(&mut self) {
        self.deactivate().await;
    }

    async fn invoke(
        &mut self,
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "toggle" => {
                if self.cookie.is_some() {
                    self.deactivate().await;
                } else {
                    let duration = Self::duration(ctx, &Value::Null)?;
                    self.activate(ctx, duration).await?;
                }
            }
            "activate" => {
                let duration = Self::duration(ctx, &args)?;
                self.activate(ctx, duration).await?;
            }
            "deactivate" => self.deactivate().await,
            "expire" => {
                if args.get("token").and_then(Value::as_u64) == Some(self.token)
                    && self.cookie.is_some()
                {
                    self.deactivate().await;
                }
            }
            other => return Err(InvokeError::UnknownAction(other.into())),
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        let Some(old) = self.cookie else { return };
        let flags = Self::wanted_flags(ctx);
        if flags == self.flags {
            return;
        }
        if flags == 0 {
            self.deactivate().await;
            return;
        }
        // Take the new inhibitor before dropping the old one: no gap.
        match self.inhibitor.inhibit(&gettext(REASON), flags).await {
            Ok(cookie) => {
                self.cookie = Some(cookie);
                self.flags = flags;
                if let Err(e) = self.inhibitor.uninhibit(old).await {
                    tracing::warn!("cannot release inhibitor {old}: {e}");
                }
            }
            Err(e) => tracing::warn!("cannot update the inhibitor: {e}"),
        }
    }

    fn state(&self) -> Map<String, Value> {
        let mut state = Map::new();
        state.insert("active".into(), json!(self.cookie.is_some()));
        state.insert("until".into(), json!(self.until));
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_executor::block_on;
    use std::cell::RefCell;
    use std::rc::Rc;
    use ubikit_core::settings::{MemoryBackend, SettingValue, SettingsBackend};

    #[derive(Default)]
    struct Calls {
        log: RefCell<Vec<String>>,
        next: RefCell<u32>,
        fail: RefCell<bool>,
    }

    struct FakeInhibitor(Rc<Calls>);

    #[async_trait(?Send)]
    impl Inhibitor for FakeInhibitor {
        async fn inhibit(&self, _reason: &str, flags: u32) -> Result<u32, String> {
            if *self.0.fail.borrow() {
                return Err("no session manager".into());
            }
            let mut next = self.0.next.borrow_mut();
            *next += 1;
            self.0
                .log
                .borrow_mut()
                .push(format!("inhibit {flags} -> {}", *next));
            Ok(*next)
        }
        async fn uninhibit(&self, cookie: u32) -> Result<(), String> {
            self.0.log.borrow_mut().push(format!("uninhibit {cookie}"));
            Ok(())
        }
    }

    type Timers = Rc<RefCell<Vec<(u64, u64)>>>;

    struct FakeScheduler(Timers);

    impl Scheduler for FakeScheduler {
        fn schedule(&self, after: Duration, token: u64) {
            self.0.borrow_mut().push((after.as_secs(), token));
        }
    }

    type Subject = KeepAwake<FakeInhibitor, FakeScheduler>;

    fn setup() -> (Subject, Rc<Calls>, Timers, MemoryBackend) {
        let calls = Rc::new(Calls::default());
        let timers: Timers = Rc::new(RefCell::new(Vec::new()));
        let ka = KeepAwake::with_clock(
            FakeInhibitor(calls.clone()),
            FakeScheduler(timers.clone()),
            || 1000,
        );
        (ka, calls, timers, MemoryBackend::with_defaults())
    }

    fn ctx(b: &MemoryBackend) -> FeatureCtx<'_> {
        FeatureCtx {
            settings: b,
            writes: Box::leak(Box::default()),
        }
    }

    fn set(b: &mut MemoryBackend, key: &str, value: SettingValue) {
        b.set(&schema_id(ID), key, value).unwrap();
    }

    #[test]
    fn toggle_inhibits_idle_and_suspend_until_turned_off() {
        let (mut ka, calls, timers, b) = setup();
        let state = block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        assert_eq!(state, json!({"active": true, "until": null}));
        assert_eq!(*calls.log.borrow(), vec!["inhibit 12 -> 1"]);
        assert!(timers.borrow().is_empty());

        let state = block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        assert_eq!(state, json!({"active": false, "until": null}));
        assert_eq!(*calls.log.borrow(), vec!["inhibit 12 -> 1", "uninhibit 1"]);
    }

    #[test]
    fn timed_activation_expires_only_with_the_current_token() {
        let (mut ka, calls, timers, b) = setup();
        let state = block_on(ka.invoke(&ctx(&b), "activate", json!({"minutes": 15}))).unwrap();
        assert_eq!(state, json!({"active": true, "until": 1900}));
        assert_eq!(*timers.borrow(), vec![(900, 1)]);

        block_on(ka.invoke(&ctx(&b), "expire", json!({"token": 0}))).unwrap();
        assert_eq!(ka.state()["active"], true);

        let state = block_on(ka.invoke(&ctx(&b), "expire", json!({"token": 1}))).unwrap();
        assert_eq!(state["active"], false);
        assert_eq!(calls.log.borrow().last().unwrap(), "uninhibit 1");
    }

    #[test]
    fn seconds_win_and_default_duration_applies_to_toggle() {
        let (mut ka, _calls, timers, mut b) = setup();
        block_on(ka.invoke(&ctx(&b), "activate", json!({"seconds": 2, "minutes": 5}))).unwrap();
        assert_eq!(*timers.borrow(), vec![(2, 1)]);
        block_on(ka.invoke(&ctx(&b), "deactivate", json!({}))).unwrap();

        set(&mut b, KEEP_AWAKE_DURATION, SettingValue::U32(30));
        block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        assert_eq!(timers.borrow().last(), Some(&(1800, 3)));
    }

    #[test]
    fn durations_are_bounded_to_one_day() {
        let (mut ka, _calls, timers, b) = setup();
        for (arg, limit, secs) in [("minutes", 1440, 86_400), ("seconds", 86_400, 86_400)] {
            block_on(ka.invoke(&ctx(&b), "activate", json!({ arg: limit }))).unwrap();
            assert_eq!(timers.borrow().last().map(|t| t.0), Some(secs));
            let err = block_on(ka.invoke(&ctx(&b), "activate", json!({ arg: limit + 1 })));
            match err {
                Err(InvokeError::InvalidArgs(msg)) => {
                    assert!(msg.contains(&limit.to_string()), "{msg}")
                }
                other => panic!("expected InvalidArgs for {arg}, got {other:?}"),
            }
        }
    }

    #[test]
    fn reactivating_resets_the_timer_without_a_second_inhibitor() {
        let (mut ka, calls, timers, b) = setup();
        block_on(ka.invoke(&ctx(&b), "activate", json!({"minutes": 15}))).unwrap();
        let state = block_on(ka.invoke(&ctx(&b), "activate", json!({"minutes": 0}))).unwrap();
        assert_eq!(state, json!({"active": true, "until": null}));
        assert_eq!(calls.log.borrow().len(), 1);
        assert_eq!(timers.borrow().len(), 1);
    }

    #[test]
    fn follows_inhibit_settings() {
        let (mut ka, calls, _timers, mut b) = setup();
        set(&mut b, KEEP_AWAKE_PREVENT_IDLE, SettingValue::Bool(false));
        block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        assert_eq!(*calls.log.borrow(), vec!["inhibit 4 -> 1"]);

        set(&mut b, KEEP_AWAKE_PREVENT_IDLE, SettingValue::Bool(true));
        block_on(ka.settings_changed(&ctx(&b)));
        assert_eq!(
            *calls.log.borrow(),
            vec!["inhibit 4 -> 1", "inhibit 12 -> 2", "uninhibit 1"]
        );

        set(&mut b, KEEP_AWAKE_PREVENT_IDLE, SettingValue::Bool(false));
        set(
            &mut b,
            KEEP_AWAKE_PREVENT_SUSPEND,
            SettingValue::Bool(false),
        );
        block_on(ka.settings_changed(&ctx(&b)));
        assert_eq!(calls.log.borrow().last().unwrap(), "uninhibit 2");
        assert_eq!(ka.state()["active"], false);

        assert!(matches!(
            block_on(ka.invoke(&ctx(&b), "toggle", json!({}))),
            Err(InvokeError::Failed(_))
        ));
    }

    #[test]
    fn inhibitor_failure_is_reported() {
        let (mut ka, calls, _timers, b) = setup();
        *calls.fail.borrow_mut() = true;
        assert_eq!(
            block_on(ka.invoke(&ctx(&b), "toggle", json!({}))),
            Err(InvokeError::Failed("no session manager".into()))
        );
        assert_eq!(ka.state()["active"], false);
    }

    #[test]
    fn stop_releases_the_inhibitor() {
        let (mut ka, calls, _timers, b) = setup();
        block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        block_on(ka.stop());
        assert_eq!(calls.log.borrow().last().unwrap(), "uninhibit 1");
        assert_eq!(ka.state()["active"], false);
    }

    #[test]
    fn rejects_bad_arguments_and_actions() {
        let (mut ka, _calls, _timers, b) = setup();
        assert!(matches!(
            block_on(ka.invoke(&ctx(&b), "activate", json!({"minutes": -1}))),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert_eq!(
            block_on(ka.invoke(&ctx(&b), "dance", json!({}))),
            Err(InvokeError::UnknownAction("dance".into()))
        );
    }
}

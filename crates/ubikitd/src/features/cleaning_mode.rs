// SPDX-License-Identifier: GPL-3.0-or-later
//! cleaning_mode: lock requests and the lock state the shell reports
//! (Phase 6 spec §9, §13.3).

use std::rc::Rc;

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::cleaning::{CleaningPrefs, AUTO_UNLOCK_DEFAULT, END_REASONS};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};

use super::args::{bool_arg, invalid, str_arg};
use crate::desktop::WallClock;

pub const ID: &str = "cleaning_mode";

/// Cleaning Mode (spec §9): the shell owns the lock; the service carries
/// the preferences, the settings app's lock requests (`lock_seq`) and the
/// lock state the shell reports. Nothing is persisted.
pub struct CleaningMode {
    clock: Rc<dyn WallClock>,
    prefs: CleaningPrefs,
    /// Monotonic for the life of the process; `stop` keeps it so an old
    /// request never locks again (§9.5).
    lock_seq: u64,
    active: bool,
    since: Option<f64>,
    last_end: Option<(&'static str, f64)>,
}

impl CleaningMode {
    pub fn new(clock: Rc<dyn WallClock>) -> Self {
        CleaningMode {
            clock,
            prefs: CleaningPrefs {
                keep_screen_visible: false,
                auto_unlock_minutes: AUTO_UNLOCK_DEFAULT,
                show_in_panel: true,
            },
            lock_seq: 0,
            active: false,
            since: None,
            last_end: None,
        }
    }

    fn report_active(&mut self, args: &Value) -> Result<(), InvokeError> {
        if bool_arg(args, "active")? {
            self.active = true;
            self.since = Some(self.clock.now());
            tracing::info!("cleaning mode started");
            return Ok(());
        }
        let given = str_arg(args, "reason")?;
        let reason = END_REASONS
            .iter()
            .copied()
            .find(|r| *r == given)
            .ok_or_else(|| invalid("reason"))?;
        self.active = false;
        self.since = None;
        self.last_end = Some((reason, self.clock.now()));
        tracing::info!("cleaning mode ended: {reason}");
        Ok(())
    }
}

#[async_trait(?Send)]
impl Feature for CleaningMode {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.prefs = CleaningPrefs::read(ctx.settings);
        Ok(())
    }

    async fn stop(&mut self) {
        self.active = false;
        self.since = None;
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "lock" => self.lock_seq += 1,
            "report_active" => self.report_active(&args)?,
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.prefs = CleaningPrefs::read(ctx.settings);
    }

    fn state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert(
            "keep_screen_visible".into(),
            json!(self.prefs.keep_screen_visible),
        );
        m.insert(
            "auto_unlock_minutes".into(),
            json!(self.prefs.auto_unlock_minutes),
        );
        m.insert("show_in_panel".into(), json!(self.prefs.show_in_panel));
        m.insert("lock_seq".into(), json!(self.lock_seq));
        m.insert("active".into(), json!(self.active));
        m.insert("since".into(), json!(self.since));
        m.insert(
            "last_end".into(),
            match self.last_end {
                Some((reason, at)) => json!({"reason": reason, "at": at}),
                None => Value::Null,
            },
        );
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::fake::FakeDesktop;
    use futures_executor::block_on;
    use std::cell::RefCell;
    use ubikit_core::catalog::schema_id;
    use ubikit_core::cleaning::VISIBLE_MODE;
    use ubikit_core::feature::SettingWrite;
    use ubikit_core::settings::{
        MemoryBackend, SettingValue, SettingsBackend, CM_AUTO_UNLOCK_MINUTES,
        CM_KEEP_SCREEN_VISIBLE, CM_SHOW_IN_PANEL,
    };

    fn ctx<'a>(b: &'a MemoryBackend, w: &'a RefCell<Vec<SettingWrite>>) -> FeatureCtx<'a> {
        FeatureCtx {
            settings: b,
            writes: w,
        }
    }

    fn started(
        b: &MemoryBackend,
        w: &RefCell<Vec<SettingWrite>>,
    ) -> (Rc<FakeDesktop>, CleaningMode) {
        let d = FakeDesktop::new();
        let mut f = CleaningMode::new(d.clone());
        block_on(f.start(&ctx(b, w))).unwrap();
        (d, f)
    }

    fn wall(d: &FakeDesktop, unix: f64) {
        d.apply(&json!({"op": "desk_wall", "unix": unix})).unwrap();
    }

    #[test]
    fn lock_counts_up() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let (_d, mut f) = started(&b, &w);
        assert_eq!(Value::Object(f.state())["lock_seq"], 0);
        block_on(f.invoke(&ctx(&b, &w), "lock", json!({}))).unwrap();
        let s = block_on(f.invoke(&ctx(&b, &w), "lock", json!({}))).unwrap();
        assert_eq!(s["lock_seq"], 2);
        assert_eq!(s["active"], false);
        assert!(w.borrow().is_empty(), "cleaning_mode never writes settings");
    }

    #[test]
    fn report_active_records_start_and_end() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let (d, mut f) = started(&b, &w);
        let s = Value::Object(f.state());
        assert_eq!(
            (s["since"].clone(), s["last_end"].clone()),
            (Value::Null, Value::Null)
        );
        wall(&d, 1000.0);
        let s = block_on(f.invoke(&ctx(&b, &w), "report_active", json!({"active": true}))).unwrap();
        assert_eq!(s["active"], true);
        assert_eq!(s["since"], 1000.0);
        wall(&d, 1060.0);
        let s = block_on(f.invoke(
            &ctx(&b, &w),
            "report_active",
            json!({"active": false, "reason": "escape"}),
        ))
        .unwrap();
        assert_eq!(s["active"], false);
        assert_eq!(s["since"], Value::Null);
        assert_eq!(s["last_end"], json!({"reason": "escape", "at": 1060.0}));
    }

    #[test]
    fn report_active_validates() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let (_d, mut f) = started(&b, &w);
        for args in [
            json!({}),
            json!({"active": false, "reason": "nope"}),
            json!({"active": false}),
        ] {
            assert!(
                matches!(
                    block_on(f.invoke(&ctx(&b, &w), "report_active", args.clone())),
                    Err(InvokeError::InvalidArgs(_))
                ),
                "{args}"
            );
        }
        assert!(block_on(f.invoke(
            &ctx(&b, &w),
            "report_active",
            json!({"active": false, "reason": "grab_failed"}),
        ))
        .is_ok());
        assert_eq!(
            block_on(f.invoke(&ctx(&b, &w), "dance", json!({}))),
            Err(InvokeError::UnknownAction("dance".into()))
        );
    }

    #[test]
    fn state_follows_prefs() {
        let mut b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let (_d, mut f) = started(&b, &w);
        let s = Value::Object(f.state());
        assert_eq!(s["auto_unlock_minutes"], 5);
        assert_eq!(s["show_in_panel"], true);
        assert_eq!(s["keep_screen_visible"], false);
        let id = schema_id(ID);
        b.set(&id, CM_AUTO_UNLOCK_MINUTES, SettingValue::U32(99))
            .unwrap();
        b.set(&id, CM_SHOW_IN_PANEL, SettingValue::Bool(false))
            .unwrap();
        b.set(&id, CM_KEEP_SCREEN_VISIBLE, SettingValue::Bool(true))
            .unwrap();
        block_on(f.settings_changed(&ctx(&b, &w)));
        let s = Value::Object(f.state());
        assert_eq!(s["auto_unlock_minutes"], 5);
        assert_eq!(s["show_in_panel"], false);
        // The key is true now, so the G2 result decides.
        assert_eq!(s["keep_screen_visible"], VISIBLE_MODE);
    }

    #[test]
    fn stop_clears_the_lock_but_not_the_counter() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let (_d, mut f) = started(&b, &w);
        block_on(f.invoke(&ctx(&b, &w), "lock", json!({}))).unwrap();
        block_on(f.invoke(&ctx(&b, &w), "report_active", json!({"active": true}))).unwrap();
        block_on(f.stop());
        block_on(f.start(&ctx(&b, &w))).unwrap();
        let s = Value::Object(f.state());
        assert_eq!(s["active"], false);
        assert_eq!(s["since"], Value::Null);
        assert_eq!(s["lock_seq"], 1);
    }
}

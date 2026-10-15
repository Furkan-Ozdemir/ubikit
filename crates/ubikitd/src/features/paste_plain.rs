// SPDX-License-Identifier: GPL-3.0-or-later
//! paste_plain: per-app rules and shortcut state (§8, §15.2).

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::clipboard::paste_rules::{self, Rule};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{get_str_list, PP_SHORTCUT};

use super::args::bool_arg;
use super::output_switcher::rejected_shortcut;

pub const ID: &str = "paste_plain";
pub const RESTORE_DELAY_MS: u32 = 500;

/// Paste as Plain Text (spec §15.2): the shell does the pasting; the
/// service publishes the resolved app rules and the shortcut status.
pub struct PastePlain {
    shortcut: Vec<String>,
    shortcut_error: Option<String>,
    rules: Vec<Rule>,
}

impl PastePlain {
    pub fn new() -> Self {
        PastePlain {
            shortcut: Vec::new(),
            shortcut_error: None,
            rules: Vec::new(),
        }
    }

    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        self.shortcut = get_str_list(ctx.settings, &schema_id(ID), PP_SHORTCUT).unwrap_or_default();
        self.rules = paste_rules::read(ctx.settings);
    }
}

impl Default for PastePlain {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait(?Send)]
impl Feature for PastePlain {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.shortcut_error = None;
        self.read(ctx);
        Ok(())
    }

    async fn stop(&mut self) {}

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "shortcut_status" => {
                let ok = bool_arg(&args, "ok")?;
                self.shortcut_error = (!ok).then(rejected_shortcut);
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read(ctx);
    }

    fn state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        // The feature is the shortcut: always on and ready (spec §15.2).
        m.insert("shortcut_enabled".into(), json!(true));
        m.insert("shortcut".into(), json!(self.shortcut.first()));
        m.insert("shortcut_ready".into(), json!(true));
        m.insert("shortcut_error".into(), json!(self.shortcut_error));
        m.insert("restore_delay_ms".into(), json!(RESTORE_DELAY_MS));
        m.insert("rules".into(), paste_rules::to_json(&self.rules));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_executor::block_on;
    use std::cell::RefCell;
    use ubikit_core::feature::SettingWrite;
    use ubikit_core::settings::{
        MemoryBackend, SettingValue, SettingsBackend, PP_APP_RULES, PP_SHORTCUT,
    };

    fn ctx<'a>(b: &'a MemoryBackend, w: &'a RefCell<Vec<SettingWrite>>) -> FeatureCtx<'a> {
        FeatureCtx {
            settings: b,
            writes: w,
        }
    }

    #[test]
    fn state_publishes_the_shortcut_and_the_resolved_rules() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let mut f = PastePlain::new();
        block_on(f.start(&ctx(&b, &w))).unwrap();
        let s = Value::Object(f.state());
        assert_eq!(s["shortcut_enabled"], true);
        assert_eq!(s["shortcut_ready"], true);
        assert_eq!(s["shortcut"], "<Control><Shift>v");
        assert_eq!(s["shortcut_error"], Value::Null);
        assert_eq!(s["restore_delay_ms"], 500);
        assert_eq!(s["rules"].as_array().unwrap().len(), 26);
        assert_eq!(s["rules"][0]["app"], "firefox");
    }

    #[test]
    fn settings_changes_are_picked_up() {
        let mut b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let mut f = PastePlain::new();
        block_on(f.start(&ctx(&b, &w))).unwrap();
        let schema = ubikit_core::catalog::schema_id(ID);
        b.set(
            &schema,
            PP_APP_RULES,
            SettingValue::Str(r#"{"firefox": "generic"}"#.into()),
        )
        .unwrap();
        b.set(&schema, PP_SHORTCUT, SettingValue::StrList(vec![]))
            .unwrap();
        block_on(f.settings_changed(&ctx(&b, &w)));
        let s = Value::Object(f.state());
        assert_eq!(s["shortcut"], Value::Null);
        let firefox = s["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["app"] == "firefox")
            .unwrap()
            .clone();
        assert_eq!(firefox["mode"], "generic");
        assert_eq!(firefox["source"], "user");
    }

    #[test]
    fn shortcut_status_and_unknown_actions() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let mut f = PastePlain::new();
        block_on(f.start(&ctx(&b, &w))).unwrap();
        let out = block_on(f.invoke(
            &ctx(&b, &w),
            "shortcut_status",
            serde_json::json!({"ok": false}),
        ))
        .unwrap();
        assert_eq!(
            out["shortcut_error"],
            "The system rejected this shortcut. Choose another one."
        );
        let out = block_on(f.invoke(
            &ctx(&b, &w),
            "shortcut_status",
            serde_json::json!({"ok": true}),
        ))
        .unwrap();
        assert_eq!(out["shortcut_error"], Value::Null);
        assert!(matches!(
            block_on(f.invoke(&ctx(&b, &w), "shortcut_status", serde_json::json!({}))),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert_eq!(
            block_on(f.invoke(&ctx(&b, &w), "dance", serde_json::json!({}))),
            Err(InvokeError::UnknownAction("dance".into()))
        );
        assert!(w.borrow().is_empty(), "paste_plain never writes settings");
    }
}

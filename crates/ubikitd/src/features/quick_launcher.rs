// SPDX-License-Identifier: GPL-3.0-or-later
//! quick_launcher: the quick panel layout and open requests (Phase 6 spec
//! §7, §13.1).

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::quick_launcher::{clean_layout, LauncherPrefs};
use ubikit_core::settings::{SettingValue, QL_HIDDEN_ITEMS, QL_ITEM_ORDER};

use super::args::{bool_arg, invalid};
use super::output_switcher::rejected_shortcut;

pub const ID: &str = "quick_launcher";

/// Quick Panel (spec §7): the shell draws the panel; the service carries
/// the preferences, the cleaned layout, the settings app's open requests
/// (`open_seq`) and the shortcut status. The extension never writes
/// settings: `set_layout` stores the layout through `ctx.set`.
pub struct QuickLauncher {
    prefs: LauncherPrefs,
    shortcut_error: Option<String>,
    /// Monotonic for the life of the process; `stop` keeps it so an old
    /// request never opens the panel again.
    open_seq: u64,
    /// A saved layout that needed cleaning was reported (once, §11.5).
    warned: bool,
}

impl QuickLauncher {
    pub fn new() -> Self {
        QuickLauncher {
            prefs: LauncherPrefs {
                shortcut_enabled: true,
                shortcut: vec!["<Control><Super>v".into()],
                show_in_panel: true,
                layout: clean_layout(&[], &[]),
            },
            shortcut_error: None,
            open_seq: 0,
            warned: false,
        }
    }

    /// Reads the keys; a saved layout that needed cleaning is used cleaned,
    /// reported once and not rewritten (spec §11.5).
    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        self.prefs = LauncherPrefs::read(ctx.settings);
        if self.prefs.layout.dropped && !self.warned {
            self.warned = true;
            tracing::warn!(
                "the saved quick panel layout has unknown, repeated or extra ids; ignoring them"
            );
        }
    }
}

/// An array of strings; anything else is `InvalidArgs`.
fn str_list(args: &Value, name: &str) -> Result<Vec<String>, InvokeError> {
    args.get(name)
        .and_then(Value::as_array)
        .and_then(|a| {
            a.iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| invalid(name))
}

impl Default for QuickLauncher {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait(?Send)]
impl Feature for QuickLauncher {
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
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "set_layout" => {
                let order = str_list(&args, "order")?;
                let hidden = str_list(&args, "hidden")?;
                let cleaned = clean_layout(&order, &hidden);
                let schema = schema_id(ID);
                ctx.set(
                    &schema,
                    QL_ITEM_ORDER,
                    SettingValue::StrList(cleaned.layout.order.clone()),
                );
                ctx.set(
                    &schema,
                    QL_HIDDEN_ITEMS,
                    SettingValue::StrList(cleaned.layout.hidden.clone()),
                );
                self.prefs.layout = cleaned;
            }
            "open" => self.open_seq += 1,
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
        let p = &self.prefs;
        let mut m = Map::new();
        m.insert("shortcut_enabled".into(), json!(p.shortcut_enabled));
        m.insert("shortcut".into(), json!(p.shortcut.first()));
        // Mutter grabs the key itself; nothing else has to be ready (§14.1).
        m.insert("shortcut_ready".into(), json!(true));
        m.insert("shortcut_error".into(), json!(self.shortcut_error));
        m.insert("show_in_panel".into(), json!(p.show_in_panel));
        m.insert("open_seq".into(), json!(self.open_seq));
        m.insert("order".into(), json!(p.layout.layout.order));
        m.insert("hidden".into(), json!(p.layout.layout.hidden));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_executor::block_on;
    use std::cell::RefCell;
    use ubikit_core::feature::SettingWrite;
    use ubikit_core::quick_launcher::ITEMS;
    use ubikit_core::settings::{MemoryBackend, SettingsBackend};

    fn ctx<'a>(b: &'a MemoryBackend, w: &'a RefCell<Vec<SettingWrite>>) -> FeatureCtx<'a> {
        FeatureCtx {
            settings: b,
            writes: w,
        }
    }

    fn started(b: &MemoryBackend, w: &RefCell<Vec<SettingWrite>>) -> QuickLauncher {
        let mut f = QuickLauncher::new();
        block_on(f.start(&ctx(b, w))).unwrap();
        f
    }

    fn written(w: &RefCell<Vec<SettingWrite>>, key: &str) -> Vec<String> {
        match w.borrow().iter().find(|x| x.key == key) {
            Some(SettingWrite {
                schema,
                value: SettingValue::StrList(v),
                ..
            }) => {
                assert_eq!(schema, &schema_id(ID));
                v.clone()
            }
            other => panic!("{key}: {other:?}"),
        }
    }

    #[test]
    fn set_layout_writes_the_cleaned_lists() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let mut f = started(&b, &w);
        // `keep_awake` after `shelf` keeps `shelf` first (see the core's
        // `unknown_and_repeated_ids_are_dropped`).
        let s = block_on(f.invoke(
            &ctx(&b, &w),
            "set_layout",
            json!({"order": ["shelf", "keep_awake", "nope"], "hidden": ["mic_mute", "nope"]}),
        ))
        .unwrap();
        let order = written(&w, QL_ITEM_ORDER);
        assert_eq!((order.len(), order[0].as_str()), (17, "shelf"));
        assert_eq!(written(&w, QL_HIDDEN_ITEMS), ["mic_mute"]);
        assert_eq!(s["order"], json!(order));
        assert_eq!(s["hidden"], json!(["mic_mute"]));
        assert_eq!(Value::Object(f.state()), s);
    }

    #[test]
    fn set_layout_validates() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let mut f = started(&b, &w);
        for args in [
            json!({"order": "x", "hidden": []}),
            json!({}),
            json!({"order": [], "hidden": [1]}),
        ] {
            assert!(
                matches!(
                    block_on(f.invoke(&ctx(&b, &w), "set_layout", args.clone())),
                    Err(InvokeError::InvalidArgs(_))
                ),
                "{args}"
            );
        }
        assert!(w.borrow().is_empty());
        assert_eq!(
            block_on(f.invoke(&ctx(&b, &w), "dance", json!({}))),
            Err(InvokeError::UnknownAction("dance".into()))
        );
    }

    #[test]
    fn open_counts_up() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let mut f = started(&b, &w);
        assert_eq!(Value::Object(f.state())["open_seq"], 0);
        block_on(f.invoke(&ctx(&b, &w), "open", json!({}))).unwrap();
        let s = block_on(f.invoke(&ctx(&b, &w), "open", json!({}))).unwrap();
        assert_eq!(s["open_seq"], 2);
        block_on(f.stop());
        block_on(f.start(&ctx(&b, &w))).unwrap();
        assert_eq!(Value::Object(f.state())["open_seq"], 2);
        assert!(w.borrow().is_empty(), "open writes no settings");
    }

    #[test]
    fn state_has_every_field() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let f = started(&b, &w);
        let s = Value::Object(f.state());
        for key in [
            "shortcut_enabled",
            "shortcut",
            "shortcut_ready",
            "shortcut_error",
            "show_in_panel",
            "open_seq",
            "order",
            "hidden",
        ] {
            assert!(s.get(key).is_some(), "{key}");
        }
        assert_eq!(s["shortcut"], "<Control><Super>v");
        assert_eq!(
            (
                s["shortcut_enabled"].clone(),
                s["shortcut_ready"].clone(),
                s["shortcut_error"].clone(),
                s["show_in_panel"].clone()
            ),
            (json!(true), json!(true), Value::Null, json!(true))
        );
        assert_eq!(s["order"], json!(ITEMS));
        assert_eq!(s["hidden"], json!([]));
    }

    #[test]
    fn a_saved_layout_is_cleaned_but_not_rewritten() {
        let mut b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let mut f = started(&b, &w);
        let id = schema_id(ID);
        b.set(
            &id,
            QL_ITEM_ORDER,
            SettingValue::StrList(vec!["shelf".into(), "keep_awake".into(), "island".into()]),
        )
        .unwrap();
        b.set(
            &id,
            QL_HIDDEN_ITEMS,
            SettingValue::StrList(vec!["window_layout".into()]),
        )
        .unwrap();
        block_on(f.settings_changed(&ctx(&b, &w)));
        let s = Value::Object(f.state());
        assert_eq!(s["order"].as_array().unwrap().len(), 17);
        assert_eq!(s["order"][0], "shelf");
        assert_eq!(s["hidden"], json!([]));
        assert!(w.borrow().is_empty(), "the keys are not rewritten");
    }

    #[test]
    fn rejected_shortcut_is_reported() {
        let b = MemoryBackend::with_defaults();
        let w = RefCell::new(Vec::new());
        let mut f = started(&b, &w);
        let s = block_on(f.invoke(&ctx(&b, &w), "shortcut_status", json!({"ok": false}))).unwrap();
        assert_eq!(s["shortcut_error"], rejected_shortcut());
        let s = block_on(f.invoke(&ctx(&b, &w), "shortcut_status", json!({"ok": true}))).unwrap();
        assert_eq!(s["shortcut_error"], Value::Null);
        assert!(matches!(
            block_on(f.invoke(&ctx(&b, &w), "shortcut_status", json!({}))),
            Err(InvokeError::InvalidArgs(_))
        ));
    }
}

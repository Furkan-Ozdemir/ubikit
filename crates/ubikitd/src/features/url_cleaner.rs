// SPDX-License-Identifier: GPL-3.0-or-later
//! url_cleaner: cleans copied links for the Shell (§9, §15.3).

use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{get_bool, UC_SHOW_IN_PANEL};
use ubikit_core::url_clean::{can_rewrite_html, outcome, Outcome, Rules};

use super::args::{invalid, str_arg};

pub const ID: &str = "url_cleaner";
/// Names kept in `last_removed`, which every state signal carries.
const MAX_LAST_REMOVED: usize = 32;

pub struct UrlCleaner {
    rules: Rules,
    show_in_panel: bool,
    last_removed: Vec<String>,
    last_cleaned_at: Option<u64>,
}

impl Default for UrlCleaner {
    fn default() -> Self {
        Self::new()
    }
}

/// An optional argument of one JSON type; present with another type is an error.
fn optional<'a, T>(
    args: &'a Value,
    name: &str,
    get: impl Fn(&'a Value) -> Option<T>,
) -> Result<Option<T>, InvokeError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => get(v).map(Some).ok_or_else(|| invalid(name)),
    }
}

impl UrlCleaner {
    pub fn new() -> Self {
        UrlCleaner {
            rules: Rules::builtin(),
            show_in_panel: true,
            last_removed: Vec::new(),
            last_cleaned_at: None,
        }
    }

    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        self.rules = Rules::from_settings(ctx.settings);
        self.show_in_panel =
            get_bool(ctx.settings, &schema_id(ID), UC_SHOW_IN_PANEL).unwrap_or(true);
    }

    /// §9.3 (automatic, from the Shell) and §9.4 (manual, from cards and settings).
    fn clean(&mut self, args: &Value) -> Result<Value, InvokeError> {
        let text = str_arg(args, "text")?;
        let html = optional(args, "html", Value::as_str)?;
        let auto = optional(args, "auto", Value::as_bool)?.unwrap_or(false);
        let (result, cleaned) = outcome(text, &self.rules);
        let changed = result == Outcome::Removed
            && cleaned
                .as_ref()
                .is_some_and(|c| html.is_none_or(|h| can_rewrite_html(h, text.trim(), &c.url)));
        if auto && changed {
            if let Some(c) = &cleaned {
                self.last_removed = c.removed.iter().take(MAX_LAST_REMOVED).cloned().collect();
                self.last_cleaned_at = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_secs());
            }
        }
        let mut m = self.state();
        m.insert("changed".into(), json!(changed));
        m.insert("outcome".into(), json!(result.as_str()));
        if let Some(c) = &cleaned {
            m.insert("text".into(), json!(c.url));
        }
        let removed = cleaned.map(|c| c.removed).unwrap_or_default();
        m.insert("removed".into(), json!(removed));
        Ok(Value::Object(m))
    }
}

#[async_trait(?Send)]
impl Feature for UrlCleaner {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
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
            "clean" => self.clean(&args),
            other => Err(InvokeError::UnknownAction(other.to_string())),
        }
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read(ctx);
    }

    fn state(&self) -> Map<String, Value> {
        let (global, sites) = self.rules.counts();
        let mut m = Map::new();
        m.insert("show_in_panel".into(), json!(self.show_in_panel));
        m.insert("last_removed".into(), json!(self.last_removed));
        m.insert("last_cleaned_at".into(), json!(self.last_cleaned_at));
        m.insert(
            "rule_counts".into(),
            json!({"global": global, "sites": sites}),
        );
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_executor::block_on;
    use serde_json::json;
    use std::cell::RefCell;
    use ubikit_core::feature::SettingWrite;
    use ubikit_core::settings::{MemoryBackend, SettingValue, SettingsBackend};

    struct Bench {
        settings: MemoryBackend,
        writes: RefCell<Vec<SettingWrite>>,
        f: UrlCleaner,
    }

    impl Bench {
        fn new() -> Bench {
            let mut b = Bench {
                settings: MemoryBackend::with_defaults(),
                writes: RefCell::new(Vec::new()),
                f: UrlCleaner::new(),
            };
            let Bench {
                settings,
                writes,
                f,
            } = &mut b;
            block_on(f.start(&FeatureCtx { settings, writes })).unwrap();
            b
        }

        fn call(&mut self, action: &str, args: Value) -> Result<Value, InvokeError> {
            let Bench {
                settings,
                writes,
                f,
            } = self;
            block_on(f.invoke(&FeatureCtx { settings, writes }, action, args))
        }

        fn set(&mut self, key: &str, value: SettingValue) {
            self.settings.set(&schema_id(ID), key, value).unwrap();
            let Bench {
                settings,
                writes,
                f,
            } = self;
            block_on(f.settings_changed(&FeatureCtx { settings, writes }));
        }
    }

    #[test]
    fn state_starts_with_the_builtin_rules() {
        let b = Bench::new();
        assert_eq!(
            Value::Object(b.f.state()),
            json!({"show_in_panel": true, "last_removed": [], "last_cleaned_at": null,
                   "rule_counts": {"global": 22, "sites": 10}})
        );
    }

    #[test]
    fn automatic_cleaning_reports_and_remembers() {
        let mut b = Bench::new();
        let r = b
            .call(
                "clean",
                json!({"text": "https://example.com/?utm_source=x&id=1", "auto": true}),
            )
            .unwrap();
        assert_eq!(r["changed"], true);
        assert_eq!(r["outcome"], "removed");
        assert_eq!(r["text"], "https://example.com/?id=1");
        assert_eq!(r["removed"], json!(["utm_source"]));
        assert_eq!(r["last_removed"], json!(["utm_source"]));
        assert!(r["last_cleaned_at"].as_u64().unwrap() > 1_700_000_000);
    }

    #[test]
    fn the_last_cleaned_names_are_capped() {
        let mut b = Bench::new();
        let query: Vec<String> = (0..100).map(|i| format!("utm_{i}=1")).collect();
        let text = format!("https://example.com/?{}", query.join("&"));
        let r = b
            .call("clean", json!({"text": text, "auto": true}))
            .unwrap();
        assert_eq!(r["removed"].as_array().unwrap().len(), 100);
        let last = r["last_removed"].as_array().unwrap();
        assert_eq!(last.len(), MAX_LAST_REMOVED);
        assert_eq!(last[0], "utm_0");
    }

    #[test]
    fn manual_cleaning_does_not_touch_the_last_cleaned_link() {
        let mut b = Bench::new();
        let r = b
            .call("clean", json!({"text": "https://example.com/?fbclid=1"}))
            .unwrap();
        assert_eq!(
            (r["changed"].clone(), r["outcome"].clone()),
            (json!(true), json!("removed"))
        );
        assert_eq!(r["last_removed"], json!([]));
        assert_eq!(r["last_cleaned_at"], Value::Null);
    }

    #[test]
    fn html_that_is_not_just_the_link_blocks_the_rewrite() {
        let mut b = Bench::new();
        let r = b
            .call(
                "clean",
                json!({"text": "https://example.com/?gclid=1",
                       "html": "<p>See <a href=\"https://example.com/?gclid=1\">this</a><img src=x></p>",
                       "auto": true}),
            )
            .unwrap();
        assert_eq!(r["changed"], false);
        assert_eq!(r["outcome"], "removed");
        assert_eq!(r["last_removed"], json!([]));
        let ok = b
            .call(
                "clean",
                json!({"text": "https://example.com/?gclid=1",
                       "html": "<a href=\"https://example.com/?gclid=1\">https://example.com/?gclid=1</a>",
                       "auto": true}),
            )
            .unwrap();
        assert_eq!(ok["changed"], true);
    }

    #[test]
    fn non_urls_and_clean_links_are_unchanged() {
        let mut b = Bench::new();
        let r = b.call("clean", json!({"text": "hello world"})).unwrap();
        assert_eq!(r["changed"], false);
        assert_eq!(r["outcome"], "not_a_url");
        assert_eq!(r["removed"], json!([]));
        assert!(r.get("text").is_none());
        let r = b
            .call(
                "clean",
                json!({"text": "https://example.com/a?b=1", "auto": true}),
            )
            .unwrap();
        assert_eq!(
            (r["changed"].clone(), r["outcome"].clone()),
            (json!(false), json!("unchanged"))
        );
    }

    #[test]
    fn arguments_are_checked() {
        let mut b = Bench::new();
        assert!(matches!(
            b.call("clean", json!({})),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert!(matches!(
            b.call("clean", json!({"text": "x", "html": 1})),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert!(matches!(
            b.call("clean", json!({"text": "x", "auto": "yes"})),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert_eq!(
            b.call("nope", json!({})),
            Err(InvokeError::UnknownAction("nope".into()))
        );
    }

    #[test]
    fn settings_changes_reload_rules_and_the_panel_switch() {
        let mut b = Bench::new();
        b.set(
            "disabled-parameters",
            SettingValue::StrList(vec!["|fbclid".into()]),
        );
        b.set("show-in-panel", SettingValue::Bool(false));
        let r = b
            .call(
                "clean",
                json!({"text": "https://example.com/?fbclid=1", "auto": true}),
            )
            .unwrap();
        assert_eq!(r["changed"], false);
        assert_eq!(r["show_in_panel"], false);
        assert_eq!(r["rule_counts"], json!({"global": 21, "sites": 10}));
    }
}

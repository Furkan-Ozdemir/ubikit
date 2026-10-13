// SPDX-License-Identifier: GPL-3.0-or-later
//! Output Switcher (§5.2): a shortcut cycles the selected outputs.

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    get_bool, get_str_list, SettingValue, MIXER_APP_OUTPUTS, SWITCHER_DEVICES, SWITCHER_SHORTCUT,
    SWITCHER_SHORTCUT_ENABLED,
};
use ubikit_core::sound::headphones::looks_like_headphones;
use ubikit_core::sound::prefs::{clean_id, clean_id_list};
use ubikit_core::sound::sorted_outputs;
use ubikit_core::sound::switcher::{next_output, reorder_selection};

use super::args::{bool_arg, invalid, not_connected, str_arg};
use crate::audio::hub::AudioHub;
use crate::audio::{Change, Device, DeviceId, Direction};
use crate::i18n::fill;

pub const ID: &str = "sound_output_switcher";

pub fn rejected_shortcut() -> String {
    gettext("The system rejected this shortcut. Choose another one.")
}

pub struct OutputSwitcher {
    hub: Rc<AudioHub>,
    shortcut_enabled: bool,
    shortcut: Vec<String>,
    selected: Vec<DeviceId>,
    optimistic: Option<DeviceId>,
    error: Option<String>,
    shortcut_error: Option<String>,
}

impl OutputSwitcher {
    pub fn new(hub: Rc<AudioHub>) -> Self {
        OutputSwitcher {
            hub,
            shortcut_enabled: false,
            shortcut: Vec::new(),
            selected: Vec::new(),
            optimistic: None,
            error: None,
            shortcut_error: None,
        }
    }

    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        let schema = schema_id(ID);
        self.shortcut_enabled =
            get_bool(ctx.settings, &schema, SWITCHER_SHORTCUT_ENABLED).unwrap_or(false);
        self.shortcut = get_str_list(ctx.settings, &schema, SWITCHER_SHORTCUT).unwrap_or_default();
        self.selected = clean_id_list(
            &get_str_list(ctx.settings, &schema, SWITCHER_DEVICES).unwrap_or_default(),
            64,
        );
    }

    /// Turning the shortcut on with nothing selected starts the cycle with
    /// the current output, however the setting was changed.
    fn seed_selection(&mut self, ctx: &FeatureCtx<'_>) {
        if !self.shortcut_enabled || !self.selected.is_empty() {
            return;
        }
        let (devices, default) = self.available();
        if let Some(current) = default.filter(|d| devices.iter().any(|x| &x.id == d)) {
            self.save_selected(ctx, vec![current]);
        }
    }

    /// Available outputs in the mixer's order.
    fn available(&self) -> (Vec<Device>, Option<DeviceId>) {
        let snap = self.hub.snapshot();
        let list = sorted_outputs(&snap.sinks, snap.default_sink.as_deref())
            .into_iter()
            .filter(Device::is_available)
            .collect();
        (list, snap.default_sink)
    }

    fn save_selected(&mut self, ctx: &FeatureCtx<'_>, selected: Vec<DeviceId>) {
        ctx.set(
            &schema_id(ID),
            SWITCHER_DEVICES,
            SettingValue::StrList(selected.clone()),
        );
        self.selected = selected;
    }

    async fn cycle(&mut self, ctx: &FeatureCtx<'_>) -> Value {
        let (devices, default) = self.available();
        let ids: Vec<DeviceId> = devices.iter().map(|d| d.id.clone()).collect();
        let current = self.optimistic.clone().or(default);
        match next_output(&self.selected, &ids, current.as_deref()) {
            Err(_) => {
                self.error = Some(gettext("Select at least one available output."));
                json!({"switched": false, "device": null, "failed": true})
            }
            Ok(None) => {
                self.error = None;
                json!({"switched": false, "device": null, "failed": false})
            }
            Ok(Some(id)) => match self.hub.backend().set_default(Direction::Output, &id).await {
                Ok(()) => {
                    self.error = None;
                    self.optimistic = Some(id.clone());
                    // A switch is universal: per-app routes are cleared (§5.2).
                    ctx.set(
                        &schema_id("mixer"),
                        MIXER_APP_OUTPUTS,
                        SettingValue::Str("{}".into()),
                    );
                    let d = devices
                        .iter()
                        .find(|d| d.id == id)
                        .expect("candidate is available");
                    json!({"switched": true, "failed": false,
                           "device": {"id": d.id, "name": d.name(), "headphones": looks_like_headphones(d)}})
                }
                Err(e) => {
                    self.error = Some(fill(&gettext("Could not switch: {}"), &[&e.user_text()]));
                    json!({"switched": false, "device": null, "failed": true})
                }
            },
        }
    }
}

#[async_trait(?Send)]
impl Feature for OutputSwitcher {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.optimistic = None;
        self.error = None;
        self.hub.acquire(ID).await.map_err(|e| {
            fill(
                &gettext("Cannot connect to the sound server: {}"),
                &[&e.user_text()],
            )
        })?;
        self.read(ctx);
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.release(ID);
    }

    async fn invoke(
        &mut self,
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let mut outcome = None;
        match action {
            "_audio" => {
                let change = Change::from_args(&args);
                if change.defaults || change.connection {
                    self.optimistic = None;
                }
            }
            "set_shortcut_enabled" => {
                let on = bool_arg(&args, "enabled")?;
                ctx.set(
                    &schema_id(ID),
                    SWITCHER_SHORTCUT_ENABLED,
                    SettingValue::Bool(on),
                );
                self.shortcut_enabled = on;
                self.seed_selection(ctx);
            }
            "set_selected" => {
                let id = clean_id(str_arg(&args, "id")?).ok_or_else(|| invalid("id"))?;
                let on = bool_arg(&args, "selected")?;
                let visible: Vec<DeviceId> = self.available().0.into_iter().map(|d| d.id).collect();
                let next = reorder_selection(&self.selected, &visible, &id, on);
                self.save_selected(ctx, next);
            }
            "shortcut_status" => {
                let ok = bool_arg(&args, "ok")?;
                self.shortcut_error = (!ok).then(rejected_shortcut);
            }
            // Settings above work while the sound server is away; switching does not.
            _ if self.hub.server() == "reconnecting" => return Err(not_connected()),
            "cycle" => outcome = Some(self.cycle(ctx).await),
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        let mut state = self.state();
        if let Some(outcome) = outcome {
            state.insert("outcome".into(), outcome);
        }
        Ok(Value::Object(state))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        let was_enabled = self.shortcut_enabled;
        self.read(ctx);
        if !was_enabled {
            self.seed_selection(ctx);
        }
    }

    fn state(&self) -> Map<String, Value> {
        let (devices, default) = self.available();
        let devices: Vec<Value> = devices
            .iter()
            .map(|d| {
                json!({
                    "id": d.id,
                    "name": d.name(),
                    "current": Some(&d.id) == default.as_ref(),
                    "selected": self.selected.contains(&d.id),
                    "headphones": looks_like_headphones(d),
                })
            })
            .collect();
        let mut m = Map::new();
        m.insert("server".into(), json!(self.hub.server()));
        m.insert("shortcut_enabled".into(), json!(self.shortcut_enabled));
        m.insert("shortcut".into(), json!(self.shortcut));
        m.insert("shortcut_error".into(), json!(self.shortcut_error));
        m.insert("devices".into(), Value::Array(devices));
        m.insert("error".into(), json!(self.error));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Change, Snapshot};
    use crate::features::test_support::{audio, sink, Harness};
    use futures_executor::block_on;
    use serde_json::json;
    use ubikit_core::settings::{SettingValue, MIXER_APP_OUTPUTS, SWITCHER_DEVICES};

    fn setup() -> (Harness, OutputSwitcher) {
        let mut h = Harness::new(Snapshot {
            sinks: vec![sink("a", "Alpha"), sink("b", "Beta"), sink("c", "Gamma")],
            default_sink: Some("a".into()),
            ..Default::default()
        });
        h.set(
            ID,
            SWITCHER_DEVICES,
            SettingValue::StrList(vec!["c".into(), "a".into()]),
        );
        h.set(
            "mixer",
            MIXER_APP_OUTPUTS,
            SettingValue::Str(r#"{"firefox":"b"}"#.into()),
        );
        let mut s = OutputSwitcher::new(h.hub.clone());
        block_on(s.start(&h.ctx())).unwrap();
        h.fake.take_calls();
        (h, s)
    }

    fn call(
        h: &mut Harness,
        s: &mut OutputSwitcher,
        action: &str,
        args: serde_json::Value,
    ) -> serde_json::Value {
        let out = block_on(s.invoke(&h.ctx(), action, args)).unwrap();
        h.commit();
        out
    }

    #[test]
    fn settings_work_while_reconnecting_but_switching_does_not() {
        let (mut h, mut s) = setup();
        h.fake.drop_connection();
        call(
            &mut h,
            &mut s,
            "_audio",
            audio(Change {
                connection: true,
                ..Change::default()
            }),
        );
        call(&mut h, &mut s, "shortcut_status", json!({"ok": false}));
        let out = call(
            &mut h,
            &mut s,
            "set_shortcut_enabled",
            json!({"enabled": false}),
        );
        assert_eq!(out["shortcut_enabled"], false);
        assert!(block_on(s.invoke(&h.ctx(), "cycle", json!({}))).is_err());
    }

    #[test]
    fn an_outside_switch_on_seeds_the_empty_selection() {
        let mut h = Harness::new(Snapshot {
            sinks: vec![sink("a", "Alpha"), sink("b", "Beta")],
            default_sink: Some("b".into()),
            ..Default::default()
        });
        let mut s = OutputSwitcher::new(h.hub.clone());
        block_on(s.start(&h.ctx())).unwrap();
        // The settings app, an import or dconf turned the shortcut on.
        h.set(ID, SWITCHER_SHORTCUT_ENABLED, SettingValue::Bool(true));
        block_on(s.settings_changed(&h.ctx()));
        h.commit();
        assert_eq!(
            h.get(ID, SWITCHER_DEVICES),
            Some(SettingValue::StrList(vec!["b".into()]))
        );
        // A later change of the selection by the user is not overwritten.
        h.set(
            ID,
            SWITCHER_DEVICES,
            SettingValue::StrList(vec!["a".into()]),
        );
        block_on(s.settings_changed(&h.ctx()));
        assert_eq!(
            h.get(ID, SWITCHER_DEVICES),
            Some(SettingValue::StrList(vec!["a".into()]))
        );
    }

    #[test]
    fn cycles_in_selection_order_from_the_optimistic_current() {
        let (mut h, mut s) = setup();
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(
            out["outcome"],
            json!({"switched": true, "device": {"id": "c", "name": "Gamma", "headphones": false}, "failed": false})
        );
        assert_eq!(
            h.get("mixer", MIXER_APP_OUTPUTS),
            Some(SettingValue::Str("{}".into()))
        );
        // Second press before the server's "defaults changed" event arrives.
        h.fake
            .set_default_external(crate::audio::Direction::Output, "a"); // server still says a
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(out["outcome"]["device"]["id"], "a");
        call(
            &mut h,
            &mut s,
            "_audio",
            audio(Change {
                defaults: true,
                ..Change::default()
            }),
        );
        let calls: Vec<String> = h.fake.take_calls().into_iter().map(|c| c.id).collect();
        assert_eq!(calls, ["c", "a"]);
    }

    #[test]
    fn nothing_available_fails_and_a_single_current_choice_is_a_no_op() {
        let (mut h, mut s) = setup();
        h.fake.remove_sink("c");
        h.fake.remove_sink("a");
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(
            out["outcome"],
            json!({"switched": false, "device": null, "failed": true})
        );
        assert_eq!(out["error"], "Select at least one available output.");
        h.fake.add_sink(sink("a", "Alpha"));
        h.fake
            .set_default_external(crate::audio::Direction::Output, "a");
        call(&mut h, &mut s, "_audio", audio(Change::ALL));
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(
            out["outcome"],
            json!({"switched": false, "device": null, "failed": false})
        );
        assert_eq!(out["error"], json!(null));
    }

    #[test]
    fn a_rejected_switch_is_reported() {
        let (mut h, mut s) = setup();
        h.fake.fail_next("set_default", 1);
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(out["outcome"]["failed"], true);
        assert!(out["error"]
            .as_str()
            .unwrap()
            .starts_with("Could not switch: "));
        assert_eq!(
            h.get("mixer", MIXER_APP_OUTPUTS),
            Some(SettingValue::Str(r#"{"firefox":"b"}"#.into()))
        );
    }

    #[test]
    fn selection_is_kept_in_visible_order_and_seeded_by_the_shortcut_switch() {
        let (mut h, mut s) = setup();
        let out = call(
            &mut h,
            &mut s,
            "set_selected",
            json!({"id": "b", "selected": true}),
        );
        assert_eq!(
            h.get(ID, SWITCHER_DEVICES),
            Some(SettingValue::StrList(vec![
                "a".into(),
                "b".into(),
                "c".into()
            ]))
        );
        let selected: Vec<bool> = out["devices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["selected"].as_bool().unwrap())
            .collect();
        assert_eq!(selected, [true, true, true]);
        for id in ["a", "b", "c"] {
            call(
                &mut h,
                &mut s,
                "set_selected",
                json!({"id": id, "selected": false}),
            );
        }
        let out = call(
            &mut h,
            &mut s,
            "set_shortcut_enabled",
            json!({"enabled": true}),
        );
        assert_eq!(out["shortcut_enabled"], true);
        assert_eq!(
            h.get(ID, SWITCHER_DEVICES),
            Some(SettingValue::StrList(vec!["a".into()]))
        );
    }

    #[test]
    fn shortcut_status_sets_a_translated_error() {
        let (mut h, mut s) = setup();
        let out = call(&mut h, &mut s, "shortcut_status", json!({"ok": false}));
        assert_eq!(
            out["shortcut_error"],
            "The system rejected this shortcut. Choose another one."
        );
        let out = call(&mut h, &mut s, "shortcut_status", json!({"ok": true}));
        assert_eq!(out["shortcut_error"], json!(null));
        assert_eq!(out["shortcut"], json!(["<Control><Alt><Super>s"]));
    }
}

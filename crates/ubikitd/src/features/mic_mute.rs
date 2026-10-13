// SPDX-License-Identifier: GPL-3.0-or-later
//! Mute Microphone (§5.4): mutes every microphone with the mute switch,
//! keeps them muted across restarts and never leaves one muted on stop.

use std::collections::BTreeSet;
use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    get_bool, get_str_list, SettingValue, MIC_SHORTCUT, MIC_SHORTCUT_ENABLED, MIC_SHOW_INDICATOR,
};
use ubikit_core::sound::mic::{MuteFile, MuteState, Outcome, Reaction};

use super::args::{bool_arg, invalid, not_connected, str_arg};
use super::output_switcher::rejected_shortcut;
use super::state_file::MuteStore;
use crate::audio::hub::AudioHub;
use crate::audio::{Change, Device, DeviceId, Direction};
use crate::i18n::fill;

pub const ID: &str = "mic_mute";

pub struct MicMute<St: MuteStore> {
    hub: Rc<AudioHub>,
    store: St,
    state: MuteState,
    saved: Option<MuteFile>,
    show_indicator: bool,
    shortcut_enabled: bool,
    shortcut: Vec<String>,
    shortcut_error: Option<String>,
    prev_ids: BTreeSet<DeviceId>,
    prev_default: Option<DeviceId>,
}

impl<St: MuteStore> MicMute<St> {
    pub fn new(hub: Rc<AudioHub>, store: St) -> Self {
        MicMute {
            hub,
            store,
            state: MuteState::default(),
            saved: None,
            show_indicator: true,
            shortcut_enabled: false,
            shortcut: Vec::new(),
            shortcut_error: None,
            prev_ids: BTreeSet::new(),
            prev_default: None,
        }
    }

    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        let schema = schema_id(ID);
        self.show_indicator = get_bool(ctx.settings, &schema, MIC_SHOW_INDICATOR).unwrap_or(true);
        self.shortcut_enabled =
            get_bool(ctx.settings, &schema, MIC_SHORTCUT_ENABLED).unwrap_or(false);
        self.shortcut = get_str_list(ctx.settings, &schema, MIC_SHORTCUT).unwrap_or_default();
    }

    /// Writes the file whenever it differs from the last written value (the
    /// claims can change without any action) and mirrors the flag to the hub.
    fn persist(&mut self) {
        let file = self.state.to_file();
        if self.saved.as_ref() != Some(&file) {
            self.store.save(&file);
            self.saved = Some(file);
        }
        self.hub.set_mic_muted(self.state.muted);
    }

    fn sources(&self) -> (Vec<Device>, Option<DeviceId>) {
        let snap = self.hub.snapshot();
        (snap.sources, snap.default_source)
    }

    fn remember(&mut self) {
        let (sources, default) = self.sources();
        self.prev_ids = sources.into_iter().map(|d| d.id).collect();
        self.prev_default = default;
    }

    async fn write_all(&self, ids: Vec<DeviceId>, muted: bool) -> Vec<(DeviceId, bool)> {
        let mut results = Vec::with_capacity(ids.len());
        for id in ids {
            let ok = match self
                .hub
                .backend()
                .set_mute(Direction::Input, &id, muted)
                .await
            {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("cannot {} {id}: {e}", if muted { "mute" } else { "unmute" });
                    false
                }
            };
            results.push((id, ok));
        }
        results
    }

    async fn mute(&mut self) -> Outcome {
        let (sources, _) = self.sources();
        let results = self.write_all(self.state.plan_mute(&sources), true).await;
        let outcome = self.state.finish_mute(&results, &sources);
        self.persist();
        outcome
    }

    async fn unmute(&mut self) -> Outcome {
        let (sources, _) = self.sources();
        let results = self
            .write_all(self.state.plan_unmute(&sources), false)
            .await;
        let outcome = self.state.finish_unmute(&results, &sources);
        self.persist();
        outcome
    }

    async fn release(&mut self, ids: Vec<DeviceId>) {
        let results = self.write_all(ids, false).await;
        self.state.finish_release(&results);
        self.persist();
    }

    async fn on_audio(&mut self, change: Change) {
        if change.connection {
            if self.hub.server() == "reconnecting" {
                return;
            }
            if self.state.muted {
                self.mute().await; // the server may have come back unmuted
            }
            self.remember();
            return;
        }
        let (sources, default) = self.sources();
        let reaction = self.state.on_sources_changed(
            &sources,
            default.as_deref(),
            &self.prev_ids,
            self.prev_default.as_deref(),
        );
        match reaction {
            // Claims may have changed without any action: persist anyway.
            Reaction::Nothing => self.persist(),
            Reaction::Remute => {
                self.mute().await;
            }
            Reaction::FullUnmute => {
                self.unmute().await;
            }
            Reaction::Release(ids) => self.release(ids).await,
        }
        self.remember();
    }

    async fn outcome_action(&mut self, action: &str) -> Outcome {
        match (action, self.state.muted) {
            ("toggle", true) | ("unmute", _) => self.unmute().await,
            _ => self.mute().await,
        }
    }
}

#[async_trait(?Send)]
impl<St: MuteStore> Feature for MicMute<St> {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.hub.acquire(ID).await.map_err(|e| {
            fill(
                &gettext("Cannot connect to the sound server: {}"),
                &[&e.user_text()],
            )
        })?;
        self.read(ctx);
        self.shortcut_error = None;
        let file = self.store.load();
        self.saved = Some(file.clone());
        self.state = MuteState::from_file(&file);
        if self.state.muted {
            self.mute().await;
        } else {
            let (sources, _) = self.sources();
            let pending = self.state.plan_unmute(&sources);
            if self.state.claimed.as_ref().is_some_and(|c| !c.is_empty()) && !pending.is_empty() {
                self.release(pending).await;
            }
        }
        self.persist();
        self.remember();
        Ok(())
    }

    async fn stop(&mut self) {
        if self.state.muted {
            self.unmute().await;
        }
        self.hub.set_mic_muted(false);
        self.hub.release(ID);
    }

    async fn shutdown(&mut self) {
        // Open the microphones but keep the file: the next start mutes again.
        let (sources, _) = self.sources();
        if self.state.muted {
            self.write_all(self.state.plan_unmute(&sources), false)
                .await;
        }
        self.hub.set_mic_muted(false);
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
            "_audio" => self.on_audio(Change::from_args(&args)).await,
            "set_option" => {
                let value = bool_arg(&args, "value")?;
                let key = match str_arg(&args, "name")? {
                    "show_indicator" => {
                        self.show_indicator = value;
                        MIC_SHOW_INDICATOR
                    }
                    "shortcut_enabled" => {
                        self.shortcut_enabled = value;
                        MIC_SHORTCUT_ENABLED
                    }
                    _ => return Err(invalid("name")),
                };
                ctx.set(&schema_id(ID), key, SettingValue::Bool(value));
            }
            "shortcut_status" => {
                let ok = bool_arg(&args, "ok")?;
                self.shortcut_error = (!ok).then(rejected_shortcut);
            }
            // Settings above work while the sound server is away; muting does not.
            _ if self.hub.server() == "reconnecting" => return Err(not_connected()),
            "toggle" | "mute" | "unmute" => outcome = Some(self.outcome_action(action).await),
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        let mut state = self.state();
        if let Some(outcome) = outcome {
            state.insert("outcome".into(), json!(outcome));
        }
        Ok(Value::Object(state))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read(ctx);
    }

    fn state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("server".into(), json!(self.hub.server()));
        m.insert("muted".into(), json!(self.state.muted));
        m.insert("show_indicator".into(), json!(self.show_indicator));
        m.insert("shortcut_enabled".into(), json!(self.shortcut_enabled));
        m.insert("shortcut".into(), json!(self.shortcut));
        m.insert("shortcut_error".into(), json!(self.shortcut_error));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{AudioBackend, Change, Snapshot};
    use crate::features::test_support::{audio, source, Harness};
    use futures_executor::block_on;
    use serde_json::json;
    use std::cell::RefCell;
    use ubikit_core::settings::{SettingValue, MIC_SHOW_INDICATOR};

    #[derive(Clone, Default)]
    struct MemoryStore(Rc<RefCell<MuteFile>>);

    impl MuteStore for MemoryStore {
        fn load(&self) -> MuteFile {
            self.0.borrow().clone()
        }
        fn save(&self, f: &MuteFile) {
            *self.0.borrow_mut() = f.clone();
        }
    }

    fn mic(id: &str, muted: bool) -> Device {
        Device {
            muted,
            ..source(id, id)
        }
    }

    fn setup(file: MuteFile) -> (Harness, MicMute<MemoryStore>, MemoryStore) {
        let h = Harness::new(Snapshot {
            sources: vec![mic("builtin", true), mic("usb", false)],
            default_source: Some("usb".into()),
            ..Default::default()
        });
        let store = MemoryStore(Rc::new(RefCell::new(file)));
        let mut m = MicMute::new(h.hub.clone(), store.clone());
        block_on(m.start(&h.ctx())).unwrap();
        (h, m, store)
    }

    fn call(h: &mut Harness, m: &mut MicMute<MemoryStore>, action: &str) -> serde_json::Value {
        let out = block_on(m.invoke(&h.ctx(), action, json!({}))).unwrap();
        h.commit();
        out
    }

    fn mute_ops(h: &Harness) -> Vec<(String, bool)> {
        h.fake
            .take_calls()
            .into_iter()
            .filter(|c| c.op == "set_mute")
            .map(|c| (c.id, c.value["muted"].as_bool().unwrap()))
            .collect()
    }

    #[test]
    fn toggle_mutes_only_open_microphones_and_unmutes_only_those() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        h.fake.take_calls();
        let out = call(&mut h, &mut m, "toggle");
        assert_eq!(out["outcome"], "muted");
        assert_eq!(out["muted"], true);
        assert_eq!(mute_ops(&h), [("usb".to_string(), true)]);
        assert_eq!(
            *store.0.borrow(),
            MuteFile {
                version: 1,
                muted: true,
                claimed: Some(vec!["usb".into()])
            }
        );
        assert!(h.hub.mic_muted());
        let out = call(&mut h, &mut m, "toggle");
        assert_eq!(out["outcome"], "unmuted");
        assert_eq!(mute_ops(&h), [("usb".to_string(), false)]);
        let sources = AudioBackend::snapshot(&*h.fake).sources;
        assert!(
            sources.iter().find(|d| d.id == "builtin").unwrap().muted,
            "built-in stays muted"
        );
        assert!(!h.hub.mic_muted());
    }

    #[test]
    fn microphones_that_appear_while_muted_are_muted() {
        let (mut h, mut m, _) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.take_calls();
        h.fake.add_source(mic("usb2", false));
        call(&mut h, &mut m, "_audio");
        assert_eq!(mute_ops(&h), [("usb2".to_string(), true)]);
    }

    #[test]
    fn an_outside_unmute_of_the_default_unmutes_everything() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        h.fake.add_source(mic("usb2", false));
        call(&mut h, &mut m, "_audio");
        call(&mut h, &mut m, "mute");
        call(&mut h, &mut m, "_audio"); // sees them muted
        h.fake.take_calls();
        h.fake.set_mute_external("input", "usb", false); // GNOME's mic key
        let out = call(&mut h, &mut m, "_audio");
        assert_eq!(out["muted"], false);
        assert_eq!(mute_ops(&h), [("usb2".to_string(), false)]);
        assert!(!store.0.borrow().muted);
    }

    #[test]
    fn a_failed_mute_of_a_recording_microphone_is_partial() {
        let (mut h, mut m, _) = setup(MuteFile::default());
        let mut rec = mic("usb", false);
        rec.running = true;
        h.fake.add_source(rec);
        h.fake.fail_next("set_mute", 1);
        let out = call(&mut h, &mut m, "toggle");
        assert_eq!(out["outcome"], "partial_mute");
        assert_eq!(out["muted"], true);
    }

    #[test]
    fn shutdown_keeps_the_file_and_the_next_start_mutes_again() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.take_calls();
        block_on(m.shutdown());
        assert_eq!(mute_ops(&h), [("usb".to_string(), false)]);
        assert!(store.0.borrow().muted);
        let mut again = MicMute::new(h.hub.clone(), store.clone());
        block_on(again.start(&h.ctx())).unwrap();
        assert_eq!(mute_ops(&h), [("usb".to_string(), true)]);
        assert_eq!(again.state()["muted"], json!(true));
    }

    #[test]
    fn stop_unmutes_and_forgets() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.take_calls();
        block_on(m.stop());
        assert_eq!(mute_ops(&h), [("usb".to_string(), false)]);
        assert_eq!(
            *store.0.borrow(),
            MuteFile {
                version: 1,
                muted: false,
                claimed: Some(vec![])
            }
        );
    }

    #[test]
    fn claims_of_unplugged_microphones_are_released_when_they_return() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.remove_source("usb");
        call(&mut h, &mut m, "_audio");
        call(&mut h, &mut m, "unmute");
        assert_eq!(store.0.borrow().claimed, Some(vec!["usb".to_string()]));
        h.fake.take_calls();
        h.fake.add_source(mic("usb", true));
        call(&mut h, &mut m, "_audio");
        assert_eq!(mute_ops(&h), [("usb".to_string(), false)]);
        assert_eq!(store.0.borrow().claimed, Some(vec![]));
    }

    #[test]
    fn claims_that_change_without_an_action_are_still_saved() {
        let (mut h, mut m, store) = setup(MuteFile {
            version: 1,
            muted: false,
            claimed: Some(vec!["gone".into()]),
        });
        assert_eq!(store.0.borrow().claimed, Some(vec!["gone".to_string()]));
        h.fake.take_calls();
        h.fake.add_source(mic("gone", false)); // back and already open
        call(&mut h, &mut m, "_audio");
        assert!(mute_ops(&h).is_empty());
        assert_eq!(store.0.borrow().claimed, Some(vec![]));
    }

    #[test]
    fn options_and_shortcut_status() {
        let (mut h, mut m, _) = setup(MuteFile::default());
        let out = block_on(m.invoke(
            &h.ctx(),
            "set_option",
            json!({"name": "show_indicator", "value": false}),
        ))
        .unwrap();
        h.commit();
        assert_eq!(out["show_indicator"], false);
        assert_eq!(
            h.get(ID, MIC_SHOW_INDICATOR),
            Some(SettingValue::Bool(false))
        );
        let out = block_on(m.invoke(&h.ctx(), "shortcut_status", json!({"ok": false}))).unwrap();
        assert_eq!(
            out["shortcut_error"],
            "The system rejected this shortcut. Choose another one."
        );
        assert_eq!(out["shortcut"], json!(["<Control><Alt><Super>m"]));
        assert!(block_on(m.invoke(
            &h.ctx(),
            "set_option",
            json!({"name": "nope", "value": true})
        ))
        .is_err());
    }

    #[test]
    fn settings_work_while_reconnecting_but_muting_does_not() {
        let (h, mut m, _) = setup(MuteFile::default());
        h.fake.drop_connection();
        block_on(m.invoke(
            &h.ctx(),
            "_audio",
            audio(Change {
                connection: true,
                ..Change::default()
            }),
        ))
        .unwrap();
        let out = block_on(m.invoke(&h.ctx(), "shortcut_status", json!({"ok": false}))).unwrap();
        assert!(!out["shortcut_error"].is_null());
        block_on(m.invoke(
            &h.ctx(),
            "set_option",
            json!({"name": "show_indicator", "value": false}),
        ))
        .unwrap();
        assert!(block_on(m.invoke(&h.ctx(), "mute", json!({}))).is_err());
    }

    #[test]
    fn a_reconnect_reimposes_the_mute() {
        let (mut h, mut m, _) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.drop_connection();
        block_on(m.invoke(
            &h.ctx(),
            "_audio",
            audio(Change {
                connection: true,
                ..Change::default()
            }),
        ))
        .unwrap();
        h.fake.set_mute_external("input", "usb", false); // the server restarted unmuted
        h.fake.restore_connection();
        h.fake.take_calls();
        block_on(m.invoke(&h.ctx(), "_audio", audio(Change::ALL))).unwrap();
        assert_eq!(mute_ops(&h), [("usb".to_string(), true)]);
    }
}

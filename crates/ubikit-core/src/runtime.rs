// SPDX-License-Identifier: GPL-3.0-or-later
//! Starts and stops features so that "running" always equals
//! "installed and enabled", and reports every observable change as an Event.

use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::catalog::{self, Group, CATALOG, ROOT_SCHEMA};
use crate::feature::{Feature, FeatureCtx, InvokeError, SettingWrite};
use crate::presets::{self, PRESETS};
use crate::settings::{
    self, SettingValue, SettingsBackend, SettingsError, KEY_INSTALLED, KEY_LAST_PRESET,
    KEY_PRESET_OFFERED,
};
use crate::transfer::{self, ImportError, ImportReport};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Stopped,
    Running,
    Error,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Stopped => "stopped",
            Status::Running => "running",
            Status::Error => "error",
        }
    }
}

struct Slot {
    feature: Box<dyn Feature>,
    status: Status,
    message: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    StateChanged { feature: String, state: Value },
    CatalogChanged,
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum RuntimeError {
    #[error("unknown feature: {0}")]
    UnknownFeature(String),
    #[error("feature is not available yet: {0}")]
    NotImplemented(String),
    #[error("feature is not running: {0}")]
    NotRunning(String),
    #[error("unknown action: {0}")]
    UnknownAction(String),
    #[error("unknown preset: {0}")]
    UnknownPreset(String),
    #[error("{0}")]
    InvalidArgs(String),
    #[error("{0}")]
    InvalidImport(ImportError),
    #[error("{0}")]
    Failed(String),
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

/// Installed ids plus every feature's enabled flag: when this changes, clients
/// must reload the catalog.
type Fingerprint = (Vec<String>, Vec<bool>);

pub struct Runtime<B: SettingsBackend + 'static> {
    backend: B,
    slots: BTreeMap<&'static str, Slot>,
    fingerprint: Fingerprint,
    /// The state clients were last told about, per feature. A feature whose
    /// `state()` reads shared state (the sound hub) can change between calls;
    /// comparing against this, not only against the state before one call,
    /// keeps such a change from going unsignalled.
    published: BTreeMap<&'static str, Value>,
}

impl<B: SettingsBackend + 'static> Runtime<B> {
    pub fn new(backend: B, features: Vec<Box<dyn Feature>>) -> Self {
        let slots = features
            .into_iter()
            .map(|feature| {
                (
                    feature.id(),
                    Slot {
                        feature,
                        status: Status::Stopped,
                        message: None,
                    },
                )
            })
            .collect();
        let mut rt = Runtime {
            backend,
            slots,
            fingerprint: (Vec::new(), Vec::new()),
            published: BTreeMap::new(),
        };
        rt.fingerprint = rt.fingerprint();
        rt.published = rt.snapshot();
        rt
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    #[cfg(test)]
    pub(crate) fn backend_mut_for_tests(&mut self) -> &mut B {
        &mut self.backend
    }

    fn installable(&self, id: &str) -> bool {
        catalog::find(id).is_some_and(|e| e.implemented) && self.slots.contains_key(id)
    }

    fn fingerprint(&self) -> Fingerprint {
        (
            settings::installed(&self.backend),
            CATALOG
                .iter()
                .map(|e| settings::feature_enabled(&self.backend, e.id))
                .collect(),
        )
    }

    fn desired(&self, id: &str) -> bool {
        settings::installed(&self.backend).iter().any(|i| i == id)
            && settings::feature_enabled(&self.backend, id)
            && self.installable(id)
    }

    fn state_of(slot: &Slot) -> Value {
        let mut map = if slot.status == Status::Running {
            slot.feature.state()
        } else {
            slot.feature.stopped_state()
        };
        map.insert("status".into(), json!(slot.status.as_str()));
        if let Some(message) = &slot.message {
            map.insert("message".into(), json!(message));
        }
        Value::Object(map)
    }

    fn snapshot(&self) -> BTreeMap<&'static str, Value> {
        self.slots
            .iter()
            .map(|(id, slot)| (*id, Self::state_of(slot)))
            .collect()
    }

    /// Events for every feature whose state differs from `before` or from
    /// what clients were last told (see `published`).
    fn diff(&mut self, before: BTreeMap<&'static str, Value>) -> Vec<Event> {
        let now = self.snapshot();
        let events = now
            .iter()
            .filter(|(id, state)| {
                before.get(*id) != Some(*state) || self.published.get(*id) != Some(*state)
            })
            .map(|(id, state)| Event::StateChanged {
                feature: (*id).to_string(),
                state: state.clone(),
            })
            .collect();
        self.published = now;
        events
    }

    /// Applies the writes a feature staged during one call, in order. A failed
    /// write is logged and does not stop the others.
    fn apply_writes(&mut self, writes: Vec<SettingWrite>) {
        for w in writes {
            if let Err(e) = self.backend.set(&w.schema, &w.key, w.value) {
                tracing::warn!("cannot save {}/{}: {e}", w.schema, w.key);
            }
        }
    }

    async fn reconcile_inner(&mut self) {
        let ids: Vec<&'static str> = self.slots.keys().copied().collect();
        for id in ids {
            let desired = self.desired(id);
            let writes = RefCell::new(Vec::new());
            let ctx = FeatureCtx {
                settings: &self.backend,
                writes: &writes,
            };
            let slot = self.slots.get_mut(id).expect("slot exists");
            match (desired, slot.status) {
                (true, Status::Stopped) => match slot.feature.start(&ctx).await {
                    Ok(()) => {
                        slot.status = Status::Running;
                        slot.message = None;
                    }
                    Err(message) => {
                        slot.status = Status::Error;
                        slot.message = Some(message);
                    }
                },
                (true, Status::Running) => slot.feature.settings_changed(&ctx).await,
                (false, Status::Running) => {
                    slot.feature.stop().await;
                    slot.status = Status::Stopped;
                }
                (false, Status::Error) => {
                    slot.status = Status::Stopped;
                    slot.message = None;
                }
                (true, Status::Error) | (false, Status::Stopped) => {}
            }
            self.apply_writes(writes.into_inner());
        }
    }

    pub async fn reconcile(&mut self) -> Vec<Event> {
        let before = self.snapshot();
        self.reconcile_inner().await;
        self.diff(before)
    }

    /// Call after any setting changed outside the runtime.
    pub async fn settings_changed(&mut self) -> Vec<Event> {
        let mut events = self.reconcile().await;
        let fingerprint = self.fingerprint();
        if fingerprint != self.fingerprint {
            self.fingerprint = fingerprint;
            events.push(Event::CatalogChanged);
        }
        events
    }

    fn write_installed(&mut self, ids: &[String]) -> Result<(), RuntimeError> {
        // Catalog order keeps the stored list stable.
        let ordered: Vec<String> = CATALOG
            .iter()
            .filter(|e| ids.iter().any(|i| i == e.id))
            .map(|e| e.id.to_string())
            .collect();
        self.backend
            .set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::StrList(ordered))?;
        Ok(())
    }

    async fn after_catalog_write(&mut self) -> Vec<Event> {
        let mut events = self.reconcile().await;
        self.fingerprint = self.fingerprint();
        events.push(Event::CatalogChanged);
        events
    }

    pub async fn set_installed(
        &mut self,
        id: &str,
        installed: bool,
    ) -> Result<Vec<Event>, RuntimeError> {
        if catalog::find(id).is_none() {
            return Err(RuntimeError::UnknownFeature(id.into()));
        }
        if installed && !self.installable(id) {
            return Err(RuntimeError::NotImplemented(id.into()));
        }
        let mut list = settings::installed(&self.backend);
        if list.iter().any(|i| i == id) == installed {
            return Ok(Vec::new());
        }
        if installed {
            list.push(id.to_string());
        } else {
            list.retain(|i| i != id);
        }
        self.write_installed(&list)?;
        Ok(self.after_catalog_write().await)
    }

    pub async fn apply_preset(&mut self, id: &str) -> Result<Vec<Event>, RuntimeError> {
        let preset = presets::find(id).ok_or_else(|| RuntimeError::UnknownPreset(id.into()))?;
        let list: Vec<String> = preset
            .features
            .iter()
            .filter(|f| self.installable(f))
            .map(|f| f.to_string())
            .collect();
        self.write_installed(&list)?;
        self.backend.set(
            ROOT_SCHEMA,
            KEY_LAST_PRESET,
            SettingValue::Str(id.to_string()),
        )?;
        self.backend.set(
            ROOT_SCHEMA,
            KEY_PRESET_OFFERED,
            SettingValue::StrList(list.clone()),
        )?;
        Ok(self.after_catalog_write().await)
    }

    pub fn export(&self) -> Value {
        transfer::export(&self.backend)
    }

    /// Validates the whole file before any write; a backend write failure can
    /// still leave a partial import.
    pub async fn import(&mut self, text: &str) -> Result<(ImportReport, Vec<Event>), RuntimeError> {
        let plan = transfer::plan_import(&self.backend, text, &|id| self.installable(id))
            .map_err(RuntimeError::InvalidImport)?;
        for (schema, key, value) in &plan.values {
            self.backend.set(schema, key, value.clone())?;
        }
        if let Some(list) = &plan.installed {
            self.write_installed(list)?;
        }
        let report = ImportReport {
            applied: plan.values.len() + usize::from(plan.installed.is_some()),
            skipped: plan.skipped,
        };
        Ok((report, self.after_catalog_write().await))
    }

    pub async fn invoke(
        &mut self,
        id: &str,
        action: &str,
        args: Value,
    ) -> Result<(Value, Vec<Event>), RuntimeError> {
        if catalog::find(id).is_none() {
            return Err(RuntimeError::UnknownFeature(id.into()));
        }
        if !self.installable(id) {
            return Err(RuntimeError::NotImplemented(id.into()));
        }
        let before = self.snapshot();
        if action == "retry" {
            if let Some(slot) = self.slots.get_mut(id) {
                if slot.status == Status::Error {
                    slot.status = Status::Stopped;
                    slot.message = None;
                }
            }
            self.reconcile_inner().await;
            let events = self.diff(before);
            return Ok((self.state(id)?, events));
        }
        let writes = RefCell::new(Vec::new());
        let ctx = FeatureCtx {
            settings: &self.backend,
            writes: &writes,
        };
        let slot = self.slots.get_mut(id).expect("installable implies a slot");
        if slot.status != Status::Running {
            return Err(RuntimeError::NotRunning(id.into()));
        }
        let result = slot.feature.invoke(&ctx, action, args).await;
        // Staged writes apply even when the call failed.
        self.apply_writes(writes.into_inner());
        let result = result.map_err(|e| match e {
            InvokeError::UnknownAction(a) => RuntimeError::UnknownAction(a),
            InvokeError::InvalidArgs(m) => RuntimeError::InvalidArgs(m),
            InvokeError::Failed(m) => RuntimeError::Failed(m),
        })?;
        Ok((result, self.diff(before)))
    }

    pub fn state(&self, id: &str) -> Result<Value, RuntimeError> {
        if catalog::find(id).is_none() {
            return Err(RuntimeError::UnknownFeature(id.into()));
        }
        Ok(match self.slots.get(id) {
            Some(slot) if self.installable(id) => Self::state_of(slot),
            _ => json!({ "status": "stopped" }),
        })
    }

    /// The full catalog for clients, with names translated by `tr`.
    pub fn catalog_json(&self, tr: &dyn Fn(&str) -> String) -> Value {
        let installed = settings::installed(&self.backend);
        let groups: Vec<Value> = Group::ALL
            .iter()
            .filter(|g| catalog::visible().any(|e| e.group == **g))
            .map(|g| json!({ "id": g, "name": tr(g.name()) }))
            .collect();
        let presets: Vec<Value> = PRESETS
            .iter()
            .map(|p| json!({ "id": p.id, "name": tr(p.name), "description": tr(p.description), "features": p.features }))
            .collect();
        let features: Vec<Value> = catalog::visible()
            .map(|e| {
                json!({
                    "id": e.id,
                    "group": e.group,
                    "side": e.side,
                    "energy": e.energy,
                    "permissions": e.permissions,
                    "support": e.support,
                    "phase": e.phase,
                    "implemented": self.installable(e.id),
                    "planned": e.planned(),
                    "panel_tab": e.panel_tab,
                    "name": tr(e.name),
                    "description": tr(e.description),
                    "installed": installed.iter().any(|i| i == e.id),
                    "enabled": settings::feature_enabled(&self.backend, e.id),
                    "state": self.state(e.id).unwrap_or(Value::Null),
                })
            })
            .collect();
        // `language`: the choice this service runs in (§27), so the settings
        // app can tell when "Apply now" is still needed.
        json!({
            "groups": groups,
            "presets": presets,
            "features": features,
            "language": crate::language::started(),
        })
    }

    pub async fn stop_all(&mut self) -> Vec<Event> {
        let before = self.snapshot();
        for slot in self.slots.values_mut() {
            if slot.status == Status::Running {
                slot.feature.shutdown().await;
            }
            slot.status = Status::Stopped;
            slot.message = None;
        }
        self.diff(before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{self, MemoryBackend, KEY_ENABLED};
    use futures_executor::block_on;
    use serde_json::Map;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Default)]
    struct Probe {
        log: RefCell<Vec<String>>,
        fail_start: Cell<bool>,
        /// State a feature reads from outside itself (like the sound hub).
        outside: Cell<u32>,
        /// Set: the feature reports `{"left": true}` while not running.
        left: Cell<bool>,
    }

    struct Fake {
        id: &'static str,
        probe: Rc<Probe>,
        count: u32,
    }

    #[async_trait::async_trait(?Send)]
    impl Feature for Fake {
        fn id(&self) -> &'static str {
            self.id
        }
        async fn start(&mut self, _ctx: &FeatureCtx<'_>) -> Result<(), String> {
            self.probe.log.borrow_mut().push("start".into());
            if self.probe.fail_start.get() {
                return Err("boom".into());
            }
            Ok(())
        }
        async fn stop(&mut self) {
            self.probe.log.borrow_mut().push("stop".into());
        }
        async fn invoke(
            &mut self,
            _ctx: &FeatureCtx<'_>,
            action: &str,
            _args: Value,
        ) -> Result<Value, InvokeError> {
            match action {
                "write" => {
                    let schema = crate::catalog::schema_id("keep_awake");
                    let before =
                        settings::get_u32(_ctx.settings, &schema, settings::KEEP_AWAKE_DURATION);
                    _ctx.set(
                        &schema,
                        settings::KEEP_AWAKE_DURATION,
                        SettingValue::U32(30),
                    );
                    _ctx.set("nope", "nope", SettingValue::Bool(true));
                    // Reads during the call still see the old value.
                    Ok(json!({ "before": before }))
                }
                "bump" => {
                    self.count += 1;
                    Ok(json!({ "count": self.count }))
                }
                "touch" => Ok(Value::Null),
                "fail" => Err(InvokeError::Failed("nope".into())),
                other => Err(InvokeError::UnknownAction(other.into())),
            }
        }
        async fn shutdown(&mut self) {
            self.probe.log.borrow_mut().push("shutdown".into());
        }
        async fn settings_changed(&mut self, _ctx: &FeatureCtx<'_>) {
            self.probe.log.borrow_mut().push("settings".into());
        }
        fn stopped_state(&self) -> Map<String, Value> {
            let mut m = Map::new();
            if self.probe.left.get() {
                m.insert("left".into(), json!(true));
            }
            m
        }
        fn state(&self) -> Map<String, Value> {
            let mut m = Map::new();
            m.insert("count".into(), json!(self.count));
            if self.probe.outside.get() != 0 {
                m.insert("outside".into(), json!(self.probe.outside.get()));
            }
            m
        }
    }

    fn runtime() -> (Runtime<MemoryBackend>, Rc<Probe>) {
        let probe = Rc::new(Probe::default());
        let features: Vec<Box<dyn Feature>> = vec![
            Box::new(Fake {
                id: "keep_awake",
                probe: probe.clone(),
                count: 0,
            }),
            // In the catalog but not implemented: must never become installable.
            Box::new(Fake {
                id: "window_layout",
                probe: Rc::new(Probe::default()),
                count: 0,
            }),
        ];
        (
            Runtime::new(MemoryBackend::with_defaults(), features),
            probe,
        )
    }

    fn status(rt: &Runtime<MemoryBackend>, id: &str) -> String {
        rt.state(id).unwrap()["status"]
            .as_str()
            .unwrap()
            .to_string()
    }

    #[test]
    fn nothing_runs_before_install() {
        let (mut rt, probe) = runtime();
        assert!(block_on(rt.reconcile()).is_empty());
        assert_eq!(status(&rt, "keep_awake"), "stopped");
        assert!(probe.log.borrow().is_empty());
    }

    #[test]
    fn install_starts_and_uninstall_stops() {
        let (mut rt, probe) = runtime();
        let events = block_on(rt.set_installed("keep_awake", true)).unwrap();
        assert_eq!(
            events,
            vec![
                Event::StateChanged {
                    feature: "keep_awake".into(),
                    state: json!({"status": "running", "count": 0})
                },
                Event::CatalogChanged,
            ]
        );
        assert_eq!(settings::installed(rt.backend()), vec!["keep_awake"]);
        assert!(block_on(rt.set_installed("keep_awake", true))
            .unwrap()
            .is_empty());

        let events = block_on(rt.set_installed("keep_awake", false)).unwrap();
        assert_eq!(events.last(), Some(&Event::CatalogChanged));
        assert_eq!(status(&rt, "keep_awake"), "stopped");
        assert_eq!(*probe.log.borrow(), vec!["start", "stop"]);
    }

    #[test]
    fn a_change_made_outside_a_call_is_signalled_by_the_next_call() {
        let (mut rt, probe) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        // The feature's state moves before the call that reports it begins.
        probe.outside.set(7);
        let (_, events) = block_on(rt.invoke("keep_awake", "touch", json!({}))).unwrap();
        assert_eq!(
            events,
            vec![Event::StateChanged {
                feature: "keep_awake".into(),
                state: json!({"status": "running", "count": 0, "outside": 7})
            }]
        );
        // Told once; a second call with nothing new is quiet.
        let (_, events) = block_on(rt.invoke("keep_awake", "touch", json!({}))).unwrap();
        assert!(events.is_empty());
    }

    #[test]
    fn install_rejects_unknown_and_unimplemented() {
        let (mut rt, _) = runtime();
        assert_eq!(
            block_on(rt.set_installed("nope", true)),
            Err(RuntimeError::UnknownFeature("nope".into()))
        );
        assert_eq!(
            block_on(rt.set_installed("window_layout", true)),
            Err(RuntimeError::NotImplemented("window_layout".into()))
        );
        assert_eq!(
            block_on(rt.set_installed("switcher", true)),
            Err(RuntimeError::NotImplemented("switcher".into()))
        );
        assert_eq!(
            block_on(rt.set_installed("window_layout", false)),
            Ok(vec![])
        );
    }

    #[test]
    fn disabled_feature_waits_until_enabled() {
        let (mut rt, probe) = runtime();
        let ka = crate::catalog::schema_id("keep_awake");
        rt.backend_mut_for_tests()
            .set(&ka, KEY_ENABLED, SettingValue::Bool(false))
            .unwrap();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        assert_eq!(status(&rt, "keep_awake"), "stopped");

        rt.backend_mut_for_tests()
            .set(&ka, KEY_ENABLED, SettingValue::Bool(true))
            .unwrap();
        let events = block_on(rt.settings_changed());
        assert_eq!(status(&rt, "keep_awake"), "running");
        assert_eq!(events.last(), Some(&Event::CatalogChanged));
        assert_eq!(*probe.log.borrow(), vec!["start"]);

        // A change that does not touch installed/enabled only notifies the feature.
        let events = block_on(rt.settings_changed());
        assert!(events.is_empty());
        assert_eq!(*probe.log.borrow(), vec!["start", "settings"]);
    }

    #[test]
    fn start_failure_is_isolated_and_retryable() {
        let (mut rt, probe) = runtime();
        probe.fail_start.set(true);
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        assert_eq!(
            rt.state("keep_awake").unwrap(),
            json!({"status": "error", "message": "boom"})
        );
        assert_eq!(
            block_on(rt.invoke("keep_awake", "bump", json!({}))),
            Err(RuntimeError::NotRunning("keep_awake".into()))
        );

        probe.fail_start.set(false);
        let (state, events) = block_on(rt.invoke("keep_awake", "retry", json!({}))).unwrap();
        assert_eq!(state["status"], "running");
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn invoke_routes_actions_and_reports_changes() {
        let (mut rt, _) = runtime();
        assert_eq!(
            block_on(rt.invoke("nope", "bump", json!({}))),
            Err(RuntimeError::UnknownFeature("nope".into()))
        );
        assert_eq!(
            block_on(rt.invoke("switcher", "bump", json!({}))),
            Err(RuntimeError::NotImplemented("switcher".into()))
        );
        block_on(rt.set_installed("keep_awake", true)).unwrap();

        let (result, events) = block_on(rt.invoke("keep_awake", "bump", json!({}))).unwrap();
        assert_eq!(result, json!({"count": 1}));
        assert_eq!(
            events,
            vec![Event::StateChanged {
                feature: "keep_awake".into(),
                state: json!({"status": "running", "count": 1})
            }]
        );
        assert_eq!(
            block_on(rt.invoke("keep_awake", "dance", json!({}))),
            Err(RuntimeError::UnknownAction("dance".into()))
        );
        assert_eq!(
            block_on(rt.invoke("keep_awake", "fail", json!({}))),
            Err(RuntimeError::Failed("nope".into()))
        );
    }

    #[test]
    fn presets_install_only_implemented_features() {
        let (mut rt, _) = runtime();
        let events = block_on(rt.apply_preset("essential")).unwrap();
        assert_eq!(events.last(), Some(&Event::CatalogChanged));
        assert_eq!(settings::installed(rt.backend()), vec!["keep_awake"]);
        assert_eq!(
            rt.backend().get(
                crate::catalog::ROOT_SCHEMA,
                crate::settings::KEY_LAST_PRESET
            ),
            Some(SettingValue::Str("essential".into()))
        );
        block_on(rt.apply_preset("battery")).unwrap();
        assert!(settings::installed(rt.backend()).is_empty());
        assert_eq!(status(&rt, "keep_awake"), "stopped");
        assert_eq!(
            block_on(rt.apply_preset("nope")),
            Err(RuntimeError::UnknownPreset("nope".into()))
        );
    }

    #[test]
    fn staged_writes_apply_after_the_call() {
        let (mut rt, _) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        let (result, _) = block_on(rt.invoke("keep_awake", "write", json!({}))).unwrap();
        assert_eq!(result, json!({"before": 0}));
        assert_eq!(
            settings::get_u32(
                rt.backend(),
                &crate::catalog::schema_id("keep_awake"),
                settings::KEEP_AWAKE_DURATION
            ),
            Some(30)
        );
    }

    #[test]
    fn apply_preset_records_what_it_offered() {
        let (mut rt, _) = runtime();
        block_on(rt.apply_preset("essential")).unwrap();
        assert_eq!(
            settings::get_str_list(
                rt.backend(),
                crate::catalog::ROOT_SCHEMA,
                settings::KEY_PRESET_OFFERED
            ),
            Some(vec!["keep_awake".to_string()])
        );
    }

    #[test]
    fn catalog_json_describes_everything() {
        let (mut rt, _) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        let tr = |s: &str| format!("tr:{s}");
        let c = rt.catalog_json(&tr);
        assert_eq!(c["groups"].as_array().unwrap().len(), 5);
        assert_eq!(
            c["groups"][0],
            json!({"id": "clipboard_files", "name": "tr:Clipboard and Files"})
        );
        assert_eq!(c["presets"].as_array().unwrap().len(), 2);
        let features = c["features"].as_array().unwrap();
        assert_eq!(features.len(), crate::catalog::visible().count());
        let ka = features.iter().find(|f| f["id"] == "keep_awake").unwrap();
        assert_eq!(ka["implemented"], true);
        assert_eq!(ka["installed"], true);
        assert_eq!(ka["enabled"], true);
        assert_eq!(ka["panel_tab"], "controls");
        assert_eq!(ka["name"], "tr:Keep Awake");
        assert_eq!(ka["state"]["status"], "running");
        assert_eq!(ka["planned"], true);
        for hidden in [
            "window_layout",
            "window_maximizer",
            "scroll_inverter",
            "quit_window_protection",
        ] {
            assert!(
                !features.iter().any(|f| f["id"] == hidden),
                "{hidden} is listed"
            );
        }
    }

    #[test]
    fn catalog_json_lists_only_visible_entries_and_groups() {
        let (rt, _) = runtime();
        let c = rt.catalog_json(&|s: &str| s.to_string());
        let ids: Vec<&str> = c["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids.len(), 37);
        for hidden in [
            "window_layout",
            "super_key",
            "wallpaper",
            "nautilus_rename",
            "scroll_inverter",
        ] {
            assert!(!ids.contains(&hidden), "{hidden}");
        }
        let groups: Vec<&str> = c["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            groups,
            [
                "clipboard_files",
                "sound",
                "energy_display",
                "tools",
                "monitor"
            ]
        );
        assert!(c["features"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["planned"] == true));
        let presets: Vec<&str> = c["presets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap())
            .collect();
        assert_eq!(presets, ["essential", "battery"]);
    }

    #[test]
    fn reserved_ids_are_not_implemented() {
        let (mut rt, _) = runtime();
        assert_eq!(
            block_on(rt.set_installed("wallpaper", true)),
            Err(RuntimeError::NotImplemented("wallpaper".into()))
        );
        assert_eq!(
            block_on(rt.invoke("window_layout", "toggle", json!({}))).map(|_| ()),
            Err(RuntimeError::NotImplemented("window_layout".into()))
        );
    }

    #[test]
    fn retired_ids_are_unknown() {
        let (mut rt, _) = runtime();
        for id in catalog::RETIRED_IDS {
            assert_eq!(
                block_on(rt.set_installed(id, true)),
                Err(RuntimeError::UnknownFeature(id.to_string()))
            );
            assert_eq!(
                block_on(rt.invoke(id, "toggle", json!({}))).map(|_| ()),
                Err(RuntimeError::UnknownFeature(id.to_string()))
            );
            assert_eq!(
                rt.state(id),
                Err(RuntimeError::UnknownFeature(id.to_string()))
            );
        }
    }

    #[test]
    fn stop_all_stops_running_features() {
        let (mut rt, probe) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        let events = block_on(rt.stop_all());
        assert_eq!(events.len(), 1);
        assert_eq!(status(&rt, "keep_awake"), "stopped");
        assert_eq!(*probe.log.borrow(), vec!["start", "shutdown"]);
    }

    #[test]
    fn stopped_states_carry_what_the_feature_leaves_behind() {
        let (mut rt, probe) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        probe.left.set(true);
        // Only while not running.
        assert_eq!(
            rt.state("keep_awake").unwrap(),
            json!({"status": "running", "count": 0})
        );
        let events = block_on(rt.set_installed("keep_awake", false)).unwrap();
        assert!(events.contains(&Event::StateChanged {
            feature: "keep_awake".into(),
            state: json!({"status": "stopped", "left": true})
        }));
        // Shutting the daemon down publishes it too, it is not cleared.
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        let events = block_on(rt.stop_all());
        assert_eq!(
            events,
            vec![Event::StateChanged {
                feature: "keep_awake".into(),
                state: json!({"status": "stopped", "left": true})
            }]
        );
        assert_eq!(
            rt.state("keep_awake").unwrap(),
            json!({"status": "stopped", "left": true})
        );
        probe.left.set(false);
        assert_eq!(
            rt.state("keep_awake").unwrap(),
            json!({"status": "stopped"})
        );
    }

    #[test]
    fn externally_installed_unimplemented_features_never_start() {
        let (mut rt, _) = runtime();
        rt.backend_mut_for_tests()
            .set(
                crate::catalog::ROOT_SCHEMA,
                crate::settings::KEY_INSTALLED,
                SettingValue::StrList(vec!["window_layout".into()]),
            )
            .unwrap();
        assert!(block_on(rt.settings_changed())
            .iter()
            .all(|e| !matches!(e, Event::StateChanged { .. })));
        assert_eq!(status(&rt, "window_layout"), "stopped");
    }

    #[test]
    fn import_applies_settings_and_installs() {
        let (mut rt, probe) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        let exported = rt.export().to_string();
        block_on(rt.set_installed("keep_awake", false)).unwrap();

        let (report, events) = block_on(rt.import(&exported)).unwrap();
        assert_eq!(report.applied, 175);
        assert!(report.skipped.is_empty());
        assert_eq!(events.last(), Some(&Event::CatalogChanged));
        assert_eq!(status(&rt, "keep_awake"), "running");
        assert_eq!(*probe.log.borrow(), vec!["start", "stop", "start"]);

        assert_eq!(
            block_on(rt.import("{}")).unwrap_err(),
            RuntimeError::InvalidImport(ImportError::NotUbikitFile)
        );
    }
}

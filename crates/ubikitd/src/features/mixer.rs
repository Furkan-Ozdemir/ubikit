// SPDX-License-Identifier: GPL-3.0-or-later
//! Volume Mixer (§5.1): per-app gain and output, pins and order, system
//! output and microphone, headphone guard and preferred microphone.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    feature_enabled, get_bool, get_str, get_u32, installed, SettingValue, MIXER_APP_OUTPUTS,
    MIXER_APP_VOLUMES, MIXER_ARRANGEMENT, MIXER_DISCONNECT_PERCENT, MIXER_HIDDEN_APPS,
    MIXER_HIDE_INACTIVE, MIXER_LOWER_ON_DISCONNECT, MIXER_PREFERRED_INPUT, PRIORITY_INPUT_ENABLED,
};
use ubikit_core::sound::apps::{group_rows, visible_when_hiding_inactive, AppRow};
use ubikit_core::sound::arrangement::Arrangement;
use ubikit_core::sound::headphones::{looks_like_headphones, HeadphoneGuard, OutputView};
use ubikit_core::sound::input::{resolve_input, restorable_input, InputDecision, InputRestore};
use ubikit_core::sound::percent::{clamp_gain, clamp_level, is_unity, round_gain, UNITY_EPSILON};
use ubikit_core::sound::prefs::{
    app_volumes_to_json, clean_id, map_to_json, parse_app_volumes, parse_hidden_apps, parse_id_map,
};
use ubikit_core::sound::{sorted_outputs, AppKey};

use super::args::{bool_arg, f64_arg, i64_arg, invalid, not_connected, str_arg, token_arg};
use super::timer::Scheduler;
use crate::audio::hub::AudioHub;
use crate::audio::{AudioError, Change, Device, DeviceId, Direction, Snapshot, StreamId};
use crate::i18n::fill;

pub const ID: &str = "mixer";
const PERSIST_DELAY: Duration = Duration::from_millis(500);
const SILENT: f64 = 0.001;

fn schema() -> String {
    schema_id(ID)
}

fn switch_error(e: &AudioError) -> String {
    fill(&gettext("Could not switch: {}"), &[&e.user_text()])
}

fn unknown_app() -> InvokeError {
    InvokeError::InvalidArgs(gettext("This app is no longer in the list"))
}

fn fixed_app() -> InvokeError {
    InvokeError::InvalidArgs(gettext("This app cannot be customized"))
}

pub struct Mixer<S: Scheduler> {
    hub: Rc<AudioHub>,
    scheduler: S,
    own_pid: u32,
    volumes: BTreeMap<AppKey, f64>,
    routes: BTreeMap<AppKey, DeviceId>,
    hidden: BTreeMap<AppKey, String>,
    arrangement: Arrangement,
    preferred_input: String,
    hide_inactive: bool,
    lower_on_disconnect: bool,
    disconnect_percent: u32,
    priority_active: bool,
    /// Gains of `stream:<id>` rows: this session only.
    session_volumes: BTreeMap<AppKey, f64>,
    /// Last gain Ubikit wrote to, or first saw on, each stream.
    applied: BTreeMap<StreamId, f64>,
    /// Written by Ubikit and not yet seen back from the server.
    unconfirmed: BTreeSet<StreamId>,
    touched: BTreeSet<StreamId>,
    seen: BTreeSet<StreamId>,
    last_audible: BTreeMap<AppKey, f64>,
    guard: HeadphoneGuard,
    prev_view: Option<(Option<DeviceId>, Vec<Device>)>,
    known_sinks: BTreeSet<DeviceId>,
    input_restore: Option<InputRestore>,
    output_error: Option<String>,
    input_error: Option<String>,
    last_seen: BTreeMap<&'static str, String>,
    persist_token: u64,
    persist_pending: bool,
}

impl<S: Scheduler> Mixer<S> {
    pub fn new(hub: Rc<AudioHub>, scheduler: S, own_pid: u32) -> Self {
        Mixer {
            hub,
            scheduler,
            own_pid,
            volumes: BTreeMap::new(),
            routes: BTreeMap::new(),
            hidden: BTreeMap::new(),
            arrangement: Arrangement::default(),
            preferred_input: String::new(),
            hide_inactive: false,
            lower_on_disconnect: false,
            disconnect_percent: 25,
            priority_active: false,
            session_volumes: BTreeMap::new(),
            applied: BTreeMap::new(),
            unconfirmed: BTreeSet::new(),
            touched: BTreeSet::new(),
            seen: BTreeSet::new(),
            last_audible: BTreeMap::new(),
            guard: HeadphoneGuard::default(),
            prev_view: None,
            known_sinks: BTreeSet::new(),
            input_restore: None,
            output_error: None,
            input_error: None,
            last_seen: BTreeMap::new(),
            persist_token: 0,
            persist_pending: false,
        }
    }

    // ---- settings ---------------------------------------------------------

    fn raw(ctx: &FeatureCtx<'_>, key: &str) -> String {
        get_str(ctx.settings, &schema(), key).unwrap_or_default()
    }

    fn read_options(&mut self, ctx: &FeatureCtx<'_>) {
        let s = ctx.settings;
        self.hide_inactive = get_bool(s, &schema(), MIXER_HIDE_INACTIVE).unwrap_or(false);
        self.lower_on_disconnect =
            get_bool(s, &schema(), MIXER_LOWER_ON_DISCONNECT).unwrap_or(false);
        self.disconnect_percent = get_u32(s, &schema(), MIXER_DISCONNECT_PERCENT)
            .unwrap_or(25)
            .clamp(10, 100);
        self.priority_active = installed(s).iter().any(|i| i == "audio_priority")
            && feature_enabled(s, "audio_priority")
            && get_bool(s, &schema_id("audio_priority"), PRIORITY_INPUT_ENABLED).unwrap_or(true);
    }

    /// Adopts one stored key; returns whether it differed from what we last saw.
    fn adopt(&mut self, ctx: &FeatureCtx<'_>, key: &'static str) -> bool {
        let raw = Self::raw(ctx, key);
        if self.last_seen.get(key) == Some(&raw) {
            return false;
        }
        let warn =
            |what: &str| tracing::warn!("mixer/{what} is not valid JSON; treating it as empty");
        match key {
            MIXER_APP_VOLUMES => {
                self.volumes = parse_app_volumes(&raw).unwrap_or_else(|| {
                    warn(key);
                    BTreeMap::new()
                })
            }
            MIXER_APP_OUTPUTS => {
                self.routes = parse_id_map(&raw).unwrap_or_else(|| {
                    warn(key);
                    BTreeMap::new()
                })
            }
            MIXER_HIDDEN_APPS => {
                self.hidden = parse_hidden_apps(&raw).unwrap_or_else(|| {
                    warn(key);
                    BTreeMap::new()
                })
            }
            MIXER_ARRANGEMENT => {
                self.arrangement = Arrangement::parse(&raw).unwrap_or_else(|| {
                    warn(key);
                    Arrangement::default()
                })
            }
            MIXER_PREFERRED_INPUT => self.preferred_input = raw.trim().to_string(),
            _ => {}
        }
        self.last_seen.insert(key, raw);
        true
    }

    fn save(&mut self, ctx: &FeatureCtx<'_>, key: &'static str, raw: String) {
        ctx.set(&schema(), key, SettingValue::Str(raw.clone()));
        self.last_seen.insert(key, raw);
    }

    fn save_routes(&mut self, ctx: &FeatureCtx<'_>) {
        let raw = map_to_json(&self.routes);
        self.save(ctx, MIXER_APP_OUTPUTS, raw);
    }

    fn save_hidden(&mut self, ctx: &FeatureCtx<'_>) {
        let raw = map_to_json(&self.hidden);
        self.save(ctx, MIXER_HIDDEN_APPS, raw);
    }

    fn save_arrangement(&mut self, ctx: &FeatureCtx<'_>) {
        let raw = self.arrangement.to_json();
        self.save(ctx, MIXER_ARRANGEMENT, raw);
    }

    fn schedule_persist(&mut self) {
        self.persist_token += 1;
        self.persist_pending = true;
        self.scheduler
            .schedule(PERSIST_DELAY, "_persist", self.persist_token);
    }

    fn persist_volumes(&mut self, ctx: &FeatureCtx<'_>) {
        self.persist_pending = false;
        let raw = app_volumes_to_json(&self.volumes);
        self.save(ctx, MIXER_APP_VOLUMES, raw);
    }

    // ---- rows -------------------------------------------------------------

    fn rows(&self, snap: &Snapshot) -> Vec<AppRow> {
        group_rows(&snap.streams, self.own_pid)
    }

    fn saved_gain(&self, row: &AppRow) -> Option<f64> {
        if row.persistent {
            self.volumes.get(&row.key).copied()
        } else {
            self.session_volumes.get(&row.key).copied()
        }
    }

    fn row_volume(&self, row: &AppRow) -> f64 {
        self.saved_gain(row).unwrap_or(row.max_gain)
    }

    fn row_muted(&self, row: &AppRow) -> bool {
        row.any_muted || self.row_volume(row) <= SILENT
    }

    /// Rows shown in the panel, in display order.
    fn visible_rows(&self, snap: &Snapshot) -> Vec<AppRow> {
        let rows: Vec<AppRow> = self
            .rows(snap)
            .into_iter()
            .filter(|r| !self.hidden.contains_key(&r.key))
            .filter(|r| {
                !self.hide_inactive
                    || visible_when_hiding_inactive(
                        r.playing,
                        self.row_volume(r),
                        self.routes.contains_key(&r.key),
                    )
            })
            .collect();
        let named: Vec<(AppKey, String)> = rows
            .iter()
            .map(|r| (r.key.clone(), r.label().to_string()))
            .collect();
        let order = self.arrangement.ordered(&named);
        let mut by_key: BTreeMap<AppKey, AppRow> =
            rows.into_iter().map(|r| (r.key.clone(), r)).collect();
        order
            .into_iter()
            .filter_map(|k| by_key.remove(&k))
            .collect()
    }

    fn visible_names(&self, snap: &Snapshot) -> Vec<(AppKey, String)> {
        self.visible_rows(snap)
            .into_iter()
            .map(|r| (r.key.clone(), r.label().to_string()))
            .collect()
    }

    fn row(&self, snap: &Snapshot, key: &str) -> Option<AppRow> {
        self.rows(snap).into_iter().find(|r| r.key == key)
    }

    // ---- stream writes ----------------------------------------------------

    async fn write_gain(&mut self, snap: &Snapshot, id: StreamId, gain: f64) {
        match self.hub.backend().set_stream_gain(id, gain).await {
            Ok(()) => {
                self.applied.insert(id, gain);
                self.unconfirmed.insert(id);
            }
            Err(e) => Self::warn_unless_gone(snap, id, "set the volume of", &e),
        }
    }

    async fn release_stream(&mut self, snap: &Snapshot, id: StreamId) {
        self.write_gain(snap, id, 1.0).await;
        if let Err(e) = self.hub.backend().clear_stream_target(id).await {
            Self::warn_unless_gone(snap, id, "release", &e);
        }
    }

    async fn move_to(&self, snap: &Snapshot, id: StreamId, sink: &str) {
        if let Err(e) = self.hub.backend().move_stream(id, sink).await {
            Self::warn_unless_gone(snap, id, "move", &e);
        }
    }

    /// A stream that closed meanwhile is not an error (§12).
    fn warn_unless_gone(snap: &Snapshot, id: StreamId, what: &str, e: &AudioError) {
        let gone =
            matches!(e, AudioError::NoSuchEntity(_)) || !snap.streams.iter().any(|s| s.id == id);
        if !gone {
            tracing::warn!("cannot {what} stream {id}: {e}");
        }
    }

    /// Sets a row's gain everywhere: memory, the saved map, every stream.
    async fn set_row_gain(&mut self, snap: &Snapshot, row: &AppRow, gain: f64) {
        let gain = round_gain(gain);
        let unity = is_unity(gain);
        let map = if row.persistent {
            &mut self.volumes
        } else {
            &mut self.session_volumes
        };
        if unity {
            map.remove(&row.key);
        } else {
            map.insert(row.key.clone(), gain);
        }
        if row.persistent {
            self.schedule_persist();
        }
        if self.hidden.contains_key(&row.key) {
            return;
        }
        let value = if unity { 1.0 } else { gain };
        for id in &row.streams {
            self.write_gain(snap, *id, value).await;
            self.touched.insert(*id);
            let muted = snap.streams.iter().any(|s| s.id == *id && s.muted);
            if muted && value > SILENT {
                let _ = self.hub.backend().set_stream_mute(*id, false).await;
            }
        }
    }

    // ---- reacting to the server -------------------------------------------

    async fn on_audio(&mut self, change: Change) {
        if change.connection {
            if self.hub.server() == "reconnecting" {
                return;
            }
            // Back after a reconnect: every stream is new again (§12).
            self.seen.clear();
            self.applied.clear();
            self.unconfirmed.clear();
            self.touched.clear();
        }
        let snap = self.hub.snapshot();
        self.apply_new_streams(&snap).await;
        self.adopt_outside_gains(&snap).await;
        self.return_routed_streams(&snap).await;
        self.guard_headphones(&snap).await;
        self.apply_preferred_input(&snap).await;
        let live: BTreeSet<StreamId> = snap.streams.iter().map(|s| s.id).collect();
        self.seen.retain(|id| live.contains(id));
        self.applied.retain(|id, _| live.contains(id));
        self.unconfirmed.retain(|id| live.contains(id));
        self.touched.retain(|id| live.contains(id));
    }

    async fn apply_new_streams(&mut self, snap: &Snapshot) {
        for row in self.rows(snap) {
            let hidden = self.hidden.contains_key(&row.key);
            let gain = if hidden { None } else { self.saved_gain(&row) };
            let target = if hidden || !row.persistent {
                None
            } else {
                self.routes
                    .get(&row.key)
                    .filter(|s| snap.sink(s).is_some())
                    .cloned()
            };
            let new: Vec<StreamId> = row
                .streams
                .iter()
                .copied()
                .filter(|id| !self.seen.contains(id))
                .collect();
            for id in new {
                self.seen.insert(id);
                let observed = snap
                    .streams
                    .iter()
                    .find(|s| s.id == id)
                    .map_or(1.0, |s| s.gain);
                self.applied.insert(id, observed);
                if let Some(g) = gain {
                    self.write_gain(snap, id, g).await;
                    self.touched.insert(id);
                }
                if let Some(sink) = &target {
                    self.move_to(snap, id, sink).await;
                    self.touched.insert(id);
                }
            }
        }
        // Unlisted streams (event sounds, our own…) are remembered and never touched.
        for s in &snap.streams {
            self.seen.insert(s.id);
        }
    }

    async fn adopt_outside_gains(&mut self, snap: &Snapshot) {
        let rows = self.rows(snap);
        for s in &snap.streams {
            let Some(applied) = self.applied.get(&s.id).copied() else {
                continue;
            };
            let close = (s.gain - applied).abs() <= UNITY_EPSILON;
            if self.unconfirmed.contains(&s.id) {
                if close {
                    self.unconfirmed.remove(&s.id);
                }
                continue;
            }
            if close {
                continue;
            }
            self.applied.insert(s.id, s.gain);
            let Some(row) = rows.iter().find(|r| r.streams.contains(&s.id)) else {
                continue;
            };
            if row.persistent && self.hidden.contains_key(&row.key) {
                continue;
            }
            let gain = round_gain(s.gain);
            // Unlisted `stream:<id>` rows live for this session only.
            let map = if row.persistent {
                &mut self.volumes
            } else {
                &mut self.session_volumes
            };
            if is_unity(gain) {
                map.remove(&row.key);
            } else {
                map.insert(row.key.clone(), gain);
            }
            if row.persistent {
                self.schedule_persist();
            }
            for sibling in row.streams.iter().copied().filter(|id| *id != s.id) {
                self.write_gain(snap, sibling, gain).await;
            }
        }
    }

    async fn return_routed_streams(&mut self, snap: &Snapshot) {
        let now: BTreeSet<DeviceId> = snap.sinks.iter().map(|d| d.id.clone()).collect();
        let returned: Vec<DeviceId> = now.difference(&self.known_sinks).cloned().collect();
        self.known_sinks = now;
        for sink in returned {
            for row in self.rows(snap) {
                if self.hidden.contains_key(&row.key) || self.routes.get(&row.key) != Some(&sink) {
                    continue;
                }
                for id in &row.streams {
                    let on = snap
                        .streams
                        .iter()
                        .find(|s| s.id == *id)
                        .and_then(|s| s.sink.clone());
                    if on.as_deref() != Some(sink.as_str()) {
                        self.move_to(snap, *id, &sink).await;
                        self.touched.insert(*id);
                    }
                }
            }
        }
    }

    async fn guard_headphones(&mut self, snap: &Snapshot) {
        let now_default = snap.default_sink.clone();
        if now_default
            .as_deref()
            .is_none_or(|d| snap.sink(d).is_none())
        {
            return; // keep the last view whose default existed
        }
        if let Some((prev_default, prev_sinks)) = &self.prev_view {
            let prev = OutputView {
                default: prev_default.as_deref(),
                sinks: prev_sinks,
            };
            let now = OutputView {
                default: now_default.as_deref(),
                sinks: &snap.sinks,
            };
            if let Some((id, level)) = self.guard.step(
                self.lower_on_disconnect,
                self.disconnect_percent,
                &prev,
                &now,
            ) {
                if let Err(e) = self
                    .hub
                    .backend()
                    .set_level(Direction::Output, &id, level)
                    .await
                {
                    tracing::warn!("cannot set the level of {id}: {e}");
                }
            }
        }
        self.prev_view = Some((now_default, snap.sinks.clone()));
    }

    async fn apply_preferred_input(&mut self, snap: &Snapshot) {
        let decision = resolve_input(
            &self.preferred_input,
            self.priority_active,
            &snap.sources,
            snap.default_source.as_deref(),
        );
        let InputDecision::SetDefault(id) = decision else {
            return;
        };
        match self.hub.backend().set_default(Direction::Input, &id).await {
            Ok(()) => {
                self.input_error = None;
                match &mut self.input_restore {
                    Some(r) => r.applied = id,
                    None => {
                        self.input_restore = Some(InputRestore {
                            original: snap.default_source.clone(),
                            applied: id,
                        })
                    }
                }
            }
            Err(e) => self.input_error = Some(switch_error(&e)),
        }
    }

    async fn restore_device_state(&mut self) {
        let snap = self.hub.snapshot();
        if let Some((id, level)) = self.guard.take_restore(&snap.sinks) {
            let _ = self
                .hub
                .backend()
                .set_level(Direction::Output, &id, level)
                .await;
        }
        if let Some(r) = self.input_restore.take() {
            if let Some(original) =
                restorable_input(&r, snap.default_source.as_deref(), &snap.sources)
            {
                let _ = self
                    .hub
                    .backend()
                    .set_default(Direction::Input, &original)
                    .await;
            }
        }
    }

    fn reset_runtime(&mut self) {
        self.session_volumes.clear();
        self.applied.clear();
        self.unconfirmed.clear();
        self.touched.clear();
        self.seen.clear();
        self.last_audible.clear();
        self.guard = HeadphoneGuard::default();
        self.prev_view = None;
        self.known_sinks.clear();
        self.input_restore = None;
        self.output_error = None;
        self.input_error = None;
        self.last_seen.clear();
        self.persist_pending = false;
    }

    // ---- actions ------------------------------------------------------------

    async fn action(
        &mut self,
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: &Value,
    ) -> Result<(), InvokeError> {
        let snap = self.hub.snapshot();
        match action {
            "set_output" => {
                let id = str_arg(args, "id")?;
                if snap.sink(id).is_none() {
                    return Err(InvokeError::InvalidArgs(gettext(
                        "This output is no longer available",
                    )));
                }
                match self.hub.backend().set_default(Direction::Output, id).await {
                    Ok(()) => {
                        self.output_error = None;
                        // Every saved route goes (hidden apps' too), but the
                        // live streams of hidden apps are not touched.
                        let routed: Vec<AppKey> = std::mem::take(&mut self.routes)
                            .into_keys()
                            .filter(|k| !self.hidden.contains_key(k))
                            .collect();
                        self.save_routes(ctx);
                        for row in self
                            .rows(&snap)
                            .into_iter()
                            .filter(|r| routed.contains(&r.key))
                        {
                            for id in &row.streams {
                                if let Err(e) = self.hub.backend().clear_stream_target(*id).await {
                                    Self::warn_unless_gone(&snap, *id, "release", &e);
                                }
                            }
                        }
                    }
                    Err(e) => self.output_error = Some(switch_error(&e)),
                }
            }
            "set_output_volume" => {
                let level =
                    clamp_level(f64_arg(args, "volume")?).ok_or_else(|| invalid("volume"))?;
                let Some(dev) = snap.default_sink.as_deref().and_then(|d| snap.sink(d)) else {
                    return Err(InvokeError::Failed(gettext("Output unavailable")));
                };
                let backend = self.hub.backend();
                backend
                    .set_level(Direction::Output, &dev.id, level)
                    .await
                    .map_err(|e| InvokeError::Failed(e.user_text()))?;
                if level > 0.0 && dev.muted {
                    let _ = backend.set_mute(Direction::Output, &dev.id, false).await;
                }
            }
            "set_input" => {
                let id = str_arg(args, "id")?.trim().to_string();
                if !id.is_empty() && snap.source(&id).is_none() && id != self.preferred_input {
                    return Err(InvokeError::InvalidArgs(gettext(
                        "This microphone is no longer available",
                    )));
                }
                if self.priority_active {
                    if !id.is_empty() {
                        self.input_restore = None;
                        match self.hub.backend().set_default(Direction::Input, &id).await {
                            Ok(()) => self.input_error = None,
                            Err(e) => self.input_error = Some(switch_error(&e)),
                        }
                    }
                } else {
                    if id.is_empty() {
                        self.input_restore = None;
                    }
                    self.preferred_input = id.clone();
                    self.save(ctx, MIXER_PREFERRED_INPUT, id);
                    self.apply_preferred_input(&snap).await;
                }
            }
            "set_input_volume" => {
                if self.hub.mic_muted() {
                    return Err(InvokeError::Failed(gettext(
                        "The level cannot change while the microphone is muted",
                    )));
                }
                let level =
                    clamp_level(f64_arg(args, "volume")?).ok_or_else(|| invalid("volume"))?;
                let Some(id) = snap
                    .default_source
                    .clone()
                    .filter(|d| snap.source(d).is_some())
                else {
                    return Err(InvokeError::Failed(gettext("Microphone unavailable")));
                };
                self.hub
                    .backend()
                    .set_level(Direction::Input, &id, level)
                    .await
                    .map_err(|e| InvokeError::Failed(e.user_text()))?;
            }
            "set_app_volume" | "reset_app_volume" | "toggle_app_mute" => {
                let key = str_arg(args, "key")?;
                let row = self.row(&snap, key).ok_or_else(unknown_app)?;
                match action {
                    "set_app_volume" => {
                        let gain = clamp_gain(f64_arg(args, "volume")?)
                            .ok_or_else(|| invalid("volume"))?;
                        self.set_row_gain(&snap, &row, gain).await;
                    }
                    "reset_app_volume" => self.set_row_gain(&snap, &row, 1.0).await,
                    _ => {
                        let volume = self.row_volume(&row);
                        if self.row_muted(&row) {
                            for s in snap
                                .streams
                                .iter()
                                .filter(|s| row.streams.contains(&s.id) && s.muted)
                            {
                                let _ = self.hub.backend().set_stream_mute(s.id, false).await;
                            }
                            if volume <= SILENT {
                                let back = self.last_audible.get(&row.key).copied().unwrap_or(1.0);
                                self.set_row_gain(&snap, &row, back).await;
                            }
                        } else {
                            self.last_audible.insert(row.key.clone(), volume);
                            self.set_row_gain(&snap, &row, 0.0).await;
                        }
                    }
                }
            }
            "set_app_output" => {
                let key = str_arg(args, "key")?.to_string();
                let id = str_arg(args, "id")?.trim().to_string();
                let row = self.row(&snap, &key).ok_or_else(unknown_app)?;
                if !row.persistent {
                    return Err(fixed_app());
                }
                if id.is_empty() {
                    self.routes.remove(&key);
                    self.save_routes(ctx);
                    for sid in &row.streams {
                        if let Err(e) = self.hub.backend().clear_stream_target(*sid).await {
                            Self::warn_unless_gone(&snap, *sid, "release", &e);
                        }
                    }
                } else {
                    let present = snap.sink(&id).is_some();
                    if !present && self.routes.get(&key) != Some(&id) {
                        return Err(InvokeError::InvalidArgs(gettext(
                            "This output is no longer available",
                        )));
                    }
                    self.routes.insert(key.clone(), id.clone());
                    self.save_routes(ctx);
                    if present && !self.hidden.contains_key(&key) {
                        for sid in &row.streams {
                            self.move_to(&snap, *sid, &id).await;
                            self.touched.insert(*sid);
                        }
                    }
                }
            }
            "set_app_pinned" | "move_app" | "place_app" => {
                let key = str_arg(args, "key")?;
                if key.starts_with("stream:") {
                    return Err(fixed_app());
                }
                // `Arrangement` does not validate keys itself.
                let key = clean_id(key).ok_or_else(|| invalid("key"))?;
                let key = key.as_str();
                let visible = self.visible_names(&snap);
                if !visible.iter().any(|(k, _)| k == key) {
                    return Err(unknown_app());
                }
                let changed = match action {
                    "set_app_pinned" => self.arrangement.set_pinned(key, bool_arg(args, "pinned")?),
                    "move_app" => {
                        let delta = i64_arg(args, "delta")?.signum() as i32;
                        self.arrangement.move_by(key, delta, &visible)
                    }
                    _ => {
                        let target =
                            clean_id(str_arg(args, "target")?).ok_or_else(|| invalid("target"))?;
                        let target = target.as_str();
                        let after = bool_arg(args, "after")?;
                        self.arrangement.place(key, target, after, &visible)
                    }
                };
                if changed {
                    self.save_arrangement(ctx);
                }
            }
            "set_app_hidden" => {
                let key = str_arg(args, "key")?.to_string();
                let hide = bool_arg(args, "hidden")?;
                if key.starts_with("stream:") {
                    return Err(fixed_app());
                }
                let row = self.row(&snap, &key);
                if row.is_none() && !self.hidden.contains_key(&key) {
                    return Err(unknown_app());
                }
                if hide {
                    // A hidden app that is not running keeps its stored name.
                    if row.is_some() || !self.hidden.contains_key(&key) {
                        let name = row
                            .as_ref()
                            .map_or_else(|| key.clone(), |r| r.label().to_string());
                        self.hidden.insert(key.clone(), name);
                    }
                    self.save_hidden(ctx);
                    if let Some(row) = &row {
                        for id in &row.streams {
                            self.release_stream(&snap, *id).await;
                            self.touched.remove(id);
                        }
                    }
                } else if self.hidden.remove(&key).is_some() {
                    self.save_hidden(ctx);
                    if let Some(row) = &row {
                        for id in &row.streams {
                            self.seen.remove(id);
                        }
                    }
                    self.apply_new_streams(&snap).await;
                }
            }
            "set_option" => {
                let name = str_arg(args, "name")?;
                match name {
                    "hide_inactive_apps" => {
                        self.hide_inactive = bool_arg(args, "value")?;
                        ctx.set(
                            &schema(),
                            MIXER_HIDE_INACTIVE,
                            SettingValue::Bool(self.hide_inactive),
                        );
                    }
                    "lower_volume_on_headphones_disconnect" => {
                        self.lower_on_disconnect = bool_arg(args, "value")?;
                        ctx.set(
                            &schema(),
                            MIXER_LOWER_ON_DISCONNECT,
                            SettingValue::Bool(self.lower_on_disconnect),
                        );
                    }
                    "headphones_disconnect_volume_percent" => {
                        let raw = args
                            .get("value")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| invalid("value"))?;
                        let percent = raw.clamp(10, 100) as u32;
                        self.disconnect_percent = ((percent + 2) / 5 * 5).clamp(10, 100);
                        ctx.set(
                            &schema(),
                            MIXER_DISCONNECT_PERCENT,
                            SettingValue::U32(self.disconnect_percent),
                        );
                    }
                    _ => return Err(invalid("name")),
                }
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(())
    }

    async fn on_settings(&mut self, ctx: &FeatureCtx<'_>) {
        let was_priority = self.priority_active;
        self.read_options(ctx);
        let old_volumes = self.volumes.clone();
        let old_routes = self.routes.clone();
        let old_hidden = self.hidden.clone();
        let volumes_changed = self.adopt(ctx, MIXER_APP_VOLUMES);
        let routes_changed = self.adopt(ctx, MIXER_APP_OUTPUTS);
        let hidden_changed = self.adopt(ctx, MIXER_HIDDEN_APPS);
        self.adopt(ctx, MIXER_ARRANGEMENT);
        let input_changed = self.adopt(ctx, MIXER_PREFERRED_INPUT);
        let snap = self.hub.snapshot();
        if volumes_changed {
            self.persist_token += 1; // an outside write wins over our pending one
            self.persist_pending = false;
            let rows: Vec<AppRow> = self
                .rows(&snap)
                .into_iter()
                .filter(|r| r.persistent && !self.hidden.contains_key(&r.key))
                .collect();
            for row in rows {
                let new = self.volumes.get(&row.key).copied();
                if new != old_volumes.get(&row.key).copied() {
                    for id in &row.streams {
                        self.write_gain(&snap, *id, new.unwrap_or(1.0)).await;
                        self.touched.insert(*id);
                    }
                }
            }
        }
        if routes_changed {
            let rows: Vec<AppRow> = self
                .rows(&snap)
                .into_iter()
                .filter(|r| r.persistent && !self.hidden.contains_key(&r.key))
                .collect();
            for row in rows {
                let new = self.routes.get(&row.key).cloned();
                if new == old_routes.get(&row.key).cloned() {
                    continue;
                }
                for id in &row.streams {
                    match &new {
                        Some(sink) if snap.sink(sink).is_some() => {
                            self.move_to(&snap, *id, sink).await;
                            self.touched.insert(*id);
                        }
                        Some(_) => {}
                        None => {
                            if let Err(e) = self.hub.backend().clear_stream_target(*id).await {
                                Self::warn_unless_gone(&snap, *id, "release", &e);
                            }
                        }
                    }
                }
            }
        }
        if hidden_changed {
            for row in self.rows(&snap) {
                let now = self.hidden.contains_key(&row.key);
                if now && !old_hidden.contains_key(&row.key) {
                    for id in &row.streams {
                        self.release_stream(&snap, *id).await;
                    }
                } else if !now && old_hidden.contains_key(&row.key) {
                    for id in &row.streams {
                        self.seen.remove(id);
                    }
                }
            }
            self.apply_new_streams(&snap).await;
        }
        if input_changed || was_priority != self.priority_active {
            self.apply_preferred_input(&snap).await;
        }
    }

    fn device_json(d: &Device, current: Option<&str>, with_headphones: bool) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(d.id));
        m.insert("name".into(), json!(d.name()));
        m.insert("current".into(), json!(Some(d.id.as_str()) == current));
        if with_headphones {
            m.insert("headphones".into(), json!(looks_like_headphones(d)));
        }
        Value::Object(m)
    }
}

#[async_trait(?Send)]
impl<S: Scheduler> Feature for Mixer<S> {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.reset_runtime();
        self.hub.acquire(ID).await.map_err(|e| {
            fill(
                &gettext("Cannot connect to the sound server: {}"),
                &[&e.user_text()],
            )
        })?;
        self.read_options(ctx);
        for key in [
            MIXER_APP_VOLUMES,
            MIXER_APP_OUTPUTS,
            MIXER_HIDDEN_APPS,
            MIXER_ARRANGEMENT,
            MIXER_PREFERRED_INPUT,
        ] {
            self.adopt(ctx, key);
        }
        self.known_sinks = self
            .hub
            .snapshot()
            .sinks
            .iter()
            .map(|d| d.id.clone())
            .collect();
        self.on_audio(Change::ALL).await;
        Ok(())
    }

    async fn stop(&mut self) {
        self.restore_device_state().await;
        let snap = self.hub.snapshot();
        for id in std::mem::take(&mut self.touched) {
            if snap.streams.iter().any(|s| s.id == id) {
                self.release_stream(&snap, id).await;
            }
        }
        self.hub.release(ID);
    }

    async fn shutdown(&mut self) {
        self.restore_device_state().await;
        self.hub.release(ID);
    }

    async fn invoke(
        &mut self,
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "_audio" => self.on_audio(Change::from_args(&args)).await,
            "_persist" => {
                if self.persist_pending && token_arg(&args) == Some(self.persist_token) {
                    self.persist_volumes(ctx);
                }
            }
            // Pure setting changes work while the sound server is away.
            "set_option" | "set_app_pinned" | "move_app" | "place_app" => {
                self.action(ctx, action, &args).await?;
            }
            _ if self.hub.server() == "reconnecting" => return Err(not_connected()),
            _ => self.action(ctx, action, &args).await?,
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.on_settings(ctx).await;
    }

    fn state(&self) -> Map<String, Value> {
        let snap = self.hub.snapshot();
        let out_current = snap.default_sink.as_deref().and_then(|d| snap.sink(d));
        let in_current = snap.default_source.as_deref().and_then(|d| snap.source(d));
        let outputs: Vec<Value> = sorted_outputs(&snap.sinks, snap.default_sink.as_deref())
            .iter()
            .map(|d| Self::device_json(d, snap.default_sink.as_deref(), true))
            .collect();
        let inputs: Vec<Value> = sorted_outputs(&snap.sources, snap.default_source.as_deref())
            .iter()
            .map(|d| Self::device_json(d, snap.default_source.as_deref(), false))
            .collect();
        let unavailable = !self.priority_active
            && resolve_input(
                &self.preferred_input,
                false,
                &snap.sources,
                snap.default_source.as_deref(),
            ) == InputDecision::Unavailable;
        let selected = if self.priority_active {
            snap.default_source.clone().unwrap_or_default()
        } else {
            self.preferred_input.clone()
        };
        let apps: Vec<Value> = self
            .visible_rows(&snap)
            .iter()
            .map(|r| {
                let route = self.routes.get(&r.key).filter(|_| r.persistent);
                json!({
                    "key": r.key,
                    "persistent": r.persistent,
                    "name": r.name.clone().unwrap_or_else(|| gettext("Unknown app")),
                    "icon": r.icon,
                    "volume": self.row_volume(r),
                    "muted": self.row_muted(r),
                    "playing": r.playing,
                    "pinned": self.arrangement.is_pinned(&r.key),
                    "output": route.cloned().unwrap_or_default(),
                    "output_available": route.is_none_or(|s| snap.sink(s).is_some()),
                    "streams": r.streams.len(),
                })
            })
            .collect();
        let mut list: Vec<(String, AppKey, bool)> = self
            .rows(&snap)
            .into_iter()
            .filter(|r| r.persistent && !self.hidden.contains_key(&r.key))
            .map(|r| (r.label().to_string(), r.key.clone(), false))
            .collect();
        list.extend(
            self.hidden
                .iter()
                .map(|(k, n)| (n.clone(), k.clone(), true)),
        );
        list.sort_by(|a, b| {
            a.0.to_lowercase()
                .cmp(&b.0.to_lowercase())
                .then_with(|| a.1.cmp(&b.1))
        });
        let app_list: Vec<Value> = list
            .into_iter()
            .map(|(name, key, hidden)| json!({"key": key, "name": name, "hidden": hidden}))
            .collect();

        let mut m = Map::new();
        m.insert("server".into(), json!(self.hub.server()));
        m.insert(
            "output".into(),
            json!({
                "devices": outputs,
                "current": out_current.map(|d| d.id.clone()),
                "volume": out_current.map(|d| d.level.min(1.0)),
                "muted": out_current.is_some_and(|d| d.muted),
                "error": self.output_error,
            }),
        );
        m.insert(
            "input".into(),
            json!({
                "devices": inputs,
                "selected": selected,
                "preferred_unavailable": unavailable,
                "priority_active": self.priority_active,
                "volume": in_current.map(|d| d.level.min(1.0)),
                "muted": in_current.is_some_and(|d| d.muted),
                "locked": self.hub.mic_muted(),
                "error": self.input_error,
            }),
        );
        m.insert("apps".into(), Value::Array(apps));
        m.insert("app_list".into(), Value::Array(app_list));
        m.insert(
            "options".into(),
            json!({
                "hide_inactive_apps": self.hide_inactive,
                "lower_volume_on_headphones_disconnect": self.lower_on_disconnect,
                "headphones_disconnect_volume_percent": self.disconnect_percent,
            }),
        );
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Change, Direction, Snapshot, Stream};
    use crate::features::test_support::{
        audio, resync, sink, source, stream, Harness, RecordingScheduler,
    };
    use futures_executor::block_on;
    use serde_json::json;
    use ubikit_core::settings::SettingValue;

    type M = Mixer<RecordingScheduler>;

    fn setup(snap: Snapshot, prefs: &[(&str, &str)]) -> (Harness, M) {
        let mut h = Harness::new(snap);
        for (key, value) in prefs {
            h.set(ID, key, SettingValue::Str(value.to_string()));
        }
        let mut m = Mixer::new(h.hub.clone(), h.scheduler(), 4242);
        block_on(m.start(&h.ctx())).unwrap();
        h.commit();
        (h, m)
    }

    fn two_outputs() -> Snapshot {
        Snapshot {
            sinks: vec![
                sink("builtin", "Built-in Audio"),
                sink("spk", "Ubikit Test Speakers"),
            ],
            default_sink: Some("builtin".into()),
            ..Default::default()
        }
    }

    fn call(
        h: &mut Harness,
        m: &mut M,
        action: &str,
        args: serde_json::Value,
    ) -> serde_json::Value {
        let out = block_on(m.invoke(&h.ctx(), action, args)).unwrap();
        h.commit();
        out
    }

    /// Everything changed except the connection: an ordinary server event.
    fn sync(h: &mut Harness, m: &mut M) {
        call(h, m, "_audio", audio(resync()));
    }

    fn ops(h: &Harness) -> Vec<(String, String, serde_json::Value)> {
        h.fake
            .take_calls()
            .into_iter()
            .map(|c| (c.op, c.id, c.value))
            .collect()
    }

    fn app_volumes(h: &Harness) -> String {
        match h.get(ID, MIXER_APP_VOLUMES) {
            Some(SettingValue::Str(s)) => s,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn saved_gain_is_applied_to_new_streams_and_unity_streams_are_untouched() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":0.5}"#)]);
        h.fake.take_calls();
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        h.fake.add_stream(stream(2, "mpv", "builtin"));
        sync(&mut h, &mut m);
        assert_eq!(
            ops(&h),
            vec![("set_stream_gain".into(), "1".into(), json!(0.5))]
        );
        sync(&mut h, &mut m);
        assert!(ops(&h).is_empty(), "own echo is not adopted");
    }

    #[test]
    fn routes_follow_their_device_away_and_back() {
        let (mut h, mut m) = setup(
            two_outputs(),
            &[(MIXER_APP_OUTPUTS, r#"{"firefox":"spk"}"#)],
        );
        h.fake.take_calls();
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        assert_eq!(
            ops(&h),
            vec![("move_stream".into(), "1".into(), json!("spk"))]
        );
        h.fake.remove_sink("spk");
        let state = call(&mut h, &mut m, "_audio", audio(resync()));
        assert_eq!(state["apps"][0]["output"], "spk");
        assert_eq!(state["apps"][0]["output_available"], false);
        assert!(ops(&h).is_empty());
        h.fake.add_sink(sink("spk", "Ubikit Test Speakers"));
        sync(&mut h, &mut m);
        assert_eq!(
            ops(&h),
            vec![("move_stream".into(), "1".into(), json!("spk"))]
        );
    }

    #[test]
    fn switching_the_system_output_clears_routes_but_keeps_gains() {
        let (mut h, mut m) = setup(
            two_outputs(),
            &[
                (MIXER_APP_OUTPUTS, r#"{"firefox":"spk"}"#),
                (MIXER_APP_VOLUMES, r#"{"firefox":1.5}"#),
            ],
        );
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        let state = call(&mut h, &mut m, "set_output", json!({"id": "spk"}));
        assert_eq!(
            ops(&h),
            vec![
                ("set_default".into(), "spk".into(), json!("output")),
                ("clear_stream_target".into(), "1".into(), json!(null)),
            ]
        );
        assert_eq!(
            h.get(ID, MIXER_APP_OUTPUTS),
            Some(SettingValue::Str("{}".into()))
        );
        assert_eq!(app_volumes(&h), r#"{"firefox":1.5}"#);
        assert_eq!(state["output"]["error"], json!(null));
    }

    #[test]
    fn switching_the_system_output_clears_routes_but_not_hidden_streams() {
        let (mut h, mut m) = setup(
            two_outputs(),
            &[
                (MIXER_APP_OUTPUTS, r#"{"firefox":"spk","mpv":"spk"}"#),
                (MIXER_HIDDEN_APPS, r#"{"firefox":"Firefox"}"#),
            ],
        );
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        h.fake.add_stream(stream(2, "mpv", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        call(&mut h, &mut m, "set_output", json!({"id": "spk"}));
        assert_eq!(
            ops(&h),
            vec![
                ("set_default".into(), "spk".into(), json!("output")),
                ("clear_stream_target".into(), "2".into(), json!(null)),
            ]
        );
        assert_eq!(
            h.get(ID, MIXER_APP_OUTPUTS),
            Some(SettingValue::Str("{}".into()))
        );
    }

    #[test]
    fn streams_returned_to_their_device_are_released_on_stop() {
        let snap = Snapshot {
            sinks: vec![sink("builtin", "Built-in Audio")],
            default_sink: Some("builtin".into()),
            ..Default::default()
        };
        let (mut h, mut m) = setup(snap, &[(MIXER_APP_OUTPUTS, r#"{"firefox":"spk"}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m); // the routed device is absent: nothing to move
        h.fake.add_sink(sink("spk", "Ubikit Test Speakers"));
        h.fake.take_calls();
        sync(&mut h, &mut m);
        assert_eq!(
            ops(&h),
            vec![("move_stream".into(), "1".into(), json!("spk"))]
        );
        block_on(m.stop());
        assert_eq!(
            ops(&h),
            vec![
                ("set_stream_gain".into(), "1".into(), json!(1.0)),
                ("clear_stream_target".into(), "1".into(), json!(null)),
                ("disconnect".into(), "".into(), json!(null)),
            ]
        );
    }

    #[test]
    fn streams_moved_by_an_outside_route_change_are_released_on_stop() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.set(
            ID,
            MIXER_APP_OUTPUTS,
            SettingValue::Str(r#"{"firefox":"spk"}"#.into()),
        );
        h.fake.take_calls();
        block_on(m.settings_changed(&h.ctx()));
        assert_eq!(
            ops(&h),
            vec![("move_stream".into(), "1".into(), json!("spk"))]
        );
        block_on(m.stop());
        assert_eq!(
            ops(&h),
            vec![
                ("set_stream_gain".into(), "1".into(), json!(1.0)),
                ("clear_stream_target".into(), "1".into(), json!(null)),
                ("disconnect".into(), "".into(), json!(null)),
            ]
        );
    }

    #[test]
    fn hiding_a_hidden_app_that_is_not_running_keeps_its_name() {
        let (mut h, mut m) = setup(
            two_outputs(),
            &[(MIXER_HIDDEN_APPS, r#"{"firefox":"Firefox"}"#)],
        );
        let state = call(
            &mut h,
            &mut m,
            "set_app_hidden",
            json!({"key": "firefox", "hidden": true}),
        );
        assert_eq!(
            state["app_list"],
            json!([{"key": "firefox", "name": "Firefox", "hidden": true}])
        );
    }

    #[test]
    fn a_failed_switch_changes_nothing_and_reports_why() {
        let (mut h, mut m) = setup(
            two_outputs(),
            &[(MIXER_APP_OUTPUTS, r#"{"firefox":"spk"}"#)],
        );
        h.fake.fail_next("set_default", 1);
        let state = call(&mut h, &mut m, "set_output", json!({"id": "spk"}));
        assert!(state["output"]["error"]
            .as_str()
            .unwrap()
            .starts_with("Could not switch: "));
        assert_eq!(
            h.get(ID, MIXER_APP_OUTPUTS),
            Some(SettingValue::Str(r#"{"firefox":"spk"}"#.into()))
        );
        assert!(block_on(m.invoke(&h.ctx(), "set_output", json!({"id": "nope"}))).is_err());
    }

    #[test]
    fn routes_cleared_by_another_writer_release_the_streams() {
        let (mut h, mut m) = setup(
            two_outputs(),
            &[(MIXER_APP_OUTPUTS, r#"{"firefox":"spk"}"#)],
        );
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        // The output switcher writes {} (§5.2); the runtime then calls settings_changed.
        h.set(ID, MIXER_APP_OUTPUTS, SettingValue::Str("{}".into()));
        block_on(m.settings_changed(&h.ctx()));
        assert_eq!(
            ops(&h),
            vec![("clear_stream_target".into(), "1".into(), json!(null))]
        );
        // Our own write is not mistaken for an outside change.
        call(
            &mut h,
            &mut m,
            "set_app_output",
            json!({"key": "firefox", "id": "spk"}),
        );
        h.fake.take_calls();
        block_on(m.settings_changed(&h.ctx()));
        assert!(ops(&h).is_empty());
    }

    #[test]
    fn outside_gain_changes_are_adopted_and_spread_to_siblings() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        h.fake.add_stream(stream(2, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        h.fake.set_gain_external(1, 0.3);
        sync(&mut h, &mut m);
        assert_eq!(
            ops(&h),
            vec![("set_stream_gain".into(), "2".into(), json!(0.3))]
        );
        let timers = h.take_timers();
        let token = timers.last().unwrap().2;
        call(&mut h, &mut m, "_persist", json!({"token": token}));
        assert_eq!(app_volumes(&h), r#"{"firefox":0.3}"#);
    }

    #[test]
    fn an_outside_gain_change_of_an_unlisted_stream_shows_in_its_row() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        let anonymous = Stream {
            props: Default::default(),
            ..stream(9, "x", "builtin")
        };
        h.fake.add_stream(anonymous);
        sync(&mut h, &mut m);
        call(
            &mut h,
            &mut m,
            "set_app_volume",
            json!({"key": "stream:9", "volume": 0.5}),
        );
        sync(&mut h, &mut m); // the server confirms 0.5
        h.fake.set_gain_external(9, 0.4);
        let state = call(&mut h, &mut m, "_audio", audio(resync()));
        let row = &state["apps"].as_array().unwrap()[0];
        assert_eq!(row["key"], "stream:9");
        assert_eq!(row["volume"], json!(0.4));
        assert_eq!(app_volumes(&h), "{}", "nothing is saved for such rows");
    }

    #[test]
    fn settings_only_actions_work_while_reconnecting() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        h.fake.drop_connection();
        let state = call(
            &mut h,
            &mut m,
            "_audio",
            audio(Change {
                connection: true,
                ..Change::default()
            }),
        );
        assert_eq!(state["server"], "reconnecting");
        let state = call(
            &mut h,
            &mut m,
            "set_option",
            json!({"name": "hide_inactive_apps", "value": true}),
        );
        assert_eq!(state["options"]["hide_inactive_apps"], true);
        assert!(block_on(m.invoke(&h.ctx(), "set_output", json!({"id": "spk"}))).is_err());
    }

    #[test]
    fn app_volume_is_saved_500_ms_later_and_unity_deletes_it() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        let state = call(
            &mut h,
            &mut m,
            "set_app_volume",
            json!({"key": "firefox", "volume": 0.5}),
        );
        assert_eq!(state["apps"][0]["volume"], json!(0.5));
        assert_eq!(
            ops(&h),
            vec![("set_stream_gain".into(), "1".into(), json!(0.5))]
        );
        assert_eq!(app_volumes(&h), "{}");
        assert_eq!(h.take_timers(), vec![(500, "_persist", 1)]);
        call(&mut h, &mut m, "_persist", json!({"token": 0}));
        assert_eq!(app_volumes(&h), "{}");
        call(&mut h, &mut m, "_persist", json!({"token": 1}));
        assert_eq!(app_volumes(&h), r#"{"firefox":0.5}"#);
        call(
            &mut h,
            &mut m,
            "reset_app_volume",
            json!({"key": "firefox"}),
        );
        let token = h.take_timers().last().unwrap().2;
        call(&mut h, &mut m, "_persist", json!({"token": token}));
        assert_eq!(app_volumes(&h), "{}");
    }

    #[test]
    fn mute_toggles_through_zero_and_back_to_the_last_audible_gain() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":1.5}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        let state = call(&mut h, &mut m, "toggle_app_mute", json!({"key": "firefox"}));
        assert_eq!(
            (
                state["apps"][0]["volume"].as_f64(),
                state["apps"][0]["muted"].as_bool()
            ),
            (Some(0.0), Some(true))
        );
        let state = call(&mut h, &mut m, "toggle_app_mute", json!({"key": "firefox"}));
        assert_eq!(state["apps"][0]["volume"], json!(1.5));
        // A server-side stream mute also counts as muted, and toggling clears it.
        h.fake.set_mute_external("stream", "1", true);
        sync(&mut h, &mut m);
        h.fake.take_calls();
        call(&mut h, &mut m, "toggle_app_mute", json!({"key": "firefox"}));
        assert_eq!(
            ops(&h),
            vec![("set_stream_mute".into(), "1".into(), json!(false))]
        );
    }

    #[test]
    fn hiding_resets_and_then_leaves_the_app_alone() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":0.5}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        let state = call(
            &mut h,
            &mut m,
            "set_app_hidden",
            json!({"key": "firefox", "hidden": true}),
        );
        assert_eq!(
            ops(&h),
            vec![
                ("set_stream_gain".into(), "1".into(), json!(1.0)),
                ("clear_stream_target".into(), "1".into(), json!(null)),
            ]
        );
        assert_eq!(state["apps"], json!([]));
        assert_eq!(
            state["app_list"],
            json!([{"key": "firefox", "name": "firefox", "hidden": true}])
        );
        assert_eq!(app_volumes(&h), r#"{"firefox":0.5}"#);
        h.fake.add_stream(stream(2, "firefox", "builtin"));
        sync(&mut h, &mut m);
        assert!(ops(&h).is_empty());
        call(
            &mut h,
            &mut m,
            "set_app_hidden",
            json!({"key": "firefox", "hidden": false}),
        );
        let mut got = ops(&h);
        got.sort_by(|a, b| a.1.cmp(&b.1));
        assert_eq!(
            got,
            vec![
                ("set_stream_gain".into(), "1".into(), json!(0.5)),
                ("set_stream_gain".into(), "2".into(), json!(0.5)),
            ]
        );
    }

    #[test]
    fn hide_inactive_keeps_playing_or_customized_rows() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"b":0.5}"#)]);
        let mut a = stream(1, "a", "builtin");
        a.corked = true;
        let mut b = stream(2, "b", "builtin");
        b.corked = true;
        h.fake.add_stream(a);
        h.fake.add_stream(b);
        h.fake.add_stream(stream(3, "c", "builtin"));
        sync(&mut h, &mut m);
        let state = call(
            &mut h,
            &mut m,
            "set_option",
            json!({"name": "hide_inactive_apps", "value": true}),
        );
        let keys: Vec<&str> = state["apps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["key"].as_str().unwrap())
            .collect();
        assert_eq!(keys, ["b", "c"]);
        assert_eq!(
            h.get(ID, MIXER_HIDE_INACTIVE),
            Some(SettingValue::Bool(true))
        );
    }

    #[test]
    fn pins_and_moves_are_saved() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        for (i, app) in ["a", "b", "c"].iter().enumerate() {
            h.fake.add_stream(stream(i as u32 + 1, app, "builtin"));
        }
        sync(&mut h, &mut m);
        call(
            &mut h,
            &mut m,
            "set_app_pinned",
            json!({"key": "c", "pinned": true}),
        );
        let state = call(&mut h, &mut m, "move_app", json!({"key": "b", "delta": -1}));
        let keys: Vec<&str> = state["apps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["key"].as_str().unwrap())
            .collect();
        assert_eq!(keys, ["c", "b", "a"]);
        assert_eq!(
            h.get(ID, MIXER_ARRANGEMENT),
            Some(SettingValue::Str(
                r#"{"order":["c","b","a"],"pinned":["c"]}"#.into()
            ))
        );
        let anonymous = Stream {
            props: Default::default(),
            ..stream(9, "x", "builtin")
        };
        h.fake.add_stream(anonymous);
        sync(&mut h, &mut m);
        assert!(block_on(m.invoke(
            &h.ctx(),
            "set_app_pinned",
            json!({"key": "stream:9", "pinned": true})
        ))
        .is_err());
        assert!(block_on(m.invoke(
            &h.ctx(),
            "set_app_volume",
            json!({"key": "gone", "volume": 1.0})
        ))
        .is_err());
    }

    #[test]
    fn headphone_guard_lowers_and_restores_the_speakers() {
        let mut hp = sink("hp", "Ubikit Test Headphones");
        hp.props
            .insert("device.form_factor".into(), "headphone".into());
        let mut spk = sink("spk", "Ubikit Test Speakers");
        spk.level = 0.8;
        let snap = Snapshot {
            sinks: vec![hp.clone(), spk],
            default_sink: Some("hp".into()),
            ..Default::default()
        };
        let (mut h, mut m) = setup(snap, &[]);
        call(
            &mut h,
            &mut m,
            "set_option",
            json!({"name": "lower_volume_on_headphones_disconnect", "value": true}),
        );
        h.fake.take_calls();
        h.fake.remove_sink("hp"); // the fake falls back to the first sink: spk
        sync(&mut h, &mut m);
        assert_eq!(
            ops(&h),
            vec![(
                "set_level".into(),
                "spk".into(),
                json!({"dir": "output", "level": 0.25})
            )]
        );
        h.fake.add_sink(hp);
        h.fake.set_default_external(Direction::Output, "hp");
        sync(&mut h, &mut m);
        assert_eq!(
            ops(&h),
            vec![(
                "set_level".into(),
                "spk".into(),
                json!({"dir": "output", "level": 0.8})
            )]
        );
    }

    #[test]
    fn preferred_microphone_is_applied_and_restored_on_stop() {
        let snap = Snapshot {
            sources: vec![
                source("builtin-mic", "Built-in"),
                source("usb-mic", "USB Mic"),
            ],
            default_source: Some("builtin-mic".into()),
            ..two_outputs()
        };
        let mut h = Harness::new(snap);
        h.set(
            ID,
            MIXER_PREFERRED_INPUT,
            SettingValue::Str("usb-mic".into()),
        );
        let mut m = Mixer::new(h.hub.clone(), h.scheduler(), 1);
        block_on(m.start(&h.ctx())).unwrap();
        assert_eq!(
            ops(&h).last().unwrap(),
            &("set_default".into(), "usb-mic".into(), json!("input"))
        );
        h.fake.remove_source("usb-mic");
        let state = call(&mut h, &mut m, "_audio", audio(resync()));
        assert_eq!(state["input"]["preferred_unavailable"], true);
        assert_eq!(state["input"]["selected"], "usb-mic");
        h.fake.add_source(source("usb-mic", "USB Mic"));
        sync(&mut h, &mut m);
        assert_eq!(
            ops(&h).last().unwrap(),
            &("set_default".into(), "usb-mic".into(), json!("input"))
        );
        block_on(m.stop());
        assert_eq!(
            ops(&h)[..1],
            [("set_default".into(), "builtin-mic".into(), json!("input"))]
        );
    }

    #[test]
    fn input_level_is_locked_while_the_microphone_is_muted() {
        let snap = Snapshot {
            sources: vec![source("mic", "Mic")],
            default_source: Some("mic".into()),
            ..two_outputs()
        };
        let (mut h, mut m) = setup(snap, &[]);
        h.hub.set_mic_muted(true);
        let err =
            block_on(m.invoke(&h.ctx(), "set_input_volume", json!({"volume": 0.5}))).unwrap_err();
        assert_eq!(
            err,
            InvokeError::Failed("The level cannot change while the microphone is muted".into())
        );
        assert_eq!(m.state()["input"]["locked"], json!(true));
        h.hub.set_mic_muted(false);
        call(&mut h, &mut m, "set_input_volume", json!({"volume": 0.5}));
    }

    #[test]
    fn a_lost_connection_shows_reconnecting_and_reapplies_on_return() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":0.5}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        h.fake.drop_connection();
        let state = call(
            &mut h,
            &mut m,
            "_audio",
            audio(Change {
                connection: true,
                ..Change::default()
            }),
        );
        assert_eq!(state["server"], "reconnecting");
        assert_eq!(
            block_on(m.invoke(&h.ctx(), "set_output", json!({"id": "spk"}))),
            Err(InvokeError::Failed(
                "Not connected to the sound server".into()
            ))
        );
        h.fake.set_gain_external(1, 1.0); // the server forgot the gain
        h.fake.restore_connection();
        call(&mut h, &mut m, "_audio", audio(Change::ALL)); // the connection came back
        assert_eq!(
            ops(&h),
            vec![("set_stream_gain".into(), "1".into(), json!(0.5))]
        );
        assert_eq!(m.state()["server"], "connected");
    }

    #[test]
    fn stop_resets_touched_streams_but_shutdown_leaves_them() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":0.5}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        block_on(m.shutdown());
        assert_eq!(ops(&h), vec![("disconnect".into(), "".into(), json!(null))]);
        block_on(m.start(&h.ctx())).unwrap();
        sync(&mut h, &mut m);
        h.fake.take_calls();
        block_on(m.stop());
        assert_eq!(
            ops(&h),
            vec![
                ("set_stream_gain".into(), "1".into(), json!(1.0)),
                ("clear_stream_target".into(), "1".into(), json!(null)),
                ("disconnect".into(), "".into(), json!(null)),
            ]
        );
    }

    #[test]
    fn state_has_every_documented_field() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        let s = call(&mut h, &mut m, "_audio", audio(resync()));
        for key in ["server", "output", "input", "apps", "app_list", "options"] {
            assert!(s.get(key).is_some(), "{key}");
        }
        assert_eq!(
            s["output"]["devices"][0],
            json!({"id": "builtin", "name": "Built-in Audio", "current": true, "headphones": false})
        );
        assert_eq!(s["output"]["current"], "builtin");
        assert_eq!(s["input"]["volume"], json!(null));
        assert_eq!(
            s["apps"][0],
            json!({"key": "firefox", "persistent": true, "name": "firefox", "icon": null, "volume": 1.0,
                   "muted": false, "playing": true, "pinned": false, "output": "", "output_available": true, "streams": 1})
        );
        assert_eq!(
            s["options"],
            json!({"hide_inactive_apps": false, "lower_volume_on_headphones_disconnect": false,
                   "headphones_disconnect_volume_percent": 25})
        );
        let s = call(
            &mut h,
            &mut m,
            "set_option",
            json!({"name": "headphones_disconnect_volume_percent", "value": 33}),
        );
        assert_eq!(s["options"]["headphones_disconnect_volume_percent"], 35);
    }

    #[test]
    fn a_failed_connect_is_a_translated_start_error() {
        let mut h = Harness::new(two_outputs());
        h.fake.fail_next("connect", 1);
        let mut m = Mixer::new(h.hub.clone(), h.scheduler(), 1);
        let err = block_on(m.start(&h.ctx())).unwrap_err();
        assert!(
            err.starts_with("Cannot connect to the sound server: "),
            "{err}"
        );
        h.commit();
    }
}

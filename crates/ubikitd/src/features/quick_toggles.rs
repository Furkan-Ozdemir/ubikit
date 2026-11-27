// SPDX-License-Identifier: GPL-3.0-or-later
//! quick_toggles: empty the Trash, eject every removable disk and show or
//! hide hidden files (Phase 6 spec §8.2, §13.2).
//!
//! Slow work (counting and emptying the Trash, reading the volumes,
//! ejecting) runs on the spawner and reports through `_count`, `_trash`
//! and `_eject`. Each result carries the generation (`gen`, bumped by
//! `start` and `stop`) and `_count` also the job token (bumped when
//! `refresh`, `empty_trash` and `eject_all` start), so a result from
//! before a restart, or a count read before an empty, never applies.

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::{gettext, ngettext};
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::prefs::clean_excluded;
use ubikit_core::monitor::Mono;
use ubikit_core::settings::{get_str_list, DISK_EJECT_EXCLUDED};
use ubikit_core::toggles::{
    eject_candidates, eject_plan, eject_summary, trash_outcome, EjectResult, Outcome, TogglesPrefs,
};

use super::args::{bool_arg, invalid, token_arg};
use super::monitor_disk::{self, eject_message, unreachable_text, UDISKS_RETRY};
use crate::desktop::{Desktop, Post, TrashError, WatchHandle};
use crate::i18n::fill;
use crate::metrics::hub::{current_volumes, MetricsHub};
use crate::metrics::{GlibSpawner, SourceError, Spawner};

pub const ID: &str = "quick_toggles";

/// The Trash row (`trash` in the state).
#[derive(Debug)]
struct TrashRow {
    available: bool,
    /// `None` until a refresh has read it.
    count: Option<u64>,
    busy: bool,
    last: Option<Value>,
}

impl Default for TrashRow {
    fn default() -> Self {
        TrashRow {
            available: true,
            count: None,
            busy: false,
            last: None,
        }
    }
}

/// The Disks row (`eject` in the state).
#[derive(Debug, Default)]
struct EjectRow {
    /// `None` until a refresh has read it.
    candidates: Option<u64>,
    names: Vec<String>,
    busy: bool,
    last: Option<Value>,
}

fn gen_of(args: &Value) -> Option<u64> {
    args.get("gen").and_then(Value::as_u64)
}

/// Hızlı eylemler, spec §8.
pub struct QuickToggles {
    desktop: Rc<Desktop>,
    hub: Rc<MetricsHub>,
    post: Rc<dyn Post>,
    spawner: Rc<dyn Spawner>,
    prefs: TogglesPrefs,
    /// `monitor-disk eject-excluded`, cleaned (D7: the one list).
    excluded: Vec<String>,
    hidden_files: bool,
    /// The GTK 4 `show-hidden` watcher while running.
    watch: Option<WatchHandle>,
    gen: u64,
    token: u64,
    trash: TrashRow,
    eject: EjectRow,
    /// When an eject last found UDisks2 unreachable.
    udisks_down_at: Option<Mono>,
}

impl QuickToggles {
    pub fn new(desktop: Rc<Desktop>, hub: Rc<MetricsHub>, post: Rc<dyn Post>) -> Self {
        QuickToggles {
            desktop,
            hub,
            post,
            spawner: Rc::new(GlibSpawner),
            prefs: TogglesPrefs {
                show_empty_trash: true,
                show_eject_disks: true,
                show_hidden_files: true,
            },
            excluded: Vec::new(),
            hidden_files: false,
            watch: None,
            gen: 0,
            token: 0,
            trash: TrashRow::default(),
            eject: EjectRow::default(),
            udisks_down_at: None,
        }
    }

    /// Unit tests run the jobs from a queue.
    #[cfg(test)]
    pub fn with_spawner(mut self, spawner: Rc<dyn Spawner>) -> Self {
        self.spawner = spawner;
        self
    }

    fn read_prefs(&mut self, ctx: &FeatureCtx<'_>) {
        self.prefs = TogglesPrefs::read(ctx.settings);
        let stored = get_str_list(
            ctx.settings,
            &schema_id(monitor_disk::ID),
            DISK_EJECT_EXCLUDED,
        )
        .unwrap_or_default();
        self.excluded = clean_excluded(&stored);
    }

    fn next_token(&mut self) -> u64 {
        self.token += 1;
        self.token
    }

    fn last(&self, outcome: Outcome) -> Map<String, Value> {
        let mut m = Map::new();
        let outcome = match outcome {
            Outcome::Done => "done",
            Outcome::Failed => "failed",
        };
        m.insert("outcome".into(), json!(outcome));
        m.insert("at".into(), json!(self.desktop.clock.now()));
        m
    }

    /// Counts the Trash and the eject candidates in one job (`_count`).
    fn refresh(&mut self) {
        let (gen, token) = (self.gen, self.next_token());
        let trash = self.desktop.trash.clone();
        let system = self.hub.sources().system.clone();
        let excluded = self.excluded.clone();
        let post = self.post.clone();
        self.spawner.spawn(Box::pin(async move {
            let (available, count) = match trash.item_count().await {
                Ok(n) => (true, Some(n)),
                Err(TrashError::Unavailable) => (false, None),
                Err(TrashError::Failed(e)) => {
                    tracing::warn!("cannot count the Trash: {e}");
                    (true, None)
                }
            };
            let (candidates, names) = match current_volumes(&*system) {
                Some(volumes) => {
                    let c = eject_candidates(&volumes, &excluded);
                    let names: Vec<String> = c.iter().map(|v| v.name.clone()).collect();
                    (Some(c.len()), names)
                }
                None => (None, Vec::new()),
            };
            post.post(
                "_count",
                json!({"gen": gen, "token": token,
                       "trash": {"available": available, "count": count},
                       "eject": {"candidates": candidates, "names": names}}),
            );
        }));
    }

    fn empty_trash(&mut self, args: &Value) -> Result<(), InvokeError> {
        if args.get("confirmed").and_then(Value::as_bool) != Some(true) {
            return Err(invalid("confirmed"));
        }
        if !self.trash.available {
            return Err(InvokeError::Failed(gettext(
                "The Trash isn't available in this session",
            )));
        }
        if self.trash.busy {
            return Ok(());
        }
        self.next_token();
        self.trash.busy = true;
        let (gen, trash, post) = (self.gen, self.desktop.trash.clone(), self.post.clone());
        self.spawner.spawn(Box::pin(async move {
            let args = match trash.empty().await {
                Ok(done) => json!({"gen": gen, "removed": done.removed, "failed": done.failed,
                                   "unavailable": false}),
                Err(TrashError::Unavailable) => {
                    json!({"gen": gen, "removed": 0, "failed": 0, "unavailable": true})
                }
                Err(TrashError::Failed(e)) => {
                    tracing::warn!("cannot empty the Trash: {e}");
                    json!({"gen": gen, "removed": 0, "failed": 0, "unavailable": false,
                           "message": e})
                }
            };
            post.post("_trash", args);
        }));
        Ok(())
    }

    fn trash_done(&mut self, args: &Value) {
        self.trash.busy = false;
        let removed = args["removed"].as_u64().unwrap_or(0) as u32;
        let failed = args["failed"].as_u64().unwrap_or(0) as u32;
        let last = if args["unavailable"].as_bool().unwrap_or(false) {
            self.trash.available = false;
            let mut m = self.last(Outcome::Failed);
            m.insert(
                "message".into(),
                json!(gettext("The Trash isn't available in this session")),
            );
            m
        } else if let Some(message) = args["message"].as_str() {
            let mut m = self.last(Outcome::Failed);
            m.insert("message".into(), json!(message));
            m
        } else {
            let mut m = self.last(trash_outcome(removed, failed));
            m.insert("removed".into(), json!(removed));
            m.insert("failed".into(), json!(failed));
            if failed > 0 {
                let text = ngettext(
                    "{} item in the Trash could not be removed.",
                    "{} items in the Trash could not be removed.",
                    failed,
                );
                m.insert("message".into(), json!(fill(&text, &[&failed.to_string()])));
            }
            m
        };
        self.trash.last = Some(Value::Object(last));
        self.refresh();
    }

    /// UDisks2 was unreachable moments ago: fail at once (Phase 2 §12).
    fn udisks_down(&self) -> Result<(), InvokeError> {
        match self.udisks_down_at {
            Some(at) if self.hub.now().saturating_sub(at) < UDISKS_RETRY => {
                Err(InvokeError::Failed(unreachable_text()))
            }
            _ => Ok(()),
        }
    }

    fn eject_all(&mut self) -> Result<(), InvokeError> {
        // While busy no UDisks failure is pending (`_eject` sets it), so
        // this early return answers as monitor_disk's order would.
        if self.eject.busy {
            return Ok(());
        }
        let volumes = current_volumes(&*self.hub.sources().system).unwrap_or_default();
        let plan = eject_plan(&eject_candidates(&volumes, &self.excluded));
        if plan.is_empty() {
            return Ok(());
        }
        self.udisks_down()?;
        self.next_token();
        self.eject.busy = true;
        let (gen, post) = (self.gen, self.post.clone());
        let disks = self.hub.sources().disks.clone();
        self.spawner.spawn(Box::pin(async move {
            let mut results = Vec::new();
            let mut unreachable = false;
            for target in plan {
                results.push(match disks.eject(&target.device).await {
                    Ok(()) => EjectResult::Ejected,
                    Err(SourceError::NotFound) => EjectResult::Gone,
                    Err(e) => {
                        unreachable |= matches!(e, SourceError::Unavailable(_));
                        EjectResult::Failed(eject_message(&e))
                    }
                });
            }
            let summary = eject_summary(&results);
            post.post(
                "_eject",
                json!({"gen": gen, "ok": summary.ok, "message": summary.message,
                       "unreachable": unreachable}),
            );
        }));
        Ok(())
    }

    fn eject_done(&mut self, args: &Value) {
        self.eject.busy = false;
        self.udisks_down_at = args["unreachable"]
            .as_bool()
            .unwrap_or(false)
            .then(|| self.hub.now());
        let ok = args["ok"].as_bool().unwrap_or(false);
        let mut m = self.last(if ok { Outcome::Done } else { Outcome::Failed });
        if let Some(message) = args["message"].as_str() {
            m.insert("message".into(), json!(message));
        }
        self.eject.last = Some(Value::Object(m));
        self.refresh();
    }

    fn set_hidden_files(&mut self, args: &Value) -> Result<(), InvokeError> {
        let value = bool_arg(args, "value")?;
        self.desktop
            .file_chooser
            .set_show_hidden(value)
            .map_err(|e| {
                InvokeError::Failed(fill(
                    &gettext("Could not change the hidden files setting: {}"),
                    &[&e],
                ))
            })?;
        self.hidden_files = value;
        Ok(())
    }
}

#[async_trait(?Send)]
impl Feature for QuickToggles {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.gen += 1;
        self.read_prefs(ctx);
        let prefs = &self.desktop.file_chooser;
        self.hidden_files = prefs.show_hidden().unwrap_or_else(|e| {
            tracing::warn!("cannot read the hidden files setting: {e}");
            false
        });
        let post = self.post.clone();
        self.watch = Some(prefs.watch(Rc::new(move |value| {
            post.post("_hidden", json!({"value": value}));
        })));
        Ok(())
    }

    async fn stop(&mut self) {
        self.gen += 1;
        self.watch = None;
        self.trash = TrashRow::default();
        self.eject = EjectRow::default();
        self.udisks_down_at = None;
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let current = gen_of(&args) == Some(self.gen);
        match action {
            "refresh" => self.refresh(),
            "empty_trash" => self.empty_trash(&args)?,
            "eject_all" => self.eject_all()?,
            "set_hidden_files" => self.set_hidden_files(&args)?,
            "_count" => {
                if current && token_arg(&args) == Some(self.token) {
                    let (trash, eject) = (&args["trash"], &args["eject"]);
                    self.trash.available = trash["available"].as_bool().unwrap_or(true);
                    self.trash.count = trash["count"].as_u64();
                    self.eject.candidates = eject["candidates"].as_u64();
                    self.eject.names = eject["names"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|n| n.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                }
            }
            "_trash" => {
                if current {
                    self.trash_done(&args);
                }
            }
            "_eject" => {
                if current {
                    self.eject_done(&args);
                }
            }
            "_hidden" => {
                if let Some(value) = args.get("value").and_then(Value::as_bool) {
                    self.hidden_files = value;
                }
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read_prefs(ctx);
    }

    fn state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert(
            "show_empty_trash".into(),
            json!(self.prefs.show_empty_trash),
        );
        m.insert(
            "show_eject_disks".into(),
            json!(self.prefs.show_eject_disks),
        );
        m.insert(
            "show_hidden_files".into(),
            json!(self.prefs.show_hidden_files),
        );
        m.insert("hidden_files".into(), json!(self.hidden_files));
        m.insert(
            "trash".into(),
            json!({"available": self.trash.available, "count": self.trash.count,
                   "busy": self.trash.busy, "last": self.trash.last}),
        );
        m.insert(
            "eject".into(),
            json!({"candidates": self.eject.candidates, "names": self.eject.names,
                   "busy": self.eject.busy, "last": self.eject.last}),
        );
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::fake::FakeDesktop;
    use crate::desktop::{RecordingPost, WallClock};
    use crate::features::test_support::MonitorHarness;
    use futures_executor::block_on;
    use ubikit_core::monitor::{Family, Need};

    const MOUNTS: &str = "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n\
        90 33 8:33 / /media/u/USB rw - vfat /dev/sdc1 rw\n\
        91 33 8:34 / /media/u/USB2 rw - vfat /dev/sdc2 rw\n\
        92 33 8:49 / /media/u/C rw - vfat /dev/sdd1 rw\n";

    fn fixture() -> Value {
        let fs = json!({"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096});
        json!({
            "mountinfo": MOUNTS,
            "statvfs": {"/": fs, "/media/u/USB": fs, "/media/u/USB2": fs, "/media/u/C": fs},
            "block_devices": [
                {"name": "sdb", "dev": "8:16", "removable": false, "usb": false},
                {"name": "sdb2", "dev": "8:18", "parent": "sdb"},
                {"name": "sdc", "dev": "8:32", "usb": true},
                {"name": "sdc1", "dev": "8:33", "parent": "sdc", "label": "USB"},
                {"name": "sdc2", "dev": "8:34", "parent": "sdc", "label": "USB2"},
                {"name": "sdd", "dev": "8:48", "usb": true},
                {"name": "sdd1", "dev": "8:49", "parent": "sdd", "label": "C"}
            ],
            "udisks": {"available": true, "eject_fail": {"/dev/sdd1": "Device is busy"}}
        })
    }

    struct Bench {
        h: MonitorHarness,
        desk: Rc<FakeDesktop>,
        post: Rc<RecordingPost>,
        f: QuickToggles,
    }

    impl Bench {
        fn new() -> Bench {
            let h = MonitorHarness::new(fixture());
            let desk = FakeDesktop::new();
            let post = Rc::new(RecordingPost::default());
            let mut f =
                QuickToggles::new(Rc::new(Desktop::fake(&desk)), h.hub.clone(), post.clone())
                    .with_spawner(h.spawner.clone());
            block_on(f.start(&h.ctx())).unwrap();
            Bench { h, desk, post, f }
        }

        fn call(&mut self, action: &str, args: Value) -> Result<Value, InvokeError> {
            block_on(self.f.invoke(&self.h.ctx(), action, args))
        }

        fn desk(&self, op: Value) {
            self.desk.apply(&op).unwrap();
        }

        /// Runs the queued jobs and delivers what they posted.
        fn deliver(&mut self) {
            self.h.spawner.run();
            for (action, args) in self.post.take() {
                self.call(action, args).unwrap();
            }
        }

        /// Runs the queued jobs and keeps what they posted, undelivered.
        fn run(&self) -> Vec<(&'static str, Value)> {
            self.h.spawner.run();
            self.post.take()
        }

        fn ejects(&self) -> Vec<String> {
            let mut devices: Vec<String> = self
                .h
                .calls("eject")
                .iter()
                .map(|c| c["device"].as_str().unwrap().to_string())
                .collect();
            devices.sort();
            devices
        }
    }

    #[test]
    fn refresh_reads_trash_and_candidates() {
        let mut b = Bench::new();
        b.desk(json!({"op": "desk_trash", "count": 8}));
        let s = b.call("refresh", json!({})).unwrap();
        assert_eq!(s["trash"]["count"], Value::Null);
        assert_eq!(s["eject"]["candidates"], Value::Null);
        b.deliver();
        let s = b.f.state();
        assert_eq!(s["trash"]["count"], 8);
        assert_eq!(s["trash"]["available"], true);
        assert_eq!(s["eject"]["candidates"], 3);
        assert_eq!(s["eject"]["names"], json!(["C", "USB", "USB2"]));
        for key in [
            "show_empty_trash",
            "show_eject_disks",
            "show_hidden_files",
            "hidden_files",
        ] {
            assert!(s.contains_key(key), "{key}");
        }
    }

    #[test]
    fn empty_trash_needs_confirmation() {
        let mut b = Bench::new();
        b.desk(json!({"op": "desk_trash", "count": 2}));
        for args in [json!({}), json!({"confirmed": false})] {
            assert!(matches!(
                b.call("empty_trash", args),
                Err(InvokeError::InvalidArgs(_))
            ));
        }
        b.h.spawner.run();
        assert!(b.desk.calls().is_empty());
    }

    #[test]
    fn partial_failure_is_reported_and_recounted() {
        let mut b = Bench::new();
        b.desk(json!({"op": "desk_trash", "count": 3, "fail": ["item-2"]}));
        let s = b.call("empty_trash", json!({"confirmed": true})).unwrap();
        assert_eq!(s["trash"]["busy"], true);
        b.deliver();
        let s = b.f.state();
        assert_eq!(
            s["trash"]["last"],
            json!({"outcome": "failed", "removed": 2, "failed": 1,
                   "message": "1 item in the Trash could not be removed.", "at": b.desk.now()})
        );
        assert_eq!(s["trash"]["busy"], false);
        let posted = b.run();
        assert!(posted.iter().any(|(a, _)| *a == "_count"), "{posted:?}");
    }

    #[test]
    fn second_empty_while_busy_is_ignored() {
        let mut b = Bench::new();
        b.desk(json!({"op": "desk_trash", "count": 3}));
        b.call("empty_trash", json!({"confirmed": true})).unwrap();
        let s = b.call("empty_trash", json!({"confirmed": true})).unwrap();
        assert_eq!(s["trash"]["busy"], true);
        b.deliver();
        let empties: Vec<Value> = b
            .desk
            .calls()
            .into_iter()
            .filter(|c| c["call"] == "trash_empty")
            .collect();
        assert_eq!(empties.len(), 1);
        assert_eq!(b.f.state()["trash"]["last"]["outcome"], "done");
    }

    #[test]
    fn unavailable_trash_fails_at_once() {
        let mut b = Bench::new();
        b.desk(json!({"op": "desk_trash", "available": false}));
        b.call("refresh", json!({})).unwrap();
        b.deliver();
        assert_eq!(b.f.state()["trash"]["available"], false);
        assert_eq!(
            b.call("empty_trash", json!({"confirmed": true})),
            Err(InvokeError::Failed(
                "The Trash isn't available in this session".into()
            ))
        );
    }

    #[test]
    fn eject_all_once_per_drive_keeps_the_udisks_text() {
        let mut b = Bench::new();
        let s = b.call("eject_all", json!({})).unwrap();
        assert_eq!(s["eject"]["busy"], true);
        b.deliver();
        assert_eq!(b.ejects(), ["/dev/sdc1", "/dev/sdd1"]);
        let s = b.f.state();
        assert_eq!(s["eject"]["busy"], false);
        assert_eq!(s["eject"]["last"]["outcome"], "failed");
        assert_eq!(s["eject"]["last"]["message"], "Device is busy");
        // Works without monitor_disk and plans no disk sampling.
        assert!(!b.h.hub.has_need(Family::Disk, Need::Usage));
    }

    #[test]
    fn eject_all_without_candidates_does_nothing() {
        let mut b = Bench::new();
        b.h.patch(json!({"mountinfo": "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n"}));
        let s = b.call("eject_all", json!({})).unwrap();
        assert_eq!(s["eject"]["busy"], false);
        b.deliver();
        assert!(b.ejects().is_empty());
    }

    #[test]
    fn unreachable_udisks_fails_fast_for_30_s() {
        let mut b = Bench::new();
        b.h.patch(json!({"udisks": {"available": false}}));
        b.call("eject_all", json!({})).unwrap();
        b.deliver();
        assert_eq!(
            b.f.state()["eject"]["last"]["message"],
            "Cannot reach the disk service"
        );
        b.ejects();
        assert_eq!(
            b.call("eject_all", json!({})),
            Err(InvokeError::Failed("Cannot reach the disk service".into()))
        );
        assert!(b.ejects().is_empty());
        b.h.advance(30_000);
        let s = b.call("eject_all", json!({})).unwrap();
        assert_eq!(s["eject"]["busy"], true);
        b.h.spawner.run();
        assert!(!b.ejects().is_empty());
    }

    #[test]
    fn hidden_files_writes_both_and_follows_outside_changes() {
        let mut b = Bench::new();
        assert_eq!(b.f.state()["hidden_files"], false);
        let s = b.call("set_hidden_files", json!({"value": true})).unwrap();
        assert_eq!(s["hidden_files"], true);
        let writes: Vec<Value> = b
            .desk
            .calls()
            .into_iter()
            .filter(|c| c["call"] == "show_hidden_write")
            .collect();
        assert_eq!(writes.len(), 2);
        assert!(writes.iter().all(|w| w["value"] == true));
        b.deliver();
        assert!(matches!(
            b.call("set_hidden_files", json!({})),
            Err(InvokeError::InvalidArgs(_))
        ));
        b.desk(json!({"op": "desk_show_hidden", "value": false}));
        let posted = b.post.take();
        assert_eq!(posted, vec![("_hidden", json!({"value": false}))]);
        for (action, args) in posted {
            b.call(action, args).unwrap();
        }
        assert_eq!(b.f.state()["hidden_files"], false);
    }

    #[test]
    fn hidden_files_write_failure() {
        let mut b = Bench::new();
        b.desk(json!({"op": "desk_show_hidden_fail", "error": "read-only"}));
        assert_eq!(
            b.call("set_hidden_files", json!({"value": true})),
            Err(InvokeError::Failed(
                "Could not change the hidden files setting: read-only".into()
            ))
        );
        assert_eq!(b.f.state()["hidden_files"], false);
    }

    #[test]
    fn stale_count_after_empty_is_ignored() {
        let mut b = Bench::new();
        b.desk(json!({"op": "desk_trash", "count": 3}));
        b.call("refresh", json!({})).unwrap();
        b.call("empty_trash", json!({"confirmed": true})).unwrap();
        let posted = b.run();
        let (stale, trash): (Vec<_>, Vec<_>) =
            posted.into_iter().partition(|(a, _)| *a == "_count");
        assert_eq!(stale.len(), 1);
        assert_eq!(stale[0].1["trash"]["count"], 3);
        for (action, args) in trash {
            b.call(action, args).unwrap();
        }
        for (action, args) in stale {
            b.call(action, args).unwrap();
        }
        assert_ne!(b.f.state()["trash"]["count"], 3);
        b.deliver();
        assert_eq!(b.f.state()["trash"]["count"], 0);
    }

    #[test]
    fn results_after_restart_are_dropped() {
        // Only a refresh before the restart: the token is still current,
        // so the generation alone must drop the old count.
        let mut b = Bench::new();
        b.desk(json!({"op": "desk_trash", "count": 3}));
        b.call("refresh", json!({})).unwrap();
        block_on(b.f.stop());
        block_on(b.f.start(&b.h.ctx())).unwrap();
        b.deliver();
        assert_eq!(b.f.state()["trash"]["count"], Value::Null);
    }

    #[test]
    fn trash_and_eject_results_after_restart_are_dropped() {
        let mut b = Bench::new();
        b.desk(json!({"op": "desk_trash", "count": 3}));
        b.call("empty_trash", json!({"confirmed": true})).unwrap();
        block_on(b.f.stop());
        block_on(b.f.start(&b.h.ctx())).unwrap();
        b.deliver();
        let s = b.f.state();
        assert_eq!(s["trash"]["last"], Value::Null);
        assert_eq!(s["trash"]["busy"], false);

        b.call("eject_all", json!({})).unwrap();
        block_on(b.f.stop());
        block_on(b.f.start(&b.h.ctx())).unwrap();
        b.deliver();
        let s = b.f.state();
        assert_eq!(s["eject"]["last"], Value::Null);
        assert_eq!(s["eject"]["busy"], false);
    }

    #[test]
    fn prefs_and_exclusions_follow_the_settings() {
        use ubikit_core::settings::{SettingValue, QT_SHOW_EJECT_DISKS};
        let mut b = Bench::new();
        assert_eq!(b.f.state()["show_eject_disks"], true);
        b.h.set(ID, QT_SHOW_EJECT_DISKS, SettingValue::Bool(false));
        b.h.set(
            "monitor_disk",
            DISK_EJECT_EXCLUDED,
            SettingValue::StrList(vec![" usb2 ".into()]),
        );
        block_on(b.f.settings_changed(&b.h.ctx()));
        assert_eq!(b.f.state()["show_eject_disks"], false);
        b.call("refresh", json!({})).unwrap();
        b.deliver();
        // USB2 is excluded, so its drive (USB too) stays put.
        assert_eq!(b.f.state()["eject"]["names"], json!(["C"]));
        assert_eq!(b.f.state()["eject"]["candidates"], 1);
        b.call("eject_all", json!({})).unwrap();
        b.deliver();
        assert_eq!(b.ejects(), ["/dev/sdd1"]);
    }
}

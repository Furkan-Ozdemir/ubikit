// SPDX-License-Identifier: GPL-3.0-or-later
//! The desktop app index (spec §6.4): installed desktop apps with their
//! source, names and icons, built on demand from the `AppSource`, cached
//! for 60 s and dropped when an `applications/` directory changes while a
//! feature watches. `kill_process` (app names, restart), `app_updates` and
//! `uninstaller` read it.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use ubikit_core::apps::desktop::DesktopKeys;
use ubikit_core::apps::source::{classify, Source};
use ubikit_core::monitor::Mono;

use crate::desktop::{AppFile, AppSource, WatchHandle};
use crate::metrics::Clock;

/// How long a built index is reused (§6.4).
pub const CACHE_MS: u64 = 60_000;

#[cfg_attr(not(test), allow(dead_code))] // used by Task 16
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// The desktop id, `.desktop` included.
    pub id: String,
    /// The desktop id without `.desktop`.
    pub app_id: String,
    pub path: PathBuf,
    pub name: String,
    pub icon: Option<String>,
    pub source: Source,
    /// Not `NoDisplay`: shown in lists (hidden ones still name leftovers).
    pub listed: bool,
    pub keys: DesktopKeys,
}

pub struct AppIndex {
    me: Weak<AppIndex>,
    source: Rc<dyn AppSource>,
    clock: Rc<dyn Clock>,
    home: PathBuf,
    /// The last list built (`by_app_id` reads it even when stale).
    apps: RefCell<Rc<Vec<App>>>,
    /// When `apps` was built; `None` before the first build and after
    /// `invalidate`.
    loaded_at: Cell<Option<Mono>>,
    /// Bumped by `invalidate`, so a build that started before is not cached.
    gen: Cell<u64>,
    /// A build is running; callers meanwhile wait for its list.
    busy: Cell<bool>,
    waiters: RefCell<Vec<futures_channel::oneshot::Sender<Rc<Vec<App>>>>>,
    /// Live `watch` handles; the source is watched while there is one.
    watchers: Cell<usize>,
    source_watch: RefCell<Option<WatchHandle>>,
}

impl AppIndex {
    pub fn new(source: Rc<dyn AppSource>, clock: Rc<dyn Clock>, home: PathBuf) -> Rc<AppIndex> {
        Rc::new_cyclic(|me| AppIndex {
            me: me.clone(),
            source,
            clock,
            home,
            apps: RefCell::new(Rc::new(Vec::new())),
            loaded_at: Cell::new(None),
            gen: Cell::new(0),
            busy: Cell::new(false),
            waiters: RefCell::new(Vec::new()),
            watchers: Cell::new(0),
            source_watch: RefCell::new(None),
        })
    }

    /// The installed apps: the cached list while it is younger than
    /// `CACHE_MS` and not invalidated, otherwise a fresh scan. A caller that
    /// comes while a scan runs waits for its list; if that scan is dropped
    /// (its job failed), the caller scans itself.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 16
    pub async fn apps(&self) -> Rc<Vec<App>> {
        loop {
            if let Some(apps) = self.fresh() {
                return apps;
            }
            if !self.busy.get() {
                return self.build().await;
            }
            let (tx, rx) = futures_channel::oneshot::channel();
            self.waiters.borrow_mut().push(tx);
            if let Ok(apps) = rx.await {
                return apps;
            }
        }
    }

    /// The app of `app_id` (a trailing `.desktop` is ignored) in the last
    /// list built, without scanning.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 16
    pub fn by_app_id(&self, app_id: &str) -> Option<App> {
        let app_id = app_id.strip_suffix(".desktop").unwrap_or(app_id);
        self.apps
            .borrow()
            .iter()
            .find(|a| a.app_id == app_id)
            .cloned()
    }

    /// Watches the source while the handle lives (a running feature holds
    /// one): a change invalidates the index. Several handles share one
    /// source watch, which ends with the last of them.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 16
    pub fn watch(&self) -> WatchHandle {
        self.watchers.set(self.watchers.get() + 1);
        if self.watchers.get() == 1 {
            let me = self.me.clone();
            let handle = self.source.watch(Rc::new(move || {
                if let Some(me) = me.upgrade() {
                    me.invalidate();
                }
            }));
            *self.source_watch.borrow_mut() = Some(handle);
        }
        let me = self.me.clone();
        WatchHandle::new(move || {
            let Some(me) = me.upgrade() else {
                return;
            };
            me.watchers.set(me.watchers.get().saturating_sub(1));
            if me.watchers.get() == 0 {
                let handle = me.source_watch.borrow_mut().take();
                drop(handle);
            }
        })
    }

    /// The next `apps` scans again.
    #[cfg_attr(not(test), allow(dead_code))] // used by Task 32
    pub fn invalidate(&self) {
        self.gen.set(self.gen.get().wrapping_add(1));
        self.loaded_at.set(None);
    }

    fn fresh(&self) -> Option<Rc<Vec<App>>> {
        let at = self.loaded_at.get()?;
        let age = self.clock.now().saturating_sub(at);
        (age < Duration::from_millis(CACHE_MS)).then(|| self.apps.borrow().clone())
    }

    /// Scans and builds the list. It is cached unless `invalidate` came in
    /// meanwhile (then the next call scans again), and handed to the callers
    /// that waited.
    async fn build(&self) -> Rc<Vec<App>> {
        let busy = Busy::new(self);
        let gen = self.gen.get();
        let files = self.source.scan().await;
        let apps = Rc::new(
            files
                .into_iter()
                .filter(|f| !f.keys.hidden)
                .map(|f| app(f, &self.home))
                .collect::<Vec<_>>(),
        );
        *self.apps.borrow_mut() = apps.clone();
        if self.gen.get() == gen {
            self.loaded_at.set(Some(self.clock.now()));
        }
        let waiters = std::mem::take(&mut *self.waiters.borrow_mut());
        drop(busy);
        for waiter in waiters {
            let _ = waiter.send(apps.clone());
        }
        apps
    }
}

/// Marks a build as running; dropping it (done, or the build's future
/// dropped half-way) clears the mark and lets every waiting caller retry.
struct Busy<'a>(&'a AppIndex);

impl<'a> Busy<'a> {
    fn new(index: &'a AppIndex) -> Busy<'a> {
        index.busy.set(true);
        Busy(index)
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.busy.set(false);
        let waiters = std::mem::take(&mut *self.0.waiters.borrow_mut());
        drop(waiters);
    }
}

fn app(f: AppFile, home: &Path) -> App {
    let source = classify(&f.path, &f.keys, f.owner.as_deref(), home);
    let app_id = f.id.strip_suffix(".desktop").unwrap_or(&f.id).to_string();
    let name = if f.keys.name.is_empty() {
        app_id.clone()
    } else {
        f.keys.name.clone()
    };
    App {
        app_id,
        path: f.path,
        name,
        icon: f.keys.icon.clone(),
        source,
        listed: !f.keys.no_display,
        keys: f.keys,
        id: f.id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::fake::FakeDesktop;
    use crate::metrics::fake::{FakeSnapshot, FakeSystem};
    use futures_executor::block_on;
    use serde_json::json;
    use std::time::Duration;

    fn entry(id: &str, name: &str) -> serde_json::Value {
        json!({
            "id": id,
            "path": format!("/usr/share/applications/{id}"),
            "keys": {"name": name, "exec": null, "try_exec": null, "icon": "app-icon",
                     "no_display": false, "hidden": false, "startup_wm_class": null,
                     "snap_instance": null, "flatpak": null, "ubikit_appimage": null},
            "owner": "pkg",
        })
    }

    fn set(desk: &FakeDesktop, entries: &[serde_json::Value]) {
        desk.apply(&json!({"op": "desk_apps", "entries": entries}))
            .unwrap();
    }

    fn bench() -> (Rc<FakeDesktop>, Rc<FakeSystem>, Rc<AppIndex>) {
        let desk = FakeDesktop::new();
        let clock = FakeSystem::new(FakeSnapshot::default());
        let index = AppIndex::new(desk.clone(), clock.clone(), PathBuf::from("/home/u"));
        (desk, clock, index)
    }

    fn names(apps: &[App]) -> Vec<&str> {
        apps.iter().map(|a| a.name.as_str()).collect()
    }

    #[test]
    fn cache_expires_after_60_s() {
        let (desk, clock, index) = bench();
        set(&desk, &[entry("a.desktop", "A")]);
        assert_eq!(names(&block_on(index.apps())), ["A"]);
        set(&desk, &[entry("b.desktop", "B")]);
        clock.advance(Duration::from_millis(CACHE_MS - 1));
        assert_eq!(names(&block_on(index.apps())), ["A"], "still cached");
        clock.advance(Duration::from_millis(1));
        assert_eq!(names(&block_on(index.apps())), ["B"], "rescanned");
    }

    #[test]
    fn invalidate_reloads() {
        let (desk, _clock, index) = bench();
        set(&desk, &[entry("a.desktop", "A")]);
        assert_eq!(names(&block_on(index.apps())), ["A"]);
        set(&desk, &[entry("b.desktop", "B")]);
        index.invalidate();
        // The last list still answers lookups until the next scan.
        assert!(index.by_app_id("a").is_some());
        assert_eq!(names(&block_on(index.apps())), ["B"]);
        assert!(index.by_app_id("a").is_none());
    }

    #[test]
    fn by_app_id_strips_desktop_suffix() {
        let (desk, _clock, index) = bench();
        set(
            &desk,
            &[entry("org.gnome.TextEditor.desktop", "Text Editor")],
        );
        assert_eq!(
            index.by_app_id("org.gnome.TextEditor"),
            None,
            "nothing scanned yet"
        );
        let apps = block_on(index.apps());
        let app = &apps[0];
        assert_eq!(app.id, "org.gnome.TextEditor.desktop");
        assert_eq!(app.app_id, "org.gnome.TextEditor");
        assert_eq!(app.icon.as_deref(), Some("app-icon"));
        assert_eq!(
            app.source,
            Source::Deb {
                package: "pkg".into()
            }
        );
        assert!(app.listed);
        assert_eq!(index.by_app_id("org.gnome.TextEditor").as_ref(), Some(app));
        assert_eq!(
            index.by_app_id("org.gnome.TextEditor.desktop").as_ref(),
            Some(app)
        );
        assert_eq!(index.by_app_id("org.gnome"), None);
    }

    #[test]
    fn watch_invalidates_until_the_last_handle_drops() {
        let (desk, _clock, index) = bench();
        set(&desk, &[entry("a.desktop", "A")]);
        let first = index.watch();
        let second = index.watch();
        assert_eq!(names(&block_on(index.apps())), ["A"]);
        set(&desk, &[entry("b.desktop", "B")]);
        assert_eq!(
            names(&block_on(index.apps())),
            ["B"],
            "a change invalidates"
        );
        drop(first);
        set(&desk, &[entry("c.desktop", "C")]);
        assert_eq!(
            names(&block_on(index.apps())),
            ["C"],
            "one handle still watches"
        );
        drop(second);
        set(&desk, &[entry("d.desktop", "D")]);
        assert_eq!(names(&block_on(index.apps())), ["C"], "no watch: cached");
    }

    /// A source whose scan waits for `release`, to look at a build that is
    /// still running.
    struct Gated {
        inner: Rc<FakeDesktop>,
        gate: RefCell<Option<futures_channel::oneshot::Receiver<()>>>,
        scans: Cell<usize>,
    }

    #[async_trait::async_trait(?Send)]
    impl AppSource for Gated {
        async fn scan(&self) -> Vec<AppFile> {
            self.scans.set(self.scans.get() + 1);
            let gate = self.gate.borrow_mut().take();
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            self.inner.scan().await
        }

        fn watch(&self, sink: Rc<dyn Fn()>) -> WatchHandle {
            AppSource::watch(&*self.inner, sink)
        }
    }

    #[test]
    fn a_waiting_caller_shares_the_running_build_and_a_dropped_one_clears_busy() {
        use futures_util::FutureExt;
        let desk = FakeDesktop::new();
        set(&desk, &[entry("a.desktop", "A")]);
        let (release, gate) = futures_channel::oneshot::channel();
        let source = Rc::new(Gated {
            inner: desk.clone(),
            gate: RefCell::new(Some(gate)),
            scans: Cell::new(0),
        });
        let clock = FakeSystem::new(FakeSnapshot::default());
        let index = AppIndex::new(source.clone(), clock, PathBuf::from("/home/u"));
        let mut first = Box::pin(index.apps());
        let mut second = Box::pin(index.apps());
        assert!(first.as_mut().now_or_never().is_none(), "the scan waits");
        assert!(
            second.as_mut().now_or_never().is_none(),
            "the second waits for it"
        );
        release.send(()).unwrap();
        assert_eq!(names(&block_on(first)), ["A"]);
        assert_eq!(names(&block_on(second)), ["A"], "the first build's list");
        assert_eq!(source.scans.get(), 1);

        // A build dropped half-way (a failed job) leaves no busy flag: the
        // waiting caller builds again.
        index.invalidate();
        let (_never, gate) = futures_channel::oneshot::channel::<()>();
        *source.gate.borrow_mut() = Some(gate);
        let mut stuck = Box::pin(index.apps());
        let mut waiting = Box::pin(index.apps());
        assert!(stuck.as_mut().now_or_never().is_none());
        assert!(waiting.as_mut().now_or_never().is_none());
        drop(stuck);
        assert_eq!(names(&block_on(waiting)), ["A"]);
        assert_eq!(source.scans.get(), 3);
    }
}

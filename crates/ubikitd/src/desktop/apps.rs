// SPDX-License-Identifier: GPL-3.0-or-later
//! The real desktop app source (spec §6.4, R§10.1): the `.desktop` files of
//! every XDG `applications/` directory and, for those under `/usr`, the
//! dpkg package that owns them.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_trait::async_trait;
use gio::prelude::*;
use ubikit_core::apps::desktop::{exec_program, parse, DesktopKeys};
use ubikit_core::review::BaseDirs;

use super::{AppFile, AppSource, Tool, Tools, WatchHandle};
use crate::features::blocking::{blocking, Blocking, GioBlocking};

/// `$XDG_DATA_DIRS` when it is unset or empty (XDG base dir spec).
const DEFAULT_DATA_DIRS: [&str; 2] = ["/usr/local/share", "/usr/share"];
/// The system Flatpak installation's exports (§6.4: added when present).
const SYSTEM_FLATPAK_EXPORTS: &str = "/var/lib/flatpak/exports/share";
/// Desktop files below this are asked to dpkg.
const DPKG_ROOT: &str = "/usr";
/// A desktop file larger than this is not read (they are a few KiB).
const MAX_DESKTOP_BYTES: u64 = 1 << 20;
/// How deep subdirectories of `applications/` are followed (`wine/Programs/…`).
const MAX_DEPTH: usize = 8;

pub struct XdgAppSource {
    data_home: PathBuf,
    data_dirs: Vec<PathBuf>,
    tools: Rc<dyn Tools>,
    /// Where the directory walk runs (`gio::spawn_blocking`; inline in tests).
    blocking: Rc<dyn Blocking>,
    /// `/usr`; a temporary tree in tests.
    dpkg_root: PathBuf,
}

impl XdgAppSource {
    /// `$XDG_DATA_HOME` and `$XDG_DATA_DIRS` (+ the Flatpak exports
    /// directories that exist).
    pub fn from_env(tools: Rc<dyn Tools>) -> Self {
        let home = glib::home_dir();
        let (data_home, data_dirs) =
            xdg_dirs(&home, &|name| std::env::var_os(name), &|dir| dir.is_dir());
        XdgAppSource {
            data_home,
            data_dirs,
            tools,
            blocking: Rc::new(GioBlocking),
            dpkg_root: PathBuf::from(DPKG_ROOT),
        }
    }

    /// Every `applications/` directory in XDG order, without repeats.
    fn roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        for dir in std::iter::once(&self.data_home).chain(&self.data_dirs) {
            let apps = dir.join("applications");
            if !roots.contains(&apps) {
                roots.push(apps);
            }
        }
        roots
    }

    /// The dpkg owners of `paths` in one batch query; none when the query
    /// fails (only the tool's name is logged: the error may name paths).
    async fn owners(&self, paths: Vec<PathBuf>) -> BTreeMap<PathBuf, String> {
        if paths.is_empty() {
            return BTreeMap::new();
        }
        let tool = Tool::DpkgOwners(paths);
        match self.tools.run(&tool).await {
            Ok(stdout) => dpkg_owners(&stdout),
            Err(_) => {
                tracing::debug!(tool = tool.key(), "app index: owner query failed");
                BTreeMap::new()
            }
        }
    }
}

/// `$XDG_DATA_HOME` (or `~/.local/share`) and `$XDG_DATA_DIRS` (or
/// `/usr/local/share:/usr/share`), relative entries ignored, followed by the
/// user and system Flatpak exports when `exists` and not already listed.
fn xdg_dirs(
    home: &Path,
    var: &dyn Fn(&str) -> Option<OsString>,
    exists: &dyn Fn(&Path) -> bool,
) -> (PathBuf, Vec<PathBuf>) {
    let data_home = BaseDirs::from_env(home, var).data;
    let mut dirs: Vec<PathBuf> = var("XDG_DATA_DIRS")
        .map(|v| {
            std::env::split_paths(&v)
                .filter(|d| d.is_absolute())
                .collect()
        })
        .unwrap_or_default();
    if dirs.is_empty() {
        dirs = DEFAULT_DATA_DIRS.iter().map(PathBuf::from).collect();
    }
    let exports = [
        PathBuf::from(SYSTEM_FLATPAK_EXPORTS),
        data_home.join("flatpak/exports/share"),
    ];
    for dir in exports {
        if !dirs.contains(&dir) && exists(&dir) {
            dirs.push(dir);
        }
    }
    (data_home, dirs)
}

/// `dpkg-query -S` output → the package that owns each path. Empty until
/// Task 21 parses it with `ubikit_core::packages::apt_text::dpkg_owners`
/// (F-4); every `/usr` app is `Unknown` until then.
fn dpkg_owners(_stdout: &str) -> BTreeMap<PathBuf, String> {
    BTreeMap::new()
}

/// One desktop file the walk kept.
struct Found {
    id: String,
    path: PathBuf,
    keys: DesktopKeys,
    /// The absolute path of the Exec program, for files below the dpkg root.
    exec_path: Option<PathBuf>,
}

/// Walks `roots` in order (runs off the main loop): the first file of a
/// desktop id wins, `Hidden=true` ones are dropped (and still hide later
/// files of their id). A panicking walk gives what was found before it.
fn collect(roots: &[PathBuf], dpkg_root: &Path, path_var: Option<OsString>) -> Vec<Found> {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    let walked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        for root in roots {
            walk(root, "", 0, &mut seen, &mut found);
        }
    }));
    if walked.is_err() {
        tracing::error!("app index: the desktop file walk panicked");
    }
    for f in &mut found {
        if f.path.starts_with(dpkg_root) {
            f.exec_path = f
                .keys
                .exec
                .as_deref()
                .and_then(exec_program)
                .and_then(|p| program_path(&p, path_var.as_deref()));
        }
    }
    found
}

/// One `applications/` directory (or a subdirectory of it, whose names
/// join the desktop id with `-`), in name order. Symlinked directories are
/// not followed.
fn walk(
    dir: &Path,
    prefix: &str,
    depth: usize,
    seen: &mut BTreeSet<String>,
    found: &mut Vec<Found>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                walk(&path, &format!("{prefix}{name}-"), depth + 1, seen, found);
            }
            continue;
        }
        if !name.ends_with(".desktop") {
            continue;
        }
        let id = format!("{prefix}{name}");
        if seen.contains(&id) {
            continue;
        }
        let Some(keys) = read_entry(&path) else {
            continue;
        };
        seen.insert(id.clone());
        if !keys.hidden {
            found.push(Found {
                id,
                path,
                keys,
                exec_path: None,
            });
        }
    }
}

/// The application entry of a regular file of at most `MAX_DESKTOP_BYTES`.
fn read_entry(path: &Path) -> Option<DesktopKeys> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_DESKTOP_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    parse(&String::from_utf8_lossy(&bytes))
}

/// An absolute program as is; a bare name looked up on `path_var`.
fn program_path(program: &str, path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let program = Path::new(program);
    if program.is_absolute() {
        return Some(program.to_path_buf());
    }
    if program.components().count() != 1 {
        return None;
    }
    std::env::split_paths(path_var?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|p| p.is_file())
}

/// A change worth a rescan (not the stream of `Changed` while a file is
/// written).
fn relevant(event: gio::FileMonitorEvent) -> bool {
    matches!(
        event,
        gio::FileMonitorEvent::Created
            | gio::FileMonitorEvent::Deleted
            | gio::FileMonitorEvent::ChangesDoneHint
            | gio::FileMonitorEvent::MovedIn
            | gio::FileMonitorEvent::MovedOut
            | gio::FileMonitorEvent::Renamed
            | gio::FileMonitorEvent::Moved
    )
}

#[async_trait(?Send)]
impl AppSource for XdgAppSource {
    async fn scan(&self) -> Vec<AppFile> {
        let roots = self.roots();
        let dpkg_root = self.dpkg_root.clone();
        let path_var = std::env::var_os("PATH");
        let found = blocking(&*self.blocking, move || {
            collect(&roots, &dpkg_root, path_var)
        })
        .await;
        let below: Vec<PathBuf> = found
            .iter()
            .filter(|f| f.path.starts_with(&self.dpkg_root))
            .map(|f| f.path.clone())
            .collect();
        let by_file = self.owners(below).await;
        let programs: BTreeSet<PathBuf> = found
            .iter()
            .filter(|f| f.path.starts_with(&self.dpkg_root) && !by_file.contains_key(&f.path))
            .filter_map(|f| f.exec_path.clone())
            .collect();
        let by_program = self.owners(programs.into_iter().collect()).await;
        tracing::debug!(apps = found.len(), "app index: desktop files scanned");
        found
            .into_iter()
            .map(|f| {
                let owner = by_file
                    .get(&f.path)
                    .or_else(|| f.exec_path.as_ref().and_then(|p| by_program.get(p)))
                    .cloned();
                AppFile {
                    id: f.id,
                    path: f.path,
                    keys: f.keys,
                    owner,
                }
            })
            .collect()
    }

    /// A `gio::FileMonitor` on each `applications/` directory that exists.
    fn watch(&self, sink: Rc<dyn Fn()>) -> WatchHandle {
        let mut monitors = Vec::new();
        for dir in self.roots().into_iter().filter(|d| d.is_dir()) {
            let monitor = match gio::File::for_path(&dir).monitor_directory(
                gio::FileMonitorFlags::WATCH_MOVES,
                None::<&gio::Cancellable>,
            ) {
                Ok(m) => m,
                Err(_) => {
                    tracing::debug!("app index: an applications directory cannot be watched");
                    continue;
                }
            };
            let sink = sink.clone();
            let handler = monitor.connect_changed(move |_, _, _, event| {
                if relevant(event) {
                    sink();
                }
            });
            monitors.push((monitor, handler));
        }
        WatchHandle::new(move || {
            for (monitor, handler) in monitors {
                monitor.disconnect(handler);
                monitor.cancel();
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::app_index::AppIndex;
    use crate::features::blocking::InlineBlocking;
    use crate::metrics::fake::{FakeSnapshot, FakeSystem};
    use futures_executor::block_on;
    use std::cell::RefCell;
    use std::time::{Duration, Instant};
    use ubikit_core::apps::source::Source;

    /// A temporary tree, removed on drop.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Tree {
            let root = std::env::temp_dir().join(format!("ubk-apps-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Tree(root)
        }

        fn path(&self, rel: &str) -> PathBuf {
            self.0.join(rel)
        }

        fn desktop(&self, rel: &str, body: &str) -> PathBuf {
            let path = self.path(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                &path,
                format!("[Desktop Entry]\nType=Application\n{body}\n"),
            )
            .unwrap();
            path
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Records each `DpkgOwners` batch; answers `reply`.
    struct RecordingTools {
        batches: RefCell<Vec<Vec<PathBuf>>>,
        reply: Result<String, String>,
    }

    impl RecordingTools {
        fn new(reply: Result<String, String>) -> Rc<RecordingTools> {
            Rc::new(RecordingTools {
                batches: RefCell::new(Vec::new()),
                reply,
            })
        }
    }

    #[async_trait(?Send)]
    impl Tools for RecordingTools {
        async fn run(&self, tool: &Tool) -> Result<String, String> {
            match tool {
                Tool::DpkgOwners(paths) => self.batches.borrow_mut().push(paths.clone()),
                other => panic!("unexpected tool {}", other.key()),
            }
            self.reply.clone()
        }
    }

    fn source(tree: &Tree, data_dirs: &[&str], tools: Rc<dyn Tools>) -> XdgAppSource {
        XdgAppSource {
            data_home: tree.path("home/.local/share"),
            data_dirs: data_dirs.iter().map(|d| tree.path(d)).collect(),
            tools,
            blocking: Rc::new(InlineBlocking),
            dpkg_root: tree.path("usr"),
        }
    }

    fn quiet() -> Rc<dyn Tools> {
        RecordingTools::new(Ok(String::new()))
    }

    fn ids(files: &[AppFile]) -> Vec<&str> {
        files.iter().map(|f| f.id.as_str()).collect()
    }

    #[test]
    fn first_dir_wins_and_hidden_is_dropped() {
        let t = Tree::new("first");
        let user = t.desktop("home/.local/share/applications/a.desktop", "Name=User A");
        t.desktop("usr/share/applications/a.desktop", "Name=System A");
        // A user file with Hidden=true hides the system file of the same id.
        t.desktop(
            "home/.local/share/applications/b.desktop",
            "Name=B\nHidden=true",
        );
        t.desktop("usr/share/applications/b.desktop", "Name=B");
        t.desktop("usr/share/applications/c.desktop", "Name=C\nHidden=true");
        t.desktop("opt/share/applications/a.desktop", "Name=Third A");
        t.desktop("opt/share/applications/d.desktop", "Name=D");
        // Subdirectories join the desktop id with `-`.
        t.desktop(
            "home/.local/share/applications/wine/Programs/notepad.desktop",
            "Name=Notepad",
        );
        // Not applications, or not desktop files.
        std::fs::write(
            t.path("usr/share/applications/link.desktop"),
            "[Desktop Entry]\nType=Link\nName=L\n",
        )
        .unwrap();
        std::fs::write(t.path("usr/share/applications/mimeinfo.cache"), "x").unwrap();
        let src = source(&t, &["usr/share", "opt/share", "missing/share"], quiet());
        let files = block_on(src.scan());
        assert_eq!(
            ids(&files),
            ["a.desktop", "wine-Programs-notepad.desktop", "d.desktop"]
        );
        assert_eq!(files[0].path, user);
        assert_eq!(files[0].keys.name, "User A");
        assert!(files.iter().all(|f| !f.keys.hidden));
    }

    #[test]
    fn nodisplay_is_indexed_but_not_listed() {
        let t = Tree::new("nodisplay");
        t.desktop("usr/share/applications/shown.desktop", "Name=Shown");
        t.desktop(
            "usr/share/applications/helper.desktop",
            "Name=Helper\nNoDisplay=true",
        );
        let src: Rc<dyn AppSource> = Rc::new(source(&t, &["usr/share"], quiet()));
        let files = block_on(src.scan());
        assert_eq!(ids(&files), ["helper.desktop", "shown.desktop"]);
        assert!(files[0].keys.no_display);
        let clock = FakeSystem::new(FakeSnapshot::default());
        let index = AppIndex::new(src, clock, t.path("home"));
        let apps = block_on(index.apps());
        let listed: Vec<(&str, bool)> = apps.iter().map(|a| (a.id.as_str(), a.listed)).collect();
        assert_eq!(listed, [("helper.desktop", false), ("shown.desktop", true)]);
        assert_eq!(
            index.by_app_id("helper").map(|a| a.name),
            Some("Helper".into())
        );
    }

    #[test]
    fn snap_and_flatpak_exports_classified() {
        let t = Tree::new("stores");
        let home = t.path("home");
        t.desktop(
            "snapd/desktop/applications/firefox_firefox.desktop",
            "Name=Firefox\nX-SnapInstanceName=firefox\nExec=/snap/bin/firefox %u",
        );
        t.desktop(
            "home/.local/share/flatpak/exports/share/applications/org.gimp.GIMP.desktop",
            "Name=GIMP\nX-Flatpak=org.gimp.GIMP\nExec=/usr/bin/flatpak run org.gimp.GIMP",
        );
        t.desktop(
            "home/.local/share/applications/my-tool.desktop",
            "Name=My Tool",
        );
        let env = |name: &str| match name {
            "XDG_DATA_HOME" => Some(OsString::from(t.path("home/.local/share"))),
            "XDG_DATA_DIRS" => Some(OsString::from(t.path("snapd/desktop"))),
            _ => None,
        };
        // Only the tree's own directories: the real system Flatpak exports
        // stay out of the test.
        let (data_home, data_dirs) = xdg_dirs(&home, &env, &|d| d.starts_with(&t.0) && d.is_dir());
        let src = XdgAppSource {
            data_home,
            data_dirs,
            tools: quiet(),
            blocking: Rc::new(InlineBlocking),
            dpkg_root: t.path("usr"),
        };
        let clock = FakeSystem::new(FakeSnapshot::default());
        let index = AppIndex::new(Rc::new(src), clock, home);
        let apps = block_on(index.apps());
        let sources: Vec<(&str, &Source)> =
            apps.iter().map(|a| (a.id.as_str(), &a.source)).collect();
        assert_eq!(
            sources,
            [
                ("my-tool.desktop", &Source::User),
                (
                    "firefox_firefox.desktop",
                    &Source::Snap {
                        name: "firefox".into()
                    }
                ),
                (
                    "org.gimp.GIMP.desktop",
                    &Source::Flatpak {
                        id: "org.gimp.GIMP".into(),
                        installation: "user".into()
                    }
                ),
            ]
        );
    }

    #[test]
    fn xdg_dirs_follow_the_environment() {
        let home = Path::new("/home/u");
        let none = |_: &str| None;
        let (data_home, dirs) = xdg_dirs(home, &none, &|_| false);
        assert_eq!(data_home, Path::new("/home/u/.local/share"));
        assert_eq!(
            dirs,
            [
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share")
            ]
        );
        // Relative and empty entries are ignored; the Flatpak exports are
        // added when they exist and are not listed yet.
        let env = |name: &str| match name {
            "XDG_DATA_HOME" => Some(OsString::from("relative/share")),
            "XDG_DATA_DIRS" => Some(OsString::from(
                "/usr/share/ubuntu::rel:/usr/share:/var/lib/flatpak/exports/share",
            )),
            _ => None,
        };
        let (data_home, dirs) = xdg_dirs(home, &env, &|_| true);
        assert_eq!(data_home, Path::new("/home/u/.local/share"));
        assert_eq!(
            dirs,
            [
                PathBuf::from("/usr/share/ubuntu"),
                PathBuf::from("/usr/share"),
                PathBuf::from("/var/lib/flatpak/exports/share"),
                PathBuf::from("/home/u/.local/share/flatpak/exports/share"),
            ]
        );
        let empty = |name: &str| (name == "XDG_DATA_DIRS").then(OsString::new);
        assert_eq!(xdg_dirs(home, &empty, &|_| false).1.len(), 2);
    }

    #[test]
    fn usr_files_ask_dpkg_in_two_batches() {
        let t = Tree::new("dpkg");
        let bin = t.path("usr/bin/gedit");
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(&bin, "").unwrap();
        let editor = t.desktop(
            "usr/share/applications/org.gnome.gedit.desktop",
            &format!("Name=Text Editor\nExec={} %U", bin.display()),
        );
        let calc = t.desktop(
            "usr/share/applications/calc.desktop",
            "Name=Calc\nExec=no-such-program-ubikit %U",
        );
        t.desktop("home/.local/share/applications/mine.desktop", "Name=Mine");
        let tools = RecordingTools::new(Ok("ignored until Task 21".into()));
        let src = source(&t, &["usr/share"], tools.clone());
        let files = block_on(src.scan());
        assert_eq!(files.len(), 3);
        assert!(files.iter().all(|f| f.owner.is_none()));
        // The first batch: every file below the dpkg root; the second: the
        // Exec programs (absolute, or found on PATH) of those not owned.
        let mut first = vec![calc.clone(), editor.clone()];
        first.sort();
        let batches = tools.batches.borrow().clone();
        assert_eq!(batches.len(), 2, "{batches:?}");
        let mut got = batches[0].clone();
        got.sort();
        assert_eq!(got, first);
        assert_eq!(batches[1], [bin]);

        // Nothing below the dpkg root: no query at all; a failing tool
        // leaves the owners empty.
        let t = Tree::new("dpkg-none");
        t.desktop("home/.local/share/applications/mine.desktop", "Name=Mine");
        let tools = RecordingTools::new(Err("dpkg-query: not found".into()));
        let files = block_on(source(&t, &["usr/share"], tools.clone()).scan());
        assert_eq!(ids(&files), ["mine.desktop"]);
        assert!(tools.batches.borrow().is_empty());
    }

    #[test]
    fn watch_reports_changes_in_existing_applications_dirs() {
        let t = Tree::new("watch");
        std::fs::create_dir_all(t.path("home/.local/share/applications")).unwrap();
        let src = source(&t, &["usr/share"], quiet());
        let main = glib::MainContext::new();
        main.with_thread_default(|| {
            let hits = Rc::new(std::cell::Cell::new(0));
            let h = hits.clone();
            let watch = src.watch(Rc::new(move || h.set(h.get() + 1)));
            t.desktop("home/.local/share/applications/new.desktop", "Name=New");
            let deadline = Instant::now() + Duration::from_secs(5);
            while hits.get() == 0 {
                assert!(Instant::now() < deadline, "no change reported");
                while main.iteration(false) {}
                std::thread::sleep(Duration::from_millis(10));
            }
            drop(watch);
            let seen = hits.get();
            t.desktop("home/.local/share/applications/later.desktop", "Name=Later");
            std::thread::sleep(Duration::from_millis(100));
            while main.iteration(false) {}
            assert_eq!(hits.get(), seen, "a dropped watch reports nothing");
        })
        .unwrap();
    }
}

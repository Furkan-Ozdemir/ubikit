// SPDX-License-Identifier: GPL-3.0-or-later
//! Watches the Downloads folder for new package files (spec §12.2). Events
//! only, no start-up scan; stability is the installer's job.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gio::prelude::*;
use ubikit_core::packages::kind_for_name;

pub struct DownloadsWatch {
    monitor: gio::FileMonitor,
    handler: Option<glib::SignalHandlerId>,
}

fn looks_like_package(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| !n.starts_with('.') && kind_for_name(n).is_some())
}

impl DownloadsWatch {
    /// `sink` gets the path of every package file that appears, is
    /// finished writing, is moved in or renamed into place.
    pub fn start(dir: &Path, sink: Rc<dyn Fn(PathBuf)>) -> Result<DownloadsWatch, String> {
        if !dir.is_dir() {
            return Err(format!("{} is not a folder", dir.display()));
        }
        let monitor = gio::File::for_path(dir)
            .monitor_directory(
                gio::FileMonitorFlags::WATCH_MOVES,
                None::<&gio::Cancellable>,
            )
            .map_err(|e| e.to_string())?;
        let handler = monitor.connect_changed(move |_, file, other, event| {
            let path = match event {
                gio::FileMonitorEvent::Created
                | gio::FileMonitorEvent::ChangesDoneHint
                | gio::FileMonitorEvent::MovedIn => file.path(),
                gio::FileMonitorEvent::Renamed => other.and_then(|o| o.path()),
                _ => None,
            };
            if let Some(path) = path.filter(|p| looks_like_package(p)) {
                sink(path);
            }
        });
        Ok(DownloadsWatch {
            monitor,
            handler: Some(handler),
        })
    }
}

impl Drop for DownloadsWatch {
    fn drop(&mut self) {
        if let Some(id) = self.handler.take() {
            self.monitor.disconnect(id);
        }
        self.monitor.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    #[test]
    fn reports_new_and_renamed_packages_only() {
        let dir = std::env::temp_dir().join(format!("ubikit-downloads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let main = glib::MainContext::new();
        main.with_thread_default(|| {
            let seen = Rc::new(RefCell::new(Vec::<PathBuf>::new()));
            let sink = seen.clone();
            let watch =
                DownloadsWatch::start(&dir, Rc::new(move |p| sink.borrow_mut().push(p))).unwrap();
            std::fs::write(dir.join("a.deb.part"), b"x").unwrap();
            std::fs::rename(dir.join("a.deb.part"), dir.join("a.deb")).unwrap();
            std::fs::write(dir.join("notes.txt"), b"x").unwrap();
            std::fs::write(dir.join(".hidden.deb"), b"x").unwrap();
            std::fs::write(dir.join("Tool.AppImage"), b"x").unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            let want = [dir.join("a.deb"), dir.join("Tool.AppImage")];
            while !want.iter().all(|w| seen.borrow().contains(w)) {
                assert!(Instant::now() < deadline, "saw only {:?}", seen.borrow());
                while main.iteration(false) {}
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(
                seen.borrow().iter().all(|p| want.contains(p)),
                "{:?}",
                seen.borrow()
            );
            drop(watch);
        })
        .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let main = glib::MainContext::new();
        main.with_thread_default(|| {
            assert!(
                DownloadsWatch::start(Path::new("/nonexistent/ubikit"), Rc::new(|_| {})).is_err()
            );
        })
        .unwrap();
    }
}

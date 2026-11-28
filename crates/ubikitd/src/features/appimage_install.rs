// SPDX-License-Identifier: GPL-3.0-or-later
//! AppImages into ~/Applications with a desktop entry (spec §12.5, D23).
//! The AppImage is read with unsquashfs and never run, except for the
//! `--appimage-extract` fallback: only when unsquashfs is not installed, and
//! only after the user confirmed the install.

use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use gettextrs::gettext;
use gio::prelude::*;
use serde_json::{json, Value};
use ubikit_core::packages::appimage::{
    self, appimage_type, desktop_icon_name, root_desktop_file, root_listing_is_electron,
    squashfs_offset, DesktopRewrite,
};

use crate::desktop::EnvProbe;
use crate::i18n::fill;

const TOOL_TIMEOUT: Duration = Duration::from_secs(5);
/// `--appimage-extract` runs the AppImage's runtime; it gets 30 s (§12.5).
const EXTRACT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_DESKTOP_BYTES: u64 = 64 << 10;

#[derive(Debug)]
pub struct AppImageResult {
    pub target: PathBuf,
    pub desktop_file: PathBuf,
    pub icon_found: bool,
}

pub struct ToolOutput {
    pub success: bool,
    pub stdout: String,
}

/// Why a tool gave no output. Only `NotFound` means "not installed".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolError {
    /// The program does not exist (named one not on `PATH`, or no such path).
    NotFound(String),
    /// It overran its time and was killed.
    TimedOut,
    /// It could not start or its output could not be read.
    Failed(String),
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::NotFound(program) => {
                f.write_str(&fill(&gettext("{} is not installed."), &[program]))
            }
            ToolError::TimedOut => f.write_str(&gettext("The tool did not finish in time.")),
            ToolError::Failed(message) => f.write_str(message),
        }
    }
}

fn missing(program: &OsStr) -> bool {
    let path = Path::new(program);
    if path.components().count() > 1 {
        !path.exists()
    } else {
        glib::find_program_in_path(path).is_none()
    }
}

/// Runs a tool without a shell. `Err` when it is missing, cannot start or
/// overran `timeout` (then it is killed); `Ok` with its exit status otherwise.
pub async fn run_tool(
    argv: &[&OsStr],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<ToolOutput, ToolError> {
    let program = argv
        .first()
        .ok_or_else(|| ToolError::Failed("no program".into()))?;
    if missing(program) {
        return Err(ToolError::NotFound(program.to_string_lossy().into_owned()));
    }
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    launcher.setenv("LC_ALL", "C", true);
    if let Some(cwd) = cwd {
        launcher.set_cwd(cwd);
    }
    let process = launcher
        .spawn(argv)
        .map_err(|e| ToolError::Failed(e.to_string()))?;
    match glib::future_with_timeout(timeout, process.communicate_utf8_future(None)).await {
        Ok(Ok((stdout, _))) => Ok(ToolOutput {
            success: process.is_successful(),
            stdout: stdout.map(|s| s.to_string()).unwrap_or_default(),
        }),
        Ok(Err(e)) => Err(ToolError::Failed(e.to_string())),
        Err(_) => {
            process.force_exit();
            Err(ToolError::TimedOut)
        }
    }
}

/// `Name=` of `[Desktop Entry]`.
pub fn entry_name(text: &str) -> Option<String> {
    let mut in_entry = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
        } else if in_entry {
            if let Some(name) = line.strip_prefix("Name=") {
                return Some(name.trim().to_string()).filter(|n| !n.is_empty());
            }
        }
    }
    None
}

fn read_head(path: &Path) -> Result<Vec<u8>, String> {
    let mut head = Vec::with_capacity(4096);
    std::fs::File::open(path)
        .and_then(|f| f.take(4096).read_to_end(&mut head))
        .map_err(|e| e.to_string())?;
    Ok(head)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// "Tool-1.2.AppImage" → "Tool-1.2".
fn stem_of(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.strip_suffix(".appimage") {
        Some(stem) => name[..stem.len()].to_string(),
        None => name.to_string(),
    }
}

/// A private scratch folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        let dir =
            std::env::temp_dir().join(format!("ubikit-appimage-{}", glib::uuid_string_random()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| e.to_string())?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

/// The unsquashfs to run (tests swap in stand-ins).
struct Unsquash<'a> {
    program: &'a OsStr,
    timeout: Duration,
}

impl Unsquash<'static> {
    fn system() -> Unsquash<'static> {
        Unsquash {
            program: OsStr::new("unsquashfs"),
            timeout: TOOL_TIMEOUT,
        }
    }
}

async fn list(image: &Path, offset: u64, tool: &Unsquash<'_>) -> Result<ToolOutput, ToolError> {
    let offset = offset.to_string();
    run_tool(
        &[
            tool.program,
            os("-o"),
            os(&offset),
            os("-l"),
            image.as_os_str(),
        ],
        None,
        tool.timeout,
    )
    .await
}

/// Extracts `members` into `<dir>/root`; missing members are ignored.
async fn extract(
    image: &Path,
    offset: u64,
    dir: &Path,
    members: &[&str],
    tool: &Unsquash<'_>,
) -> Result<PathBuf, ToolError> {
    let offset = offset.to_string();
    let out = dir.join("root");
    let mut argv = vec![
        tool.program,
        os("-o"),
        os(&offset),
        os("-d"),
        out.as_os_str(),
        os("-f"),
        image.as_os_str(),
    ];
    argv.extend(members.iter().map(|m| os(m)));
    run_tool(&argv, None, tool.timeout).await?;
    Ok(out)
}

fn read_small(path: &Path) -> Option<String> {
    // Not `metadata`: a link inside the image must not reach outside it.
    let meta = std::fs::symlink_metadata(path).ok()?;
    (meta.is_file() && meta.len() <= MAX_DESKTOP_BYTES)
        .then(|| std::fs::read_to_string(path).ok())
        .flatten()
}

pub async fn inspect_appimage_in(
    path: &Path,
    env: &dyn EnvProbe,
    home: &Path,
) -> Result<Value, String> {
    let head = read_head(path)?;
    let kind = appimage_type(&head).ok_or_else(|| gettext("This file is not an AppImage."))?;
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    let name_of_file = file_name(path);
    let target = home.join("Applications").join(&name_of_file);
    let exists = target.exists();
    let mut name = stem_of(&name_of_file);
    let mut electron = Value::Null;
    if kind == 2 && env.unsquashfs() {
        if let Ok(offset) = squashfs_offset(&head) {
            let tool = Unsquash::system();
            if let Ok(listing) = list(path, offset, &tool).await.map(|o| o.stdout) {
                electron = json!(root_listing_is_electron(&listing));
                if let Some(desktop) = root_desktop_file(&listing) {
                    let scratch = Scratch::new()?;
                    if let Ok(root) = extract(path, offset, &scratch.0, &[&desktop], &tool).await {
                        if let Some(found) = read_small(&root.join(&desktop))
                            .as_deref()
                            .and_then(entry_name)
                        {
                            name = found;
                        }
                    }
                }
            }
        }
    }
    let reason = exists.then(|| {
        fill(
            &gettext("{} is already in ~/Applications."),
            &[&name_of_file],
        )
    });
    Ok(json!({
        "kind": "appimage",
        "type": kind,
        "size": size,
        "name": name,
        "target": target,
        "exists": exists,
        "electron": electron,
        "fuse2": env.fuse2(),
        "userns_restricted": env.userns_restricted(),
        "installable": !exists,
        "reason": reason,
    }))
}

/// The icon to keep: `<Icon>.png`, `<Icon>.svg`, then `.DirIcon`, never
/// following a link out of `root`.
fn pick_icon(root: &Path, icon: Option<&str>) -> Option<PathBuf> {
    let base = root.canonicalize().ok()?;
    let mut candidates = Vec::new();
    if let Some(icon) = icon {
        candidates.push(root.join(format!("{icon}.png")));
        candidates.push(root.join(format!("{icon}.svg")));
    }
    candidates.push(root.join(".DirIcon"));
    candidates.into_iter().find(|c| {
        c.canonicalize()
            .is_ok_and(|real| real.starts_with(&base) && real.is_file())
    })
}

fn icon_ext(path: &Path) -> &'static str {
    let mut head = [0u8; 512];
    let n = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    let head = &head[..n];
    if head.starts_with(b"\x89PNG") {
        "png"
    } else if head.windows(4).any(|w| w == b"<svg") {
        "svg"
    } else {
        "png"
    }
}

/// The embedded desktop entry and icon, read with unsquashfs. Only when
/// unsquashfs is not installed and the user confirmed the install does the
/// AppImage's own `--appimage-extract` run, in a scratch folder (D23). Any
/// other unsquashfs failure (timeout, unreadable output, non-zero exit)
/// gives the generic entry and never runs the AppImage.
async fn integration(
    image: &Path,
    head: &[u8],
    scratch: &Path,
    tool: &Unsquash<'_>,
    user_confirmed: bool,
) -> (Option<String>, Option<PathBuf>) {
    let Ok(offset) = squashfs_offset(head) else {
        return (None, None);
    };
    match list(image, offset, tool).await {
        Ok(listing) if listing.success => {
            let Some(desktop) = root_desktop_file(&listing.stdout) else {
                return (None, None);
            };
            let Ok(root) = extract(image, offset, scratch, &[&desktop, ".DirIcon"], tool).await
            else {
                return (None, None);
            };
            let text = read_small(&root.join(&desktop));
            let icon = text.as_deref().and_then(desktop_icon_name);
            if let Some(icon) = icon.as_deref() {
                let png = format!("{icon}.png");
                let svg = format!("{icon}.svg");
                let _ = extract(image, offset, scratch, &[&png, &svg], tool).await;
            }
            let found = pick_icon(&root, icon.as_deref());
            (text, found)
        }
        Ok(_) => (None, None),
        Err(ToolError::NotFound(_)) if user_confirmed => extract_by_running(image, scratch).await,
        Err(e) => {
            tracing::warn!("cannot read the AppImage with unsquashfs: {e}");
            (None, None)
        }
    }
}

/// The §12.5 fallback: the AppImage extracts its own entry and icon.
async fn extract_by_running(image: &Path, scratch: &Path) -> (Option<String>, Option<PathBuf>) {
    for pattern in ["*.desktop", ".DirIcon"] {
        let _ = run_tool(
            &[image.as_os_str(), os("--appimage-extract"), os(pattern)],
            Some(scratch),
            EXTRACT_TIMEOUT,
        )
        .await;
    }
    let root = scratch.join("squashfs-root");
    let desktop = std::fs::read_dir(&root).ok().and_then(|entries| {
        entries
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "desktop"))
    });
    let text = desktop.as_deref().and_then(read_small);
    let icon = text.as_deref().and_then(desktop_icon_name);
    let found = pick_icon(&root, icon.as_deref());
    (text, found)
}

async fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            let (copy, _progress) = gio::File::for_path(from).copy_future(
                &gio::File::for_path(to),
                gio::FileCopyFlags::NONE,
                glib::Priority::DEFAULT,
            );
            copy.await.map_err(|e| e.to_string())?;
            std::fs::remove_file(from).map_err(|e| e.to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

fn ensure_dirs(path: &Path) -> Result<(), String> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(path)
        .map_err(|e| e.to_string())
}

/// The file a user confirmed: the same inode, size and modification time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: i64,
    mtime_nsec: i64,
}

impl FileStamp {
    pub fn of(path: &Path) -> Option<FileStamp> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path).ok()?;
        Some(FileStamp {
            dev: m.dev(),
            ino: m.ino(),
            size: m.size(),
            mtime: m.mtime(),
            mtime_nsec: m.mtime_nsec(),
        })
    }
}

pub fn changed_message() -> String {
    gettext("The file changed after it was checked. Open it again to confirm.")
}

/// Moves the AppImage into `~/Applications` and writes its desktop entry.
/// `confirmed`: the file as the user saw it in the confirmation window. A
/// different file is refused, and only the confirmed file, still the same
/// after the move, may run its own `--appimage-extract`.
pub async fn install_appimage(
    path: &Path,
    home: &Path,
    confirmed: Option<FileStamp>,
) -> Result<AppImageResult, String> {
    // The desktop entry and the result carry the name as text; a lossy
    // conversion would point them at a file that does not exist.
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string)
        .ok_or_else(|| {
            gettext("The file name is not valid UTF-8. Rename the file and try again.")
        })?;
    if confirmed.is_some() && FileStamp::of(path) != confirmed {
        return Err(changed_message());
    }
    let head = read_head(path)?;
    let kind = appimage_type(&head).ok_or_else(|| gettext("This file is not an AppImage."))?;
    let apps = home.join("Applications");
    ensure_dirs(&apps)?;
    let target = apps.join(&name);
    if target.exists() {
        return Err(fill(&gettext("{} is already in ~/Applications."), &[&name]));
    }
    move_file(path, &target).await?;
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| e.to_string())?;

    // A rename keeps the inode; a copy across file systems does not, and
    // then the image is not run.
    let still_confirmed = confirmed.is_some() && FileStamp::of(&target) == confirmed;
    let scratch = Scratch::new()?;
    let (desktop, icon_src) = if kind == 2 {
        integration(
            &target,
            &head,
            &scratch.0,
            &Unsquash::system(),
            still_confirmed,
        )
        .await
    } else {
        (None, None)
    };
    let stem = stem_of(&name);
    let entries = home.join(".local/share/applications");
    ensure_dirs(&entries)?;
    let slug = appimage::slug(&stem, &|s| {
        entries
            .join(format!("ubikit-appimage-{s}.desktop"))
            .exists()
    });
    let icon_path = match icon_src {
        Some(src) => {
            let icons = home.join(".local/share/icons/ubikit-appimage");
            ensure_dirs(&icons)?;
            let dst = icons.join(format!("{slug}.{}", icon_ext(&src)));
            std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
            Some(dst)
        }
        None => None,
    };
    let text = appimage::rewrite_desktop(
        desktop.as_deref(),
        &stem,
        &DesktopRewrite {
            exec_path: target.clone(),
            icon_path: icon_path.clone(),
        },
    );
    let desktop_file = entries.join(format!("ubikit-appimage-{slug}.desktop"));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&desktop_file)
        .map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut file, text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(AppImageResult {
        target,
        desktop_file,
        icon_found: icon_path.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    struct Env {
        unsquashfs: bool,
    }

    impl EnvProbe for Env {
        fn packagekit(&self) -> bool {
            false
        }
        fn unsquashfs(&self) -> bool {
            self.unsquashfs
        }
        fn fuse2(&self) -> bool {
            false
        }
        fn userns_restricted(&self) -> bool {
            true
        }
        fn python_nautilus(&self) -> bool {
            false
        }
        fn system_monitor(&self) -> bool {
            false
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ubikit-appimage-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Builds the synthetic AppImage with the Task 18 script; `None` = skipped (exit 77).
    pub fn fixture(dir: &Path, electron: bool) -> Option<PathBuf> {
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/packages/make-test-appimage.sh");
        let mut cmd = Command::new("bash");
        cmd.arg(script).arg(dir);
        if electron {
            cmd.arg("--electron");
        }
        let status = cmd.stdout(std::process::Stdio::null()).status().unwrap();
        if status.code() == Some(77) {
            eprintln!("skipped: mksquashfs not found");
            return None;
        }
        assert!(status.success());
        Some(dir.join("Test.AppImage"))
    }

    #[test]
    fn inspection_reads_the_embedded_entry_without_running_it() {
        let root = temp("inspect");
        let Some(image) = fixture(&root.join("dl"), false) else {
            return;
        };
        let home = root.join("home");
        let main = glib::MainContext::new();
        let info = main
            .block_on(inspect_appimage_in(
                &image,
                &Env { unsquashfs: true },
                &home,
            ))
            .unwrap();
        assert_eq!(info["kind"], "appimage");
        assert_eq!(info["type"], 2);
        assert_eq!(info["name"], "Ubikit Test");
        assert_eq!(info["electron"], false);
        assert_eq!(info["exists"], false);
        assert_eq!(info["installable"], true);
        assert_eq!(info["fuse2"], false);
        assert_eq!(info["userns_restricted"], true);
        assert_eq!(
            info["target"],
            home.join("Applications/Test.AppImage").to_str().unwrap()
        );
        let without = main
            .block_on(inspect_appimage_in(
                &image,
                &Env { unsquashfs: false },
                &home,
            ))
            .unwrap();
        assert_eq!(without["name"], "Test");
        assert_eq!(without["electron"], Value::Null);
        let not_one = root.join("x.AppImage");
        std::fs::write(&not_one, b"PK\x03\x04").unwrap();
        assert!(main
            .block_on(inspect_appimage_in(
                &not_one,
                &Env { unsquashfs: true },
                &home
            ))
            .is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn electron_apps_are_recognised() {
        let root = temp("electron");
        let Some(image) = fixture(&root.join("dl"), true) else {
            return;
        };
        let info = glib::MainContext::new()
            .block_on(inspect_appimage_in(
                &image,
                &Env { unsquashfs: true },
                &root.join("home"),
            ))
            .unwrap();
        assert_eq!(info["electron"], true);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn install_moves_the_file_and_writes_an_absolute_entry() {
        let root = temp("install");
        let Some(image) = fixture(&root.join("dl"), false) else {
            return;
        };
        let home = root.join("home");
        let main = glib::MainContext::new();
        let r = main
            .block_on(install_appimage(&image, &home, FileStamp::of(&image)))
            .unwrap();
        let target = home.join("Applications/Test.AppImage");
        assert_eq!(r.target, target);
        assert!(!image.exists());
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(
            r.desktop_file,
            home.join(".local/share/applications/ubikit-appimage-test.desktop")
        );
        assert!(r.icon_found);
        let icon = home.join(".local/share/icons/ubikit-appimage/test.png");
        assert!(icon.is_file());
        let text = std::fs::read_to_string(&r.desktop_file).unwrap();
        assert!(
            text.contains(&format!("Exec=\"{}\" %U\n", target.display())),
            "{text}"
        );
        assert!(
            text.contains(&format!("Icon={}\n", icon.display())),
            "{text}"
        );
        assert!(text.contains("Name=Ubikit Test\n"));
        assert!(text.contains("Name[tr]=Ubikit Deneme\n"));
        assert!(text.contains(&format!("Exec=\"{}\" --second\n", target.display())));
        assert!(!text.contains("X-AppImage-Version"));
        assert_eq!(entry_name(&text).as_deref(), Some("Ubikit Test"));
        assert_eq!(
            std::fs::metadata(&r.desktop_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );
        // The same name again is refused, and nothing is overwritten.
        let again = fixture(&root.join("dl2"), false).unwrap();
        let err = main
            .block_on(install_appimage(&again, &home, None))
            .unwrap_err();
        assert_eq!(err, "Test.AppImage is already in ~/Applications.");
        assert!(again.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn tools_report_status_and_time_out() {
        let main = glib::MainContext::new();
        let ok = main
            .block_on(run_tool(
                &[OsStr::new("printf"), OsStr::new("hi")],
                None,
                Duration::from_secs(5),
            ))
            .unwrap();
        assert!(ok.success);
        assert_eq!(ok.stdout, "hi");
        let failed = main
            .block_on(run_tool(
                &[OsStr::new("false")],
                None,
                Duration::from_secs(5),
            ))
            .unwrap();
        assert!(!failed.success);
        assert!(main
            .block_on(run_tool(
                &[OsStr::new("sleep"), OsStr::new("5")],
                None,
                Duration::from_millis(200)
            ))
            .is_err());
        assert!(main
            .block_on(run_tool(
                &[OsStr::new("/nonexistent/tool")],
                None,
                Duration::from_secs(1)
            ))
            .is_err());
    }

    #[test]
    fn tool_errors_are_told_apart() {
        let root = temp("tool-errors");
        let main = glib::MainContext::new();
        let run = |argv: &[&OsStr], timeout| main.block_on(run_tool(argv, None, timeout));
        assert!(matches!(
            run(&[OsStr::new("/nonexistent/tool")], Duration::from_secs(1)),
            Err(ToolError::NotFound(_))
        ));
        assert!(matches!(
            run(&[OsStr::new("ubikit-no-such-tool")], Duration::from_secs(1)),
            Err(ToolError::NotFound(_))
        ));
        assert_eq!(
            run(
                &[OsStr::new("sleep"), OsStr::new("5")],
                Duration::from_millis(200)
            )
            .err(),
            Some(ToolError::TimedOut)
        );
        // There but not runnable: an error, not "missing".
        let plain = root.join("not-executable");
        std::fs::write(&plain, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            run(&[plain.as_os_str()], Duration::from_secs(1)),
            Err(ToolError::Failed(_))
        ));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// An executable script, never an AppImage.
    fn script(path: &Path, body: &str) -> PathBuf {
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_path_buf()
    }

    #[test]
    fn the_extract_fallback_runs_only_without_unsquashfs_and_after_confirmation() {
        let root = temp("fallback");
        let Some(image) = fixture(&root.join("dl"), false) else {
            return;
        };
        let head = read_head(&image).unwrap();
        // Stands in for the AppImage: it only records that it was run.
        let marker = root.join("ran");
        let runner = script(
            &root.join("runner"),
            &format!("echo \"$@\" >> '{}'", marker.display()),
        );
        let slow = script(&root.join("slow-unsquashfs"), "exec sleep 5");
        let failing = script(&root.join("failing-unsquashfs"), "exit 1");
        let broken = root.join("broken-unsquashfs");
        std::fs::write(&broken, "#!/bin/sh\n").unwrap();
        let missing = root.join("missing-unsquashfs");
        let main = glib::MainContext::new();
        let attempt = |program: &Path, confirmed: bool| {
            let scratch = Scratch::new().unwrap();
            let tool = Unsquash {
                program: program.as_os_str(),
                timeout: Duration::from_millis(300),
            };
            main.block_on(integration(&runner, &head, &scratch.0, &tool, confirmed))
        };
        for (program, confirmed) in [
            (&missing, false),
            (&slow, true),
            (&failing, true),
            (&broken, true),
        ] {
            assert_eq!(attempt(program, confirmed), (None, None), "{program:?}");
            assert!(!marker.exists(), "ran the image for {program:?}");
        }
        assert_eq!(attempt(&missing, true), (None, None));
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap(),
            "--appimage-extract *.desktop\n--appimage-extract .DirIcon\n"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn names_that_are_not_utf8_are_refused() {
        use std::os::unix::ffi::OsStrExt;
        let root = temp("utf8");
        let Some(image) = fixture(&root.join("dl"), false) else {
            return;
        };
        let odd = root.join("dl").join(OsStr::from_bytes(b"T\xffst.AppImage"));
        std::fs::rename(&image, &odd).unwrap();
        let home = root.join("home");
        let err = glib::MainContext::new()
            .block_on(install_appimage(&odd, &home, None))
            .unwrap_err();
        assert_eq!(
            err,
            "The file name is not valid UTF-8. Rename the file and try again."
        );
        assert!(odd.exists());
        assert!(!home.join("Applications").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_file_changed_since_the_check_is_refused_before_it_moves() {
        let root = temp("changed");
        let Some(image) = fixture(&root.join("dl"), false) else {
            return;
        };
        let checked = FileStamp::of(&image).unwrap();
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&image)
                .unwrap();
            f.write_all(b"x").unwrap();
        }
        let home = root.join("home");
        let err = glib::MainContext::new()
            .block_on(install_appimage(&image, &home, Some(checked)))
            .unwrap_err();
        assert_eq!(
            err,
            "The file changed after it was checked. Open it again to confirm."
        );
        assert!(image.exists());
        assert!(!home.join("Applications").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

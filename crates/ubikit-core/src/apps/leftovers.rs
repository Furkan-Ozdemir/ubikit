// SPDX-License-Identifier: GPL-3.0-or-later
//! Leftover matching (spec §11.3–11.4, D37, D38, R§3.2): an entry name is
//! an exact match (pre-checked), a related one (unchecked) or none.
//! Shared vectors: tests/vectors/leftover-match.json.

use std::path::{Component, Path, PathBuf};

use crate::review::Critical;

/// Tokens too common to tie an entry to an app (§11.4, verbatim).
pub const GENERIC_TOKENS: &[&str] = &[
    "gnome", "org", "com", "io", "net", "github", "gitlab", "desktop", "app", "apps", "linux",
    "ubuntu", "snap", "flatpak", "config", "data", "cache", "share", "local", "state", "user",
    "files", "settings", "client", "editor", "viewer", "player", "tools", "manager", "browser",
    "electron", "mozilla",
];

/// Entries GNOME and the session share across apps (D38): never offered
/// as a leftover, not even unchecked, whatever the app. Matched by the
/// exact child name (ASCII case-insensitive) under any leftover root,
/// `~/.config`, `~/.local/share`, `~/.local/state`, `~/.cache` and their
/// `$XDG_*_HOME` forms alike.
pub const NEVER: &[&str] = &[
    "applications",
    "autostart",
    "backgrounds",
    "dbus-1",
    "dconf",
    "desktop-directories",
    "enchant",
    "environment.d",
    "evolution",
    "flatpak",
    "fontconfig",
    "fonts",
    "glib-2.0",
    "gnome-background-properties",
    "gnome-initial-setup-done",
    "gnome-session",
    "gnome-settings-daemon",
    "gnome-shell",
    "goa-1.0",
    "gstreamer-1.0",
    "gtk-2.0",
    "gtk-3.0",
    "gtk-4.0",
    "gvfs-metadata",
    "help",
    "ibus",
    "icons",
    "keyrings",
    "menus",
    "mesa_shader_cache",
    "mesa_shader_cache_db",
    "mime",
    "mimeapps.list",
    "monitors.xml",
    "pipewire",
    "pulse",
    "recently-used.xbel",
    "sounds",
    "systemd",
    "themes",
    "thumbnails",
    "tracker3",
    "ubikit",
    "Trash",
    "user-dirs.dirs",
    "user-dirs.locale",
    "vulkan",
    "webkitgtk",
    "wireplumber",
    "xdg-desktop-portal",
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppIdentity {
    pub app_id: Option<String>,
    pub desktop_stem: String,
    pub package: Option<String>,
    pub snap: Option<String>,
    pub flatpak: Option<String>,
    pub exec_base: Option<String>,
    pub wm_class: Option<String>,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Candidates {
    exact: Vec<String>,
    tokens: Vec<String>,
    /// The wider set an *other* installed app claims with (N1): `exact`
    /// plus the Exec base name, `StartupWMClass`, the normalized `Name` and
    /// its words, so `~/.config/libreoffice` (Exec of Writer and Calc)
    /// stays hidden while one of them is still installed.
    claims: Vec<String>,
}

/// Names shorter than this are never a related token (§11.4).
const MIN_TOKEN: usize = 4;

/// Extensions dropped before comparing (`foo.conf` ~ `foo`); a free
/// "last dot" rule would turn `org.gnome.TextEditor.Devel` into the app id.
const EXTENSIONS: &[&str] = &[
    "desktop", "conf", "cfg", "ini", "json", "toml", "yaml", "yml", "xml", "log", "db", "sqlite",
    "lock", "txt",
];

/// All names in lowercase ASCII. Exact candidates are only the
/// desktop-file id (`app_id`, `desktop_stem`), the package and snap names
/// and the Flatpak app id; a `Name` (`Fonts` would claim
/// `~/.local/share/fonts`), the Exec base name and `StartupWMClass` only
/// give tokens. The `Name` is normalized (spaces → `-` and → nothing) when
/// at least 4 characters long. A name that is itself a generic token is
/// never an exact candidate. `claimed_by_other` uses every name.
pub fn candidates(app: &AppIdentity) -> Candidates {
    let lower = |names: &[Option<&str>]| -> Vec<String> {
        names
            .iter()
            .flatten()
            .map(|n| n.to_ascii_lowercase())
            .filter(|n| !n.is_empty() && !GENERIC_TOKENS.contains(&n.as_str()))
            .collect()
    };
    let ids = lower(&[
        app.app_id.as_deref(),
        Some(app.desktop_stem.as_str()),
        app.package.as_deref(),
        app.snap.as_deref(),
        app.flatpak.as_deref(),
    ]);
    let mut others = lower(&[app.exec_base.as_deref(), app.wm_class.as_deref()]);
    let words: Vec<String> = app
        .name
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    for joined in [words.join("-"), words.concat()] {
        if joined.chars().count() >= MIN_TOKEN {
            others.push(joined);
        }
    }
    let mut c = Candidates::default();
    for name in ids.iter().chain(&others) {
        for token in tokens(name) {
            if !c.tokens.contains(&token) {
                c.tokens.push(token);
            }
        }
    }
    let name_words = words
        .iter()
        .filter(|w| w.chars().count() >= MIN_TOKEN && !GENERIC_TOKENS.contains(&w.as_str()))
        .cloned();
    for name in ids.iter().chain(&others).cloned().chain(name_words) {
        if !c.claims.contains(&name) {
            c.claims.push(name);
        }
    }
    for name in ids {
        if !c.exact.contains(&name) {
            c.exact.push(name);
        }
    }
    c
}

/// The `-`/`_`/`.`/space separated parts that can tie names together:
/// at least 4 characters and not generic.
fn tokens(name: &str) -> impl Iterator<Item = String> + '_ {
    name.split(['-', '_', '.', ' '])
        .filter(|t| t.chars().count() >= MIN_TOKEN && !GENERIC_TOKENS.contains(t))
        .map(str::to_string)
}

fn strip_extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty() && EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(ext)) =>
        {
            stem
        }
        _ => name,
    }
}

/// Reverse DNS (`org.gnome.TextEditor`, `com.vercel.cli`): three or more
/// dot-separated labels, each starting with an ASCII letter, so dotted
/// versions (`pycharm-community-2024.1.3`) are not.
fn is_reverse_dns(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    parts.len() >= 3
        && parts
            .iter()
            .all(|p| p.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    Exact,
    Related,
    None,
}

/// Exact: the entry name (without its extension, ASCII case-insensitive)
/// equals a candidate. Related: a token of it equals a candidate's token,
/// except for reverse-DNS names, which match only exactly. A `NEVER`
/// entry matches nothing.
pub fn matches(entry_name: &str, c: &Candidates) -> Match {
    match_names(entry_name, &c.exact, &c.tokens)
}

fn match_names(entry_name: &str, exact: &[String], tokens_of: &[String]) -> Match {
    if NEVER.iter().any(|n| n.eq_ignore_ascii_case(entry_name)) {
        return Match::None;
    }
    let full = entry_name.to_ascii_lowercase();
    let stem = strip_extension(&full);
    if exact.iter().any(|e| *e == full || e == stem) {
        return Match::Exact;
    }
    if is_reverse_dns(stem) {
        return Match::None;
    }
    if tokens(stem).any(|t| tokens_of.contains(&t)) {
        Match::Related
    } else {
        Match::None
    }
}

/// Exact for another installed app → that entry is not listed (Exact); related → kept unchecked with a note (Related).
///
/// "Exact" here uses each other app's wider claim set (desktop id,
/// package, snap/Flatpak id, Exec base, `StartupWMClass`, `Name`), not the
/// narrow exact rule that pre-checks the removed app's own leftovers.
pub fn claimed_by_other(entry_name: &str, others: &[Candidates]) -> Match {
    let mut claim = Match::None;
    for other in others {
        match match_names(entry_name, &other.claims, &other.tokens) {
            Match::Exact => return Match::Exact,
            Match::Related => claim = Match::Related,
            Match::None => {}
        }
    }
    claim
}

/// D37: the ancestor of `exec_abs` that is a direct child of $HOME, ~/Applications, ~/Downloads, ~/opt or ~/.local/opt,
/// not critical, and related to the app's candidates; None → caller falls back to the Exec file itself.
pub fn app_folder_candidate(
    exec_abs: &Path,
    home: &Path,
    c: &Candidates,
    critical: &Critical,
) -> Option<PathBuf> {
    if !exec_abs.is_absolute()
        || !exec_abs.starts_with(home)
        || exec_abs
            .components()
            .any(|p| matches!(p, Component::ParentDir | Component::CurDir))
    {
        return None;
    }
    let roots = [
        home.to_path_buf(),
        home.join("Applications"),
        home.join("Downloads"),
        home.join("opt"),
        home.join(".local/opt"),
    ];
    // The deepest qualifying ancestor; the path's own bytes are kept.
    exec_abs.ancestors().skip(1).find_map(|dir| {
        let parent = dir.parent()?;
        let name = dir.file_name()?.to_string_lossy();
        let qualifies = roots.iter().any(|r| r == parent)
            && !critical.contains(dir)
            && matches(&name, c) != Match::None;
        qualifies.then(|| dir.to_path_buf())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Identity {
        app_id: Option<String>,
        desktop_stem: String,
        package: Option<String>,
        snap: Option<String>,
        flatpak: Option<String>,
        exec_base: Option<String>,
        wm_class: Option<String>,
        name: String,
    }

    impl From<Identity> for AppIdentity {
        fn from(i: Identity) -> AppIdentity {
            AppIdentity {
                app_id: i.app_id,
                desktop_stem: i.desktop_stem,
                package: i.package,
                snap: i.snap,
                flatpak: i.flatpak,
                exec_base: i.exec_base,
                wm_class: i.wm_class,
                name: i.name,
            }
        }
    }

    #[derive(Deserialize)]
    struct Row {
        entry: String,
        app: Identity,
        #[serde(default)]
        others: Vec<Identity>,
        expect: String,
    }

    #[test]
    fn leftover_vectors() {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/leftover-match.json"
        ));
        let rows: Vec<Row> = serde_json::from_str(text).expect("vector file parses");
        assert!(rows.len() >= 20, "{} rows", rows.len());
        let mut seen = std::collections::BTreeSet::new();
        for row in rows {
            seen.insert(row.expect.clone());
            let own = candidates(&row.app.into());
            let others: Vec<Candidates> = row
                .others
                .into_iter()
                .map(|o| candidates(&o.into()))
                .collect();
            let claimed = claimed_by_other(&row.entry, &others);
            match row.expect.as_str() {
                "claimed" => assert_eq!(claimed, Match::Exact, "{}", row.entry),
                expect => {
                    let want = match expect {
                        "exact" => Match::Exact,
                        "related" => Match::Related,
                        "none" => Match::None,
                        other => panic!("bad expect {other}"),
                    };
                    assert_eq!(matches(&row.entry, &own), want, "{}", row.entry);
                    assert_ne!(claimed, Match::Exact, "{}", row.entry);
                }
            }
        }
        let all: std::collections::BTreeSet<String> = ["claimed", "exact", "none", "related"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(seen, all);
    }

    #[test]
    fn generic_tokens_are_the_spec_list() {
        assert_eq!(GENERIC_TOKENS.len(), 32);
        for t in GENERIC_TOKENS {
            assert_eq!(*t, t.to_ascii_lowercase());
            let only = Candidates {
                exact: vec![],
                tokens: vec![t.to_string()],
                claims: vec![],
            };
            assert_eq!(matches(t, &only), Match::None, "{t}");
        }
    }

    #[test]
    fn related_claim_by_another_app_is_reported() {
        let other = candidates(&AppIdentity {
            desktop_stem: "texmaker".into(),
            name: "Texmaker".into(),
            ..AppIdentity::default()
        });
        assert_eq!(
            claimed_by_other("texmaker-backup", std::slice::from_ref(&other)),
            Match::Related
        );
        assert_eq!(
            claimed_by_other("texmaker", std::slice::from_ref(&other)),
            Match::Exact
        );
        assert_eq!(claimed_by_other("unrelated", &[other]), Match::None);
        assert_eq!(claimed_by_other("texmaker", &[]), Match::None);
    }

    const HOME: &str = "/home/u";

    fn critical() -> Critical {
        let dirs: Vec<PathBuf> = [
            "Desktop",
            "Documents",
            "Downloads",
            "Music",
            "Pictures",
            "Videos",
        ]
        .iter()
        .map(|d| Path::new(HOME).join(d))
        .collect();
        Critical::new(Path::new(HOME), &dirs, &|p: &Path| Some(p.to_path_buf()))
    }

    fn folder(exec: &Path, name: &str, exec_base: &str) -> Option<PathBuf> {
        let c = candidates(&AppIdentity {
            desktop_stem: name.into(),
            exec_base: Some(exec_base.into()),
            name: name.into(),
            ..AppIdentity::default()
        });
        app_folder_candidate(exec, Path::new(HOME), &c, &critical())
    }

    #[test]
    fn app_folder_rules() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(
            folder(
                &p("/home/u/Downloads/ubk-accept/run.sh"),
                "ubk-accept",
                "run.sh"
            ),
            Some(p("/home/u/Downloads/ubk-accept"))
        );
        assert_eq!(
            folder(&p("/home/u/Downloads/run.sh"), "ubk-accept", "run.sh"),
            None
        );
        assert_eq!(folder(&p("/home/u/.config/x/run"), "x-tool", "run"), None);
        // Each root, at any depth below the direct child.
        assert_eq!(
            folder(
                &p("/home/u/Applications/Krita-App/bin/krita"),
                "Krita",
                "krita"
            ),
            Some(p("/home/u/Applications/Krita-App"))
        );
        assert_eq!(
            folder(&p("/home/u/opt/zoom/zoom"), "Zoom Meetings", "zoom"),
            Some(p("/home/u/opt/zoom"))
        );
        assert_eq!(
            folder(
                &p("/home/u/.local/opt/blender-4.2/blender"),
                "Blender",
                "blender"
            ),
            Some(p("/home/u/.local/opt/blender-4.2"))
        );
        // I3: dotted version numbers are not reverse DNS.
        assert_eq!(
            folder(
                &p("/home/u/opt/pycharm-community-2024.1.3/bin/pycharm.sh"),
                "PyCharm",
                "pycharm.sh"
            ),
            Some(p("/home/u/opt/pycharm-community-2024.1.3"))
        );
        assert_eq!(
            folder(
                &p("/home/u/Downloads/blender-4.2.1-linux-x64/blender"),
                "Blender",
                "blender"
            ),
            Some(p("/home/u/Downloads/blender-4.2.1-linux-x64"))
        );
        assert_eq!(
            folder(
                &p("/home/u/pycharm-2024/bin/pycharm.sh"),
                "PyCharm",
                "pycharm.sh"
            ),
            Some(p("/home/u/pycharm-2024"))
        );
        // A folder whose name is unrelated to the app is not offered.
        assert_eq!(
            folder(&p("/home/u/Downloads/stuff/run.sh"), "ubk-accept", "run.sh"),
            None
        );
        // Never outside $HOME, never critical, never through `..`.
        assert_eq!(folder(&p("/opt/zoom/zoom"), "Zoom", "zoom"), None);
        assert_eq!(
            folder(&p("/home/u/Downloads/../zoom/zoom"), "Zoom", "zoom"),
            None
        );
        assert_eq!(folder(&p("/home/u/.ssh/zoom/zoom"), "Zoom", "zoom"), None);
        assert_eq!(folder(&p("relative/zoom/zoom"), "Zoom", "zoom"), None);
        assert_eq!(folder(&p("/home/u/zoom"), "Zoom", "zoom"), None);
        // `Applications` itself is critical even when it matches by name.
        assert_eq!(
            folder(&p("/home/u/Applications/run"), "Applications", "run"),
            None
        );
    }

    #[test]
    fn app_folder_keeps_raw_bytes() {
        // Review Focus 4: a non-UTF-8 folder name comes back byte for byte.
        let mut raw = b"/home/u/Downloads/\xffubk-accept".to_vec();
        let dir = PathBuf::from(OsStr::from_bytes(&raw));
        raw.extend_from_slice(b"/run.sh");
        let exec = PathBuf::from(OsStr::from_bytes(&raw));
        let got = folder(&exec, "ubk-accept", "run.sh").expect("related by a token");
        assert_eq!(got.as_os_str().as_bytes(), dir.as_os_str().as_bytes());
    }

    #[test]
    fn never_offered_names_match_nothing() {
        // I2: shared session folders are never a leftover, even when they
        // are an app's own exact name.
        for name in NEVER {
            let own = candidates(&AppIdentity {
                desktop_stem: name.to_string(),
                package: Some(name.to_string()),
                name: name.to_string(),
                ..AppIdentity::default()
            });
            assert_eq!(matches(name, &own), Match::None, "{name}");
            assert_eq!(
                matches(&name.to_ascii_uppercase(), &own),
                Match::None,
                "{name}"
            );
            assert_eq!(claimed_by_other(name, &[own]), Match::None, "{name}");
        }
        for name in [
            "fonts",
            "icons",
            "themes",
            "dconf",
            "Trash",
            "gtk-3.0",
            "user-dirs.dirs",
            "ubikit",
            "mesa_shader_cache_db",
            "webkitgtk",
            "vulkan",
            "help",
            "gnome-background-properties",
        ] {
            assert!(NEVER.contains(&name), "{name}");
        }
    }

    #[test]
    fn single_word_name_is_never_exact() {
        // I1: gnome-font-viewer is Name=Fonts; its Name only ties by token.
        let c = candidates(&AppIdentity {
            desktop_stem: "org.gnome.Logs".into(),
            package: Some("gnome-logs".into()),
            exec_base: Some("gnome-logs".into()),
            wm_class: Some("gnome-logs-window".into()),
            name: "Logbook".into(),
            ..AppIdentity::default()
        });
        assert_eq!(matches("logbook", &c), Match::Related);
        assert_eq!(matches("gnome-logs-window", &c), Match::Related);
        assert_eq!(matches("gnome-logs", &c), Match::Exact);
        assert_eq!(matches("org.gnome.Logs", &c), Match::Exact);
    }

    #[test]
    fn candidates_drop_generic_exact_names_and_keep_short_ids() {
        let c = candidates(&AppIdentity {
            desktop_stem: "vlc".into(),
            exec_base: Some("flatpak".into()),
            name: "Files".into(),
            ..AppIdentity::default()
        });
        assert_eq!(matches("vlc", &c), Match::Exact);
        assert_eq!(matches("VLC", &c), Match::Exact);
        assert_eq!(matches("flatpak", &c), Match::None);
        assert_eq!(matches("files", &c), Match::None);
    }
}

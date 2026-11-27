// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 5 end-to-end tests (spec §22.3): a real ubikitd on a private bus
//! with UBIKIT_DESKTOP_FAKE=1 and throwaway XDG folders. `make test` runs
//! them; a plain `cargo test` skips them.

#[macro_use]
mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use support::*;

const SIX: [&str; 6] = [
    "clipboard_history",
    "paste_plain",
    "url_cleaner",
    "shelf",
    "nautilus_cut_paste",
    "package_installer",
];

/// A 1×1 RGBA PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f,
    0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn start_fake(home: &FakeHome) -> (Daemon, zbus::blocking::Connection) {
    let env = home.env();
    spawn_daemon_with_desktop_fake(&pairs(&env))
}

fn error_parts(e: zbus::Error) -> (String, String) {
    match e {
        zbus::Error::MethodError(name, message, _) => {
            (name.to_string(), message.unwrap_or_default())
        }
        other => panic!("unexpected error {other:?}"),
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Sets one key through ImportSettings (the daemon's GSettings are in memory).
fn set_key(p: &UbikitProxyBlocking, schema: &str, key: &str, value: Value) {
    let mut exported = parse(p.export_settings().unwrap());
    exported["keys"][format!("io.github.furkan.Ubikit.{schema}/{key}")] = value;
    let report = parse(p.import_settings(&exported.to_string()).unwrap());
    assert_eq!(report["skipped"], json!([]), "{report}");
}

fn script(name: &str, dir: &Path) -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/packages")
        .join(name);
    let out = Command::new("bash").arg(path).arg(dir).output().unwrap();
    if out.status.code() == Some(77) {
        eprintln!("skipped part: {name} needs a missing tool");
        return None;
    }
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(PathBuf::from(String::from_utf8(out.stdout).unwrap().trim()))
}

fn calls_of(t: &TestingProxyBlocking, kind: &str) -> Vec<Value> {
    parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["call"] == kind)
        .cloned()
        .collect()
}

/// Collects Calls() until `done` holds for everything seen so far.
fn calls_until(
    t: &TestingProxyBlocking,
    what: &str,
    done: impl Fn(&[Value]) -> bool,
) -> Vec<Value> {
    let mut seen = Vec::new();
    wait_until(what, || {
        seen.extend(
            parse(t.calls().unwrap())
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
        done(&seen)
    });
    seen
}

fn test_pkg_installed() -> bool {
    Command::new("dpkg-query")
        .args(["-W", "-f", "${db:Status-Abbrev}", "ubikit-test-pkg"])
        .output()
        .is_ok_and(|o| o.status.success() && o.stdout.get(1) == Some(&b'i'))
}

// 1
#[test]
fn six_features_install_with_their_state_fields() {
    guard!();
    let home = FakeHome::new("six");
    let (_daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    let c = catalog(&p);
    for id in SIX {
        let f = feature(&c, id);
        assert_eq!(f["implemented"], true, "{id}");
        assert_eq!(f["planned"], true, "{id}");
        install(&p, id);
    }
    assert!(!c["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["id"] == "nautilus_rename"));
    assert!(c["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["phase"] == 4)
        .all(|f| f["planned"] == false));
    let expect = |id: &str, keys: &[&str]| {
        let s = state(&p, id);
        for key in keys {
            assert!(s.get(*key).is_some(), "{id} state lacks {key}: {s}");
        }
    };
    expect(
        "clipboard_history",
        &[
            "recording",
            "limit",
            "skip_sensitive",
            "include_images_files",
            "ignored_apps",
            "counts",
            "rev",
            "latest",
            "topbar_preview",
            "show_in_panel",
            "quick_preview",
            "window",
            "shortcut_enabled",
            "shortcut",
            "shortcut_ready",
            "shortcut_error",
            "takeover",
            "clear_seq",
            "clear_pending",
            "auto_clear",
        ],
    );
    expect(
        "paste_plain",
        &[
            "shortcut_enabled",
            "shortcut",
            "shortcut_ready",
            "shortcut_error",
            "restore_delay_ms",
            "rules",
        ],
    );
    expect(
        "url_cleaner",
        &[
            "show_in_panel",
            "last_removed",
            "last_cleaned_at",
            "rule_counts",
        ],
    );
    expect(
        "shelf",
        &[
            "rev",
            "count",
            "pinned_count",
            "visible",
            "shortcut_enabled",
            "shortcut",
            "shortcut_ready",
            "shortcut_error",
            "dnd",
            "shake_to_open",
            "drop_zone",
            "drop_zone_placement",
            "excluded_apps",
            "remove_after_drop",
            "close_after_drop",
            "clear_on_close",
        ],
    );
    expect(
        "nautilus_cut_paste",
        &[
            "python_nautilus",
            "extension_file",
            "extension_seen",
            "extension_outdated",
        ],
    );
    expect(
        "package_installer",
        &[
            "watch_downloads",
            "downloads",
            "trash_after_install",
            "env",
            "job",
        ],
    );
    let shelf = state(&p, "shelf");
    if shelf["dnd"] == "unsupported" {
        assert_eq!(
            (shelf["shake_to_open"].clone(), shelf["drop_zone"].clone()),
            (json!(false), json!(false))
        );
    }
}

// 2
#[test]
fn history_records_text_images_and_files() {
    guard!();
    let home = FakeHome::new("history");
    let (_daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    install(&p, "clipboard_history");
    let added = invoke(
        &p,
        "clipboard_history",
        "record",
        json!({"kind": "text", "text": "hello ubikit", "app_id": "org.gnome.TextEditor"}),
    );
    assert_eq!(added["outcome"], "added");
    let text_id = added["id"].as_str().unwrap().to_string();
    let again = invoke(
        &p,
        "clipboard_history",
        "record",
        json!({"kind": "text", "text": "hello ubikit"}),
    );
    assert_eq!(again["outcome"], "updated");
    let secret = invoke(
        &p,
        "clipboard_history",
        "record",
        json!({"kind": "text", "text": "password: abc"}),
    );
    assert_eq!(
        (secret["outcome"].clone(), secret["reason"].clone()),
        (json!("skipped"), json!("sensitive"))
    );

    let spool = home.path("runtime/ubikit/spool");
    std::fs::create_dir_all(&spool).unwrap();
    std::fs::set_permissions(
        home.path("runtime/ubikit"),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    std::fs::set_permissions(&spool, std::fs::Permissions::from_mode(0o700)).unwrap();
    let uuid = "12345678-1234-4123-8123-123456789abc";
    std::fs::write(spool.join(uuid), PNG).unwrap();
    std::fs::set_permissions(spool.join(uuid), std::fs::Permissions::from_mode(0o600)).unwrap();
    invoke(
        &p,
        "clipboard_history",
        "record",
        json!({"kind": "image", "spool": uuid, "mime": "image/png"}),
    );
    // The spool file is taken on a worker thread after `record` returns.
    wait_until("spool files are deleted once read", || {
        !spool.join(uuid).exists()
    });

    let file = home.path("home/report.pdf");
    std::fs::write(&file, b"%PDF").unwrap();
    invoke(
        &p,
        "clipboard_history",
        "record",
        json!({"kind": "files", "paths": [file]}),
    );

    wait_until("three items", || {
        invoke(&p, "clipboard_history", "list", json!({}))["total"] == 3
    });
    let list = invoke(&p, "clipboard_history", "list", json!({}));
    let items = list["items"].as_array().unwrap();
    let of = |kind: &str| items.iter().find(|i| i["kind"] == kind).unwrap().clone();
    let mut kinds: Vec<&str> = items.iter().map(|i| i["kind"].as_str().unwrap()).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["files", "image", "text"]);
    assert_eq!(of("image")["image"]["width"], 1);
    assert_eq!(of("files")["files"]["names"], json!(["report.pdf"]));
    let item = invoke(&p, "clipboard_history", "get", json!({"id": text_id}));
    assert_eq!(item["item"]["text"], "hello ubikit");
    let used = invoke(&p, "clipboard_history", "use", json!({"ids": [text_id]}));
    assert_eq!(
        used["payload"],
        json!({"kind": "text", "text": "hello ubikit"})
    );

    let dir = home.path("data/ubikit/clipboard");
    // Saves are coalesced on the desktop timers, which the fake drives.
    apply(&testing(&conn), json!([{"op": "desk_advance", "ms": 300}]));
    wait_until("history.json", || dir.join("history.json").exists());
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("history.json")), 0o600);
    // State signals never carry the text (topbar preview is off).
    assert!(!state(&p, "clipboard_history")
        .to_string()
        .contains("hello ubikit"));
}

// 3
#[test]
fn auto_clear_counts_session_events_and_the_delay() {
    guard!();
    let home = FakeHome::new("autoclear");
    let (_daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    let t = testing(&conn);
    set_key(&p, "clipboard-history", "auto-clear-on-lock", json!(true));
    install(&p, "clipboard_history");
    let seq =
        |p: &UbikitProxyBlocking| state(p, "clipboard_history")["clear_seq"].as_u64().unwrap();
    let start = seq(&p);
    invoke(
        &p,
        "clipboard_history",
        "record",
        json!({"kind": "text", "text": "to be cleared"}),
    );
    apply(&t, json!([{"op": "desk_session", "event": "lock"}]));
    wait_until("clear after lock", || seq(&p) == start + 1);
    let pending = |p: &UbikitProxyBlocking| state(p, "clipboard_history")["clear_pending"].clone();
    assert_eq!(
        pending(&p),
        json!(true),
        "no Shell has emptied the clipboard yet"
    );
    invoke(
        &p,
        "clipboard_history",
        "cleared",
        json!({"seq": start + 1}),
    );
    assert_eq!(pending(&p), json!(false));
    apply(
        &t,
        json!([{"op": "desk_session", "event": "unlock"}, {"op": "desk_session", "event": "lock"}]),
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(seq(&p), start + 1, "nothing changed since the last clear");

    set_key(&p, "clipboard-history", "auto-clear-delay", json!(true));
    set_key(
        &p,
        "clipboard-history",
        "auto-clear-delay-seconds",
        json!(5),
    );
    invoke(
        &p,
        "clipboard_history",
        "record",
        json!({"kind": "text", "text": "later"}),
    );
    apply(&t, json!([{"op": "desk_advance", "ms": 4000}]));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(seq(&p), start + 1);
    apply(&t, json!([{"op": "desk_advance", "ms": 1500}]));
    wait_until("clear after the delay", || seq(&p) == start + 2);
}

// 4
#[test]
fn super_v_takeover_and_give_back() {
    guard!();
    let home = FakeHome::new("takeover");
    let snapshot = home.path("state/ubikit/keybinding-takeover.json");
    let (mut daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "clipboard_history");
    calls_until(&t, "takeover and its notice", |seen| {
        seen.iter()
            .any(|c| c["call"] == "keybindings_set" && c["value"] == json!(["<Super>m"]))
            && seen.iter().any(|c| {
                c["call"] == "notify" && c["title"] == "Super+V now opens clipboard history"
            })
    });
    assert_eq!(mode(&snapshot), 0o600);
    wait_until("shortcut ready", || {
        state(&p, "clipboard_history")["shortcut_ready"] == true
    });

    p.set_installed("clipboard_history", false).unwrap();
    let seen = wait_call(&t, "give back", |c| {
        c["call"] == "keybindings_set" && c["value"] == json!(["<Super>v", "<Super>m"])
    });
    assert!(
        !seen.iter().any(|c| c["call"] == "notify"),
        "the notice is shown once"
    );
    wait_until("snapshot removed", || !snapshot.exists());

    // Stopping the service keeps the takeover (shutdown ≠ stop).
    install(&p, "clipboard_history");
    wait_until("snapshot again", || snapshot.exists());
    let taken = std::fs::read(&snapshot).unwrap();
    let modified = std::fs::metadata(&snapshot).unwrap().modified().unwrap();
    drop((p, t));
    assert!(daemon.terminate().success());
    drop(conn);
    assert!(snapshot.exists());

    // A restart with the same XDG_STATE_HOME finds GNOME's value already
    // taken over: no new snapshot, no keybinding write, no second notice.
    let (_daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    let t = testing(&conn);
    apply(
        &t,
        json!([{"op": "desk_keybindings", "value": ["<Super>m"]}]),
    );
    install(&p, "clipboard_history");
    wait_until("shortcut ready after the restart", || {
        state(&p, "clipboard_history")["shortcut_ready"] == true
    });
    std::thread::sleep(Duration::from_millis(300));
    let seen = parse(t.calls().unwrap());
    assert!(
        !seen
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["call"] == "keybindings_set" || c["call"] == "notify"),
        "{seen}"
    );
    assert_eq!(std::fs::read(&snapshot).unwrap(), taken);
    assert_eq!(
        std::fs::metadata(&snapshot).unwrap().modified().unwrap(),
        modified
    );
    let original: Value = serde_json::from_slice(&taken).unwrap();
    assert_eq!(original["original"], json!(["<Super>v", "<Super>m"]));
}

#[test]
fn restore_keybindings_writes_the_original_and_forgets_the_snapshot() {
    guard!();
    let has_schema = Command::new("gsettings")
        .args(["list-keys", "org.gnome.shell.keybindings"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !has_schema {
        return eprintln!("skipped: org.gnome.shell.keybindings is not installed");
    }
    let home = FakeHome::new("restore");
    let env = [
        ("GSETTINGS_BACKEND", "keyfile".to_string()),
        ("XDG_CONFIG_HOME", home.path("config").display().to_string()),
        ("XDG_STATE_HOME", home.path("state").display().to_string()),
        ("HOME", home.path("home").display().to_string()),
        ("XDG_DATA_HOME", home.path("data").display().to_string()),
        ("XDG_CACHE_HOME", home.path("cache").display().to_string()),
        (
            "XDG_RUNTIME_DIR",
            home.path("runtime").display().to_string(),
        ),
        ("GIO_USE_VFS", "local".to_string()),
    ];
    let gsettings = |args: &[&str]| {
        let out = Command::new("gsettings")
            .args(args)
            .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    let restore = || {
        Command::new(env!("CARGO_BIN_EXE_ubikitd"))
            .arg("--restore-keybindings")
            .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
            .status()
            .unwrap()
    };
    gsettings(&[
        "set",
        "org.gnome.shell.keybindings",
        "toggle-message-tray",
        "['<Super>m']",
    ]);
    let snapshot = home.path("state/ubikit/keybinding-takeover.json");
    std::fs::create_dir_all(snapshot.parent().unwrap()).unwrap();
    std::fs::write(
        &snapshot,
        json!({"version": 1, "schema": "org.gnome.shell.keybindings", "key": "toggle-message-tray",
               "original": ["<Super>v", "<Super>m"], "applied": ["<Super>m"], "removed": ["<Super>v"]})
        .to_string(),
    )
    .unwrap();
    assert!(restore().success());
    assert_eq!(
        gsettings(&["get", "org.gnome.shell.keybindings", "toggle-message-tray"]),
        "['<Super>v', '<Super>m']"
    );
    assert!(!snapshot.exists());
    // No snapshot: nothing to do, still success, no write.
    gsettings(&[
        "set",
        "org.gnome.shell.keybindings",
        "toggle-message-tray",
        "['<Super>n']",
    ]);
    assert!(restore().success());
    assert_eq!(
        gsettings(&["get", "org.gnome.shell.keybindings", "toggle-message-tray"]),
        "['<Super>n']"
    );
}

// 5
#[test]
fn url_cleaner_cleans_over_dbus() {
    guard!();
    let home = FakeHome::new("url");
    let (_daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    install(&p, "url_cleaner");
    let url = "https://www.youtube.com/watch?v=abc&si=XYZ&utm_source=x#t=5";
    let out = invoke(&p, "url_cleaner", "clean", json!({"text": url}));
    assert_eq!(out["changed"], true);
    // Task 4: parameters removed → "removed"; "rewritten" is only a trimmed, otherwise unchanged URL.
    assert_eq!(out["outcome"], "removed");
    assert_eq!(out["text"], "https://www.youtube.com/watch?v=abc#t=5");
    assert_eq!(out["removed"], json!(["si", "utm_source"]));
    assert_eq!(
        state(&p, "url_cleaner")["last_removed"],
        json!([]),
        "manual cleaning is not recorded"
    );
    invoke(
        &p,
        "url_cleaner",
        "clean",
        json!({"text": url, "auto": true}),
    );
    assert_eq!(
        state(&p, "url_cleaner")["last_removed"],
        json!(["si", "utm_source"])
    );
    let plain = invoke(&p, "url_cleaner", "clean", json!({"text": "not a url"}));
    assert_eq!(
        (plain["changed"].clone(), plain["outcome"].clone()),
        (json!(false), json!("not_a_url"))
    );
    let clean = invoke(
        &p,
        "url_cleaner",
        "clean",
        json!({"text": "https://example.com/a?b=1"}),
    );
    assert_eq!(clean["outcome"], "unchanged");
}

// 6
#[test]
fn shelf_holds_items_and_opens_through_activation() {
    guard!();
    let home = FakeHome::new("shelf");
    let (_daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "shelf");
    let file = home.path("home/a.zip");
    std::fs::write(&file, b"zip").unwrap();
    let out = invoke(
        &p,
        "shelf",
        "add",
        json!({"items": [{"kind": "file", "path": file}]}),
    );
    assert_eq!(out["added"], 1);
    let list = invoke(&p, "shelf", "list", json!({}));
    let node = &list["items"][0];
    assert_eq!(
        (node["kind"].clone(), node["exists"].clone()),
        (json!("file"), json!(true))
    );
    let file_id = node["id"].as_str().unwrap().to_string();
    invoke(&p, "shelf", "pin", json!({"id": file_id, "pinned": true}));
    invoke(
        &p,
        "shelf",
        "add",
        json!({"items": [{"kind": "text", "text": "note"}, {"kind": "link", "url": "https://x.org"}]}),
    );
    assert_eq!(state(&p, "shelf")["count"], 3);
    invoke(&p, "shelf", "clear", json!({}));
    assert_eq!(state(&p, "shelf")["count"], 1, "pinned items stay");
    // dropped_out removes unpinned items only.
    invoke(
        &p,
        "shelf",
        "add",
        json!({"items": [{"kind": "text", "text": "gone soon"}]}),
    );
    let ids: Vec<String> = invoke(&p, "shelf", "list", json!({}))["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap().to_string())
        .collect();
    invoke(&p, "shelf", "dropped_out", json!({"ids": ids}));
    assert_eq!(state(&p, "shelf")["count"], 1);
    // 200 leaves at most: 1 pinned + 199 fit, one more does not.
    let many: Vec<Value> = (0..199)
        .map(|i| json!({"kind": "text", "text": format!("n{i}")}))
        .collect();
    invoke(&p, "shelf", "add", json!({"items": many}));
    let over = p.invoke(
        "shelf",
        "add",
        &json!({"items": [{"kind": "text", "text": "one too many"}]}).to_string(),
    );
    assert_eq!(error_name(over.unwrap_err()), format!("{ERR}.Failed"));
    invoke(&p, "shelf", "open", json!({"reason": "panel"}));
    let seen = wait_call(&t, "app_activate", |c| c["call"] == "app_activate");
    let call = seen.iter().find(|c| c["call"] == "app_activate").unwrap();
    assert_eq!(call["app"], "io.github.furkan.Ubikit.Shelf");
    assert_eq!(call["action"], "show");
    assert_eq!(call["param"][0], "panel");
}

// 7
#[test]
fn packages_inspect_install_and_downloads() {
    guard!();
    let home = FakeHome::new("packages");
    let (_daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "package_installer");
    let downloads = home.path("home/Downloads");
    assert_eq!(
        state(&p, "package_installer")["downloads"],
        downloads.to_str().unwrap()
    );
    let Some(deb) = script("make-test-deb.sh", &home.path("fixtures")) else {
        return;
    };
    // `inspect` answers at once; the result arrives in the state.
    let id = invoke(&p, "package_installer", "inspect", json!({"path": deb}))["inspection"]["id"]
        .clone();
    wait_until("inspected", || {
        let inspection = state(&p, "package_installer")["inspection"].clone();
        inspection["id"] == id && inspection["status"] != "running"
    });
    let info = state(&p, "package_installer")["inspection"]["info"].clone();
    assert_eq!(
        (info["kind"].clone(), info["package"].clone()),
        (json!("deb"), json!("ubikit-test-pkg"))
    );

    if test_pkg_installed() {
        eprintln!("skipped install part: ubikit-test-pkg is installed");
    } else {
        apply(
            &t,
            json!([{"op": "desk_pk", "script": [{"percent": 40}, {"finished": "success"}]}]),
        );
        invoke(
            &p,
            "package_installer",
            "install",
            json!({"path": deb, "trash_download": false}),
        );
        wait_until("deb installed", || {
            state(&p, "package_installer")["job"]["phase"] == "done"
        });
        let calls = parse(t.calls().unwrap());
        assert!(calls
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["call"] == "pk_install"));
        apply(
            &t,
            json!([{"op": "desk_pk", "script": [
            {"authorizing": true}, {"error": "not-authorized", "details": "no"}, {"finished": "failed"}]}]),
        );
        invoke(&p, "package_installer", "install", json!({"path": deb}));
        wait_until("refused", || {
            state(&p, "package_installer")["job"]["phase"] == "failed"
        });
        assert_eq!(
            state(&p, "package_installer")["job"]["message"],
            "Permission was not granted; nothing was changed."
        );
    }

    invoke(
        &p,
        "package_installer",
        "request_install",
        json!({"path": deb}),
    );
    assert_eq!(
        calls_of(&t, "install_package_window")[0]["path"],
        deb.to_str().unwrap()
    );

    // A browser download: written as .part, then renamed into place.
    let part = downloads.join("ubikit-test-pkg_1.0_all.deb.part");
    std::fs::copy(&deb, &part).unwrap();
    std::fs::rename(&part, downloads.join("ubikit-test-pkg_1.0_all.deb")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let note = loop {
        apply(&t, json!([{"op": "desk_advance", "ms": 2000}]));
        if let Some(n) = calls_of(&t, "notify")
            .into_iter()
            .find(|c| c["title"] == "Package downloaded")
        {
            break n;
        }
        assert!(Instant::now() < deadline, "no download notification");
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(note["body"], "ubikit-test-pkg_1.0_all.deb — install it?");
    apply(
        &t,
        json!([{"op": "desk_notify_action", "id": note["id"], "action": "install"}]),
    );
    wait_call(&t, "install window", |c| {
        c["call"] == "install_package_window"
            && c["path"]
                == downloads
                    .join("ubikit-test-pkg_1.0_all.deb")
                    .to_str()
                    .unwrap()
    });
}

// 8
#[test]
fn internal_actions_are_not_reachable_from_outside() {
    guard!();
    let home = FakeHome::new("internal");
    let (_daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    for (id, action) in [
        ("clipboard_history", "_image_ready"),
        ("clipboard_history", "_autoclear"),
        ("shelf", "_save_done"),
        ("package_installer", "_pk"),
        ("package_installer", "_download"),
    ] {
        install(&p, id);
        // Refused as unknown before the arguments are looked at: the same
        // error as for an action that does not exist.
        let (name, message) = error_parts(p.invoke(id, action, "{}").unwrap_err());
        let (_, unknown) = error_parts(p.invoke(id, "zz_no_such_action", "{}").unwrap_err());
        assert_eq!(name, format!("{ERR}.InvalidArgs"), "{id}/{action}");
        assert_eq!(
            message,
            unknown.replace("zz_no_such_action", action),
            "{id}/{action}"
        );
    }
}

// 9
#[test]
fn exports_hold_no_history_and_bad_values_are_refused() {
    guard!();
    let home = FakeHome::new("export");
    let (_daemon, conn) = start_fake(&home);
    let p = proxy(&conn);
    install(&p, "clipboard_history");
    invoke(
        &p,
        "clipboard_history",
        "record",
        json!({"kind": "text", "text": "ubikit-marker-31337"}),
    );
    let exported = p.export_settings().unwrap();
    assert!(!exported.contains("ubikit-marker-31337"));
    for (key, value) in [
        (
            "io.github.furkan.Ubikit.paste-plain/app-rules",
            json!("not json"),
        ),
        (
            "io.github.furkan.Ubikit.shelf/drop-zone-placement",
            json!("nowhere"),
        ),
    ] {
        let mut bad = parse(exported.clone());
        bad["keys"][key] = value;
        let err = p.import_settings(&bad.to_string()).unwrap_err();
        assert_eq!(error_name(err), format!("{ERR}.InvalidImport"), "{key}");
        assert_eq!(
            p.export_settings().unwrap(),
            exported,
            "{key} left the keys alone"
        );
    }
}

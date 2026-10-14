// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional end-to-end check against the real pipewire-pulse of this
//! session: `make smoke-audio`.
//!
//! It creates three null nodes (`ubikit-smoke-*`) and a silent test stream,
//! and for about a second makes its own sinks the default output, so the
//! session's real default output does move briefly. Cleanup (also on
//! failure) stops the stream, puts the configured defaults back exactly
//! (`pw-metadata`), destroys its nodes, removes its temp file and restores
//! the WirePlumber state files it makes WirePlumber write
//! (`default-nodes`, `restore-stream`) byte for byte.
//!
//! Limitation: WirePlumber 0.4 also keeps those state entries in memory
//! (the `default.configured.audio.sink.N` history and the `restore-stream`
//! table) and only reads the files at startup, so its next unrelated save
//! can write `ubikit-smoke-*` lines back until WirePlumber restarts. They
//! name nodes that no longer exist and are harmless; the cleanup prints how
//! to remove them for good. The test stream has its own `media.role`: the
//! table is keyed by role, and pw-play's default role ("Music") would make
//! WirePlumber start every real Music stream at the test's 50% gain.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use futures_util::future::join;
use serde_json::Value;

use super::pulse::PulseBackend;
use super::{AudioBackend, Direction, Snapshot};

const NODES: [&str; 3] = ["ubikit-smoke-a", "ubikit-smoke-b", "ubikit-smoke-mic"];

/// Runs a helper; `Err` carries what to report. Never panics.
fn try_run(args: &[&str]) -> Result<String, String> {
    let out = Command::new(args[0])
        .args(&args[1..])
        .output()
        .map_err(|e| format!("{args:?}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `try_run` for the test body, where a failure should fail the test.
fn run(args: &[&str]) -> String {
    try_run(args).unwrap_or_else(|e| panic!("{e}"))
}

/// PipeWire object id of the node whose `prop` equals `value`.
fn node_id(prop: &str, value: &str) -> Option<u64> {
    let dump: Value = serde_json::from_str(&try_run(&["pw-dump"]).ok()?).ok()?;
    dump.as_array()?.iter().find_map(|o| {
        (o["info"]["props"][prop].as_str() == Some(value))
            .then(|| o["id"].as_u64())
            .flatten()
    })
}

fn create_node(name: &str, description: &str, class: &str) {
    let spec = format!(
        "{{ factory.name=support.null-audio-sink node.name={name} node.description=\"{description}\" \
         media.class={class} object.linger=true audio.position=[FL FR] }}"
    );
    run(&["pw-cli", "create-node", "adapter", &spec]);
}

fn silence(path: &Path, seconds: u32) {
    let rate = 48_000u32;
    let data_len = rate * 2 * 2 * seconds;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&2u16.to_le_bytes()); // stereo
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(44 + data_len as usize, 0);
    std::fs::write(path, wav).expect("write silence");
}

async fn wait_for(backend: &PulseBackend, what: &str, ok: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let snap = backend.snapshot();
        if ok(&snap) {
            return snap;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        glib::timeout_future(Duration::from_millis(50)).await;
    }
}

/// The `default.configured.audio.*` keys the test may change.
const CONFIGURED: [&str; 2] = [
    "default.configured.audio.sink",
    "default.configured.audio.source",
];

/// Value of a key of the `default` metadata object: `Ok(None)` when the key
/// is absent, `Err` when it is present but cannot be read back (the test
/// must then not touch anything: it could not restore it).
fn configured(dump: &str, key: &str) -> Result<Option<String>, String> {
    let marker = format!("key:'{key}' value:'");
    let Some(line) = dump.lines().find(|l| l.contains(&format!("key:'{key}'"))) else {
        return Ok(None);
    };
    let value = line
        .find(&marker)
        .map(|at| &line[at + marker.len()..])
        .and_then(|rest| rest.rfind("' type:'").map(|end| &rest[..end]));
    match value {
        Some(v) => Ok(Some(v.to_string())),
        None => Err(format!("cannot parse the {key} entry: {line}")),
    }
}

/// WirePlumber's state files the test makes it write.
fn wireplumber_state() -> Vec<PathBuf> {
    let dir = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/state")))
        .unwrap_or_default()
        .join("wireplumber");
    ["default-nodes", "restore-stream"]
        .iter()
        .map(|f| dir.join(f))
        .collect()
}

/// `None` = the file did not exist.
fn read_state(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn write_state(path: &Path, content: &Option<Vec<u8>>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot restore {}: {e}", path.display());
    match content {
        Some(bytes) => {
            // Same directory, then rename: WirePlumber never sees half a file.
            let tmp = path.with_extension("ubikit-smoke-tmp");
            std::fs::write(&tmp, bytes).map_err(fail)?;
            std::fs::rename(&tmp, path).map_err(fail)
        }
        None => match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(fail(e)),
            _ => Ok(()),
        },
    }
}

/// Everything needed to undo the test. Built before the first change.
struct Cleanup {
    player: Option<Child>,
    wav: PathBuf,
    /// The configured defaults before the test (`None` = key was absent).
    saved: Vec<(&'static str, Option<String>)>,
    /// WirePlumber state files before the test (`None` = absent).
    state: Vec<(PathBuf, Option<Vec<u8>>)>,
    done: bool,
}

impl Cleanup {
    /// Fails, before anything is changed, when the current state could not
    /// be put back afterwards.
    fn prepare() -> Result<Cleanup, String> {
        let dump = try_run(&["pw-metadata", "-n", "default"])?;
        let saved = CONFIGURED
            .iter()
            .map(|k| configured(&dump, k).map(|v| (*k, v)))
            .collect::<Result<_, _>>()?;
        let state = wireplumber_state()
            .into_iter()
            .map(|p| read_state(&p).map(|c| (p, c)))
            .collect::<Result<_, _>>()?;
        let wav = std::env::temp_dir().join(format!("ubikit-smoke-{}.wav", std::process::id()));
        Ok(Cleanup {
            player: None,
            wav,
            saved,
            state,
            done: false,
        })
    }

    /// Undoes everything it can; returns what failed. Never panics.
    fn undo(&mut self) -> Vec<String> {
        self.done = true;
        let mut failed = Vec::new();
        if let Some(mut p) = self.player.take() {
            let _ = p.kill();
            let _ = p.wait();
        }
        if let Err(e) = std::fs::remove_file(&self.wav) {
            if e.kind() != std::io::ErrorKind::NotFound {
                failed.push(format!("cannot remove {}: {e}", self.wav.display()));
            }
        }
        // Put the user's configured defaults back exactly as they were.
        for (key, value) in &self.saved {
            let result = match value {
                Some(v) => try_run(&[
                    "pw-metadata",
                    "-n",
                    "default",
                    "0",
                    key,
                    v,
                    "Spa:String:JSON",
                ]),
                None => try_run(&["pw-metadata", "-n", "default", "-d", "0", key]),
            };
            if let Err(e) = result {
                failed.push(e);
            }
        }
        for name in NODES {
            if let Some(id) = node_id("node.name", name) {
                if let Err(e) = try_run(&["pw-cli", "destroy", &id.to_string()]) {
                    failed.push(e);
                }
            }
        }
        // WirePlumber saves its state about a second after a change; let
        // those saves land, then put the files back.
        std::thread::sleep(Duration::from_secs(3));
        for (path, content) in &self.state {
            if let Err(e) = write_state(path, content) {
                failed.push(e);
            }
        }
        failed
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let failed = self.undo();
        if failed.is_empty() {
            return;
        }
        eprintln!("smoke-audio cleanup was incomplete:");
        for f in &failed {
            eprintln!("  - {f}");
        }
        eprintln!(
            "To recover by hand: `pw-metadata -n default` shows the configured defaults \
             (set them back with `pw-metadata -n default 0 <key> '<value>' Spa:String:JSON`), \
             `pw-cli destroy <id>` removes leftover ubikit-smoke-* nodes (`wpctl status`), and \
             deleting the lines that mention ubikit-smoke from \
             ~/.local/state/wireplumber/{{default-nodes,restore-stream}} while WirePlumber is \
             stopped clears its saved state."
        );
    }
}

#[test]
fn configured_keys_are_read_or_refused() {
    let dump = "Found \"default\" metadata 36\n\
        update: id:0 key:'default.configured.audio.sink' value:'{\"name\":\"x\"}' type:'Spa:String:JSON'\n\
        update: id:0 key:'default.configured.audio.source' value:'garbled\n";
    assert_eq!(
        configured(dump, "default.configured.audio.sink"),
        Ok(Some("{\"name\":\"x\"}".into()))
    );
    assert!(configured(dump, "default.configured.audio.source").is_err());
    assert_eq!(configured(dump, "default.audio.sink"), Ok(None));
}

#[test]
fn state_files_are_restored_exactly() {
    // Not state_file.rs's directory: both tests run at once and remove theirs.
    let dir = std::env::temp_dir().join(format!("ubikit-smoke-state-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("default-nodes");
    std::fs::write(&file, "new").unwrap();
    write_state(&file, &Some(b"old".to_vec())).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"old");
    write_state(&file, &None).unwrap();
    assert_eq!(read_state(&file), Ok(None));
    write_state(&file, &None).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn real_pipewire_smoke() {
    if std::env::var("UBIKIT_AUDIO_SMOKE").as_deref() != Ok("1") {
        eprintln!("skipped: set UBIKIT_AUDIO_SMOKE=1 (make smoke-audio)");
        return;
    }
    let main_context = glib::MainContext::default();
    main_context.block_on(async {
        let mut cleanup = Cleanup::prepare().expect("the current state can be restored");
        let backend = PulseBackend::new();
        // A second connect() while the first is in progress shares it.
        let (first, second) = join(backend.connect(), backend.connect()).await;
        first.expect("connect to pipewire-pulse");
        second.expect("a concurrent connect shares the first");
        assert!(
            !backend.snapshot().sinks.is_empty(),
            "connect() resolves after the full sync"
        );

        create_node("ubikit-smoke-a", "Ubikit Smoke A", "Audio/Sink");
        create_node("ubikit-smoke-b", "Ubikit Smoke B", "Audio/Sink");
        create_node(
            "ubikit-smoke-mic",
            "Ubikit Smoke Mic",
            "Audio/Source/Virtual",
        );
        let snap = wait_for(&backend, "test devices", |s| {
            s.sink("ubikit-smoke-a").is_some()
                && s.sink("ubikit-smoke-b").is_some()
                && s.source("ubikit-smoke-mic").is_some()
        })
        .await;
        assert!(
            snap.sink("ubikit-smoke-a").unwrap().card_props.is_none(),
            "null sinks have no card"
        );

        silence(&cleanup.wav, 30);
        cleanup.player = Some(
            Command::new("pw-play")
                .args([
                    "-P",
                    "{ application.id = \"ubikit.smoke\" application.name = \"Ubikit Smoke\" media.role = \"ubikit-smoke\" }",
                ])
                .args(["--target", "ubikit-smoke-a"])
                .arg(&cleanup.wav)
                .stdout(Stdio::null())
                .spawn()
                .expect("pw-play"),
        );
        let snap = wait_for(&backend, "the test stream", |s| {
            s.streams.iter().any(|st| {
                st.props.get("application.id").map(String::as_str) == Some("ubikit.smoke")
            })
        })
        .await;
        let id = snap
            .streams
            .iter()
            .find(|st| st.props.get("application.id").map(String::as_str) == Some("ubikit.smoke"))
            .unwrap()
            .id;
        let stream = |s: &Snapshot| s.streams.iter().find(|st| st.id == id).cloned();

        // Every successful write shows in the snapshot at once (no waiting
        // for the server's event), then the server confirms it.
        backend.set_stream_gain(id, 0.5).await.expect("gain");
        assert!(stream(&backend.snapshot()).is_some_and(|st| (st.gain - 0.5).abs() < 0.01));
        wait_for(&backend, "gain 0.5", |s| {
            stream(s).is_some_and(|st| (st.gain - 0.5).abs() < 0.01)
        })
        .await;
        // wpctl wants the PipeWire global id; PA indexes are object serials.
        let node = node_id("application.id", "ubikit.smoke").expect("stream node");
        let cubic = run(&["wpctl", "get-volume", &node.to_string()]);
        assert!(
            cubic.contains("0.79"),
            "wpctl shows the cubic value: {cubic}"
        );

        backend
            .move_stream(id, "ubikit-smoke-b")
            .await
            .expect("move");
        assert!(stream(&backend.snapshot())
            .is_some_and(|st| st.sink.as_deref() == Some("ubikit-smoke-b")));
        wait_for(&backend, "moved to b", |s| {
            stream(s).is_some_and(|st| st.sink.as_deref() == Some("ubikit-smoke-b"))
        })
        .await;

        backend.clear_stream_target(id).await.expect("clear target");
        let a = node_id("node.name", "ubikit-smoke-a").expect("a id");
        run(&["wpctl", "set-default", &a.to_string()]);
        wait_for(&backend, "the stream to follow the new default", |s| {
            stream(s).is_some_and(|st| st.sink.as_deref() == Some("ubikit-smoke-a"))
        })
        .await;

        backend
            .set_default(Direction::Output, "ubikit-smoke-b")
            .await
            .expect("set default");
        assert_eq!(
            backend.snapshot().default_sink.as_deref(),
            Some("ubikit-smoke-b")
        );
        wait_for(&backend, "default b", |s| {
            s.default_sink.as_deref() == Some("ubikit-smoke-b")
        })
        .await;

        // Mute then unmute right away: the second write must see the first.
        let mic_muted = |s: &Snapshot| s.source("ubikit-smoke-mic").map(|d| d.muted);
        backend
            .set_mute(Direction::Input, "ubikit-smoke-mic", true)
            .await
            .expect("mute mic");
        assert_eq!(mic_muted(&backend.snapshot()), Some(true));
        backend
            .set_mute(Direction::Input, "ubikit-smoke-mic", false)
            .await
            .expect("unmute mic");
        assert_eq!(mic_muted(&backend.snapshot()), Some(false));
        // Let both server events arrive; the final state stays unmuted.
        glib::timeout_future(Duration::from_millis(300)).await;
        wait_for(&backend, "mic unmuted", |s| mic_muted(s) == Some(false)).await;

        backend
            .set_level(Direction::Output, "ubikit-smoke-a", 0.4)
            .await
            .expect("level");
        let level_a = |s: &Snapshot| s.sink("ubikit-smoke-a").map(|d| d.level);
        assert!(level_a(&backend.snapshot()).is_some_and(|l| (l - 0.4).abs() < 0.01));
        wait_for(&backend, "level 0.4", |s| {
            level_a(s).is_some_and(|l| (l - 0.4).abs() < 0.01)
        })
        .await;

        let failed = cleanup.undo();
        assert!(failed.is_empty(), "cleanup failed: {failed:?}");
        backend.disconnect();
    });
}

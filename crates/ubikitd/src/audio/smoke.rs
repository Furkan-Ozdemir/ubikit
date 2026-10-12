// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional end-to-end check against the real pipewire-pulse of this
//! session: `make smoke-audio`. Touches only the nodes it creates and puts
//! the default output and input back at the end.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::pulse::PulseBackend;
use super::{AudioBackend, Direction, Snapshot};

fn run(args: &[&str]) -> String {
    let out = Command::new(args[0])
        .args(&args[1..])
        .output()
        .expect("run helper");
    assert!(
        out.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// PipeWire object id of the node whose `prop` equals `value`.
fn node_id(prop: &str, value: &str) -> Option<u64> {
    let dump: Value = serde_json::from_str(&run(&["pw-dump"])).ok()?;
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

fn destroy(name: &str) {
    if let Some(id) = node_id("node.name", name) {
        let _ = Command::new("pw-cli")
            .args(["destroy", &id.to_string()])
            .status();
    }
}

fn silence(path: &std::path::Path, seconds: u32) {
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

/// Current value of a metadata key of the `default` metadata object (id 0).
fn configured(key: &str) -> Option<String> {
    let dump = run(&["pw-metadata", "-n", "default"]);
    let marker = format!("key:'{key}' value:'");
    let line = dump.lines().find(|l| l.contains(&marker))?;
    let rest = &line[line.find(&marker)? + marker.len()..];
    Some(rest[..rest.find("' type:'")?].to_string())
}

struct Cleanup {
    player: Option<Child>,
    /// The configured defaults before the test (`None` = key was absent).
    saved: Vec<(&'static str, Option<String>)>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(mut p) = self.player.take() {
            let _ = p.kill();
            let _ = p.wait();
        }
        // Put the user's configured defaults back exactly as they were.
        for (key, value) in &self.saved {
            let mut cmd = Command::new("pw-metadata");
            cmd.args(["-n", "default"]);
            match value {
                Some(v) => cmd.args(["0", key, v, "Spa:String:JSON"]),
                None => cmd.args(["-d", "0", key]),
            };
            let _ = cmd.stdout(Stdio::null()).status();
        }
        for name in ["ubikit-smoke-a", "ubikit-smoke-b", "ubikit-smoke-mic"] {
            destroy(name);
        }
    }
}

#[test]
fn real_pipewire_smoke() {
    if std::env::var("UBIKIT_AUDIO_SMOKE").as_deref() != Ok("1") {
        eprintln!("skipped: set UBIKIT_AUDIO_SMOKE=1 (make smoke-audio)");
        return;
    }
    let main_context = glib::MainContext::default();
    main_context.block_on(async {
        let backend = PulseBackend::new();
        backend.connect().await.expect("connect to pipewire-pulse");
        let mut cleanup = Cleanup {
            player: None,
            saved: CONFIGURED.iter().map(|k| (*k, configured(k))).collect(),
        };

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

        let wav = std::env::temp_dir().join("ubikit-smoke-silence.wav");
        silence(&wav, 30);
        cleanup.player = Some(
            Command::new("pw-play")
                .args([
                    "-P",
                    "{ application.id = \"ubikit.smoke\" application.name = \"Ubikit Smoke\" }",
                ])
                .args(["--target", "ubikit-smoke-a"])
                .arg(&wav)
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

        backend.set_stream_gain(id, 0.5).await.expect("gain");
        wait_for(&backend, "gain 0.5", |s| {
            s.streams
                .iter()
                .any(|st| st.id == id && (st.gain - 0.5).abs() < 0.01)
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
        wait_for(&backend, "moved to b", |s| {
            s.streams
                .iter()
                .any(|st| st.id == id && st.sink.as_deref() == Some("ubikit-smoke-b"))
        })
        .await;

        backend.clear_stream_target(id).await.expect("clear target");
        let a = node_id("node.name", "ubikit-smoke-a").expect("a id");
        run(&["wpctl", "set-default", &a.to_string()]);
        wait_for(&backend, "the stream to follow the new default", |s| {
            s.streams
                .iter()
                .any(|st| st.id == id && st.sink.as_deref() == Some("ubikit-smoke-a"))
        })
        .await;

        backend
            .set_default(Direction::Output, "ubikit-smoke-b")
            .await
            .expect("set default");
        wait_for(&backend, "default b", |s| {
            s.default_sink.as_deref() == Some("ubikit-smoke-b")
        })
        .await;

        backend
            .set_mute(Direction::Input, "ubikit-smoke-mic", true)
            .await
            .expect("mute mic");
        wait_for(&backend, "mic muted", |s| {
            s.source("ubikit-smoke-mic").is_some_and(|d| d.muted)
        })
        .await;
        backend
            .set_mute(Direction::Input, "ubikit-smoke-mic", false)
            .await
            .expect("unmute mic");
        wait_for(&backend, "mic unmuted", |s| {
            s.source("ubikit-smoke-mic").is_some_and(|d| !d.muted)
        })
        .await;

        backend
            .set_level(Direction::Output, "ubikit-smoke-a", 0.4)
            .await
            .expect("level");
        wait_for(&backend, "level 0.4", |s| {
            s.sink("ubikit-smoke-a")
                .is_some_and(|d| (d.level - 0.4).abs() < 0.01)
        })
        .await;

        drop(cleanup);
        backend.disconnect();
    });
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Which streams the mixer lists, and how they become per-app rows (§5.1.1).

use std::collections::BTreeMap;

use super::percent::is_unity;
use super::prefs::clean_id;
use super::{AppKey, Stream, StreamId};

const SERVER_BINARIES: [&str; 2] = ["pipewire", "wireplumber"];

/// Event sounds, Ubikit's own streams, the server's internal streams and
/// virtual/loopback nodes are never listed.
pub fn is_listable(props: &BTreeMap<String, String>, own_pid: u32) -> bool {
    let get = |k: &str| props.get(k).map(String::as_str);
    let event = get("media.role").is_some_and(|r| r.eq_ignore_ascii_case("event"))
        || props.contains_key("event.id");
    let own =
        get("application.process.id").and_then(|p| p.trim().parse::<u32>().ok()) == Some(own_pid);
    let server = get("application.process.binary").is_some_and(|b| SERVER_BINARIES.contains(&b));
    let virtual_node =
        get("node.virtual") == Some("true") || get("stream.is-loopback") == Some("true");
    !(event || own || server || virtual_node)
}

/// Persistent row key: application.id, then process binary, then app name.
pub fn app_key(props: &BTreeMap<String, String>) -> Option<AppKey> {
    [
        "application.id",
        "application.process.binary",
        "application.name",
    ]
    .iter()
    .find_map(|k| props.get(*k).and_then(|v| clean_id(v)))
}

pub fn display_name(props: &BTreeMap<String, String>) -> Option<String> {
    [
        "application.name",
        "application.process.binary",
        "media.name",
    ]
    .iter()
    .find_map(|k| {
        props
            .get(*k)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    })
}

/// All streams of one app.
#[derive(Clone, Debug, PartialEq)]
pub struct AppRow {
    pub key: AppKey,
    /// `false` for `stream:<id>` rows: adjustable for the session, never saved.
    pub persistent: bool,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub streams: Vec<StreamId>,
    /// At least one stream is not corked.
    pub playing: bool,
    pub max_gain: f64,
    /// At least one stream has its server-side mute switch on.
    pub any_muted: bool,
}

impl AppRow {
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.key)
    }
}

/// Listable streams grouped by key, sorted by lowercased label then key.
pub fn group_rows(streams: &[Stream], own_pid: u32) -> Vec<AppRow> {
    let mut rows: Vec<AppRow> = Vec::new();
    for s in streams.iter().filter(|s| is_listable(&s.props, own_pid)) {
        let (key, persistent) = match app_key(&s.props) {
            Some(k) => (k, true),
            None => (format!("stream:{}", s.id), false),
        };
        let i = match rows.iter().position(|r| r.key == key) {
            Some(i) => i,
            None => {
                rows.push(AppRow {
                    key,
                    persistent,
                    name: None,
                    icon: None,
                    streams: Vec::new(),
                    playing: false,
                    max_gain: 0.0,
                    any_muted: false,
                });
                rows.len() - 1
            }
        };
        let row = &mut rows[i];
        row.streams.push(s.id);
        row.playing |= !s.corked;
        row.max_gain = row.max_gain.max(s.gain);
        row.any_muted |= s.muted;
        if row.name.is_none() {
            row.name = display_name(&s.props);
        }
        if row.icon.is_none() {
            row.icon = s
                .props
                .get("application.icon_name")
                .and_then(|i| clean_id(i));
        }
    }
    rows.sort_by(|a, b| {
        a.label()
            .to_lowercase()
            .cmp(&b.label().to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    rows
}

/// "Hide inactive apps": a row stays visible while it plays, has a custom
/// volume or a saved route.
pub fn visible_when_hiding_inactive(playing: bool, volume: f64, routed: bool) -> bool {
    playing || !is_unity(volume) || routed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn stream(id: StreamId, pairs: &[(&str, &str)], gain: f64, corked: bool) -> Stream {
        Stream {
            id,
            props: props(pairs),
            sink: Some("s".into()),
            gain,
            muted: false,
            corked,
        }
    }

    #[test]
    fn key_prefers_app_id_then_binary_then_name() {
        let all = props(&[
            ("application.id", "org.mozilla.firefox"),
            ("application.process.binary", "firefox"),
            ("application.name", "Firefox"),
        ]);
        assert_eq!(app_key(&all).as_deref(), Some("org.mozilla.firefox"));
        let p = props(&[
            ("application.id", "  "),
            ("application.process.binary", "mpv"),
            ("application.name", "mpv Media Player"),
        ]);
        assert_eq!(app_key(&p).as_deref(), Some("mpv"));
        assert_eq!(
            app_key(&props(&[("application.name", "Game")])).as_deref(),
            Some("Game")
        );
        assert_eq!(app_key(&props(&[("media.name", "x")])), None);
    }

    #[test]
    fn display_name_falls_back_to_binary_then_media_name() {
        assert_eq!(
            display_name(&props(&[("application.name", "Firefox")])).as_deref(),
            Some("Firefox")
        );
        assert_eq!(
            display_name(&props(&[("application.process.binary", "mpv")])).as_deref(),
            Some("mpv")
        );
        assert_eq!(
            display_name(&props(&[("media.name", "Song")])).as_deref(),
            Some("Song")
        );
        assert_eq!(display_name(&props(&[])), None);
    }

    #[test]
    fn system_streams_are_not_listed() {
        assert!(is_listable(&props(&[("application.name", "A")]), 100));
        for excluded in [
            props(&[("media.role", "Event")]),
            props(&[("event.id", "bell")]),
            props(&[("application.process.id", "100")]),
            props(&[("application.process.binary", "wireplumber")]),
            props(&[("application.process.binary", "pipewire")]),
            props(&[("node.virtual", "true")]),
            props(&[("stream.is-loopback", "true")]),
        ] {
            assert!(!is_listable(&excluded, 100), "{excluded:?}");
        }
        assert!(is_listable(
            &props(&[("application.process.id", "101")]),
            100
        ));
    }

    #[test]
    fn streams_group_into_rows_by_key() {
        let streams = vec![
            stream(
                1,
                &[
                    ("application.id", "firefox"),
                    ("application.name", "Firefox"),
                ],
                0.5,
                true,
            ),
            stream(
                2,
                &[
                    ("application.id", "firefox"),
                    ("application.name", "Firefox"),
                ],
                0.8,
                false,
            ),
            stream(3, &[("media.name", "beep")], 1.0, true),
            stream(4, &[("event.id", "bell")], 1.0, false),
        ];
        let rows = group_rows(&streams, 1);
        assert_eq!(rows.len(), 2);
        // Sorted by label: "beep" < "Firefox".
        assert_eq!(rows[0].key, "stream:3");
        assert!(!rows[0].persistent);
        assert!(!rows[0].playing);
        assert_eq!(rows[0].label(), "beep");
        assert_eq!(rows[1].key, "firefox");
        assert_eq!(rows[1].streams, [1, 2]);
        assert!(rows[1].playing);
        assert_eq!(rows[1].max_gain, 0.8);
        assert!(rows[1].persistent);
    }

    #[test]
    fn same_named_apps_sort_by_key() {
        let streams = vec![
            stream(
                1,
                &[("application.id", "zz"), ("application.name", "Player")],
                1.0,
                true,
            ),
            stream(
                2,
                &[("application.id", "aa"), ("application.name", "player")],
                1.0,
                true,
            ),
        ];
        let keys: Vec<_> = group_rows(&streams, 1).into_iter().map(|r| r.key).collect();
        assert_eq!(keys, ["aa", "zz"]);
    }

    #[test]
    fn hide_inactive_keeps_playing_customized_or_routed_rows() {
        assert!(!visible_when_hiding_inactive(false, 1.0, false));
        assert!(visible_when_hiding_inactive(true, 1.0, false));
        assert!(visible_when_hiding_inactive(false, 0.5, false));
        assert!(visible_when_hiding_inactive(false, 1.002, true));
    }
}

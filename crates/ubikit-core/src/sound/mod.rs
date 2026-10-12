// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound rules shared by ubikitd and ubikit-settings. Pure functions over
//! plain data; nothing here talks to a sound server.

pub mod apps;
pub mod arrangement;
pub mod headphones;
pub mod input;
pub mod mic;
pub mod percent;
pub mod prefs;
pub mod priority;
pub mod switcher;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Sink or source name: the stable id PulseAudio/PipeWire keep across replugs.
pub type DeviceId = String;
/// Per-app row key (see `apps::app_key`).
pub type AppKey = String;
/// Sink-input index (= PipeWire global id).
pub type StreamId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Output,
    Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Builtin,
    Hardware,
    Virtual,
}

/// Mirror of libpulse's `DevicePortType` (only what Ubikit looks at).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortType {
    #[default]
    Unknown,
    Speaker,
    Headphones,
    Headset,
    Hdmi,
    Spdif,
    Usb,
    Bluetooth,
    Mic,
    Line,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Yes,
    No,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Port {
    pub name: String,
    pub description: String,
    pub port_type: PortType,
    pub available: Availability,
}

fn one() -> f64 {
    1.0
}

/// A sink or (non-monitor) source. The backend fills raw fields only; tier
/// and headphone decisions are computed from them by this module.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    /// `None`: no card (null sink, filter, loopback, combine).
    #[serde(default)]
    pub card_props: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub active_port: Option<Port>,
    #[serde(default)]
    pub ports: Vec<Port>,
    /// Highest channel / PA_VOLUME_NORM (cubic scale, 1.0 = 100%).
    #[serde(default = "one")]
    pub level: f64,
    #[serde(default)]
    pub muted: bool,
    /// In the RUNNING state (for a source: something is recording).
    #[serde(default)]
    pub running: bool,
}

impl Device {
    /// Present and usable: no ports, or at least one port not known to be unplugged.
    pub fn is_available(&self) -> bool {
        self.ports.is_empty() || self.ports.iter().any(|p| p.available != Availability::No)
    }

    /// What users see: the description, or the id when it is empty.
    pub fn name(&self) -> &str {
        if self.description.trim().is_empty() {
            &self.id
        } else {
            &self.description
        }
    }

    /// A property of the device, falling back to its card's.
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props
            .get(key)
            .or_else(|| self.card_props.as_ref().and_then(|c| c.get(key)))
            .map(String::as_str)
    }
}

/// One playback stream (sink-input).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stream {
    pub id: StreamId,
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    #[serde(default)]
    pub sink: Option<DeviceId>,
    /// Highest channel as linear amplitude (1.0 = 100%).
    #[serde(default = "one")]
    pub gain: f64,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub corked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    pub sinks: Vec<Device>,
    /// Monitor sources are never included.
    pub sources: Vec<Device>,
    pub streams: Vec<Stream>,
    pub default_sink: Option<DeviceId>,
    pub default_source: Option<DeviceId>,
}

impl Snapshot {
    pub fn sink(&self, id: &str) -> Option<&Device> {
        self.sinks.iter().find(|d| d.id == id)
    }

    pub fn source(&self, id: &str) -> Option<&Device> {
        self.sources.iter().find(|d| d.id == id)
    }

    pub fn devices(&self, dir: Direction) -> &[Device] {
        match dir {
            Direction::Output => &self.sinks,
            Direction::Input => &self.sources,
        }
    }

    pub fn default(&self, dir: Direction) -> Option<&str> {
        match dir {
            Direction::Output => self.default_sink.as_deref(),
            Direction::Input => self.default_source.as_deref(),
        }
    }
}

/// Output picker order (§5.1.9): current first, then by name (case-insensitive), then id.
pub fn sorted_outputs(sinks: &[Device], current: Option<&str>) -> Vec<Device> {
    let mut out = sinks.to_vec();
    out.sort_by(|a, b| {
        let a_cur = Some(a.id.as_str()) == current;
        let b_cur = Some(b.id.as_str()) == current;
        b_cur
            .cmp(&a_cur)
            .then_with(|| a.name().to_lowercase().cmp(&b.name().to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn dev(id: &str, description: &str) -> Device {
        Device {
            id: id.into(),
            description: description.into(),
            props: BTreeMap::new(),
            card_props: None,
            active_port: None,
            ports: Vec::new(),
            level: 1.0,
            muted: false,
            running: false,
        }
    }

    fn port(available: Availability) -> Port {
        Port {
            available,
            ..Port::default()
        }
    }

    #[test]
    fn availability_needs_one_usable_port() {
        let mut d = dev("a", "A");
        assert!(d.is_available());
        d.ports = vec![port(Availability::No)];
        assert!(!d.is_available());
        d.ports.push(port(Availability::Unknown));
        assert!(d.is_available());
    }

    #[test]
    fn names_fall_back_to_ids_and_props_to_the_card() {
        let mut d = dev("alsa_output.x", " ");
        assert_eq!(d.name(), "alsa_output.x");
        d.card_props = Some(BTreeMap::from([("device.bus".into(), "usb".into())]));
        assert_eq!(d.prop("device.bus"), Some("usb"));
        d.props.insert("device.bus".into(), "pci".into());
        assert_eq!(d.prop("device.bus"), Some("pci"));
    }

    #[test]
    fn outputs_sort_current_first_then_by_name() {
        let sinks = vec![
            dev("c", "beta"),
            dev("b", "Alpha"),
            dev("a", "alpha"),
            dev("z", "Zed"),
        ];
        let ids: Vec<_> = sorted_outputs(&sinks, Some("z"))
            .into_iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(ids, ["z", "a", "b", "c"]);
    }

    #[test]
    fn fixtures_deserialize_with_defaults() {
        let d: Device = serde_json::from_str(r#"{"id":"s","description":"S"}"#).unwrap();
        assert_eq!(d.level, 1.0);
        assert!(d.card_props.is_none());
        let s: Stream = serde_json::from_str(r#"{"id":7,"props":{"application.id":"a"}}"#).unwrap();
        assert_eq!((s.gain, s.corked, s.sink.clone()), (1.0, false, None));
        let snap: Snapshot = serde_json::from_str(r#"{"default_sink":"s"}"#).unwrap();
        assert_eq!(snap.default(Direction::Output), Some("s"));
        assert_eq!(serde_json::to_value(Direction::Input).unwrap(), "input");
    }
}

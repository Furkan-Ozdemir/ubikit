// SPDX-License-Identifier: GPL-3.0-or-later
//! Headphone detection and "lower volume when headphones disconnect" (R§3, §5.1.7).

use super::percent::UNITY_EPSILON;
use super::{Device, DeviceId, PortType};

const HINTS: [&str; 15] = [
    "headphone",
    "headset",
    "earphone",
    "earbud",
    "airpod",
    "earpod",
    "galaxy buds",
    "pixel buds",
    "beats",
    "bose qc",
    "sony wh",
    "sony wf",
    "jabra",
    "soundcore",
    "kulaklik",
];

fn fold(c: char) -> Option<char> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ı' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'ş' => 's',
        'ğ' => 'g',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        '\u{300}'..='\u{36f}' => return None, // combining marks (e.g. from 'İ'.to_lowercase())
        c => c,
    })
}

/// Lowercase, accent-folded, non-alphanumerics as single spaces.
pub fn normalize(text: &str) -> String {
    let folded: String = text.to_lowercase().chars().filter_map(fold).collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Port type first, then a clear form factor, then a name heuristic
/// (also used for ambiguous form factors such as hands-free or portable).
pub fn looks_like_headphones(d: &Device) -> bool {
    let port_type = d.active_port.as_ref().map(|p| p.port_type);
    if matches!(port_type, Some(PortType::Headphones | PortType::Headset)) {
        return true;
    }
    if let Some(ff) = d
        .prop("device.form_factor")
        .or_else(|| d.prop("device.form-factor"))
    {
        match ff {
            "headphone" | "headset" => return true,
            // Clearly not headphones; the name must not overrule these.
            "speaker" | "internal" | "tv" | "car" | "hifi" | "computer" | "webcam"
            | "microphone" => return false,
            // hands-free, portable, unknown or empty: let the name decide.
            _ => {}
        }
    }
    if matches!(
        port_type,
        Some(PortType::Speaker | PortType::Hdmi | PortType::Spdif)
    ) {
        return false;
    }
    let port_text = d
        .active_port
        .as_ref()
        .map(|p| p.description.as_str())
        .unwrap_or("");
    let haystack = normalize(&format!("{} {} {}", d.description, d.id, port_text));
    HINTS.iter().any(|h| haystack.contains(h))
}

#[derive(Clone, Debug, PartialEq)]
pub struct RestorePoint {
    pub device: DeviceId,
    pub port: Option<String>,
    pub saved: f64,
    pub applied: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeadphoneGuard {
    pub last_lowered_for: Option<DeviceId>,
    pub restore: Option<RestorePoint>,
}

/// The default output and the sinks of one snapshot.
pub struct OutputView<'a> {
    pub default: Option<&'a str>,
    pub sinks: &'a [Device],
}

impl OutputView<'_> {
    fn default_device(&self) -> Option<&Device> {
        let id = self.default?;
        self.sinks.iter().find(|d| d.id == id)
    }
}

impl HeadphoneGuard {
    /// Compares two consecutive views; returns a level to write.
    pub fn step(
        &mut self,
        enabled: bool,
        percent: u32,
        prev: &OutputView,
        now: &OutputView,
    ) -> Option<(DeviceId, f64)> {
        let now_dev = now.default_device();
        if let Some(d) = now_dev {
            if looks_like_headphones(d) {
                self.last_lowered_for = None;
                return self.take_restore(now.sinks);
            }
        }
        if !enabled {
            return None;
        }
        let prev_dev = prev.default_device()?;
        if !looks_like_headphones(prev_dev) {
            return None;
        }
        if now
            .sinks
            .iter()
            .any(|d| d.id == prev_dev.id && looks_like_headphones(d))
        {
            return None;
        }
        let now_dev = now_dev?;
        if self.last_lowered_for.as_deref() == Some(now_dev.id.as_str()) {
            return None;
        }
        let level = f64::from(percent.clamp(10, 100)) / 100.0;
        self.last_lowered_for = Some(now_dev.id.clone());
        self.restore = (now_dev.level > level).then(|| RestorePoint {
            device: now_dev.id.clone(),
            port: now_dev.active_port.as_ref().map(|p| p.name.clone()),
            saved: now_dev.level,
            applied: level,
        });
        Some((now_dev.id.clone(), level))
    }

    /// Restores the saved level if the device is back on the same port and
    /// still at the level Ubikit applied. The point is dropped either way.
    pub fn take_restore(&mut self, sinks: &[Device]) -> Option<(DeviceId, f64)> {
        let point = self.restore.take()?;
        let d = sinks.iter().find(|d| d.id == point.device)?;
        let port = d.active_port.as_ref().map(|p| p.name.clone());
        (port == point.port && (d.level - point.applied).abs() < UNITY_EPSILON)
            .then_some((point.device, point.saved))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::tests::dev;
    use crate::sound::{Availability, Port, PortType};

    fn port(name: &str, t: PortType) -> Port {
        Port {
            name: name.into(),
            description: name.into(),
            port_type: t,
            available: Availability::Yes,
        }
    }
    fn with_port(mut d: Device, name: &str, t: PortType) -> Device {
        d.active_port = Some(port(name, t));
        d
    }
    fn with_ff(mut d: Device, ff: &str) -> Device {
        d.props.insert("device.form_factor".into(), ff.into());
        d
    }

    #[test]
    fn normalize_folds_case_accents_and_punctuation() {
        assert_eq!(normalize("Sony  WH-1000XM4"), "sony wh 1000xm4");
        assert_eq!(normalize("Kulaklık (Bluetooth)"), "kulaklik bluetooth");
        assert_eq!(normalize("Écouteurs"), "ecouteurs");
    }

    #[test]
    fn detects_common_headphones() {
        assert!(looks_like_headphones(&dev(
            "bluez_output.AA",
            "AirPods Pro"
        )));
        assert!(looks_like_headphones(&dev(
            "bluez_output.BB",
            "Galaxy Buds2"
        )));
        assert!(looks_like_headphones(&dev(
            "bluez_output.CC",
            "Bose QC35 II"
        )));
        assert!(looks_like_headphones(&dev(
            "bluez_output.DD",
            "Sony WH-1000XM4"
        )));
        assert!(looks_like_headphones(&with_port(
            dev("alsa_output.pci", "Built-in Audio"),
            "analog-output-headphones",
            PortType::Headphones
        )));
        assert!(looks_like_headphones(&with_ff(
            dev("usb", "USB Audio"),
            "headset"
        )));
    }

    #[test]
    fn rejects_speakers() {
        let speaker = with_ff(
            with_port(
                dev("alsa_output.pci", "Built-in Audio Analog Stereo"),
                "analog-output-speaker",
                PortType::Speaker,
            ),
            "internal",
        );
        assert!(!looks_like_headphones(&speaker));
        assert!(!looks_like_headphones(&with_ff(
            dev("bluez_output.EE", "JBL Flip 5"),
            "speaker"
        )));
        assert!(!looks_like_headphones(&dev(
            "ubikit-test-spk",
            "Ubikit Test Speakers"
        )));
    }

    #[test]
    fn port_type_wins_over_form_factor_which_wins_over_names() {
        let jack = with_ff(
            with_port(
                dev("alsa_output.pci", "Built-in Audio"),
                "analog-output-headphones",
                PortType::Headphones,
            ),
            "internal",
        );
        assert!(looks_like_headphones(&jack));
        assert!(!looks_like_headphones(&with_ff(
            dev("x", "Headphones Adapter"),
            "speaker"
        )));
        assert!(!looks_like_headphones(&with_port(
            dev("x", "Headphones over HDMI"),
            "hdmi-output-0",
            PortType::Hdmi
        )));
    }

    #[test]
    fn ambiguous_form_factors_fall_back_to_the_name() {
        assert!(looks_like_headphones(&with_ff(
            dev("bluez_output.FF", "AirPods Pro"),
            "hands-free"
        )));
        assert!(!looks_like_headphones(&with_ff(
            dev("bluez_output.GG", "Portable Speaker"),
            "portable"
        )));
        assert!(looks_like_headphones(&with_ff(
            dev("bluez_output.HH", "Galaxy Buds2"),
            "portable"
        )));
        assert!(looks_like_headphones(&with_ff(
            dev("bluez_output.II", "Sony WH-1000XM4"),
            ""
        )));
        assert!(!looks_like_headphones(&with_ff(
            dev("bluez_output.JJ", "Headphones Dock"),
            "speaker"
        )));
        for ff in [
            "internal",
            "tv",
            "car",
            "hifi",
            "computer",
            "webcam",
            "microphone",
        ] {
            assert!(
                !looks_like_headphones(&with_ff(dev("x", "Headset Thing"), ff)),
                "{ff}"
            );
        }
    }

    fn hp() -> Device {
        with_ff(dev("hp", "Ubikit Test Headphones"), "headphone")
    }
    fn spk(level: f64) -> Device {
        Device {
            level,
            ..dev("spk", "Ubikit Test Speakers")
        }
    }

    #[test]
    fn lowers_once_and_remembers_a_higher_level() {
        let mut g = HeadphoneGuard::default();
        let before = [hp(), spk(0.8)];
        let after = [spk(0.8)];
        let prev = OutputView {
            default: Some("hp"),
            sinks: &before,
        };
        let now = OutputView {
            default: Some("spk"),
            sinks: &after,
        };
        assert_eq!(g.step(true, 25, &prev, &now), Some(("spk".into(), 0.25)));
        assert_eq!(
            g.restore,
            Some(RestorePoint {
                device: "spk".into(),
                port: None,
                saved: 0.8,
                applied: 0.25
            })
        );
        // Same new default again (no headphones in between): no second lowering.
        assert_eq!(g.step(true, 25, &prev, &now), None);
        // Disabled or not coming from headphones: nothing.
        let mut off = HeadphoneGuard::default();
        assert_eq!(off.step(false, 25, &prev, &now), None);
        let from_spk = OutputView {
            default: Some("spk"),
            sinks: &after,
        };
        assert_eq!(
            HeadphoneGuard::default().step(true, 25, &from_spk, &now),
            None
        );
    }

    #[test]
    fn quieter_speakers_are_set_but_not_restored() {
        let mut g = HeadphoneGuard::default();
        let before = [hp(), spk(0.1)];
        let after = [spk(0.1)];
        let r = g.step(
            true,
            25,
            &OutputView {
                default: Some("hp"),
                sinks: &before,
            },
            &OutputView {
                default: Some("spk"),
                sinks: &after,
            },
        );
        assert_eq!(r, Some(("spk".into(), 0.25)));
        assert_eq!(g.restore, None);
    }

    #[test]
    fn restores_when_headphones_return_unless_the_user_changed_it() {
        let mut g = HeadphoneGuard::default();
        let before = [hp(), spk(0.8)];
        let after = [spk(0.8)];
        g.step(
            true,
            25,
            &OutputView {
                default: Some("hp"),
                sinks: &before,
            },
            &OutputView {
                default: Some("spk"),
                sinks: &after,
            },
        );
        let lowered = [spk(0.25), hp()];
        let back = g.step(
            true,
            25,
            &OutputView {
                default: Some("spk"),
                sinks: &lowered,
            },
            &OutputView {
                default: Some("hp"),
                sinks: &lowered,
            },
        );
        assert_eq!(back, Some(("spk".into(), 0.8)));
        assert_eq!(g.last_lowered_for, None);
        assert_eq!(g.restore, None);

        let mut g = HeadphoneGuard::default();
        g.step(
            true,
            25,
            &OutputView {
                default: Some("hp"),
                sinks: &before,
            },
            &OutputView {
                default: Some("spk"),
                sinks: &after,
            },
        );
        let changed = [spk(0.5), hp()];
        assert_eq!(
            g.step(
                true,
                25,
                &OutputView {
                    default: Some("spk"),
                    sinks: &changed
                },
                &OutputView {
                    default: Some("hp"),
                    sinks: &changed
                }
            ),
            None
        );
        assert_eq!(g.restore, None);
    }

    #[test]
    fn same_sink_port_change_lowers_but_skips_the_restore() {
        let jack_hp = Device {
            level: 0.7,
            ..with_port(
                dev("pci", "Built-in"),
                "analog-output-headphones",
                PortType::Headphones,
            )
        };
        let jack_spk = Device {
            level: 0.7,
            ..with_port(
                dev("pci", "Built-in"),
                "analog-output-speaker",
                PortType::Speaker,
            )
        };
        let mut g = HeadphoneGuard::default();
        let r = g.step(
            true,
            25,
            &OutputView {
                default: Some("pci"),
                sinks: std::slice::from_ref(&jack_hp),
            },
            &OutputView {
                default: Some("pci"),
                sinks: std::slice::from_ref(&jack_spk),
            },
        );
        assert_eq!(r, Some(("pci".into(), 0.25)));
        let replugged = Device {
            level: 0.25,
            ..jack_hp.clone()
        };
        let r = g.step(
            true,
            25,
            &OutputView {
                default: Some("pci"),
                sinks: std::slice::from_ref(&jack_spk),
            },
            &OutputView {
                default: Some("pci"),
                sinks: std::slice::from_ref(&replugged),
            },
        );
        assert_eq!(r, None);
    }

    #[test]
    fn stopping_restores_like_a_returning_headphone() {
        let mut g = HeadphoneGuard::default();
        let before = [hp(), spk(0.8)];
        let after = [spk(0.8)];
        g.step(
            true,
            25,
            &OutputView {
                default: Some("hp"),
                sinks: &before,
            },
            &OutputView {
                default: Some("spk"),
                sinks: &after,
            },
        );
        assert_eq!(g.take_restore(&[spk(0.25)]), Some(("spk".into(), 0.8)));
        assert_eq!(g.take_restore(&[spk(0.25)]), None);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! One-click starting points for the Features hub. Applying a preset installs
//! its implemented features and uninstalls the rest; settings are kept.

use crate::catalog::n_;

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub features: &'static [&'static str],
}

pub static PRESETS: &[Preset] = &[
    Preset {
        id: "essential",
        name: n_("Essential"),
        description: n_(
            "Volume mixer, output switcher, microphone mute, Keep Awake and the system monitor.",
        ),
        features: &[
            "mixer",
            "sound_output_switcher",
            "mic_mute",
            "keep_awake",
            "monitor_cpu",
            "monitor_gpu",
            "monitor_memory",
            "monitor_network",
            "monitor_disk",
            "monitor_power",
        ],
    },
    Preset {
        id: "battery",
        name: n_("Battery"),
        description: n_("A lean monitor with nothing that listens to input."),
        features: &["monitor_cpu", "monitor_memory", "monitor_power"],
    },
];

pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    #[test]
    fn presets_reference_visible_features() {
        assert_eq!(PRESETS.len(), 2);
        for p in PRESETS {
            for id in p.features {
                assert!(
                    catalog::find(id).unwrap().visible(),
                    "preset {} has hidden {}",
                    p.id,
                    id
                );
            }
        }
    }

    #[test]
    fn find_by_id() {
        assert_eq!(find("essential").unwrap().features.len(), 10);
        assert!(find("nope").is_none());
    }
}

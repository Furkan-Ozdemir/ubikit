// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio device priority lists (R§5.3, §5.3.1–5.3.2). Enforcement timing
//! (baseline, 250 ms settle, 2 s placement) lives in the daemon feature.

use std::collections::BTreeMap;

use super::{Device, DeviceId, PortType, Tier};

pub const MAX_ENTRIES: usize = 64;

/// True for a name, port or profile that points at HDMI, DisplayPort or S/PDIF.
fn is_digital_hint(text: &str) -> bool {
    let t = text.to_lowercase();
    ["hdmi", "displayport", "iec958", "spdif", "s/pdif"]
        .iter()
        .any(|h| t.contains(h))
}

/// virtual: no card; hardware: HDMI/DisplayPort/S/PDIF (checked first, as
/// Intel HDA marks every port of its card `internal`) and everything that is
/// not on-board; builtin: internal form factor, or an analog PCI card.
pub fn tier(d: &Device) -> Tier {
    if d.card_props.is_none() {
        return Tier::Virtual;
    }
    let digital = d.active_port.as_ref().is_some_and(|p| {
        matches!(p.port_type, PortType::Hdmi | PortType::Spdif)
            || is_digital_hint(&p.name)
            || is_digital_hint(&p.description)
    }) || is_digital_hint(&d.id)
        || d.prop("device.profile.name").is_some_and(is_digital_hint);
    if digital {
        return Tier::Hardware;
    }
    let form = d
        .prop("device.form_factor")
        .or_else(|| d.prop("device.form-factor"));
    if form == Some("internal") || d.prop("device.bus") == Some("pci") {
        return Tier::Builtin;
    }
    Tier::Hardware
}

fn rank(t: Tier) -> u8 {
    match t {
        Tier::Builtin => 0,
        Tier::Hardware => 1,
        Tier::Virtual => 2,
    }
}

/// First list for an empty setting: the current device, then builtin,
/// hardware and virtual devices, each in server order. Only available ones.
pub fn seed(devices: &[Device], current: Option<&str>) -> Vec<DeviceId> {
    let mut avail: Vec<&Device> = devices.iter().filter(|d| d.is_available()).collect();
    avail.sort_by_key(|d| (Some(d.id.as_str()) != current, rank(tier(d))));
    avail
        .into_iter()
        .take(MAX_ENTRIES)
        .map(|d| d.id.clone())
        .collect()
}

/// Where a device that settled unplaced goes: the top if it is current;
/// the end if it is virtual; otherwise just above the first virtual entry.
/// `tier_of` must report entries that are not connected as `Hardware`.
pub fn place_new(
    list: &[DeviceId],
    id: &str,
    is_current: bool,
    tier_of: &dyn Fn(&str) -> Tier,
) -> Vec<DeviceId> {
    let mut out = list.to_vec();
    if out.iter().any(|x| x == id) {
        return out;
    }
    if is_current {
        out.insert(0, id.to_string());
    } else if tier_of(id) == Tier::Virtual {
        out.push(id.to_string());
    } else {
        let at = out
            .iter()
            .position(|x| tier_of(x) == Tier::Virtual)
            .unwrap_or(out.len());
        out.insert(at, id.to_string());
    }
    out.truncate(MAX_ENTRIES);
    out
}

/// The first listed device that is connected and available.
pub fn target(list: &[DeviceId], devices: &[Device]) -> Option<DeviceId> {
    list.iter()
        .find(|id| devices.iter().any(|d| &d.id == *id && d.is_available()))
        .cloned()
}

/// Moves `id` to `index` (clamped). Unknown ids leave the list unchanged.
pub fn move_to(list: &[DeviceId], id: &str, index: usize) -> Vec<DeviceId> {
    let mut out = list.to_vec();
    let Some(from) = out.iter().position(|x| x == id) else {
        return out;
    };
    let item = out.remove(from);
    out.insert(index.min(out.len()), item);
    out
}

/// Last known names for every listed id: live names win, old names are
/// kept for disconnected entries, ids in no list are dropped.
pub fn device_names(
    old: &BTreeMap<DeviceId, String>,
    lists: &[&[DeviceId]],
    devices: &[Device],
) -> BTreeMap<DeviceId, String> {
    let mut out = BTreeMap::new();
    for id in lists.iter().flat_map(|l| l.iter()) {
        let name = devices
            .iter()
            .find(|d| &d.id == id)
            .map(|d| d.name().to_string())
            .or_else(|| old.get(id).cloned());
        if let Some(name) = name {
            out.insert(id.clone(), name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::tests::dev;
    use crate::sound::{Availability, Port, PortType};

    fn card(pairs: &[(&str, &str)]) -> Option<BTreeMap<String, String>> {
        Some(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    fn builtin(id: &str) -> Device {
        Device {
            card_props: card(&[("device.form_factor", "internal"), ("device.bus", "pci")]),
            ..dev(id, id)
        }
    }
    fn hdmi(id: &str) -> Device {
        Device {
            card_props: card(&[("device.bus", "pci")]),
            active_port: Some(Port {
                port_type: PortType::Hdmi,
                available: Availability::Yes,
                ..Port::default()
            }),
            ..dev(id, id)
        }
    }
    fn usb(id: &str) -> Device {
        Device {
            card_props: card(&[("device.bus", "usb")]),
            ..dev(id, id)
        }
    }
    fn virt(id: &str) -> Device {
        dev(id, id)
    }

    #[test]
    fn tiers_follow_card_bus_and_port() {
        assert_eq!(
            tier(&builtin("alsa_output.pci-0000_00_1f.3.analog-stereo")),
            Tier::Builtin
        );
        assert_eq!(
            tier(&hdmi("alsa_output.pci-0000_01_00.1.hdmi-stereo")),
            Tier::Hardware
        );
        let mut pci_analog = usb("alsa_output.pci-x.analog-stereo");
        pci_analog.card_props = card(&[("device.bus", "pci")]);
        assert_eq!(tier(&pci_analog), Tier::Builtin);
        let mut spdif = pci_analog.clone();
        spdif.id = "alsa_output.pci-x.iec958-stereo".into();
        assert_eq!(tier(&spdif), Tier::Hardware);
        assert_eq!(tier(&usb("alsa_output.usb-x")), Tier::Hardware);
        assert_eq!(tier(&virt("ubikit-test-x")), Tier::Virtual);
    }

    #[test]
    fn on_board_hdmi_is_hardware_even_on_an_internal_card() {
        // Intel HDA reports form_factor=internal for every port of the card.
        let mut by_port = builtin("alsa_output.pci-0000_00_1f.3.analog-stereo");
        by_port.active_port = Some(Port {
            port_type: PortType::Hdmi,
            ..Port::default()
        });
        assert_eq!(tier(&by_port), Tier::Hardware);
        let mut by_port_name = builtin("alsa_output.pci-0000_00_1f.3.analog-stereo");
        by_port_name.active_port = Some(Port {
            name: "hdmi-output-1".into(),
            description: "DisplayPort / HDMI Output".into(),
            ..Port::default()
        });
        assert_eq!(tier(&by_port_name), Tier::Hardware);
        assert_eq!(
            tier(&builtin("alsa_output.pci-0000_00_1f.3.hdmi-stereo-extra1")),
            Tier::Hardware
        );
        assert_eq!(
            tier(&builtin("alsa_output.pci-0000_00_1f.3.iec958-stereo")),
            Tier::Hardware
        );
        let mut profile = builtin("alsa_output.pci-0000_00_1f.3.stereo");
        profile
            .card_props
            .as_mut()
            .unwrap()
            .insert("device.profile.name".into(), "hdmi-stereo".into());
        assert_eq!(tier(&profile), Tier::Hardware);
        // The analog output of the same card stays builtin.
        assert_eq!(
            tier(&builtin("alsa_output.pci-0000_00_1f.3.analog-stereo")),
            Tier::Builtin
        );
    }

    #[test]
    fn device_properties_take_precedence_over_the_card() {
        let mut d = builtin("alsa_output.pci-x.analog-stereo");
        d.props
            .insert("device.form_factor".into(), "headset".into());
        d.props.insert("device.bus".into(), "usb".into());
        assert_eq!(tier(&d), Tier::Hardware);
    }

    #[test]
    fn seed_puts_current_then_builtin_hardware_virtual() {
        let devices = vec![virt("v"), usb("u"), builtin("b"), hdmi("h")];
        assert_eq!(seed(&devices, Some("h")), ["h", "b", "u", "v"]);
        assert_eq!(seed(&devices, None), ["b", "u", "h", "v"]);
    }

    #[test]
    fn a_virtual_device_in_use_leads_the_new_list() {
        let devices = vec![builtin("b"), virt("v")];
        let list = seed(&devices, Some("v"));
        assert_eq!(list, ["v", "b"]);
        // Installing changes nothing: the target is the current device.
        assert_eq!(target(&list, &devices).as_deref(), Some("v"));
    }

    #[test]
    fn unavailable_devices_are_not_seeded_but_are_skipped_by_target() {
        let mut gone = usb("u");
        gone.ports = vec![Port {
            available: Availability::No,
            ..Port::default()
        }];
        let devices = vec![gone, builtin("b")];
        assert_eq!(seed(&devices, None), ["b"]);
        let list: Vec<DeviceId> = ["x", "u", "b"].iter().map(|s| s.to_string()).collect();
        assert_eq!(target(&list, &devices).as_deref(), Some("b"));
        assert_eq!(target(&[], &devices), None);
    }

    #[test]
    fn new_devices_are_placed_by_rule() {
        let list: Vec<DeviceId> = ["b", "u", "v1", "v2"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let tiers = |id: &str| {
            if id.starts_with('v') {
                Tier::Virtual
            } else {
                Tier::Hardware
            }
        };
        assert_eq!(
            place_new(&list, "n", false, &tiers),
            ["b", "u", "n", "v1", "v2"]
        );
        assert_eq!(
            place_new(&list, "n", true, &tiers),
            ["n", "b", "u", "v1", "v2"]
        );
        assert_eq!(
            place_new(&list, "v3", false, &tiers),
            ["b", "u", "v1", "v2", "v3"]
        );
        assert_eq!(
            place_new(&list, "v3", true, &tiers),
            ["v3", "b", "u", "v1", "v2"]
        );
        assert_eq!(place_new(&list, "u", true, &tiers), list);
        let hw_only: Vec<DeviceId> = vec!["b".into()];
        assert_eq!(place_new(&hw_only, "n", false, &tiers), ["b", "n"]);
    }

    #[test]
    fn lists_are_capped_at_64() {
        let list: Vec<DeviceId> = (0..64).map(|i| format!("d{i:02}")).collect();
        let out = place_new(&list, "new", true, &|_| Tier::Hardware);
        assert_eq!(out.len(), 64);
        assert_eq!(out[0], "new");
        assert!(!out.contains(&"d63".to_string()));
    }

    #[test]
    fn move_to_clamps_the_index() {
        let list: Vec<DeviceId> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(move_to(&list, "c", 0), ["c", "a", "b"]);
        assert_eq!(move_to(&list, "a", 99), ["b", "c", "a"]);
        assert_eq!(move_to(&list, "zz", 0), list);
    }

    #[test]
    fn names_are_refreshed_and_pruned() {
        let old = BTreeMap::from([
            ("gone".to_string(), "Old Headset".to_string()),
            ("unlisted".to_string(), "X".to_string()),
        ]);
        let outputs: Vec<DeviceId> = vec!["b".into(), "gone".into()];
        let inputs: Vec<DeviceId> = vec!["m".into()];
        let devices = vec![dev("b", "Built-in"), dev("m", "")];
        let names = device_names(&old, &[&outputs, &inputs], &devices);
        assert_eq!(
            names,
            BTreeMap::from([
                ("b".to_string(), "Built-in".to_string()),
                ("gone".to_string(), "Old Headset".to_string()),
                ("m".to_string(), "m".to_string()),
            ])
        );
    }
}

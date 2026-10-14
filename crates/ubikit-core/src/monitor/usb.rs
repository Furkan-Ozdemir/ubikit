// SPDX-License-Identifier: GPL-3.0-or-later
//! External USB peripherals (§3.8, §4.13, D24): no root hubs, hubs (class 9)
//! or billboards (0x11), nothing built in (`removable == fixed` or
//! `port/connect_type == hardwired`), non-zero ids.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsbView {
    /// Directory name under /sys/bus/usb/devices (`1-2`, `usb1`).
    pub sysname: String,
    pub vendor: u16,
    pub product: u16,
    pub class: u8,
    pub serial: Option<String>,
    /// `product` file.
    pub name: Option<String>,
    pub manufacturer: Option<String>,
    pub removable: Option<String>,
    pub connect_type: Option<String>,
    pub busnum: u32,
    pub devpath: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsbDevice {
    pub id: String,
    /// Empty when the device has no product string ("USB Device" in the UI).
    pub name: String,
    pub vendor: Option<String>,
}

fn is_root_hub(sysname: &str) -> bool {
    sysname
        .strip_prefix("usb")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn counts(d: &UsbView) -> bool {
    !d.sysname.contains(':')
        && !is_root_hub(&d.sysname)
        && d.vendor != 0
        && d.product != 0
        && d.class != 0x09
        && d.class != 0x11
        && d.removable.as_deref() != Some("fixed")
        && d.connect_type.as_deref() != Some("hardwired")
}

fn id_of(d: &UsbView) -> String {
    match d.serial.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(serial) => format!("{:04x}:{:04x}:{serial}", d.vendor, d.product),
        None => format!(
            "{:04x}:{:04x}@{}-{}",
            d.vendor, d.product, d.busnum, d.devpath
        ),
    }
}

/// Filtered, de-duplicated by id, sorted by name (case-insensitive) then id.
pub fn connected_devices(list: &[UsbView]) -> Vec<UsbDevice> {
    let mut out: Vec<UsbDevice> = Vec::new();
    for d in list.iter().filter(|d| counts(d)) {
        let id = id_of(d);
        if out.iter().any(|o| o.id == id) {
            continue;
        }
        out.push(UsbDevice {
            id,
            name: d.name.clone().unwrap_or_default().trim().to_string(),
            vendor: d
                .manufacturer
                .clone()
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty()),
        });
    }
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(
        sysname: &str,
        vid: u16,
        pid: u16,
        class: u8,
        removable: &str,
        connect: Option<&str>,
        name: &str,
    ) -> UsbView {
        UsbView {
            sysname: sysname.into(),
            vendor: vid,
            product: pid,
            class,
            name: Some(name.into()),
            removable: Some(removable.into()),
            connect_type: connect.map(str::to_string),
            busnum: 1,
            devpath: sysname.trim_start_matches("1-").into(),
            ..Default::default()
        }
    }

    fn this_machine() -> Vec<UsbView> {
        let mut receiver = dev(
            "1-2",
            0x046d,
            0xc52b,
            0,
            "removable",
            Some("hotplug"),
            "USB Receiver",
        );
        receiver.manufacturer = Some("Logitech".into());
        vec![
            dev(
                "usb1",
                0x1d6b,
                0x0002,
                9,
                "unknown",
                None,
                "xHCI Host Controller",
            ),
            dev(
                "usb2",
                0x1d6b,
                0x0003,
                9,
                "unknown",
                None,
                "xHCI Host Controller",
            ),
            receiver,
            dev(
                "1-5",
                0x0c45,
                0x6718,
                0xef,
                "fixed",
                Some("hardwired"),
                "Integrated_Webcam_HD",
            ),
            dev(
                "1-9",
                0x27c6,
                0x5381,
                0xef,
                "fixed",
                Some("hardwired"),
                "Goodix Fingerprint",
            ),
            dev("1-14", 0x8087, 0x0aaa, 0xe0, "fixed", Some("not used"), ""),
            dev(
                "1-2:1.0",
                0x046d,
                0xc52b,
                0,
                "removable",
                None,
                "USB Receiver",
            ),
        ]
    }

    #[test]
    fn only_the_logitech_receiver_counts_here() {
        let out = connected_devices(&this_machine());
        assert_eq!(
            out,
            vec![UsbDevice {
                id: "046d:c52b@1-2".into(),
                name: "USB Receiver".into(),
                vendor: Some("Logitech".into()),
            }]
        );
    }

    #[test]
    fn hubs_billboards_and_zero_ids_are_skipped() {
        let hub = dev(
            "1-3",
            0x05e3,
            0x0610,
            9,
            "removable",
            Some("hotplug"),
            "Hub",
        );
        let billboard = dev(
            "1-4",
            0x1234,
            0x0001,
            0x11,
            "removable",
            Some("hotplug"),
            "Billboard",
        );
        let zero = dev("1-6", 0, 0x0001, 0, "removable", Some("hotplug"), "Zero");
        let hardwired_only = dev(
            "1-7",
            0x1111,
            0x2222,
            0,
            "removable",
            Some("hardwired"),
            "Cam",
        );
        assert!(connected_devices(&[hub, billboard, zero, hardwired_only]).is_empty());
    }

    #[test]
    fn serials_ids_dedupe_and_order() {
        let mut a = dev(
            "1-3",
            0x0781,
            0x5581,
            0,
            "removable",
            Some("hotplug"),
            "ultra",
        );
        a.serial = Some("4C53".into());
        let mut a_again = a.clone();
        a_again.sysname = "2-1".into();
        let b = dev(
            "1-4",
            0x046d,
            0xc077,
            0,
            "removable",
            Some("hotplug"),
            "Mouse",
        );
        let nameless = UsbView {
            name: None,
            ..dev("1-5", 0x1209, 0x0001, 0, "removable", None, "")
        };
        let out = connected_devices(&[a, a_again, b, nameless]);
        let ids: Vec<_> = out.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["1209:0001@1-5", "046d:c077@1-4", "0781:5581:4C53"]);
        assert_eq!(out[0].name, "");
    }
}

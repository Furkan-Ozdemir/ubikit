// SPDX-License-Identifier: GPL-3.0-or-later
//! Network rates and addresses (§4.9). Only interfaces with a sysfs `device`
//! link count (D17): no loopback, bridges, VPN tunnels or containers.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

pub const NET_MAX_GAP: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NetCounters {
    pub rx: u64,
    pub tx: u64,
}

/// `/proc/net/dev`: two header lines, then `name: rx_bytes … (8 more) tx_bytes …`.
pub fn parse_net_dev(text: &str) -> BTreeMap<String, NetCounters> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let nums: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        if nums.len() >= 9 {
            out.insert(
                name.trim().to_string(),
                NetCounters {
                    rx: nums[0],
                    tx: nums[8],
                },
            );
        }
    }
    out
}

/// Byte rates between samples. The first sample and gaps over 10 s give
/// `None` and a new baseline; a counter that went back counts 0; session
/// totals only grow, and survive `None` ticks.
#[derive(Clone, Debug, Default)]
pub struct RateMeter {
    prev: Option<(BTreeMap<String, NetCounters>, Mono)>,
    pub session_down: u64,
    pub session_up: u64,
}

impl RateMeter {
    pub fn update(
        &mut self,
        counters: Option<&BTreeMap<String, NetCounters>>,
        now: Mono,
    ) -> Option<(f64, f64)> {
        let cur = counters?;
        let (prev, at) = self.prev.replace((cur.clone(), now))?;
        let dt = now.saturating_sub(at);
        if dt.is_zero() || dt > NET_MAX_GAP {
            return None;
        }
        let (mut down, mut up) = (0u64, 0u64);
        for (name, c) in cur {
            if let Some(p) = prev.get(name) {
                down += c.rx.saturating_sub(p.rx);
                up += c.tx.saturating_sub(p.tx);
            }
        }
        self.session_down += down;
        self.session_up += up;
        let secs = dt.as_secs_f64();
        Some((down as f64 / secs, up as f64 / secs))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IfaceKind {
    Wifi,
    Ethernet,
    Wwan,
    #[default]
    Other,
}

impl IfaceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            IfaceKind::Wifi => "wifi",
            IfaceKind::Ethernet => "ethernet",
            IfaceKind::Wwan => "wwan",
            IfaceKind::Other => "other",
        }
    }
}

/// Wi-Fi and Ethernet both report ARPHRD_ETHER (1) here; `wireless/` or
/// `DEVTYPE=wlan` tells them apart.
pub fn iface_kind(wireless: bool, arphrd: Option<u32>, devtype: Option<&str>) -> IfaceKind {
    if wireless || devtype == Some("wlan") {
        IfaceKind::Wifi
    } else if devtype == Some("wwan") {
        IfaceKind::Wwan
    } else if arphrd == Some(1) {
        IfaceKind::Ethernet
    } else {
        IfaceKind::Other
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IfaceInfo {
    pub name: String,
    /// Has a sysfs `device` link.
    pub physical: bool,
    pub kind: IfaceKind,
    /// IFF_UP and IFF_RUNNING.
    pub up_running: bool,
    pub ipv4: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Address {
    pub address: String,
    pub interface: String,
    pub kind: IfaceKind,
}

/// One row per IPv4 address of a physical, up-and-running interface,
/// sorted by address text.
pub fn addresses(ifaces: &[IfaceInfo]) -> Vec<Address> {
    let mut out: Vec<Address> = ifaces
        .iter()
        .filter(|i| i.physical && i.up_running)
        .flat_map(|i| {
            i.ipv4.iter().map(move |a| Address {
                address: a.clone(),
                interface: i.name.clone(),
                kind: i.kind,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        a.address
            .cmp(&b.address)
            .then_with(|| a.interface.cmp(&b.interface))
    });
    out
}

/// Counters of physical interfaces only.
pub fn physical_counters(
    all: &BTreeMap<String, NetCounters>,
    ifaces: &[IfaceInfo],
) -> BTreeMap<String, NetCounters> {
    all.iter()
        .filter(|(name, _)| ifaces.iter().any(|i| i.physical && &i.name == *name))
        .map(|(n, c)| (n.clone(), *c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NET_DEV: &str = "Inter-|   Receive                                                |  Transmit\n \
face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    \
lo: 2261231909 1145144 0 0 0 0 0 0 2261231909 1145144 0 0 0 0 0 0\n\
wlp0s20f3: 9000000 7000 0 0 0 0 0 0 1000000 5000 0 0 0 0 0 0\n";

    fn s(secs: u64) -> Mono {
        Duration::from_secs(secs)
    }

    fn one(rx: u64, tx: u64) -> BTreeMap<String, NetCounters> {
        BTreeMap::from([("wlp0s20f3".to_string(), NetCounters { rx, tx })])
    }

    #[test]
    fn parses_proc_net_dev() {
        let c = parse_net_dev(NET_DEV);
        assert_eq!(
            c["lo"],
            NetCounters {
                rx: 2261231909,
                tx: 2261231909
            }
        );
        assert_eq!(
            c["wlp0s20f3"],
            NetCounters {
                rx: 9000000,
                tx: 1000000
            }
        );
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn rates_need_a_baseline_and_survive_missing_reads() {
        let mut m = RateMeter::default();
        assert_eq!(m.update(Some(&one(0, 0)), s(0)), None);
        assert_eq!(
            m.update(Some(&one(2000, 1000)), s(2)),
            Some((1000.0, 500.0))
        );
        assert_eq!(m.update(None, s(3)), None);
        assert_eq!((m.session_down, m.session_up), (2000, 1000));
        // The baseline was kept through the failed read.
        assert_eq!(m.update(Some(&one(4000, 1000)), s(4)), Some((1000.0, 0.0)));
    }

    #[test]
    fn long_gaps_and_counter_resets_never_spike() {
        let mut m = RateMeter::default();
        m.update(Some(&one(1000, 1000)), s(0));
        assert_eq!(m.update(Some(&one(900_000, 900_000)), s(14)), None);
        assert_eq!(
            m.update(Some(&one(901_000, 900_000)), s(15)),
            Some((1000.0, 0.0))
        );
        // The interface came back with fresh counters.
        assert_eq!(m.update(Some(&one(10, 10)), s(16)), Some((0.0, 0.0)));
        assert_eq!(m.session_down, 1000);
    }

    #[test]
    fn interface_kinds_and_addresses() {
        assert_eq!(iface_kind(true, Some(1), None), IfaceKind::Wifi);
        assert_eq!(iface_kind(false, Some(1), None), IfaceKind::Ethernet);
        assert_eq!(iface_kind(false, Some(1), Some("wwan")), IfaceKind::Wwan);
        assert_eq!(iface_kind(false, Some(772), None), IfaceKind::Other);
        let ifaces = vec![
            IfaceInfo {
                name: "lo".into(),
                physical: false,
                up_running: true,
                ipv4: vec!["127.0.0.1".into()],
                ..Default::default()
            },
            IfaceInfo {
                name: "wlp0s20f3".into(),
                physical: true,
                kind: IfaceKind::Wifi,
                up_running: true,
                ipv4: vec!["192.168.0.19".into()],
            },
            IfaceInfo {
                name: "enp59s0".into(),
                physical: true,
                kind: IfaceKind::Ethernet,
                up_running: false,
                ipv4: vec!["10.0.0.2".into()],
            },
        ];
        let a = addresses(&ifaces);
        assert_eq!(a.len(), 1);
        assert_eq!(
            (a[0].address.as_str(), a[0].kind),
            ("192.168.0.19", IfaceKind::Wifi)
        );
        let counts = physical_counters(&parse_net_dev(NET_DEV), &ifaces);
        assert_eq!(counts.keys().collect::<Vec<_>>(), ["wlp0s20f3"]);
    }
}

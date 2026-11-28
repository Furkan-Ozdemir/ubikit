// SPDX-License-Identifier: GPL-3.0-or-later
//! Listening sockets from /proc/net/{tcp,tcp6,udp,udp6} (§7.2).

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Proto {
    Tcp,
    Tcp6,
    Udp,
    Udp6,
}

impl Proto {
    fn is_tcp(self) -> bool {
        matches!(self, Proto::Tcp | Proto::Tcp6)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    pub proto: Proto,
    pub addr: std::net::IpAddr,
    pub port: u16,
    pub uid: u32,
    pub inode: u64,
}

/// TCP_LISTEN.
const LISTEN: &str = "0A";
/// TCP_CLOSE: an unconnected UDP socket.
const UNCONNECTED: &str = "07";

/// The kernel prints each 32-bit word of the address in host byte order.
fn hex_word(h: &str) -> Option<[u8; 4]> {
    u32::from_str_radix(h, 16).ok().map(u32::to_ne_bytes)
}

/// `ADDR:PORT` in /proc/net hex; IPv4-mapped IPv6 becomes IPv4.
fn hex_endpoint(s: &str) -> Option<(IpAddr, u16)> {
    let (addr, port) = s.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let addr = match addr.len() {
        8 => IpAddr::V4(Ipv4Addr::from(hex_word(addr)?)),
        32 => {
            let mut bytes = [0u8; 16];
            for (i, chunk) in bytes.chunks_mut(4).enumerate() {
                chunk.copy_from_slice(&hex_word(addr.get(i * 8..i * 8 + 8)?)?);
            }
            let v6 = Ipv6Addr::from(bytes);
            match v6.to_ipv4_mapped() {
                Some(v4) => IpAddr::V4(v4),
                None => IpAddr::V6(v6),
            }
        }
        _ => return None,
    };
    Some((addr, port))
}

/// LISTEN (0A) TCP rows, or unconnected (07, remote 0) UDP rows; IPv4-mapped IPv6 becomes IPv4; duplicates once.
pub fn parse(proto: Proto, text: &str) -> Vec<Listener> {
    let mut seen: HashSet<(IpAddr, u16, u64)> = HashSet::new();
    let mut out = Vec::new();
    for line in text.lines() {
        // sl local rem st tx:rx tr:when retrnsmt uid timeout inode ...
        let f: Vec<&str> = line.split_whitespace().collect();
        let (Some(local), Some(remote), Some(st), Some(uid), Some(inode)) =
            (f.get(1), f.get(2), f.get(3), f.get(7), f.get(9))
        else {
            continue;
        };
        let wanted = if proto.is_tcp() {
            st.eq_ignore_ascii_case(LISTEN)
        } else {
            st.eq_ignore_ascii_case(UNCONNECTED)
                && hex_endpoint(remote).is_some_and(|(a, p)| a.is_unspecified() && p == 0)
        };
        if !wanted {
            continue;
        }
        let (Some((addr, port)), Ok(uid), Ok(inode)) = (
            hex_endpoint(local),
            uid.parse::<u32>(),
            inode.parse::<u64>(),
        ) else {
            continue;
        };
        if seen.insert((addr, port, inode)) {
            out.push(Listener {
                proto,
                addr,
                port,
                uid,
                inode,
            });
        }
    }
    out
}

/// `0.0.0.0` or `::`: reachable on every interface.
pub fn all_interfaces(addr: &IpAddr) -> bool {
    addr.is_unspecified()
}

/// "127.0.0.1:8765", "[::1]:8765", "192.168.1.5:80"; any-address becomes loopback.
pub fn browser_url(addr: &IpAddr, port: u16) -> String {
    match addr {
        IpAddr::V4(a) if a.is_unspecified() => display(&IpAddr::V4(Ipv4Addr::LOCALHOST), port),
        IpAddr::V6(a) if a.is_unspecified() => display(&IpAddr::V6(Ipv6Addr::LOCALHOST), port),
        _ => display(addr, port),
    }
}

/// `addr:port`, IPv6 in brackets.
pub fn display(addr: &IpAddr, port: u16) -> String {
    match addr {
        IpAddr::V4(a) => format!("{a}:{port}"),
        IpAddr::V6(a) => format!("[{a}]:{port}"),
    }
}

/// "socket:[12345]" → 12345.
pub fn fd_target_inode(link: &str) -> Option<u64> {
    link.strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

    fn line(local: &str, remote: &str, st: &str, uid: u32, inode: u64) -> String {
        format!("   0: {local} {remote} {st} 00000000:00000000 00:00000000 00000000 {uid:>5}        0 {inode} 1 0000000000000000 100 0 0 10 0\n")
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn shown(v: &[Listener]) -> Vec<(String, u32, u64)> {
        v.iter()
            .map(|l| (display(&l.addr, l.port), l.uid, l.inode))
            .collect()
    }

    // Text as a little-endian kernel prints it (each 32-bit word in host order).
    #[test]
    #[cfg_attr(target_endian = "big", ignore = "little-endian /proc/net fixtures")]
    fn proc_net_tcp_rows() {
        let v4z = "00000000:0000";
        let v6z = "00000000000000000000000000000000:0000";
        let tcp = [
            HEAD.to_string(),
            line("0100007F:1F90", v4z, "0A", 1000, 26113),
            line("00000000:0050", v4z, "0A", 0, 15545),
            line("0100007F:1F90", "0100007F:A000", "01", 1000, 0), // ESTABLISHED
            line("0100007F:1F90", v4z, "0A", 1000, 26113),         // the same socket again
            "garbage\n".to_string(),
        ]
        .concat();
        let got = parse(Proto::Tcp, &tcp);
        assert_eq!(
            shown(&got),
            [
                ("127.0.0.1:8080".to_string(), 1000, 26113),
                ("0.0.0.0:80".to_string(), 0, 15545)
            ]
        );
        assert!(got.iter().all(|l| l.proto == Proto::Tcp));
        assert!(!all_interfaces(&got[0].addr) && all_interfaces(&got[1].addr));

        let tcp6 = [
            HEAD.to_string(),
            line(
                "0000000000000000FFFF00000100007F:1F90",
                v6z,
                "0A",
                1000,
                777,
            ),
            line("00000000000000000000000000000000:0277", v6z, "0A", 0, 888),
            line(
                "00000000000000000000000001000000:1F91",
                v6z,
                "0A",
                1000,
                999,
            ),
            line("00000000000000000000000001000000:1F92", v6z, "06", 1000, 0), // TIME_WAIT
        ]
        .concat();
        let got = parse(Proto::Tcp6, &tcp6);
        assert_eq!(
            shown(&got),
            [
                ("127.0.0.1:8080".to_string(), 1000, 777), // IPv4-mapped
                ("[::]:631".to_string(), 0, 888),
                ("[::1]:8081".to_string(), 1000, 999),
            ]
        );
        assert_eq!(got[0].addr, ip("127.0.0.1"));
        assert_eq!(got[0].proto, Proto::Tcp6);
        assert!(all_interfaces(&got[1].addr));

        let udp = [
            HEAD.to_string(),
            line("00000000:14E9", v4z, "07", 113, 4242),
            line("3600007F:0035", "0100007F:0035", "07", 991, 15544), // connected
            line("0100007F:0044", v4z, "01", 0, 7),
        ]
        .concat();
        assert_eq!(
            shown(&parse(Proto::Udp, &udp)),
            [("0.0.0.0:5353".to_string(), 113, 4242)]
        );
        // A TCP table never yields 07 rows, nor UDP 0A ones.
        assert!(parse(Proto::Tcp, &udp).is_empty());
        assert!(parse(Proto::Udp, &tcp).is_empty());
        assert_eq!(serde_json::to_string(&Proto::Udp6).unwrap(), "\"udp6\"");
    }

    #[test]
    fn urls_and_socket_links() {
        assert_eq!(browser_url(&"0.0.0.0".parse().unwrap(), 80), "127.0.0.1:80");
        assert_eq!(browser_url(&"::".parse().unwrap(), 631), "[::1]:631");
        assert_eq!(browser_url(&ip("127.0.0.1"), 8765), "127.0.0.1:8765");
        assert_eq!(browser_url(&ip("::1"), 8765), "[::1]:8765");
        assert_eq!(browser_url(&ip("192.168.1.5"), 80), "192.168.1.5:80");
        assert_eq!(display(&ip("fe80::1"), 22), "[fe80::1]:22");
        assert_eq!(display(&ip("0.0.0.0"), 22), "0.0.0.0:22");
        assert_eq!(fd_target_inode("socket:[12345]"), Some(12345));
        assert_eq!(fd_target_inode("pipe:[1]"), None);
        assert_eq!(fd_target_inode("socket:[x]"), None);
        assert_eq!(fd_target_inode("/dev/null"), None);
    }
}

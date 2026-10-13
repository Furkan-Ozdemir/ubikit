// SPDX-License-Identifier: GPL-3.0-or-later
//! Volumes, activity and SMART summaries (§4.11, R§2.3, R§8).

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

pub const DISK_MAX_GAP: Duration = Duration::from_secs(15);

const ALLOWED_FS: &[&str] = &[
    "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "vfat", "exfat", "ntfs", "ntfs3", "zfs",
    "bcachefs", "hfsplus", "iso9660", "udf",
];
const HIDDEN: &[&str] = &[
    "/boot",
    "/efi",
    "/snap",
    "/var/snap",
    "/var/lib/snapd",
    "/var/lib/docker",
    "/proc",
    "/sys",
    "/dev",
    "/tmp",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mount {
    pub id: u32,
    /// `major:minor`.
    pub dev: String,
    pub root: String,
    pub mount_point: String,
    pub fstype: String,
    pub source: String,
}

/// `\040` → space, `\134` → backslash (mountinfo escapes).
pub fn unescape_octal(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 4 <= bytes.len() {
            let oct = &bytes[i + 1..i + 4];
            if oct.iter().all(|b| (b'0'..=b'7').contains(b)) {
                let value = oct
                    .iter()
                    .fold(0u32, |acc, b| acc * 8 + u32::from(b - b'0'));
                out.push(value as u8);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Optional fields vary in number, so fstype and source are found after the
/// ` - ` separator by position.
pub fn parse_mountinfo(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(' ').collect();
            let sep = f.iter().position(|x| *x == "-")?;
            if sep < 6 || f.len() < sep + 3 {
                return None;
            }
            Some(Mount {
                id: f[0].parse().ok()?,
                dev: f[2].to_string(),
                root: unescape_octal(f[3]),
                mount_point: unescape_octal(f[4]),
                fstype: f[sep + 1].to_string(),
                source: unescape_octal(f[sep + 2]),
            })
        })
        .collect()
}

pub fn allowed_fs(fstype: &str, source: &str) -> bool {
    ALLOWED_FS.contains(&fstype) || (fstype == "fuseblk" && source.starts_with("/dev/"))
}

pub fn hidden_mount(path: &str) -> bool {
    let under = |p: &str| {
        path == p
            || path
                .strip_prefix(p)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    if under("/run") {
        return !path.starts_with("/run/media/");
    }
    HIDDEN.iter().any(|p| under(p))
}

/// Allowed and visible, one mount per source (the shortest path wins; bind
/// mounts and btrfs subvolumes collapse), in mountinfo order.
pub fn candidate_mounts(mounts: &[Mount]) -> Vec<Mount> {
    let mut out: Vec<Mount> = Vec::new();
    for m in mounts
        .iter()
        .filter(|m| allowed_fs(&m.fstype, &m.source) && !hidden_mount(&m.mount_point))
    {
        match out.iter_mut().find(|o| o.source == m.source) {
            Some(o) if m.mount_point.len() < o.mount_point.len() => *o = m.clone(),
            Some(_) => {}
            None => out.push(m.clone()),
        }
    }
    out
}

/// R§8: known names map, other 2–6 letter/digit tokens with a letter are
/// upper-cased, everything else has no tag.
pub fn fs_label(fstype: &str, udev_type: Option<&str>) -> Option<String> {
    let t = if fstype == "fuseblk" {
        udev_type?
    } else {
        fstype
    };
    let known = match t {
        "ntfs" | "ntfs3" => "NTFS",
        "vfat" | "msdos" | "fat" => "FAT",
        "exfat" => "exFAT",
        "hfsplus" => "HFS+",
        "iso9660" => "ISO 9660",
        "apfs" => "APFS",
        _ => "",
    };
    if !known.is_empty() {
        return Some(known.to_string());
    }
    let ok = (2..=6).contains(&t.len())
        && t.chars().all(|c| c.is_ascii_alphanumeric())
        && t.chars().any(|c| c.is_ascii_alphabetic());
    ok.then(|| t.to_ascii_uppercase())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockInfo {
    /// `sdb2`, `dm-0`, `nvme0n1p2`.
    pub name: String,
    /// `major:minor`.
    pub dev: String,
    /// The whole disk of a partition.
    pub parent: Option<String>,
    /// `slaves/` entries (dm-crypt, LVM, md).
    pub slaves: Vec<String>,
    /// `/sys/block/<disk>/removable` of the whole disk.
    pub removable: bool,
    /// The sysfs path goes through USB.
    pub usb: bool,
    /// `dm/name` (`/dev/mapper/<name>`).
    pub dm_name: Option<String>,
    pub label: Option<String>,
    pub uuid: Option<String>,
    pub fs_type: Option<String>,
}

fn is_virtual(name: &str) -> bool {
    name.starts_with("loop") || name.starts_with("ram") || name.starts_with("zram")
}

fn walk(name: &str, blocks: &BTreeMap<String, BlockInfo>, out: &mut Vec<String>, depth: u32) {
    if depth > 8 || is_virtual(name) {
        return;
    }
    let Some(b) = blocks.get(name) else { return };
    if let Some(parent) = &b.parent {
        return walk(parent, blocks, out, depth + 1);
    }
    if !b.slaves.is_empty() {
        for s in &b.slaves {
            walk(s, blocks, out, depth + 1);
        }
        return;
    }
    if !out.iter().any(|o| o == name) {
        out.push(name.to_string());
    }
}

/// Whole physical disks behind a block device (partition → disk, mapper →
/// its slaves, recursively). loop, ram and zram never count.
pub fn physical_disks(name: &str, blocks: &BTreeMap<String, BlockInfo>) -> Vec<String> {
    let mut out = Vec::new();
    walk(name, blocks, &mut out, 0);
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FsStat {
    pub blocks: u64,
    pub bfree: u64,
    pub bavail: u64,
    pub frsize: u64,
}

/// Translated names for `/` and `/home`.
pub struct VolumeNames<'a> {
    pub root: &'a str,
    pub home: &'a str,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VolumeView {
    /// The source device (`/dev/sdb2`).
    pub id: String,
    pub name: String,
    pub mount: String,
    pub fs: Option<String>,
    pub internal: bool,
    pub ejectable: bool,
    pub total: u64,
    pub used: u64,
    pub available: u64,
    #[serde(skip)]
    pub disks: Vec<String>,
    #[serde(skip)]
    pub uuid: Option<String>,
}

fn block_of<'a>(m: &Mount, blocks: &'a BTreeMap<String, BlockInfo>) -> Option<&'a BlockInfo> {
    if let Some(b) = blocks.values().find(|b| b.dev == m.dev) {
        return Some(b);
    }
    if let Some(dm) = m.source.strip_prefix("/dev/mapper/") {
        return blocks.values().find(|b| b.dm_name.as_deref() == Some(dm));
    }
    blocks.get(m.source.strip_prefix("/dev/")?)
}

/// Compares names with digit runs as numbers ("Disk 2" < "Disk 10").
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut n: u64 = 0;
                    while let Some(d) = it.peek().and_then(|c| c.to_digit(10)) {
                        n = n.saturating_mul(10).saturating_add(u64::from(d));
                        it.next();
                    }
                    n
                };
                match take(&mut a).cmp(&take(&mut b)) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            (Some(x), Some(y)) => match x.to_lowercase().cmp(y.to_lowercase()) {
                Ordering::Equal => {
                    a.next();
                    b.next();
                }
                other => return other,
            },
        }
    }
}

/// §4.11: allowed visible mounts with a non-zero size; label, else
/// "System"/"Home", else the last path component; internal first, `/`
/// first, then natural name order.
pub fn build_volumes(
    mounts: &[Mount],
    blocks: &BTreeMap<String, BlockInfo>,
    stat: &dyn Fn(&str) -> Option<FsStat>,
    names: &VolumeNames<'_>,
) -> Vec<VolumeView> {
    let mut out: Vec<VolumeView> = candidate_mounts(mounts)
        .into_iter()
        .filter_map(|m| {
            let s = stat(&m.mount_point)?;
            let total = s.blocks.saturating_mul(s.frsize);
            if total == 0 {
                return None;
            }
            let block = block_of(&m, blocks);
            let disks = block
                .map(|b| physical_disks(&b.name, blocks))
                .unwrap_or_default();
            let external = disks
                .iter()
                .filter_map(|d| blocks.get(d))
                .any(|d| d.removable || d.usb);
            let label = block
                .and_then(|b| b.label.clone())
                .filter(|l| !l.trim().is_empty());
            let name = label.unwrap_or_else(|| match m.mount_point.as_str() {
                "/" => names.root.to_string(),
                "/home" => names.home.to_string(),
                p => p
                    .rsplit('/')
                    .find(|c| !c.is_empty())
                    .unwrap_or(p)
                    .to_string(),
            });
            Some(VolumeView {
                id: m.source.clone(),
                name,
                mount: m.mount_point.clone(),
                fs: fs_label(&m.fstype, block.and_then(|b| b.fs_type.as_deref())),
                internal: !external,
                ejectable: external,
                total,
                used: s.blocks.saturating_sub(s.bfree).saturating_mul(s.frsize),
                available: s.bavail.saturating_mul(s.frsize),
                disks,
                uuid: block.and_then(|b| b.uuid.clone()),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.internal
            .cmp(&a.internal)
            .then_with(|| (b.mount == "/").cmp(&(a.mount == "/")))
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskCounters {
    pub read: u64,
    pub written: u64,
}

/// `/proc/diskstats`: name (3rd field), sectors read (6th) and written
/// (10th), × 512.
pub fn parse_diskstats(text: &str) -> BTreeMap<String, DiskCounters> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 10 {
                return None;
            }
            let read: u64 = f[5].parse().ok()?;
            let written: u64 = f[9].parse().ok()?;
            Some((
                f[2].to_string(),
                DiskCounters {
                    read: read * 512,
                    written: written * 512,
                },
            ))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DiskRate {
    pub read: f64,
    pub write: f64,
}

/// Per-disk byte rates. First sample and gaps over 15 s give `None`; a
/// counter that went back counts 0; session totals only grow.
#[derive(Clone, Debug, Default)]
pub struct IoMeter {
    prev: Option<(BTreeMap<String, DiskCounters>, Mono)>,
    pub session: BTreeMap<String, DiskCounters>,
}

impl IoMeter {
    pub fn update(
        &mut self,
        disks: &BTreeMap<String, DiskCounters>,
        now: Mono,
    ) -> Option<BTreeMap<String, DiskRate>> {
        let (prev, at) = self.prev.replace((disks.clone(), now))?;
        let dt = now.saturating_sub(at);
        if dt.is_zero() || dt > DISK_MAX_GAP {
            return None;
        }
        let secs = dt.as_secs_f64();
        let mut out = BTreeMap::new();
        for (name, c) in disks {
            let p = prev.get(name).copied().unwrap_or(*c);
            let (r, w) = (
                c.read.saturating_sub(p.read),
                c.written.saturating_sub(p.written),
            );
            let s = self.session.entry(name.clone()).or_default();
            s.read += r;
            s.written += w;
            out.insert(
                name.clone(),
                DiskRate {
                    read: r as f64 / secs,
                    write: w as f64 / secs,
                },
            );
        }
        Some(out)
    }
}

/// Eject All skips volumes matching by name, file-system UUID or mount path
/// (case-insensitive).
pub fn is_excluded(v: &VolumeView, list: &[String]) -> bool {
    list.iter().any(|e| {
        e.eq_ignore_ascii_case(&v.name)
            || e.eq_ignore_ascii_case(&v.mount)
            || v.uuid.as_deref().is_some_and(|u| e.eq_ignore_ascii_case(u))
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartStatus {
    Verified,
    Failing,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmartView {
    pub status: SmartStatus,
    pub temperature: Option<f64>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    /// 0–100 (NVMe: 100 − percentage_used).
    pub health: Option<u32>,
    pub total_read: Option<u64>,
    pub total_written: Option<u64>,
}

/// Kelvin above 150 is converted; anything outside 0–125 °C is dropped.
pub fn smart_temperature(v: f64) -> Option<f64> {
    let c = if v > 150.0 { v - 273.15 } else { v };
    (c.is_finite() && c > 0.0 && c < 125.0).then_some(c)
}

pub fn nvme_data_units(units: u64) -> u64 {
    units.saturating_mul(512_000)
}

pub fn health_from_used(percentage_used: u64) -> u32 {
    100u64.saturating_sub(percentage_used).min(100) as u32
}

/// UDisks values first; the helper's `smartctl` summary fills the gaps.
pub fn merge_smart(base: Option<SmartView>, extra: Option<SmartView>) -> Option<SmartView> {
    match (base, extra) {
        (None, None) => None,
        (Some(b), None) => Some(b),
        (None, Some(e)) => Some(e),
        (Some(b), Some(e)) => Some(SmartView {
            status: if b.status == SmartStatus::Unknown {
                e.status
            } else {
                b.status
            },
            temperature: b.temperature.or(e.temperature),
            power_on_hours: b.power_on_hours.or(e.power_on_hours),
            power_cycles: b.power_cycles.or(e.power_cycles),
            health: b.health.or(e.health),
            total_read: b.total_read.or(e.total_read),
            total_written: b.total_written.or(e.total_written),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTINFO: &str = "\
33 2 8:18 / / rw,relatime shared:1 - ext4 /dev/sdb2 rw\n\
83 33 8:17 / /boot/efi rw,relatime shared:108 - vfat /dev/sdb1 rw,fmask=0077\n\
58 33 7:9 / /snap/firefox/8995 ro,nodev,relatime shared:31 - squashfs /dev/loop9 ro\n\
24 33 0:22 / /proc rw,nosuid shared:13 - proc proc rw\n\
40 33 0:35 / /run rw shared:5 - tmpfs tmpfs rw\n\
90 33 8:33 / /run/media/furkan/USB\\040STICK rw shared:200 - vfat /dev/sdc1 rw\n\
91 33 8:18 /home/furkan/bind /mnt/bind rw shared:1 - ext4 /dev/sdb2 rw\n";

    fn blocks() -> BTreeMap<String, BlockInfo> {
        let b = |name: &str, dev: &str, parent: Option<&str>| BlockInfo {
            name: name.into(),
            dev: dev.into(),
            parent: parent.map(str::to_string),
            ..Default::default()
        };
        let mut usb = b("sdc", "8:32", None);
        usb.removable = true;
        usb.usb = true;
        let mut stick = b("sdc1", "8:33", Some("sdc"));
        stick.label = Some("USB STICK".into());
        stick.uuid = Some("1234-ABCD".into());
        stick.fs_type = Some("vfat".into());
        let mut crypt = b("dm-0", "253:0", None);
        crypt.slaves = vec!["sda3".into()];
        crypt.dm_name = Some("luks-root".into());
        [
            b("sdb", "8:16", None),
            b("sdb1", "8:17", Some("sdb")),
            b("sdb2", "8:18", Some("sdb")),
            usb,
            stick,
            b("sda", "8:0", None),
            b("sda3", "8:3", Some("sda")),
            crypt,
            b("loop9", "7:9", None),
        ]
        .into_iter()
        .map(|x| (x.name.clone(), x))
        .collect()
    }

    fn stat(mount: &str) -> Option<FsStat> {
        match mount {
            "/" => Some(FsStat {
                blocks: 60984407,
                bfree: 21923288,
                bavail: 18807244,
                frsize: 4096,
            }),
            "/run/media/furkan/USB STICK" => Some(FsStat {
                blocks: 1000,
                bfree: 500,
                bavail: 500,
                frsize: 4096,
            }),
            _ => None,
        }
    }

    fn names() -> VolumeNames<'static> {
        VolumeNames {
            root: "System",
            home: "Home",
        }
    }

    #[test]
    fn mountinfo_fields_and_escapes() {
        let m = parse_mountinfo(MOUNTINFO);
        assert_eq!(m.len(), 7);
        assert_eq!(
            (m[0].dev.as_str(), m[0].mount_point.as_str()),
            ("8:18", "/")
        );
        assert_eq!(
            (m[0].fstype.as_str(), m[0].source.as_str()),
            ("ext4", "/dev/sdb2")
        );
        assert_eq!(m[5].mount_point, "/run/media/furkan/USB STICK");
        assert_eq!(unescape_octal("a\\134b\\011"), "a\\b\t");
    }

    #[test]
    fn only_root_and_removable_media_are_listed() {
        let c = candidate_mounts(&parse_mountinfo(MOUNTINFO));
        let points: Vec<_> = c.iter().map(|m| m.mount_point.as_str()).collect();
        // The bind mount of sdb2 collapses into "/"; boot, snaps, /proc, /run go.
        assert_eq!(points, ["/", "/run/media/furkan/USB STICK"]);
        assert!(
            hidden_mount("/boot/efi")
                && hidden_mount("/var/snap/x")
                && hidden_mount("/run/user/1000")
        );
        assert!(
            !hidden_mount("/run/media/u/x") && !hidden_mount("/home") && !hidden_mount("/bootleg")
        );
        assert!(allowed_fs("fuseblk", "/dev/sdd1") && !allowed_fs("fuseblk", "sshfs#host:"));
        assert!(!allowed_fs("squashfs", "/dev/loop9") && !allowed_fs("fuse.portal", "portal"));
    }

    #[test]
    fn volumes_are_named_measured_and_ordered() {
        let v = build_volumes(&parse_mountinfo(MOUNTINFO), &blocks(), &stat, &names());
        assert_eq!(v.len(), 2);
        let root = &v[0];
        assert_eq!(
            (root.id.as_str(), root.name.as_str(), root.mount.as_str()),
            ("/dev/sdb2", "System", "/")
        );
        assert_eq!(root.fs.as_deref(), Some("EXT4"));
        assert!(root.internal && !root.ejectable);
        assert_eq!(root.total, 60984407 * 4096);
        assert_eq!(root.used, (60984407 - 21923288) * 4096);
        assert_eq!(root.available, 18807244 * 4096);
        assert_eq!(root.disks, ["sdb"]);
        let stick = &v[1];
        assert_eq!(
            (stick.name.as_str(), stick.fs.as_deref()),
            ("USB STICK", Some("FAT"))
        );
        assert!(!stick.internal && stick.ejectable);
        assert_eq!(stick.uuid.as_deref(), Some("1234-ABCD"));
    }

    #[test]
    fn mapper_devices_resolve_to_physical_disks() {
        let b = blocks();
        assert_eq!(physical_disks("dm-0", &b), ["sda"]);
        assert_eq!(physical_disks("sdb2", &b), ["sdb"]);
        assert!(physical_disks("loop9", &b).is_empty());
        let mut m = parse_mountinfo("50 33 253:0 / /data rw - ext4 /dev/mapper/luks-root rw\n");
        m[0].dev = "0:44".into(); // btrfs-style anonymous device: resolve by source
        let stat = |_: &str| {
            Some(FsStat {
                blocks: 10,
                bfree: 5,
                bavail: 5,
                frsize: 4096,
            })
        };
        let v = build_volumes(&m, &b, &stat, &names());
        assert_eq!(v[0].disks, ["sda"]);
        assert_eq!(v[0].name, "data");
    }

    #[test]
    fn file_system_labels() {
        assert_eq!(fs_label("ext4", None).as_deref(), Some("EXT4"));
        assert_eq!(fs_label("btrfs", None).as_deref(), Some("BTRFS"));
        assert_eq!(fs_label("vfat", None).as_deref(), Some("FAT"));
        assert_eq!(fs_label("ntfs3", None).as_deref(), Some("NTFS"));
        assert_eq!(fs_label("fuseblk", Some("ntfs")).as_deref(), Some("NTFS"));
        assert_eq!(fs_label("exfat", None).as_deref(), Some("exFAT"));
        assert_eq!(fs_label("iso9660", None).as_deref(), Some("ISO 9660"));
        assert_eq!(fs_label("bcachefs", None), None); // longer than six
        assert_eq!(fs_label("x", None), None);
        assert_eq!(fs_label("1234", None), None);
    }

    #[test]
    fn diskstats_rates_resets_and_gaps() {
        let text = "   8      16 sdb 100 0 2000 0 50 0 4000 0 0 0 0 0 0 0 0 0 0 0\n   \
8      18 sdb2 90 0 1800 0 40 0 3000 0 0 0 0 0 0 0 0 0 0 0\n";
        let d = parse_diskstats(text);
        assert_eq!(
            d["sdb"],
            DiskCounters {
                read: 2000 * 512,
                written: 4000 * 512
            }
        );
        let only = |r: u64, w: u64| {
            BTreeMap::from([(
                "sdb".to_string(),
                DiskCounters {
                    read: r,
                    written: w,
                },
            )])
        };
        let s = |x: u64| Duration::from_secs(x);
        let mut m = IoMeter::default();
        assert_eq!(m.update(&only(0, 0), s(0)), None);
        let r = m.update(&only(1000, 2000), s(1)).unwrap();
        assert_eq!(
            r["sdb"],
            DiskRate {
                read: 1000.0,
                write: 2000.0
            }
        );
        let r = m.update(&only(10, 10), s(2)).unwrap(); // reset → 0
        assert_eq!(
            r["sdb"],
            DiskRate {
                read: 0.0,
                write: 0.0
            }
        );
        assert_eq!(m.update(&only(5000, 5000), s(20)), None); // > 15 s
        assert_eq!(
            m.session["sdb"],
            DiskCounters {
                read: 1000,
                written: 2000
            }
        );
    }

    #[test]
    fn exclusion_matches_name_uuid_or_mount() {
        let v = build_volumes(&parse_mountinfo(MOUNTINFO), &blocks(), &stat, &names());
        let stick = &v[1];
        assert!(is_excluded(stick, &["usb stick".into()]));
        assert!(is_excluded(stick, &["1234-abcd".into()]));
        assert!(is_excluded(stick, &["/run/media/furkan/USB STICK".into()]));
        assert!(!is_excluded(stick, &["System".into()]));
    }

    #[test]
    fn smart_conversions() {
        assert_eq!(
            smart_temperature(318.15).map(|c| (c * 10.0).round() / 10.0),
            Some(45.0)
        );
        assert_eq!(smart_temperature(40.0), Some(40.0));
        assert_eq!(smart_temperature(0.0), None);
        assert_eq!(nvme_data_units(3), 1_536_000);
        assert_eq!(health_from_used(7), 93);
        assert_eq!(health_from_used(150), 0);
        let base = SmartView {
            status: SmartStatus::Verified,
            temperature: Some(40.0),
            power_on_hours: Some(2785),
            ..Default::default()
        };
        let extra = SmartView {
            power_cycles: Some(900),
            temperature: Some(41.0),
            ..Default::default()
        };
        let m = merge_smart(Some(base), Some(extra)).unwrap();
        assert_eq!(
            (m.status, m.temperature, m.power_cycles),
            (SmartStatus::Verified, Some(40.0), Some(900))
        );
        assert_eq!(merge_smart(None, None), None);
    }
}

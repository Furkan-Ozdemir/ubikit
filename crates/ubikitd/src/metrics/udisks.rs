// SPDX-License-Identifier: GPL-3.0-or-later
//! UDisks2 on the system bus (§4.11): unprivileged SMART status and
//! ejecting external drives. Drive object paths contain serial numbers;
//! they never leave this module.

use std::cell::RefCell;
use std::collections::HashMap;

use async_trait::async_trait;
use gettextrs::gettext;
use ubikit_core::monitor::disk::{smart_temperature, SmartStatus, SmartView};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::sysbus::{timed_out, SystemBus, ACTION_TIMEOUT, READ_TIMEOUT};
use super::{DiskService, SourceError};

const SERVICE: &str = "org.freedesktop.UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";
const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";

type Props = HashMap<String, OwnedValue>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;

fn err(e: impl std::fmt::Display) -> SourceError {
    SourceError::Unavailable(e.to_string())
}

fn get<T: TryFrom<OwnedValue>>(props: &Props, key: &str) -> Option<T> {
    props
        .get(key)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| T::try_from(v).ok())
}

/// `Block.Device` is a NUL-terminated byte string.
fn device_path(block: &Props) -> Option<String> {
    let bytes: Vec<u8> = get(block, "Device")?;
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// SMART summary of a drive object's interfaces, `None` without SMART.
pub fn smart_of(ifaces: &HashMap<String, Props>) -> Option<SmartView> {
    if let Some(ata) = ifaces.get(ATA) {
        if !get::<bool>(ata, "SmartSupported").unwrap_or(false) {
            return None;
        }
        let failing = get::<bool>(ata, "SmartFailing").unwrap_or(false);
        return Some(SmartView {
            status: if failing {
                SmartStatus::Failing
            } else {
                SmartStatus::Verified
            },
            temperature: get::<f64>(ata, "SmartTemperature").and_then(smart_temperature),
            power_on_hours: get::<u64>(ata, "SmartPowerOnSeconds")
                .filter(|s| *s > 0)
                .map(|s| s / 3600),
            ..Default::default()
        });
    }
    let nvme = ifaces.get(NVME)?;
    let warnings: Vec<String> = get(nvme, "SmartCriticalWarning").unwrap_or_default();
    Some(SmartView {
        status: if warnings.is_empty() {
            SmartStatus::Verified
        } else {
            SmartStatus::Failing
        },
        temperature: get::<u16>(nvme, "SmartTemperature")
            .and_then(|k| smart_temperature(f64::from(k))),
        power_on_hours: get::<u64>(nvme, "SmartPowerOnHours").filter(|h| *h > 0),
        ..Default::default()
    })
}

/// Reads give up after `READ_TIMEOUT`; an eject's Unmount, Lock, Eject and
/// PowerOff calls use their own connection that waits `ACTION_TIMEOUT`.
#[derive(Default)]
pub struct UDisksService {
    bus: SystemBus,
    conn: RefCell<Option<zbus::Connection>>,
}

impl UDisksService {
    #[cfg(test)]
    pub fn with_bus(bus: SystemBus) -> Self {
        UDisksService {
            bus,
            conn: RefCell::default(),
        }
    }

    async fn connection(&self) -> Result<zbus::Connection, SourceError> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let c = self.bus.connect(READ_TIMEOUT).await.map_err(err)?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }

    async fn objects(&self) -> Result<(zbus::Connection, Objects), SourceError> {
        let conn = self.connection().await?;
        let om = zbus::fdo::ObjectManagerProxy::builder(&conn)
            .destination(SERVICE)
            .map_err(err)?
            .path("/org/freedesktop/UDisks2")
            .map_err(err)?
            .build()
            .await
            .map_err(err)?;
        let raw = om.get_managed_objects().await.map_err(err)?;
        let objects = raw
            .into_iter()
            .map(|(path, ifaces)| {
                (
                    path,
                    ifaces
                        .into_iter()
                        .map(|(name, props)| (name.to_string(), props))
                        .collect(),
                )
            })
            .collect();
        Ok((conn, objects))
    }

    /// The drive object behind a block device path (`/dev/sdb`, or a
    /// `/dev/mapper/…` name of a LUKS cleartext device on it).
    fn drive_of(objects: &Objects, device: &str) -> Option<OwnedObjectPath> {
        let mut block = objects.values().find_map(|ifaces| {
            let block = ifaces.get(BLOCK)?;
            names_device(block, device).then_some(block)
        })?;
        for _ in 0..MAX_DEPTH {
            let drive = get::<OwnedObjectPath>(block, "Drive").filter(|d| d.as_str() != "/");
            if drive.is_some() {
                return drive;
            }
            let backing = get::<OwnedObjectPath>(block, "CryptoBackingDevice")?;
            block = objects.get(&backing)?.get(BLOCK)?;
        }
        None
    }
}

/// `Block.Device`, `PreferredDevice` or one of its `Symlinks` is `device`.
fn names_device(block: &Props, device: &str) -> bool {
    let nul_free = |b: Vec<u8>| {
        let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        b[..end] == *device.as_bytes()
    };
    device_path(block).as_deref() == Some(device)
        || get::<Vec<u8>>(block, "PreferredDevice").is_some_and(nul_free)
        || get::<Vec<Vec<u8>>>(block, "Symlinks").is_some_and(|l| l.into_iter().any(nul_free))
}

/// Deeper than any real device stack; also ends a cycle.
const MAX_DEPTH: usize = 16;

/// What `eject` needs from the bus; a fake in tests.
#[async_trait(?Send)]
trait Bus {
    async fn objects(&self) -> Result<Objects, SourceError>;
    async fn call(
        &self,
        path: &OwnedObjectPath,
        iface: &str,
        method: &str,
    ) -> Result<(), SourceError>;
    /// Kernel holders of a block device (`/dev/sdb1` → `["/dev/dm-0"]`).
    fn holders(&self, device: &str) -> Vec<String>;
}

/// One eject on the system bus; its action connection lives as long.
struct LiveBus<'a> {
    service: &'a UDisksService,
    actions: RefCell<Option<zbus::Connection>>,
}

impl<'a> LiveBus<'a> {
    fn new(service: &'a UDisksService) -> Self {
        LiveBus {
            service,
            actions: RefCell::new(None),
        }
    }

    async fn actions(&self) -> Result<zbus::Connection, SourceError> {
        if let Some(c) = self.actions.borrow().clone() {
            return Ok(c);
        }
        let c = self
            .service
            .bus
            .connect(ACTION_TIMEOUT)
            .await
            .map_err(call_error)?;
        *self.actions.borrow_mut() = Some(c.clone());
        Ok(c)
    }
}

#[async_trait(?Send)]
impl Bus for LiveBus<'_> {
    async fn objects(&self) -> Result<Objects, SourceError> {
        Ok(self.service.objects().await?.1)
    }

    async fn call(
        &self,
        path: &OwnedObjectPath,
        iface: &str,
        method: &str,
    ) -> Result<(), SourceError> {
        let conn = self.actions().await?;
        let proxy = zbus::Proxy::new(&conn, SERVICE, path.as_str(), iface)
            .await
            .map_err(call_error)?;
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        proxy
            .call::<_, _, ()>(method, &(options,))
            .await
            .map_err(call_error)
    }

    fn holders(&self, device: &str) -> Vec<String> {
        let Some(name) = device.strip_prefix("/dev/") else {
            return Vec::new();
        };
        std::fs::read_dir(format!("/sys/class/block/{name}/holders"))
            .map(|d| {
                d.filter_map(Result::ok)
                    .map(|e| format!("/dev/{}", e.file_name().to_string_lossy()))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// UDisks and GDBus error texts can name drive object paths, which carry
/// serial numbers, so only the error name is looked at and the text is ours.
fn method_error(name: &str) -> SourceError {
    match name {
        "org.freedesktop.DBus.Error.UnknownObject"
        | "org.freedesktop.DBus.Error.UnknownInterface"
        | "org.freedesktop.DBus.Error.UnknownMethod" => SourceError::NotFound,
        "org.freedesktop.DBus.Error.ServiceUnknown"
        | "org.freedesktop.DBus.Error.NameHasNoOwner"
        | "org.freedesktop.DBus.Error.NoReply"
        | "org.freedesktop.DBus.Error.Disconnected" => SourceError::Unavailable(name.to_string()),
        "org.freedesktop.DBus.Error.AccessDenied" => SourceError::Denied,
        "org.freedesktop.UDisks2.Error.NotAuthorized"
        | "org.freedesktop.UDisks2.Error.NotAuthorizedCanObtain"
        | "org.freedesktop.UDisks2.Error.NotAuthorizedDismissed" => SourceError::NotAuthorized,
        "org.freedesktop.UDisks2.Error.DeviceBusy" => busy(),
        _ => SourceError::Failed(gettext("The disk service reported an error")),
    }
}

fn busy() -> SourceError {
    SourceError::Failed(gettext("The disk is in use"))
}

fn call_error(e: zbus::Error) -> SourceError {
    use zbus::DBusError;
    if timed_out(&e) {
        return SourceError::Failed(gettext("The disk service did not answer in time"));
    }
    match e {
        zbus::Error::MethodError(name, _, _) => method_error(name.as_str()),
        zbus::Error::FDO(e) => method_error(e.name().as_str()),
        _ => SourceError::Unavailable("D-Bus".to_string()),
    }
}

fn mounted(ifaces: &HashMap<String, Props>) -> bool {
    ifaces
        .get(FILESYSTEM)
        .and_then(|fs| get::<Vec<Vec<u8>>>(fs, "MountPoints"))
        .is_some_and(|m| !m.is_empty())
}

fn unlocked(ifaces: &HashMap<String, Props>) -> bool {
    ifaces
        .get(ENCRYPTED)
        .and_then(|e| get::<OwnedObjectPath>(e, "CleartextDevice"))
        .is_some_and(|c| c.as_str() != "/")
}

/// Every block object of `drive` and the ones stacked on them (LUKS
/// cleartext devices, device-mapper/LVM/MD holders), topmost first.
fn stack(
    objects: &Objects,
    drive: &OwnedObjectPath,
    holders: &dyn Fn(&str) -> Vec<String>,
) -> Vec<OwnedObjectPath> {
    let blocks: Vec<(&OwnedObjectPath, &Props)> = objects
        .iter()
        .filter_map(|(path, ifaces)| Some((path, ifaces.get(BLOCK)?)))
        .collect();
    let mut depth: HashMap<&OwnedObjectPath, usize> = HashMap::new();
    let mut queue: Vec<(&OwnedObjectPath, usize)> = blocks
        .iter()
        .filter(|(_, b)| get::<OwnedObjectPath>(b, "Drive").as_ref() == Some(drive))
        .map(|(p, _)| (*p, 0))
        .collect();
    while let Some((path, d)) = queue.pop() {
        if d > MAX_DEPTH || depth.get(path).is_some_and(|old| *old >= d) {
            continue;
        }
        depth.insert(path, d);
        let device = objects
            .get(path)
            .and_then(|i| i.get(BLOCK))
            .and_then(device_path);
        let held: Vec<String> = device.as_deref().map(holders).unwrap_or_default();
        for (p, b) in &blocks {
            let on_top = get::<OwnedObjectPath>(b, "CryptoBackingDevice").as_ref() == Some(path)
                || device_path(b).is_some_and(|dev| held.contains(&dev));
            if on_top {
                queue.push((*p, d + 1));
            }
        }
    }
    let mut out: Vec<(&OwnedObjectPath, usize)> = depth.into_iter().collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.as_str().cmp(b.0.as_str())));
    out.into_iter().map(|(p, _)| p.clone()).collect()
}

/// Unmounts every file system on the drive behind `device`, stacked ones
/// included, locks its unlocked encrypted devices, then `Drive.Eject`,
/// falling back to `PowerOff`. Succeeds only when nothing on the drive is
/// left mounted.
async fn eject_on(bus: &dyn Bus, device: &str) -> Result<(), SourceError> {
    let objects = bus.objects().await?;
    let drive = UDisksService::drive_of(&objects, device).ok_or(SourceError::NotFound)?;
    let holders = |d: &str| bus.holders(d);
    for path in stack(&objects, &drive, &holders) {
        let Some(ifaces) = objects.get(&path) else {
            continue;
        };
        if mounted(ifaces) {
            bus.call(&path, FILESYSTEM, "Unmount").await?;
        }
        if unlocked(ifaces) {
            // Best effort: e.g. active LVM volumes keep it open, and an open
            // mapping with nothing mounted loses no data.
            if let Err(e) = bus.call(&path, ENCRYPTED, "Lock").await {
                tracing::debug!("cannot lock an encrypted device before ejecting: {e}");
            }
        }
    }
    let objects = bus.objects().await?;
    if stack(&objects, &drive, &holders)
        .iter()
        .any(|p| objects.get(p).is_some_and(mounted))
    {
        return Err(busy());
    }
    let props = objects
        .get(&drive)
        .and_then(|i| i.get(DRIVE))
        .ok_or(SourceError::NotFound)?;
    let ejectable = get::<bool>(props, "Ejectable").unwrap_or(false);
    let can_power_off = get::<bool>(props, "CanPowerOff").unwrap_or(false);
    if ejectable {
        match bus.call(&drive, DRIVE, "Eject").await {
            Ok(()) => return Ok(()),
            Err(e) if !can_power_off => return Err(e),
            Err(_) => {}
        }
    }
    if can_power_off {
        return bus.call(&drive, DRIVE, "PowerOff").await;
    }
    // Nothing is mounted any more: safe to remove without Eject or PowerOff.
    Ok(())
}

#[async_trait(?Send)]
impl DiskService for UDisksService {
    async fn smart(&self, disk: &str) -> Result<Option<SmartView>, SourceError> {
        let (_, objects) = self.objects().await?;
        let Some(drive) = Self::drive_of(&objects, &format!("/dev/{disk}")) else {
            return Ok(None);
        };
        Ok(objects.get(&drive).and_then(smart_of))
    }

    async fn eject(&self, device: &str) -> Result<(), SourceError> {
        eject_on(&LiveBus::new(self), device).await
    }

    fn release(&self) {
        self.conn.borrow_mut().take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: Vec<(&str, Value<'static>)>) -> Props {
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_string(), OwnedValue::try_from(v).unwrap()))
            .collect()
    }

    #[test]
    fn ata_smart_is_converted_from_kelvin_and_seconds() {
        let ifaces = HashMap::from([(
            ATA.to_string(),
            props(vec![
                ("SmartSupported", Value::Bool(true)),
                ("SmartFailing", Value::Bool(false)),
                ("SmartTemperature", Value::F64(318.15)),
                ("SmartPowerOnSeconds", Value::U64(2785 * 3600 + 59)),
            ]),
        )]);
        let s = smart_of(&ifaces).unwrap();
        assert_eq!(s.status, SmartStatus::Verified);
        assert_eq!(s.temperature.map(|t| t.round()), Some(45.0));
        assert_eq!(s.power_on_hours, Some(2785));
        let unsupported = HashMap::from([(
            ATA.to_string(),
            props(vec![("SmartSupported", Value::Bool(false))]),
        )]);
        assert_eq!(smart_of(&unsupported), None);
        assert_eq!(smart_of(&HashMap::new()), None);
    }

    #[test]
    fn nvme_warnings_mean_failing() {
        let ifaces = HashMap::from([(
            NVME.to_string(),
            props(vec![
                (
                    "SmartCriticalWarning",
                    Value::from(vec!["temperature".to_string()]),
                ),
                ("SmartTemperature", Value::U16(320)),
                ("SmartPowerOnHours", Value::U64(100)),
            ]),
        )]);
        let s = smart_of(&ifaces).unwrap();
        assert_eq!(s.status, SmartStatus::Failing);
        assert_eq!(s.power_on_hours, Some(100));
    }

    fn path(p: &str) -> OwnedObjectPath {
        OwnedObjectPath::try_from(p).unwrap()
    }

    fn op(p: &str) -> Value<'static> {
        Value::from(zbus::zvariant::ObjectPath::try_from(p.to_string()).unwrap())
    }

    const DRV: &str = "/org/freedesktop/UDisks2/drives/Stick_SERIAL123";

    /// A block object: device, drive, optional backing device and mounts.
    fn block(dev: &str, drive: &str, backing: &str, mounts: &[&str]) -> HashMap<String, Props> {
        let mut ifaces = HashMap::from([(
            BLOCK.to_string(),
            props(vec![
                ("Device", Value::from(format!("{dev}\0").into_bytes())),
                ("Drive", op(drive)),
                ("CryptoBackingDevice", op(backing)),
            ]),
        )]);
        if !mounts.is_empty() {
            let m: Vec<Vec<u8>> = mounts.iter().map(|m| m.as_bytes().to_vec()).collect();
            ifaces.insert(
                FILESYSTEM.to_string(),
                props(vec![("MountPoints", Value::from(m))]),
            );
        }
        ifaces
    }

    fn drive(ejectable: bool, power_off: bool) -> HashMap<String, Props> {
        HashMap::from([(
            DRIVE.to_string(),
            props(vec![
                ("Ejectable", Value::Bool(ejectable)),
                ("CanPowerOff", Value::Bool(power_off)),
            ]),
        )])
    }

    /// UDisks in memory: Unmount clears the mounts (unless `sticky`), Lock
    /// clears the cleartext link, and `fail` answers a method with an error.
    #[derive(Default)]
    struct FakeBus {
        objects: RefCell<Objects>,
        holders: HashMap<String, Vec<String>>,
        sticky: bool,
        fail: HashMap<&'static str, SourceError>,
        calls: RefCell<Vec<String>>,
    }

    impl FakeBus {
        fn with(objects: Vec<(&str, HashMap<String, Props>)>) -> FakeBus {
            FakeBus {
                objects: RefCell::new(objects.into_iter().map(|(p, i)| (path(p), i)).collect()),
                ..Default::default()
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    #[async_trait(?Send)]
    impl Bus for FakeBus {
        async fn objects(&self) -> Result<Objects, SourceError> {
            Ok(self
                .objects
                .borrow()
                .iter()
                .map(|(p, i)| {
                    let i = i
                        .iter()
                        .map(|(n, props)| {
                            let props = props
                                .iter()
                                .map(|(k, v)| (k.clone(), v.try_clone().unwrap()))
                                .collect();
                            (n.clone(), props)
                        })
                        .collect();
                    (p.clone(), i)
                })
                .collect())
        }

        async fn call(
            &self,
            p: &OwnedObjectPath,
            _iface: &str,
            method: &str,
        ) -> Result<(), SourceError> {
            let name = p.as_str().rsplit('/').next().unwrap();
            self.calls.borrow_mut().push(format!("{method} {name}"));
            if let Some(e) = self.fail.get(method) {
                return Err(e.clone());
            }
            let mut objects = self.objects.borrow_mut();
            let ifaces = objects.get_mut(p).unwrap();
            match method {
                "Unmount" if !self.sticky => {
                    ifaces.insert(
                        FILESYSTEM.to_string(),
                        props(vec![("MountPoints", Value::from(Vec::<Vec<u8>>::new()))]),
                    );
                }
                "Lock" => {
                    ifaces.insert(
                        ENCRYPTED.to_string(),
                        props(vec![("CleartextDevice", op("/"))]),
                    );
                }
                _ => {}
            }
            Ok(())
        }

        fn holders(&self, device: &str) -> Vec<String> {
            self.holders.get(device).cloned().unwrap_or_default()
        }
    }

    const BLK: &str = "/org/freedesktop/UDisks2/block_devices";

    fn eject(bus: &FakeBus, device: &str) -> Result<(), SourceError> {
        futures_executor::block_on(eject_on(bus, device))
    }

    #[test]
    fn a_luks_volume_is_unmounted_and_locked_before_the_drive_ejects() {
        let mut part = block("/dev/sdb1", DRV, "/", &[]);
        part.insert(
            ENCRYPTED.to_string(),
            props(vec![("CleartextDevice", op(&format!("{BLK}/dm_2d0")))]),
        );
        let mut clear = block(
            "/dev/dm-0",
            "/",
            &format!("{BLK}/sdb1"),
            &["/media/u/Secret"],
        );
        clear.get_mut(BLOCK).unwrap().insert(
            "Symlinks".to_string(),
            OwnedValue::try_from(Value::from(vec![b"/dev/mapper/luks-1\0".to_vec()])).unwrap(),
        );
        let bus = FakeBus::with(vec![
            (DRV, drive(true, true)),
            (&format!("{BLK}/sdb"), block("/dev/sdb", DRV, "/", &[])),
            (&format!("{BLK}/sdb1"), part),
            (&format!("{BLK}/dm_2d0"), clear),
            (
                &format!("{BLK}/sda2"),
                block(
                    "/dev/sda2",
                    "/org/freedesktop/UDisks2/drives/Internal",
                    "/",
                    &["/"],
                ),
            ),
        ]);
        // The volume's id is its mount source, the mapper name.
        assert_eq!(eject(&bus, "/dev/mapper/luks-1"), Ok(()));
        assert_eq!(
            bus.calls(),
            ["Unmount dm_2d0", "Lock sdb1", "Eject Stick_SERIAL123"]
        );
    }

    #[test]
    fn file_systems_on_holders_are_unmounted_first() {
        let mut bus = FakeBus::with(vec![
            (DRV, drive(true, false)),
            (
                &format!("{BLK}/sdb1"),
                block("/dev/sdb1", DRV, "/", &["/media/u/A"]),
            ),
            (
                &format!("{BLK}/dm_2d1"),
                block("/dev/dm-1", "/", "/", &["/media/u/LV"]),
            ),
        ]);
        bus.holders = HashMap::from([("/dev/sdb1".to_string(), vec!["/dev/dm-1".to_string()])]);
        assert_eq!(eject(&bus, "/dev/sdb1"), Ok(()));
        assert_eq!(
            bus.calls(),
            ["Unmount dm_2d1", "Unmount sdb1", "Eject Stick_SERIAL123"]
        );
    }

    #[test]
    fn a_file_system_left_mounted_fails_the_eject() {
        let mut bus = FakeBus::with(vec![
            (DRV, drive(true, true)),
            (
                &format!("{BLK}/sdb1"),
                block("/dev/sdb1", DRV, "/", &["/media/u/A"]),
            ),
        ]);
        bus.sticky = true;
        assert_eq!(eject(&bus, "/dev/sdb1"), Err(busy()));
        assert_eq!(bus.calls(), ["Unmount sdb1"]);
    }

    #[test]
    fn eject_and_power_off_errors_are_not_swallowed() {
        let blk = format!("{BLK}/sdb1");
        let objects = || {
            vec![
                (DRV, drive(true, false)),
                (blk.as_str(), block("/dev/sdb1", DRV, "/", &[])),
            ]
        };
        let mut bus = FakeBus::with(objects());
        bus.fail.insert("Eject", busy());
        assert_eq!(eject(&bus, "/dev/sdb1"), Err(busy()));

        let mut bus = FakeBus::with(objects());
        bus.objects
            .borrow_mut()
            .insert(path(DRV), drive(true, true));
        bus.fail.insert("Eject", busy());
        bus.fail.insert("PowerOff", SourceError::NotAuthorized);
        assert_eq!(eject(&bus, "/dev/sdb1"), Err(SourceError::NotAuthorized));
        assert_eq!(
            bus.calls(),
            ["Eject Stick_SERIAL123", "PowerOff Stick_SERIAL123"]
        );
    }

    #[test]
    fn a_drive_that_cannot_eject_is_safe_once_nothing_is_mounted() {
        let blk = format!("{BLK}/mmcblk0p1");
        let bus = FakeBus::with(vec![
            (DRV, drive(false, false)),
            (
                blk.as_str(),
                block("/dev/mmcblk0p1", DRV, "/", &["/media/u/SD"]),
            ),
        ]);
        assert_eq!(eject(&bus, "/dev/mmcblk0p1"), Ok(()));
        assert_eq!(bus.calls(), ["Unmount mmcblk0p1"]);
        assert_eq!(eject(&bus, "/dev/sdz9"), Err(SourceError::NotFound));
    }

    #[test]
    fn a_device_without_a_drive_is_not_ejected() {
        let blk = format!("{BLK}/dm_2d3");
        let bus = FakeBus::with(vec![(
            blk.as_str(),
            block("/dev/dm-3", "/", "/", &["/srv"]),
        )]);
        assert_eq!(eject(&bus, "/dev/dm-3"), Err(SourceError::NotFound));
        assert!(bus.calls().is_empty());
    }

    #[test]
    fn error_texts_never_reach_the_caller() {
        let leak =
            "Object does not exist at path “/org/freedesktop/UDisks2/drives/Stick_SERIAL123”";
        let reply = zbus::Message::method_call("/", "Eject")
            .unwrap()
            .build(&())
            .unwrap();
        let cases = [
            (
                "org.freedesktop.DBus.Error.UnknownObject",
                SourceError::NotFound,
            ),
            (
                "org.freedesktop.DBus.Error.UnknownMethod",
                SourceError::NotFound,
            ),
            (
                "org.freedesktop.UDisks2.Error.NotAuthorizedCanObtain",
                SourceError::NotAuthorized,
            ),
            ("org.freedesktop.UDisks2.Error.DeviceBusy", busy()),
            (
                "org.freedesktop.UDisks2.Error.Failed",
                SourceError::Failed("The disk service reported an error".to_string()),
            ),
        ];
        for (name, want) in cases {
            let e = zbus::Error::MethodError(
                zbus::names::OwnedErrorName::try_from(name).unwrap(),
                Some(leak.to_string()),
                reply.clone(),
            );
            let got = call_error(e);
            assert!(!got.to_string().contains("SERIAL123"), "{got}");
            assert_eq!(got, want);
        }
        let fdo = zbus::Error::FDO(Box::new(zbus::fdo::Error::UnknownObject(leak.to_string())));
        assert_eq!(call_error(fdo), SourceError::NotFound);
        let other = call_error(zbus::Error::Failure(leak.to_string()));
        assert!(!other.to_string().contains("SERIAL123"));
    }

    #[test]
    fn reads_and_actions_give_up_when_udisksd_never_answers() {
        use crate::metrics::sysbus::{testing::silent, ACTION_TIMEOUT, READ_TIMEOUT};
        use futures_executor::block_on;
        let s = silent();
        let service = UDisksService::with_bus(s.bus.clone());
        assert!(matches!(
            block_on(service.smart("sda")),
            Err(SourceError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(service.eject("/dev/sdb1")),
            Err(SourceError::Unavailable(_))
        ));
        assert_eq!(*s.requested.borrow(), [READ_TIMEOUT]);
        // Unmount, Lock, Eject and PowerOff use the long limit, and a call
        // that runs out of it is a failure with our own text.
        let live = LiveBus::new(&service);
        assert_eq!(
            block_on(live.call(&path(DRV), DRIVE, "Eject")),
            Err(SourceError::Failed(
                "The disk service did not answer in time".to_string()
            ))
        );
        assert_eq!(s.requested.borrow().last(), Some(&ACTION_TIMEOUT));
    }

    #[test]
    fn block_device_bytes_drop_the_nul() {
        let block = props(vec![("Device", Value::from(b"/dev/sdb2\0".to_vec()))]);
        assert_eq!(device_path(&block).as_deref(), Some("/dev/sdb2"));
    }
}

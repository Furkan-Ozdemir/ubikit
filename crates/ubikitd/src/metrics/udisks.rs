// SPDX-License-Identifier: GPL-3.0-or-later
//! UDisks2 on the system bus (§4.11): unprivileged SMART status and
//! ejecting external drives. Drive object paths contain serial numbers;
//! they never leave this module.

use std::cell::RefCell;
use std::collections::HashMap;

use async_trait::async_trait;
use ubikit_core::monitor::disk::{smart_temperature, SmartStatus, SmartView};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{DiskService, SourceError};

const SERVICE: &str = "org.freedesktop.UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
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

#[derive(Default)]
pub struct UDisksService {
    conn: RefCell<Option<zbus::Connection>>,
}

impl UDisksService {
    async fn connection(&self) -> Result<zbus::Connection, SourceError> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let c = zbus::Connection::system().await.map_err(err)?;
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

    /// The drive object behind a block device path (`/dev/sdb`).
    fn drive_of(objects: &Objects, device: &str) -> Option<OwnedObjectPath> {
        objects.values().find_map(|ifaces| {
            let block = ifaces.get(BLOCK)?;
            (device_path(block).as_deref() == Some(device))
                .then(|| get::<OwnedObjectPath>(block, "Drive"))?
        })
    }

    async fn call(
        conn: &zbus::Connection,
        path: &OwnedObjectPath,
        iface: &str,
        method: &str,
    ) -> Result<(), SourceError> {
        let proxy = zbus::Proxy::new(conn, SERVICE, path.as_str(), iface)
            .await
            .map_err(err)?;
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        proxy
            .call::<_, _, ()>(method, &(options,))
            .await
            .map_err(|e| match e {
                zbus::Error::MethodError(_, Some(text), _) => SourceError::Failed(text),
                other => SourceError::Failed(other.to_string()),
            })
    }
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
        let (conn, objects) = self.objects().await?;
        let drive = Self::drive_of(&objects, device).ok_or(SourceError::NotFound)?;
        for (path, ifaces) in &objects {
            let (Some(block), Some(fs)) = (ifaces.get(BLOCK), ifaces.get(FILESYSTEM)) else {
                continue;
            };
            let mounted = get::<Vec<Vec<u8>>>(fs, "MountPoints").is_some_and(|m| !m.is_empty());
            if mounted && get::<OwnedObjectPath>(block, "Drive").as_ref() == Some(&drive) {
                Self::call(&conn, path, FILESYSTEM, "Unmount").await?;
            }
        }
        let props = objects.get(&drive).and_then(|i| i.get(DRIVE));
        let ejectable = props
            .and_then(|p| get::<bool>(p, "Ejectable"))
            .unwrap_or(false);
        let can_power_off = props
            .and_then(|p| get::<bool>(p, "CanPowerOff"))
            .unwrap_or(false);
        if ejectable && Self::call(&conn, &drive, DRIVE, "Eject").await.is_ok() {
            return Ok(());
        }
        if can_power_off {
            return Self::call(&conn, &drive, DRIVE, "PowerOff").await;
        }
        // Unmounted is already safe to remove when the drive cannot eject.
        Ok(())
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

    #[test]
    fn block_device_bytes_drop_the_nul() {
        let block = props(vec![("Device", Value::from(b"/dev/sdb2\0".to_vec()))]);
        assert_eq!(device_path(&block).as_deref(), Some("/dev/sdb2"));
    }
}

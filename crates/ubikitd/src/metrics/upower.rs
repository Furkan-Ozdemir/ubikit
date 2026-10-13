// SPDX-License-Identifier: GPL-3.0-or-later
//! UPower on the system bus (§4.12): devices are read once on connect and
//! kept current by their PropertiesChanged and the manager's DeviceAdded /
//! DeviceRemoved signals. Every change calls the hub's listener, which reads
//! power at once when the plan needs it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};

use async_trait::async_trait;
use futures_util::future::{abortable, AbortHandle};
use futures_util::StreamExt;
use ubikit_core::monitor::power::{PowerView, UpDevice};
use zbus::names::InterfaceName;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::{PowerSource, SourceError};

const DEVICE_IFACE: &str = "org.freedesktop.UPower.Device";

#[zbus::proxy(
    interface = "org.freedesktop.UPower",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower"
)]
trait UPower {
    fn enumerate_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    fn get_display_device(&self) -> zbus::Result<OwnedObjectPath>;
    #[zbus(signal)]
    fn device_added(&self, device: OwnedObjectPath) -> zbus::Result<()>;
    #[zbus(signal)]
    fn device_removed(&self, device: OwnedObjectPath) -> zbus::Result<()>;
}

fn err(e: impl std::fmt::Display) -> SourceError {
    SourceError::Unavailable(e.to_string())
}

/// UPower `Device` properties → the core's plain copy.
pub fn device_from(path: &str, props: &HashMap<String, OwnedValue>) -> UpDevice {
    fn get<T: TryFrom<OwnedValue>>(props: &HashMap<String, OwnedValue>, key: &str) -> Option<T> {
        props
            .get(key)
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| T::try_from(v).ok())
    }
    UpDevice {
        path: path.to_string(),
        kind: get(props, "Type").unwrap_or(0),
        power_supply: get(props, "PowerSupply").unwrap_or(false),
        online: get(props, "Online").unwrap_or(false),
        state: get(props, "State").unwrap_or(0),
        percentage: get(props, "Percentage").unwrap_or(f64::NAN),
        battery_level: get(props, "BatteryLevel").unwrap_or(0),
        energy_rate: get(props, "EnergyRate").unwrap_or(0.0),
        time_to_empty: get(props, "TimeToEmpty").unwrap_or(0),
        capacity: get(props, "Capacity").unwrap_or(0.0),
        charge_cycles: get(props, "ChargeCycles").unwrap_or(-1),
        temperature: get(props, "Temperature").unwrap_or(0.0),
        model: get(props, "Model").unwrap_or_default(),
        native_path: get(props, "NativePath").unwrap_or_default(),
        is_present: get(props, "IsPresent").unwrap_or(false),
    }
}

#[derive(Default)]
struct Cache {
    devices: BTreeMap<String, UpDevice>,
    display: Option<UpDevice>,
    display_path: String,
}

pub struct UPowerSource {
    me: Weak<UPowerSource>,
    conn: RefCell<Option<zbus::Connection>>,
    cache: RefCell<Cache>,
    tasks: RefCell<Vec<AbortHandle>>,
    listener: RefCell<Option<Rc<dyn Fn()>>>,
    connected: Cell<bool>,
}

impl UPowerSource {
    pub fn new() -> Rc<UPowerSource> {
        Rc::new_cyclic(|me| UPowerSource {
            me: me.clone(),
            conn: RefCell::new(None),
            cache: RefCell::new(Cache::default()),
            tasks: RefCell::new(Vec::new()),
            listener: RefCell::new(None),
            connected: Cell::new(false),
        })
    }

    fn notify(&self) {
        let listener = self.listener.borrow().clone();
        if let Some(l) = listener {
            l();
        }
    }

    async fn read_device(conn: &zbus::Connection, path: &str) -> Result<UpDevice, SourceError> {
        let props = zbus::fdo::PropertiesProxy::builder(conn)
            .destination("org.freedesktop.UPower")
            .map_err(err)?
            .path(path)
            .map_err(err)?
            .build()
            .await
            .map_err(err)?;
        let all = props
            .get_all(InterfaceName::from_static_str_unchecked(DEVICE_IFACE))
            .await
            .map_err(err)?;
        Ok(device_from(path, &all))
    }

    /// Follows one device's PropertiesChanged; re-reads it on each change.
    fn follow(&self, conn: &zbus::Connection, path: String) {
        let (conn, weak) = (conn.clone(), self.me.clone());
        let (task, handle) = abortable(async move {
            let Ok(builder) =
                zbus::fdo::PropertiesProxy::builder(&conn).destination("org.freedesktop.UPower")
            else {
                return;
            };
            let Ok(builder) = builder.path(path.as_str()) else {
                return;
            };
            let Ok(props) = builder.build().await else {
                return;
            };
            let Ok(mut changes) = props.receive_properties_changed().await else {
                return;
            };
            while changes.next().await.is_some() {
                let Ok(device) = UPowerSource::read_device(&conn, &path).await else {
                    continue;
                };
                let Some(me) = weak.upgrade() else { return };
                {
                    let mut cache = me.cache.borrow_mut();
                    if cache.display_path == path {
                        cache.display = Some(device);
                    } else {
                        cache.devices.insert(path.clone(), device);
                    }
                }
                me.notify();
            }
        });
        self.tasks.borrow_mut().push(handle);
        glib::spawn_future_local(async move {
            let _ = task.await;
        });
    }

    fn follow_manager(&self, conn: &zbus::Connection) {
        let (conn, weak) = (conn.clone(), self.me.clone());
        let (task, handle) = abortable(async move {
            let Ok(manager) = UPowerProxy::new(&conn).await else {
                return;
            };
            let (Ok(added), Ok(removed)) = (
                manager.receive_device_added().await,
                manager.receive_device_removed().await,
            ) else {
                return;
            };
            let added = added
                .filter_map(|s| async move { s.args().ok().map(|a| (true, a.device.to_string())) });
            let removed = removed.filter_map(|s| async move {
                s.args().ok().map(|a| (false, a.device.to_string()))
            });
            let events = futures_util::stream::select(added.boxed_local(), removed.boxed_local());
            futures_util::pin_mut!(events);
            while let Some((is_added, path)) = events.next().await {
                let Some(me) = weak.upgrade() else { return };
                if is_added {
                    if let Ok(device) = UPowerSource::read_device(&conn, &path).await {
                        me.cache.borrow_mut().devices.insert(path.clone(), device);
                        me.follow(&conn, path);
                    }
                } else {
                    me.cache.borrow_mut().devices.remove(&path);
                }
                me.notify();
            }
        });
        self.tasks.borrow_mut().push(handle);
        glib::spawn_future_local(async move {
            let _ = task.await;
        });
    }
}

#[async_trait(?Send)]
impl PowerSource for UPowerSource {
    async fn connect(&self) -> Result<(), SourceError> {
        if self.connected.get() {
            return Ok(());
        }
        let conn = zbus::Connection::system().await.map_err(err)?;
        let manager = UPowerProxy::new(&conn).await.map_err(err)?;
        let paths = manager.enumerate_devices().await.map_err(err)?;
        let display_path = manager.get_display_device().await.map_err(err)?.to_string();
        let mut cache = Cache {
            display_path: display_path.clone(),
            ..Default::default()
        };
        for p in &paths {
            if let Ok(d) = UPowerSource::read_device(&conn, p.as_str()).await {
                cache.devices.insert(p.to_string(), d);
            }
        }
        cache.display = UPowerSource::read_device(&conn, &display_path).await.ok();
        *self.cache.borrow_mut() = cache;
        for p in paths.iter().map(|p| p.to_string()).chain([display_path]) {
            self.follow(&conn, p);
        }
        self.follow_manager(&conn);
        *self.conn.borrow_mut() = Some(conn);
        self.connected.set(true);
        Ok(())
    }

    fn disconnect(&self) {
        for h in self.tasks.borrow_mut().drain(..) {
            h.abort();
        }
        self.conn.borrow_mut().take();
        *self.cache.borrow_mut() = Cache::default();
        self.connected.set(false);
    }

    fn connected(&self) -> bool {
        self.connected.get()
    }

    fn snapshot(&self) -> PowerView {
        let cache = self.cache.borrow();
        PowerView {
            devices: cache.devices.values().cloned().collect(),
            display: cache.display.clone(),
            ucsi: Vec::new(),
        }
    }

    fn set_listener(&self, on_change: Box<dyn Fn()>) {
        *self.listener.borrow_mut() = Some(Rc::from(on_change));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value;

    #[test]
    fn properties_map_to_a_device() {
        let mut p: HashMap<String, OwnedValue> = HashMap::new();
        let mut put = |k: &str, v: Value<'static>| {
            p.insert(k.to_string(), OwnedValue::try_from(v).unwrap());
        };
        put("Type", Value::U32(2));
        put("PowerSupply", Value::Bool(true));
        put("State", Value::U32(1));
        put("Percentage", Value::F64(23.0));
        put("TimeToEmpty", Value::I64(0));
        put("ChargeCycles", Value::I32(-1));
        put("Model", Value::from("DELL"));
        put("IsPresent", Value::Bool(true));
        let d = device_from("/org/freedesktop/UPower/devices/battery_BAT0", &p);
        assert_eq!(
            (d.kind, d.state, d.percentage, d.charge_cycles),
            (2, 1, 23.0, -1)
        );
        assert!(d.power_supply && d.is_present && !d.online);
        assert_eq!(d.model, "DELL");
    }
}

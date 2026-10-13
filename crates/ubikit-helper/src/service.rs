// SPDX-License-Identifier: GPL-3.0-or-later
//! `io.github.furkan.UbikitHelper1` (§9.2). Every method acts for the
//! calling uid only; reads need that uid's grant; Grant asks polkit.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use zbus::message::Header;
use zbus::names::BusName;

use crate::config::Config;
use crate::grants::Grants;
use crate::polkit::{self, Decision};
use crate::rapl::{self, PowerMeter};
use crate::smart::{self, SmartCache};

pub const BUS_NAME: &str = "io.github.furkan.UbikitHelper1";
pub const OBJECT_PATH: &str = "/io/github/furkan/UbikitHelper";
pub const VERSION: u32 = 1;
pub const CAPABILITIES: [&str; 2] = ["system_power", "disk_health"];

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "io.github.furkan.UbikitHelper1.Error")]
pub enum HelperError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NotAuthorized(String),
    Unsupported(String),
    InvalidArgs(String),
    Failed(String),
    Cancelled(String),
}

impl From<zbus::fdo::Error> for HelperError {
    fn from(e: zbus::fdo::Error) -> Self {
        HelperError::ZBus(e.into())
    }
}

/// Calls in flight and the time of the last one, for the idle exit.
#[derive(Debug)]
pub struct Activity {
    pub busy: AtomicUsize,
    pub last: Mutex<Instant>,
}

impl Default for Activity {
    fn default() -> Self {
        Activity {
            busy: AtomicUsize::new(0),
            last: Mutex::new(Instant::now()),
        }
    }
}

struct Busy<'a>(&'a Activity);

impl<'a> Busy<'a> {
    fn new(a: &'a Activity) -> Self {
        a.busy.fetch_add(1, Ordering::SeqCst);
        Busy(a)
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        *self.0.last.lock().expect("activity lock") = Instant::now();
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct Helper {
    cfg: Config,
    grants: Grants,
    power: Mutex<PowerMeter>,
    smart: Mutex<SmartCache>,
    started: Instant,
    pub activity: Arc<Activity>,
}

impl Helper {
    pub fn new(cfg: Config) -> Helper {
        Helper {
            grants: Grants::new(cfg.state_dir.clone()),
            cfg,
            power: Mutex::new(PowerMeter::default()),
            smart: Mutex::new(SmartCache::default()),
            started: Instant::now(),
            activity: Arc::new(Activity::default()),
        }
    }

    async fn caller(
        hdr: &Header<'_>,
        conn: &zbus::Connection,
    ) -> Result<(String, u32), HelperError> {
        let sender = hdr
            .sender()
            .ok_or_else(|| HelperError::Failed("no sender".into()))?
            .to_owned();
        let dbus = zbus::fdo::DBusProxy::new(conn).await?;
        let uid = dbus
            .get_connection_unix_user(BusName::Unique(sender.clone()))
            .await?;
        Ok((sender.to_string(), uid))
    }

    fn domains(&self) -> Vec<rapl::Domain> {
        rapl::discover(&self.cfg.sys("/sys/class/powercap"))
    }

    /// `None` when supported, else the reason.
    fn unsupported(&self, cap: &str) -> Option<&'static str> {
        match cap {
            "system_power" if self.domains().is_empty() => Some("hardware"),
            "disk_health" if !self.cfg.smartctl.exists() => Some("missing_tool"),
            _ => None,
        }
    }

    fn check_cap(cap: &str) -> Result<(), HelperError> {
        if CAPABILITIES.contains(&cap) {
            Ok(())
        } else {
            Err(HelperError::InvalidArgs(format!(
                "unknown capability {cap}"
            )))
        }
    }

    fn require(&self, uid: u32, cap: &str) -> Result<(), HelperError> {
        if self.grants.has(uid, cap) {
            Ok(())
        } else {
            Err(HelperError::NotAuthorized(format!("{cap} is not granted")))
        }
    }
}

#[zbus::interface(name = "io.github.furkan.UbikitHelper1")]
impl Helper {
    async fn get_status(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<String, HelperError> {
        let _busy = Busy::new(&self.activity);
        let (_, uid) = Self::caller(&hdr, conn).await?;
        let caps: serde_json::Map<String, serde_json::Value> = CAPABILITIES
            .iter()
            .map(|cap| {
                let reason = self.unsupported(cap);
                let v = json!({"supported": reason.is_none(), "granted": self.grants.has(uid, cap), "reason": reason});
                (cap.to_string(), v)
            })
            .collect();
        Ok(json!({"version": VERSION, "caps": caps}).to_string())
    }

    async fn grant(
        &self,
        capability: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<(), HelperError> {
        let _busy = Busy::new(&self.activity);
        Self::check_cap(&capability)?;
        if let Some(reason) = self.unsupported(&capability) {
            return Err(HelperError::Unsupported(reason.into()));
        }
        let (sender, uid) = Self::caller(&hdr, conn).await?;
        let interactive = hdr
            .primary()
            .flags()
            .contains(zbus::message::Flags::AllowInteractiveAuth);
        let action = polkit::action_for(&capability).expect("checked above");
        match polkit::check(conn, &sender, action, interactive).await? {
            Decision::Allowed => self
                .grants
                .set(uid, &capability, true)
                .map_err(|e| HelperError::Failed(e.to_string())),
            Decision::Denied => Err(HelperError::NotAuthorized("authorization denied".into())),
            Decision::Cancelled => Err(HelperError::Cancelled("authorization dismissed".into())),
        }
    }

    /// Removing one's own grant needs no authentication.
    async fn revoke(
        &self,
        capability: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<(), HelperError> {
        let _busy = Busy::new(&self.activity);
        Self::check_cap(&capability)?;
        let (_, uid) = Self::caller(&hdr, conn).await?;
        self.grants
            .set(uid, &capability, false)
            .map_err(|e| HelperError::Failed(e.to_string()))
    }

    async fn read_power(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<String, HelperError> {
        let _busy = Busy::new(&self.activity);
        let (_, uid) = Self::caller(&hdr, conn).await?;
        self.require(uid, "system_power")?;
        let domains = self.domains();
        let now = self.started.elapsed();
        let read =
            |p: &std::path::Path| std::fs::read_to_string(p).ok()?.trim().parse::<u64>().ok();
        let result = self
            .power
            .lock()
            .expect("power lock")
            .read(uid, &domains, now, &read);
        Ok(rapl::reply(&result).to_string())
    }

    async fn read_disk_health(
        &self,
        disk: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<String, HelperError> {
        let _busy = Busy::new(&self.activity);
        if !smart::valid_disk(&disk) || !self.cfg.sys(&format!("/sys/block/{disk}")).exists() {
            return Err(HelperError::InvalidArgs(format!("not a disk: {disk}")));
        }
        let (_, uid) = Self::caller(&hdr, conn).await?;
        self.require(uid, "disk_health")?;
        if !self.cfg.smartctl.exists() {
            return Err(HelperError::Unsupported("missing_tool".into()));
        }
        let summary = self
            .smart
            .lock()
            .expect("smart lock")
            .get(&self.cfg.smartctl, &disk)
            .map_err(HelperError::Failed)?;
        Ok(serde_json::to_string(&summary).expect("summary serializes"))
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        VERSION
    }
}

/// Exits after `idle` without calls (none in flight).
pub fn idle_loop(activity: &Activity, idle: Duration) {
    loop {
        std::thread::sleep(Duration::from_millis(500).min(idle));
        let quiet = activity.last.lock().expect("activity lock").elapsed() >= idle;
        if quiet && activity.busy.load(Ordering::SeqCst) == 0 {
            return;
        }
    }
}

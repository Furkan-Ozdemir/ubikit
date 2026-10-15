// SPDX-License-Identifier: GPL-3.0-or-later
//! PackageKit on the system bus: CreateTransaction → SetHints → InstallFiles,
//! progress and result as `PkEvent`s (spec §12.4). Flag 0 (not
//! ONLY_TRUSTED) makes polkit ask for the administrator password each time.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use async_trait::async_trait;
use futures_util::StreamExt;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::{PackageKit, PkEvent};

pub const PK_NAME: &str = "org.freedesktop.PackageKit";
pub const PK_PATH: &str = "/org/freedesktop/PackageKit";
/// PkStatusEnum WAITING_FOR_AUTH.
const STATUS_WAITING_FOR_AUTH: u32 = 31;
/// PkExitEnum SUCCESS.
const EXIT_SUCCESS: u32 = 1;

#[zbus::proxy(
    interface = "org.freedesktop.PackageKit",
    default_service = "org.freedesktop.PackageKit",
    default_path = "/org/freedesktop/PackageKit"
)]
trait Manager {
    fn create_transaction(&self) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.PackageKit.Transaction",
    default_service = "org.freedesktop.PackageKit"
)]
trait Transaction {
    fn set_hints(&self, hints: &[&str]) -> zbus::Result<()>;
    fn install_files(&self, transaction_flags: u64, full_paths: &[&str]) -> zbus::Result<()>;
    fn cancel(&self) -> zbus::Result<()>;
}

/// `interactive=true` lets polkit ask; the locale makes PackageKit's own
/// messages match the session.
pub fn hints(lang: Option<&str>) -> Vec<String> {
    vec![
        "interactive=true".to_string(),
        format!("locale={}", lang.filter(|l| !l.is_empty()).unwrap_or("C")),
    ]
}

/// PkErrorEnum values the installer tells apart; the rest keep their number.
pub fn error_name(code: u32) -> String {
    match code {
        4 => "internal-error".into(),
        17 => "transaction-cancelled".into(),
        26 => "cannot-get-lock".into(),
        29 => "local-install-failed".into(),
        38 => "invalid-package-file".into(),
        45 => "incompatible-architecture".into(),
        48 => "not-authorized".into(),
        other => format!("error-{other}"),
    }
}

pub fn status_event(status: u32) -> Option<PkEvent> {
    (status == STATUS_WAITING_FOR_AUTH).then_some(PkEvent::Authorizing)
}

/// 101 means "unknown"; 0 carries no news.
pub fn percent_event(percent: u32) -> Option<PkEvent> {
    (1..=100)
        .contains(&percent)
        .then_some(PkEvent::Percentage(percent))
}

pub struct PkClient {
    address: Option<String>,
    current: RefCell<Option<TransactionProxy<'static>>>,
}

impl Default for PkClient {
    fn default() -> Self {
        PkClient::new()
    }
}

impl PkClient {
    /// PackageKit on the system bus.
    pub fn new() -> PkClient {
        PkClient {
            address: None,
            current: RefCell::new(None),
        }
    }

    /// PackageKit on another bus (tests run a private one).
    pub fn on_bus(address: &str) -> PkClient {
        PkClient {
            address: Some(address.to_string()),
            current: RefCell::new(None),
        }
    }

    async fn connection(&self) -> zbus::Result<zbus::Connection> {
        match &self.address {
            None => zbus::Connection::system().await,
            Some(address) => {
                zbus::connection::Builder::address(address.as_str())?
                    .build()
                    .await
            }
        }
    }

    async fn run(
        &self,
        path: &Path,
        hints: &[String],
        events: &dyn Fn(PkEvent),
    ) -> zbus::Result<()> {
        let conn = self.connection().await?;
        let tid = ManagerProxy::new(&conn).await?.create_transaction().await?;
        let tx = TransactionProxy::builder(&conn)
            .path(tid.clone())?
            .build()
            .await?;
        // One ordered stream of this transaction's signals, subscribed
        // before the call so nothing is missed.
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .path(tid.as_ref())?
            .build();
        let mut stream = zbus::MessageStream::for_match_rule(rule, &conn, None).await?;
        *self.current.borrow_mut() = Some(tx.clone());
        let hint_refs: Vec<&str> = hints.iter().map(String::as_str).collect();
        tx.set_hints(&hint_refs).await?;
        let file = path
            .to_str()
            .ok_or_else(|| zbus::Error::Failure("the package path is not UTF-8".into()))?;
        tx.install_files(0, &[file]).await?;
        while let Some(message) = stream.next().await {
            let message = message?;
            let header = message.header();
            let member = header.member().map(|m| m.as_str().to_string());
            match member.as_deref() {
                Some("PropertiesChanged") => {
                    let (_, changed, _): (String, HashMap<String, OwnedValue>, Vec<String>) =
                        message.body().deserialize()?;
                    if let Some(p) = changed
                        .get("Percentage")
                        .and_then(|v| v.downcast_ref::<u32>().ok())
                    {
                        if let Some(e) = percent_event(p) {
                            events(e);
                        }
                    }
                    if let Some(s) = changed
                        .get("Status")
                        .and_then(|v| v.downcast_ref::<u32>().ok())
                    {
                        if let Some(e) = status_event(s) {
                            events(e);
                        }
                    }
                }
                Some("ErrorCode") => {
                    let (code, details): (u32, String) = message.body().deserialize()?;
                    events(PkEvent::Error {
                        code: error_name(code),
                        details,
                    });
                }
                Some("Finished") => {
                    let (exit, _runtime): (u32, u32) = message.body().deserialize()?;
                    events(PkEvent::Finished {
                        success: exit == EXIT_SUCCESS,
                    });
                    break;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[async_trait(?Send)]
impl PackageKit for PkClient {
    async fn available(&self) -> bool {
        let Ok(conn) = self.connection().await else {
            return false;
        };
        let Ok(dbus) = zbus::fdo::DBusProxy::new(&conn).await else {
            return false;
        };
        let name = zbus::names::BusName::try_from(PK_NAME).expect("valid bus name");
        if dbus.name_has_owner(name).await.unwrap_or(false) {
            return true;
        }
        dbus.list_activatable_names()
            .await
            .map(|names| names.iter().any(|n| n.as_str() == PK_NAME))
            .unwrap_or(false)
    }

    async fn install_file(
        &self,
        path: &Path,
        hints: &[String],
        events: Rc<dyn Fn(PkEvent)>,
    ) -> Result<(), String> {
        let result = self.run(path, hints, &*events).await;
        self.current.borrow_mut().take();
        result.map_err(|e| match e {
            zbus::Error::MethodError(_, Some(message), _) => message,
            other => other.to_string(),
        })
    }

    fn cancel(&self) {
        let Some(tx) = self.current.borrow().clone() else {
            return;
        };
        glib::spawn_future_local(async move {
            if let Err(e) = tx.cancel().await {
                tracing::warn!("cannot cancel the PackageKit transaction: {e}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex};

    use zbus::object_server::SignalEmitter;
    use zbus::zvariant::OwnedObjectPath;

    /// A private dbus-daemon: the client never sees the real system bus.
    struct Bus(Child, String);

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// No service directories: the session config would list snapd's
    /// session-activatable org.freedesktop.PackageKit, and nothing on this
    /// bus may be activated.
    const BUS_CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

    fn private_bus() -> Option<Bus> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let config =
            std::env::temp_dir().join(format!("ubikit-pk-bus-{}-{n}.conf", std::process::id()));
        std::fs::write(&config, BUS_CONFIG).ok()?;
        let spawned = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn();
        let Ok(mut child) = spawned else {
            let _ = std::fs::remove_file(&config);
            return None;
        };
        let mut line = String::new();
        let read = BufReader::new(child.stdout.take()?).read_line(&mut line);
        // The daemon has read its config once it printed the address.
        let _ = std::fs::remove_file(&config);
        read.ok()?;
        Some(Bus(child, line.trim().to_string()))
    }

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);

    struct FakePk {
        log: Log,
        refuse: bool,
    }

    #[zbus::interface(name = "org.freedesktop.PackageKit")]
    impl FakePk {
        async fn create_transaction(
            &self,
            #[zbus(object_server)] server: &zbus::ObjectServer,
        ) -> zbus::fdo::Result<OwnedObjectPath> {
            let path = OwnedObjectPath::try_from("/1_test").expect("valid path");
            let tx = FakeTx {
                log: self.log.clone(),
                refuse: self.refuse,
                percentage: 101,
            };
            server.at(&path, tx).await?;
            Ok(path)
        }
    }

    struct FakeTx {
        log: Log,
        refuse: bool,
        percentage: u32,
    }

    #[zbus::interface(name = "org.freedesktop.PackageKit.Transaction")]
    impl FakeTx {
        fn set_hints(&self, hints: Vec<String>) {
            self.log
                .0
                .lock()
                .unwrap()
                .push(format!("hints {}", hints.join(",")));
        }

        async fn install_files(
            &mut self,
            flags: u64,
            files: Vec<String>,
            #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        ) -> zbus::fdo::Result<()> {
            self.log
                .0
                .lock()
                .unwrap()
                .push(format!("install {flags} {}", files.join(",")));
            self.percentage = 40;
            self.percentage_changed(&emitter).await?;
            if self.refuse {
                Self::error_code(&emitter, 48, "Not authorized").await?;
                Self::finished(&emitter, 2, 0).await?;
            } else {
                Self::finished(&emitter, 1, 5).await?;
            }
            Ok(())
        }

        fn cancel(&self) {
            self.log.0.lock().unwrap().push("cancel".into());
        }

        #[zbus(property)]
        fn percentage(&self) -> u32 {
            self.percentage
        }

        #[zbus(signal)]
        async fn error_code(
            emitter: &SignalEmitter<'_>,
            code: u32,
            details: &str,
        ) -> zbus::Result<()>;

        #[zbus(signal)]
        async fn finished(emitter: &SignalEmitter<'_>, exit: u32, runtime: u32)
            -> zbus::Result<()>;
    }

    fn serve(address: &str, refuse: bool) -> (zbus::blocking::Connection, Log) {
        let log = Log::default();
        let conn = zbus::blocking::connection::Builder::address(address)
            .unwrap()
            .name(PK_NAME)
            .unwrap()
            .serve_at(
                PK_PATH,
                FakePk {
                    log: log.clone(),
                    refuse,
                },
            )
            .unwrap()
            .build()
            .unwrap();
        (conn, log)
    }

    fn install(client: &PkClient) -> Vec<PkEvent> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        futures_executor::block_on(client.install_file(
            Path::new("/tmp/ubikit-test.deb"),
            &["interactive=true".to_string(), "locale=C".to_string()],
            Rc::new(move |e| sink.borrow_mut().push(e)),
        ))
        .unwrap();
        events.take()
    }

    #[test]
    fn installs_through_a_fake_packagekit_on_a_private_bus() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, log) = serve(&bus.1, false);
        let client = PkClient::on_bus(&bus.1);
        assert!(futures_executor::block_on(client.available()));
        assert_eq!(
            install(&client),
            [PkEvent::Percentage(40), PkEvent::Finished { success: true }]
        );
        assert_eq!(
            *log.0.lock().unwrap(),
            [
                "hints interactive=true,locale=C",
                "install 0 /tmp/ubikit-test.deb"
            ]
        );
    }

    #[test]
    fn a_refused_password_reports_not_authorized() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        let (_server, _log) = serve(&bus.1, true);
        let client = PkClient::on_bus(&bus.1);
        assert_eq!(
            install(&client),
            [
                PkEvent::Percentage(40),
                PkEvent::Error {
                    code: "not-authorized".into(),
                    details: "Not authorized".into()
                },
                PkEvent::Finished { success: false },
            ]
        );
    }

    #[test]
    fn no_packagekit_means_unavailable() {
        let Some(bus) = private_bus() else {
            return eprintln!("skipped: dbus-daemon not found");
        };
        assert!(!futures_executor::block_on(
            PkClient::on_bus(&bus.1).available()
        ));
    }

    #[test]
    fn hints_and_codes() {
        assert_eq!(
            hints(Some("tr_TR.UTF-8")),
            ["interactive=true", "locale=tr_TR.UTF-8"]
        );
        assert_eq!(hints(None), ["interactive=true", "locale=C"]);
        assert_eq!(error_name(48), "not-authorized");
        assert_eq!(error_name(17), "transaction-cancelled");
        assert_eq!(error_name(999), "error-999");
        assert_eq!(status_event(31), Some(PkEvent::Authorizing));
        assert_eq!(status_event(9), None);
        assert_eq!(percent_event(40), Some(PkEvent::Percentage(40)));
        assert_eq!(percent_event(0), None);
        assert_eq!(percent_event(101), None);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! D-Bus client for ubikitd and the catalog it returns.

use gettextrs::gettext;
use serde::Deserialize;
use serde_json::Value;

pub const API_VERSION: u32 = 1;

#[zbus::proxy(
    interface = "io.github.furkan.Ubikit1",
    default_service = "io.github.furkan.Ubikit1",
    default_path = "/io/github/furkan/Ubikit"
)]
pub trait Ubikit {
    fn get_catalog(&self) -> zbus::Result<String>;
    fn set_installed(&self, id: &str, installed: bool) -> zbus::Result<()>;
    fn apply_preset(&self, preset: &str) -> zbus::Result<()>;
    fn export_settings(&self) -> zbus::Result<String>;
    fn import_settings(&self, json: &str) -> zbus::Result<String>;
    fn invoke(&self, feature: &str, action: &str, args_json: &str) -> zbus::Result<String>;
    fn get_state(&self, feature: &str) -> zbus::Result<String>;
    fn restart(&self) -> zbus::Result<()>;
    #[zbus(signal)]
    fn catalog_changed(&self) -> zbus::Result<()>;
    #[zbus(signal)]
    fn feature_state_changed(&self, feature: String, state: String) -> zbus::Result<()>;
    #[zbus(property)]
    fn api_version(&self) -> zbus::Result<u32>;
}

#[derive(Clone, Debug, Deserialize)]
pub struct Catalog {
    pub groups: Vec<GroupInfo>,
    pub presets: Vec<PresetInfo>,
    pub features: Vec<FeatureInfo>,
    /// The language ubikitd runs in (§27); `None` from an older service.
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GroupInfo {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PresetInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub features: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FeatureInfo {
    pub id: String,
    pub group: String,
    pub energy: String,
    pub permissions: Vec<String>,
    pub support: String,
    pub phase: u8,
    pub implemented: bool,
    /// False for features dropped from the roadmap; `parse` drops them.
    #[serde(default = "planned_by_default")]
    pub planned: bool,
    pub name: String,
    pub description: String,
    pub installed: bool,
    pub state: Value,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ImportReport {
    pub applied: usize,
    pub skipped: Vec<String>,
}

impl Catalog {
    /// Parses `GetCatalog`, dropping entries that must never be shown (not
    /// planned or unsupported) in case an older service still lists them,
    /// then the groups and presets left without features (spec §2.4).
    pub fn parse(text: &str) -> Result<Catalog, String> {
        let mut catalog: Catalog = serde_json::from_str(text).map_err(|e| {
            format!(
                "{}: {e}",
                gettext("Unexpected reply from the Ubikit service")
            )
        })?;
        catalog
            .features
            .retain(|f| f.planned && f.support != "none");
        let features = &catalog.features;
        catalog
            .groups
            .retain(|g| features.iter().any(|f| f.group == g.id));
        catalog
            .presets
            .retain(|p| features.iter().any(|f| p.features.contains(&f.id)));
        Ok(catalog)
    }

    /// Installed, implemented features that have their own settings page.
    pub fn pages(&self) -> impl Iterator<Item = &FeatureInfo> {
        self.features
            .iter()
            .filter(|f| f.installed && f.implemented && has_page(&f.id))
    }

    /// Permissions the preset's implemented features need, catalog order, no repeats.
    pub fn preset_permissions(&self, preset: &str) -> Vec<String> {
        let Some(preset) = self.presets.iter().find(|p| p.id == preset) else {
            return Vec::new();
        };
        let mut out: Vec<String> = Vec::new();
        for feature in self
            .features
            .iter()
            .filter(|f| f.implemented && preset.features.contains(&f.id))
        {
            for permission in &feature.permissions {
                if !out.contains(permission) {
                    out.push(permission.clone());
                }
            }
        }
        out
    }
}

fn planned_by_default() -> bool {
    true
}

impl FeatureInfo {
    /// The start error the service reported, if any.
    pub fn error_message(&self) -> Option<&str> {
        (self.state["status"] == "error")
            .then(|| self.state["message"].as_str().unwrap_or_default())
    }
}

/// The seven System Monitor features share one settings page (spec §10.1).
pub const MONITOR_IDS: [&str; 7] = [
    "monitor_cpu",
    "monitor_gpu",
    "monitor_memory",
    "monitor_network",
    "monitor_disk",
    "monitor_power",
    "connected_devices",
];
pub const MONITOR_PAGE: &str = "monitor";

pub fn is_monitor(id: &str) -> bool {
    MONITOR_IDS.contains(&id)
}

/// The sidebar page that holds feature `id`'s settings.
pub fn page_of(id: &str) -> &str {
    if is_monitor(id) {
        MONITOR_PAGE
    } else {
        id
    }
}

/// Features with a page in this app (the monitors through the shared one).
pub fn has_page(id: &str) -> bool {
    matches!(
        id,
        "keep_awake"
            | "mixer"
            | "sound_output_switcher"
            | "audio_priority"
            | "mic_mute"
            | "url_cleaner"
            | "clipboard_history"
            | "paste_plain"
            | "nautilus_cut_paste"
            | "package_installer"
            | "shelf"
            | "cleaning_mode"
            | "quick_toggles"
            | "scratchpad"
            | "quick_launcher"
            | "port_manager"
            | "kill_process"
    ) || id == MONITOR_PAGE
        || is_monitor(id)
}

/// Connects to ubikitd (D-Bus activating it) and checks the API version.
pub async fn connect() -> Result<UbikitProxy<'static>, String> {
    let unreachable =
        |e: &dyn std::fmt::Display| format!("{}: {e}", gettext("Cannot reach the Ubikit service"));
    let conn = zbus::Connection::session()
        .await
        .map_err(|e| unreachable(&e))?;
    let proxy = UbikitProxy::new(&conn).await.map_err(|e| unreachable(&e))?;
    match proxy.api_version().await {
        Ok(API_VERSION) => Ok(proxy),
        Ok(other) => Err(gettext(
            "The Ubikit service uses API version {}, but this app needs version {}.",
        )
        .replacen("{}", &other.to_string(), 1)
        .replacen("{}", &API_VERSION.to_string(), 1)),
        Err(e) => Err(unreachable(&error_text(&e))),
    }
}

pub async fn load_catalog(proxy: &UbikitProxy<'_>) -> Result<Catalog, String> {
    let text = proxy.get_catalog().await.map_err(|e| error_text(&e))?;
    Catalog::parse(&text)
}

/// The service's own message for D-Bus errors, without the error name.
pub fn error_text(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(_, Some(message), _) => message.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use ubikit_core::runtime::Runtime;
    use ubikit_core::settings::MemoryBackend;

    /// The exact JSON ubikitd sends, built by the core itself.
    fn core_catalog() -> Value {
        Runtime::new(MemoryBackend::with_defaults(), Vec::new())
            .catalog_json(&|s: &str| s.to_string())
    }

    fn edit(id: &str, change: impl Fn(&mut Value)) -> Catalog {
        let mut v = core_catalog();
        for f in v["features"].as_array_mut().unwrap() {
            if f["id"] == id {
                change(f);
            }
        }
        Catalog::parse(&v.to_string()).unwrap()
    }

    #[test]
    fn parses_the_core_catalog() {
        let c = Catalog::parse(&core_catalog().to_string()).unwrap();
        assert_eq!(c.groups.len(), 5);
        assert_eq!(c.presets.len(), 2);
        assert_eq!(c.features.len(), 37);
        assert_eq!(c.pages().count(), 0);
        assert_eq!(c.language.as_deref(), Some("system"));
        assert!(Catalog::parse("[]").is_err());
        assert!(
            c.features
                .iter()
                .find(|f| f.id == "keep_awake")
                .unwrap()
                .planned
        );
        // An older service without the field: everything counts as planned.
        let mut old = core_catalog();
        for f in old["features"].as_array_mut().unwrap() {
            f.as_object_mut().unwrap().remove("planned");
        }
        let old = Catalog::parse(&old.to_string()).unwrap();
        assert!(old.features.iter().all(|f| f.planned));
    }

    #[test]
    fn parse_drops_hidden_entries_of_older_services() {
        let feature = |id: &str, group: &str, support: &str, planned: bool| {
            json!({
                "id": id, "group": group, "energy": "idle", "permissions": [],
                "support": support, "phase": 5, "implemented": true, "planned": planned,
                "name": id, "description": id, "installed": false,
                "state": {"status": "stopped"},
            })
        };
        let old = json!({
            "groups": [
                {"id": "windows_dock", "name": "Windows and Dock"},
                {"id": "tools", "name": "Tools"},
            ],
            "presets": [
                {"id": "old", "name": "Old", "description": "old", "features": ["a"]},
                {"id": "essential", "name": "Essential", "description": "e", "features": ["c"]},
            ],
            "features": [
                feature("a", "windows_dock", "full", false),
                feature("b", "windows_dock", "none", true),
                feature("c", "tools", "full", true),
            ],
        });
        let c = Catalog::parse(&old.to_string()).unwrap();
        assert_eq!(
            c.features.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["c"]
        );
        assert_eq!(
            c.groups.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
            ["tools"]
        );
        assert_eq!(
            c.presets.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["essential"]
        );
    }

    #[test]
    fn pages_need_install_implementation_and_a_page() {
        let c = edit("keep_awake", |f| {
            f["installed"] = json!(true);
            f["implemented"] = json!(true);
        });
        assert_eq!(
            c.pages().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["keep_awake"]
        );
        let c = edit("keep_awake", |f| f["installed"] = json!(true));
        assert_eq!(c.pages().count(), 0);
        assert!(has_page("keep_awake"));
        for id in [
            "mixer",
            "sound_output_switcher",
            "audio_priority",
            "mic_mute",
            "url_cleaner",
            "clipboard_history",
            "paste_plain",
            "nautilus_cut_paste",
            "package_installer",
            "shelf",
            "cleaning_mode",
            "quick_toggles",
            "scratchpad",
            "quick_launcher",
            "port_manager",
            "kill_process",
        ] {
            assert!(has_page(id), "{id}");
        }
        assert!(!has_page("music_block"));
    }

    #[test]
    fn the_seven_monitors_share_one_page() {
        for id in MONITOR_IDS {
            assert!(has_page(id), "{id}");
            assert_eq!(page_of(id), "monitor");
        }
        assert!(has_page("monitor"));
        assert_eq!(page_of("keep_awake"), "keep_awake");
        assert!(!is_monitor("monitor"));
        let c = edit("monitor_cpu", |f| {
            f["installed"] = json!(true);
            f["implemented"] = json!(true);
        });
        assert_eq!(
            c.pages().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["monitor_cpu"]
        );
    }

    #[test]
    fn error_message_only_in_error_state() {
        let c = edit("keep_awake", |f| {
            f["state"] = json!({"status": "error", "message": "boom"})
        });
        let ka = c.features.iter().find(|f| f.id == "keep_awake").unwrap();
        assert_eq!(ka.error_message(), Some("boom"));
        let mixer = c.features.iter().find(|f| f.id == "mixer").unwrap();
        assert_eq!(mixer.error_message(), None);
    }

    #[test]
    fn preset_permissions_come_from_implemented_features() {
        let mut v = core_catalog();
        for f in v["features"].as_array_mut().unwrap() {
            if f["id"] == "keep_awake" {
                f["implemented"] = json!(true);
                f["permissions"] = json!(["polkit", "camera", "polkit"]);
            }
            if f["id"] == "mixer" {
                f["permissions"] = json!(["i2c"]);
            }
        }
        let c = Catalog::parse(&v.to_string()).unwrap();
        assert_eq!(c.preset_permissions("essential"), ["polkit", "camera"]);
        assert!(c.preset_permissions("battery").is_empty());
        assert!(c.preset_permissions("nope").is_empty());
    }
}

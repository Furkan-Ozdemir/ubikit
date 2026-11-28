// SPDX-License-Identifier: GPL-3.0-or-later
//! Typed settings model shared by the daemon (GSettings) and tests (memory).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::catalog::{self, ROOT_SCHEMA};

pub const KEY_INSTALLED: &str = "installed-features";
pub const KEY_HAS_ONBOARDED: &str = "has-onboarded";
pub const KEY_LAST_PRESET: &str = "last-preset";
/// The app-level language: `system`, `tr` or `en` (spec §27).
pub const KEY_LANGUAGE: &str = "language";
pub const LANGUAGES: &[&str] = &["system", "tr", "en"];
pub const KEY_ENABLED: &str = "enabled";
pub const KEEP_AWAKE_DURATION: &str = "default-duration-minutes";
pub const KEEP_AWAKE_PREVENT_IDLE: &str = "prevent-idle";
pub const KEEP_AWAKE_PREVENT_SUSPEND: &str = "prevent-suspend";
pub const KEY_PRESET_OFFERED: &str = "preset-offered";
pub const MIXER_APP_VOLUMES: &str = "app-volumes";
pub const MIXER_APP_OUTPUTS: &str = "app-outputs";
pub const MIXER_HIDE_INACTIVE: &str = "hide-inactive-apps";
pub const MIXER_HIDDEN_APPS: &str = "hidden-apps";
pub const MIXER_ARRANGEMENT: &str = "arrangement";
pub const MIXER_LOWER_ON_DISCONNECT: &str = "lower-volume-on-headphones-disconnect";
pub const MIXER_DISCONNECT_PERCENT: &str = "headphones-disconnect-volume-percent";
pub const MIXER_PREFERRED_INPUT: &str = "preferred-input";
pub const SWITCHER_SHORTCUT_ENABLED: &str = "shortcut-enabled";
pub const SWITCHER_SHORTCUT: &str = "ubikit-output-switcher-shortcut";
pub const SWITCHER_DEVICES: &str = "devices";
pub const PRIORITY_OUTPUT_ENABLED: &str = "output-enabled";
pub const PRIORITY_INPUT_ENABLED: &str = "input-enabled";
pub const PRIORITY_OUTPUT_DEVICES: &str = "output-devices";
pub const PRIORITY_INPUT_DEVICES: &str = "input-devices";
pub const PRIORITY_DEVICE_NAMES: &str = "device-names";
pub const MIC_SHORTCUT_ENABLED: &str = "shortcut-enabled";
pub const MIC_SHORTCUT: &str = "ubikit-mic-mute-shortcut";
pub const MIC_SHOW_INDICATOR: &str = "show-indicator";

/// Display, panel, readout and alert-repeat preferences shared by every
/// monitor feature (§5.1). Not a feature schema: it has no `enabled` key.
pub const MONITOR_SCHEMA: &str = "io.github.furkan.Ubikit.monitor";
pub const MON_INTERVAL: &str = "interval-seconds";
pub const MON_TEMPERATURE_UNIT: &str = "temperature-unit";
pub const MON_SPEED_UNIT: &str = "network-speed-unit";
pub const MON_MEMORY_METRIC: &str = "memory-metric";
pub const MON_GRAPH_SCALE: &str = "graph-scale";
pub const MON_GRAPH_KEYS: [&str; 7] = [
    "graph-cpu",
    "graph-gpu",
    "graph-memory",
    "graph-network",
    "graph-disk",
    "graph-power",
    "graph-battery",
];
pub const MON_SECTION_ORDER: &str = "panel-section-order";
pub const MON_SYSTEM_ORDER: &str = "panel-system-order";
pub const MON_NETWORK_ORDER: &str = "panel-network-order";
pub const MON_DISK_ORDER: &str = "panel-disk-order";
pub const MON_POWER_ORDER: &str = "panel-power-order";
pub const MON_HIDDEN: &str = "panel-hidden";
pub const MON_READOUT_ORDER: &str = "readout-order";
pub const MON_READOUTS: &str = "readouts";
pub const MON_APPEARANCE: &str = "readout-appearance";
pub const MON_BAR_NORMAL: &str = "readout-bar-normal-color";
pub const MON_BAR_ELEVATED: &str = "readout-bar-elevated-color";
pub const MON_BAR_CRITICAL: &str = "readout-bar-critical-color";
pub const MON_BAR_MEDIUM: &str = "readout-bar-medium-threshold";
pub const MON_BAR_HIGH: &str = "readout-bar-high-threshold";
pub const MON_COMBINE_TEMPS: &str = "readout-combine-temperatures";
pub const MON_SEPARATE: &str = "readout-separate";
pub const MON_SPACING: &str = "readout-spacing";
pub const MON_HIDE_ICON: &str = "readout-hide-icon";
pub const MON_MEMORY_STYLE: &str = "readout-memory-style";
pub const MON_DISK_STYLE: &str = "readout-disk-style";
pub const MON_UPLOAD_FIRST: &str = "readout-network-upload-first";
pub const MON_COOLDOWN: &str = "alert-cooldown-minutes";
pub const ALERT_USAGE: &str = "alert-usage";
pub const ALERT_USAGE_THRESHOLD: &str = "alert-usage-threshold";
pub const ALERT_TEMPERATURE: &str = "alert-temperature";
pub const ALERT_TEMPERATURE_THRESHOLD: &str = "alert-temperature-threshold";
pub const ALERT_CRITICAL_PRESSURE: &str = "alert-critical-pressure";
pub const ALERT_LOW_SPACE: &str = "alert-low-space";
pub const ALERT_FREE_PERCENT: &str = "alert-free-percent";
pub const DISK_EJECT_EXCLUDED: &str = "eject-excluded";
pub const ALERT_LOW_BATTERY: &str = "alert-low-battery";
pub const ALERT_BATTERY_PERCENT: &str = "alert-battery-percent";
pub const ALERT_BATTERY_TEMPERATURE: &str = "alert-battery-temperature";
pub const ALERT_BATTERY_TEMPERATURE_THRESHOLD: &str = "alert-battery-temperature-threshold";

// Clipboard and Files (Phase 5 spec §13). Feature schemas also have `enabled`.
pub const CH_SAVE_HISTORY: &str = "save-history";
pub const CH_LIMIT: &str = "limit";
pub const CH_SKIP_SENSITIVE: &str = "skip-sensitive";
pub const CH_INCLUDE_IMAGES_FILES: &str = "include-images-files";
pub const CH_IGNORED_APPS: &str = "ignored-apps";
pub const CH_SHORTCUT_ENABLED: &str = "shortcut-enabled";
pub const CH_SHORTCUT: &str = "ubikit-clipboard-history-shortcut";
pub const CH_QUICK_PREVIEW: &str = "quick-preview";
pub const CH_WINDOW_WIDTH: &str = "window-width";
pub const CH_WINDOW_HEIGHT: &str = "window-height";
pub const CH_TOPBAR_PREVIEW: &str = "topbar-preview";
pub const CH_TOPBAR_PREVIEW_LENGTH: &str = "topbar-preview-length";
pub const CH_SHOW_IN_PANEL: &str = "show-in-panel";
pub const CH_AUTO_CLEAR_DELAY: &str = "auto-clear-delay";
pub const CH_AUTO_CLEAR_DELAY_SECONDS: &str = "auto-clear-delay-seconds";
pub const CH_AUTO_CLEAR_ON_SLEEP: &str = "auto-clear-on-sleep";
pub const CH_AUTO_CLEAR_ON_SCREEN_OFF: &str = "auto-clear-on-screen-off";
pub const CH_AUTO_CLEAR_ON_LOCK: &str = "auto-clear-on-lock";
pub const PP_SHORTCUT: &str = "ubikit-paste-plain-shortcut";
pub const PP_APP_RULES: &str = "app-rules";
pub const UC_SHOW_IN_PANEL: &str = "show-in-panel";
pub const UC_CUSTOM_PARAMETERS: &str = "custom-parameters";
pub const UC_SITE_PARAMETERS: &str = "site-parameters";
pub const UC_DISABLED_PARAMETERS: &str = "disabled-parameters";
pub const SH_SHORTCUT_ENABLED: &str = "shortcut-enabled";
pub const SH_SHORTCUT: &str = "ubikit-shelf-shortcut";
pub const SH_SHAKE_TO_OPEN: &str = "shake-to-open";
pub const SH_DROP_ZONE: &str = "drop-zone";
pub const SH_DROP_ZONE_PLACEMENT: &str = "drop-zone-placement";
pub const SH_EXCLUDED_APPS: &str = "excluded-apps";
pub const SH_REMOVE_AFTER_DROP: &str = "remove-after-drop";
pub const SH_CLOSE_AFTER_DROP: &str = "close-after-drop";
pub const SH_CLEAR_ON_CLOSE: &str = "clear-on-close";
pub const PI_WATCH_DOWNLOADS: &str = "watch-downloads";
pub const PI_TRASH_AFTER_INSTALL: &str = "trash-after-install";
pub const QL_SHORTCUT_ENABLED: &str = "shortcut-enabled";
pub const QL_SHORTCUT: &str = "ubikit-quick-launcher-shortcut";
pub const QL_ITEM_ORDER: &str = "item-order";
pub const QL_HIDDEN_ITEMS: &str = "hidden-items";
pub const QL_SHOW_IN_PANEL: &str = "show-in-panel";
pub const QT_SHOW_EMPTY_TRASH: &str = "show-empty-trash";
pub const QT_SHOW_EJECT_DISKS: &str = "show-eject-disks";
pub const QT_SHOW_HIDDEN_FILES: &str = "show-hidden-files";
pub const CM_KEEP_SCREEN_VISIBLE: &str = "keep-screen-visible";
pub const CM_AUTO_UNLOCK_MINUTES: &str = "auto-unlock-minutes";
pub const CM_SHOW_IN_PANEL: &str = "show-in-panel";
pub const SP_SHORTCUT_ENABLED: &str = "shortcut-enabled";
pub const SP_SHORTCUT: &str = "ubikit-scratchpad-shortcut";
pub const SP_RETENTION: &str = "retention";
pub const SP_CLOSE_ON_CLICK_OUTSIDE: &str = "close-on-click-outside";
pub const SP_BACKGROUND_OPACITY: &str = "background-opacity";
pub const SP_TEXT_SIZE: &str = "text-size";
pub const SP_SHOW_IN_PANEL: &str = "show-in-panel";
pub const PM_SHOW_UDP: &str = "show-udp";
pub const KP_GROUP_RELATED: &str = "group-related";
pub const KP_SORT_COLUMN: &str = "sort-column";
pub const KP_ONLY_MINE: &str = "only-mine";
pub const AU_BACKGROUND_CHECK: &str = "background-check";
pub const AU_NOTIFY: &str = "notify";
pub const AU_SKIPPED_VERSIONS: &str = "skipped-versions";
pub const AU_IGNORED: &str = "ignored";
pub const PKG_SEARCH_KIND: &str = "search-kind";
pub const PKG_ALL_PACKAGES: &str = "all-packages";
pub const CL_SCHEDULE: &str = "schedule";
pub const CL_SCHEDULE_HOUR: &str = "schedule-hour";
pub const CL_SCHEDULE_MINUTE: &str = "schedule-minute";
pub const CL_SCHEDULE_WEEKDAY: &str = "schedule-weekday";
pub const CL_NOTIFY_WHEN_DONE: &str = "notify-when-done";
pub const CL_SCREENSHOT_AGE_DAYS: &str = "screenshot-age-days";
/// Shared by the five Phase 8 schemas that have a panel card.
pub const APP_MGMT_SHOW_IN_PANEL: &str = "show-in-panel";

#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    U32(u32),
    Str(String),
    StrList(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyType {
    Bool,
    U32,
    Str,
    StrList,
}

impl KeyType {
    /// Maps a GVariant type string to a key type Ubikit supports.
    pub fn from_gvariant(signature: &str) -> Option<KeyType> {
        match signature {
            "b" => Some(KeyType::Bool),
            "u" => Some(KeyType::U32),
            "s" => Some(KeyType::Str),
            "as" => Some(KeyType::StrList),
            _ => None,
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            KeyType::Bool => "a boolean",
            KeyType::U32 => "an unsigned integer",
            KeyType::Str => "a string",
            KeyType::StrList => "a list of strings",
        }
    }
}

impl SettingValue {
    pub fn key_type(&self) -> KeyType {
        match self {
            SettingValue::Bool(_) => KeyType::Bool,
            SettingValue::U32(_) => KeyType::U32,
            SettingValue::Str(_) => KeyType::Str,
            SettingValue::StrList(_) => KeyType::StrList,
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            SettingValue::Bool(b) => Value::from(*b),
            SettingValue::U32(n) => Value::from(*n),
            SettingValue::Str(s) => Value::from(s.clone()),
            SettingValue::StrList(l) => Value::from(l.clone()),
        }
    }

    /// Converts JSON to a value of `kind`; `None` when the JSON has another type.
    pub fn from_json(kind: KeyType, value: &Value) -> Option<SettingValue> {
        match (kind, value) {
            (KeyType::Bool, Value::Bool(b)) => Some(SettingValue::Bool(*b)),
            (KeyType::U32, Value::Number(n)) => n
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .map(SettingValue::U32),
            (KeyType::Str, Value::String(s)) => Some(SettingValue::Str(s.clone())),
            (KeyType::StrList, Value::Array(items)) => items
                .iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
                .map(SettingValue::StrList),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum SettingsError {
    #[error("unknown setting {schema}/{key}")]
    UnknownKey { schema: String, key: String },
    #[error("wrong type for setting {schema}/{key}")]
    TypeMismatch { schema: String, key: String },
    #[error("settings backend: {0}")]
    Backend(String),
}

/// Storage for Ubikit's settings: GSettings in the daemon, memory in tests.
pub trait SettingsBackend {
    /// Every schema id this backend knows, root first.
    fn schemas(&self) -> Vec<String>;
    /// Every key of `schema`, sorted.
    fn keys(&self, schema: &str) -> Vec<String>;
    fn key_type(&self, schema: &str, key: &str) -> Option<KeyType>;
    fn get(&self, schema: &str, key: &str) -> Option<SettingValue>;
    fn set(&mut self, schema: &str, key: &str, value: SettingValue) -> Result<(), SettingsError>;
    /// Whether `value` is inside the key's allowed range.
    fn range_check(&self, _schema: &str, _key: &str, _value: &SettingValue) -> bool {
        true
    }
}

/// Every schema and key Ubikit ships, with defaults. Must match
/// `data/io.github.furkan.Ubikit.gschema.xml` (checked by tests/schema_xml.rs).
pub fn schema_defaults() -> Vec<(String, Vec<(&'static str, SettingValue)>)> {
    let s = |v: &str| SettingValue::Str(v.to_string());
    let list = |v: &[&str]| SettingValue::StrList(v.iter().map(|x| x.to_string()).collect());
    vec![
        (
            ROOT_SCHEMA.to_string(),
            vec![
                (KEY_HAS_ONBOARDED, SettingValue::Bool(false)),
                (KEY_INSTALLED, list(&[])),
                (KEY_LANGUAGE, s("system")),
                (KEY_LAST_PRESET, s("")),
                (KEY_PRESET_OFFERED, list(&[])),
            ],
        ),
        (
            catalog::schema_id("keep_awake"),
            vec![
                (KEEP_AWAKE_DURATION, SettingValue::U32(0)),
                (KEY_ENABLED, SettingValue::Bool(true)),
                (KEEP_AWAKE_PREVENT_IDLE, SettingValue::Bool(true)),
                (KEEP_AWAKE_PREVENT_SUSPEND, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("mixer"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (MIXER_APP_VOLUMES, s("{}")),
                (MIXER_APP_OUTPUTS, s("{}")),
                (MIXER_HIDE_INACTIVE, SettingValue::Bool(false)),
                (MIXER_HIDDEN_APPS, s("{}")),
                (MIXER_ARRANGEMENT, s("{}")),
                (MIXER_LOWER_ON_DISCONNECT, SettingValue::Bool(false)),
                (MIXER_DISCONNECT_PERCENT, SettingValue::U32(25)),
                (MIXER_PREFERRED_INPUT, s("")),
            ],
        ),
        (
            catalog::schema_id("sound_output_switcher"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (SWITCHER_SHORTCUT_ENABLED, SettingValue::Bool(false)),
                (SWITCHER_SHORTCUT, list(&["<Control><Alt><Super>s"])),
                (SWITCHER_DEVICES, list(&[])),
            ],
        ),
        (
            catalog::schema_id("audio_priority"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (PRIORITY_OUTPUT_ENABLED, SettingValue::Bool(true)),
                (PRIORITY_INPUT_ENABLED, SettingValue::Bool(true)),
                (PRIORITY_OUTPUT_DEVICES, list(&[])),
                (PRIORITY_INPUT_DEVICES, list(&[])),
                (PRIORITY_DEVICE_NAMES, s("{}")),
            ],
        ),
        (
            catalog::schema_id("mic_mute"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (MIC_SHORTCUT_ENABLED, SettingValue::Bool(false)),
                (MIC_SHORTCUT, list(&["<Control><Alt><Super>m"])),
                (MIC_SHOW_INDICATOR, SettingValue::Bool(true)),
            ],
        ),
        (
            MONITOR_SCHEMA.to_string(),
            vec![
                (MON_INTERVAL, SettingValue::U32(2)),
                (MON_TEMPERATURE_UNIT, s("celsius")),
                (MON_SPEED_UNIT, s("bytes")),
                (MON_MEMORY_METRIC, s("used")),
                (MON_GRAPH_SCALE, SettingValue::Bool(true)),
                (MON_GRAPH_KEYS[0], SettingValue::Bool(true)),
                (MON_GRAPH_KEYS[1], SettingValue::Bool(true)),
                (MON_GRAPH_KEYS[2], SettingValue::Bool(true)),
                (MON_GRAPH_KEYS[3], SettingValue::Bool(true)),
                (MON_GRAPH_KEYS[4], SettingValue::Bool(true)),
                (MON_GRAPH_KEYS[5], SettingValue::Bool(true)),
                (MON_GRAPH_KEYS[6], SettingValue::Bool(true)),
                (
                    MON_SECTION_ORDER,
                    list(&["system", "network", "disk", "power"]),
                ),
                (
                    MON_SYSTEM_ORDER,
                    list(&["temps", "usage", "memory", "uptime", "connected-devices"]),
                ),
                (
                    MON_NETWORK_ORDER,
                    list(&["speed", "totals", "addresses", "test"]),
                ),
                (
                    MON_DISK_ORDER,
                    list(&["usage", "activity", "smart", "protection", "tools"]),
                ),
                (
                    MON_POWER_ORDER,
                    list(&[
                        "charge",
                        "temperature",
                        "system",
                        "adapter",
                        "battery",
                        "remaining",
                        "health",
                        "peripherals",
                    ]),
                ),
                (MON_HIDDEN, list(&[])),
                (
                    MON_READOUT_ORDER,
                    list(&[
                        "cpu",
                        "cpu-temperature",
                        "gpu",
                        "gpu-temperature",
                        "memory",
                        "battery",
                        "battery-time",
                        "battery-temperature",
                        "peripheral-battery",
                        "network",
                        "disk-usage",
                        "disk-activity",
                        "connected-devices",
                        "power",
                    ]),
                ),
                (MON_READOUTS, list(&[])),
                (MON_APPEARANCE, s("values")),
                (MON_BAR_NORMAL, s("#64D2FF")),
                (MON_BAR_ELEVATED, s("#FFD60A")),
                (MON_BAR_CRITICAL, s("#FF453A")),
                (MON_BAR_MEDIUM, SettingValue::U32(70)),
                (MON_BAR_HIGH, SettingValue::U32(90)),
                (MON_COMBINE_TEMPS, SettingValue::Bool(true)),
                (MON_SEPARATE, SettingValue::Bool(false)),
                (MON_SPACING, s("compact")),
                (MON_HIDE_ICON, SettingValue::Bool(false)),
                (MON_MEMORY_STYLE, s("percent")),
                (MON_DISK_STYLE, s("percent")),
                (MON_UPLOAD_FIRST, SettingValue::Bool(false)),
                (MON_COOLDOWN, SettingValue::U32(15)),
            ],
        ),
        (
            catalog::schema_id("monitor_cpu"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (ALERT_USAGE, SettingValue::Bool(false)),
                (ALERT_USAGE_THRESHOLD, SettingValue::U32(90)),
                (ALERT_TEMPERATURE, SettingValue::Bool(false)),
                (ALERT_TEMPERATURE_THRESHOLD, SettingValue::U32(90)),
            ],
        ),
        (
            catalog::schema_id("monitor_gpu"),
            vec![(KEY_ENABLED, SettingValue::Bool(true))],
        ),
        (
            catalog::schema_id("monitor_memory"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (ALERT_CRITICAL_PRESSURE, SettingValue::Bool(false)),
            ],
        ),
        (
            catalog::schema_id("monitor_network"),
            vec![(KEY_ENABLED, SettingValue::Bool(true))],
        ),
        (
            catalog::schema_id("monitor_disk"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (ALERT_LOW_SPACE, SettingValue::Bool(false)),
                (ALERT_FREE_PERCENT, SettingValue::U32(10)),
                (DISK_EJECT_EXCLUDED, list(&[])),
            ],
        ),
        (
            catalog::schema_id("monitor_power"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (ALERT_LOW_BATTERY, SettingValue::Bool(false)),
                (ALERT_BATTERY_PERCENT, SettingValue::U32(15)),
                (ALERT_BATTERY_TEMPERATURE, SettingValue::Bool(false)),
                (ALERT_BATTERY_TEMPERATURE_THRESHOLD, SettingValue::U32(40)),
            ],
        ),
        (
            catalog::schema_id("connected_devices"),
            vec![(KEY_ENABLED, SettingValue::Bool(true))],
        ),
        (
            catalog::schema_id("clipboard_history"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (CH_SAVE_HISTORY, SettingValue::Bool(true)),
                (CH_LIMIT, SettingValue::U32(50)),
                (CH_SKIP_SENSITIVE, SettingValue::Bool(true)),
                (CH_INCLUDE_IMAGES_FILES, SettingValue::Bool(true)),
                (CH_IGNORED_APPS, list(&[])),
                (CH_SHORTCUT_ENABLED, SettingValue::Bool(true)),
                (CH_SHORTCUT, list(&["<Super>v"])),
                (CH_QUICK_PREVIEW, SettingValue::Bool(false)),
                (CH_WINDOW_WIDTH, SettingValue::U32(0)),
                (CH_WINDOW_HEIGHT, SettingValue::U32(0)),
                (CH_TOPBAR_PREVIEW, SettingValue::Bool(false)),
                (CH_TOPBAR_PREVIEW_LENGTH, SettingValue::U32(20)),
                (CH_SHOW_IN_PANEL, SettingValue::Bool(true)),
                (CH_AUTO_CLEAR_DELAY, SettingValue::Bool(false)),
                (CH_AUTO_CLEAR_DELAY_SECONDS, SettingValue::U32(20)),
                (CH_AUTO_CLEAR_ON_SLEEP, SettingValue::Bool(false)),
                (CH_AUTO_CLEAR_ON_SCREEN_OFF, SettingValue::Bool(false)),
                (CH_AUTO_CLEAR_ON_LOCK, SettingValue::Bool(false)),
            ],
        ),
        (
            catalog::schema_id("paste_plain"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (PP_SHORTCUT, list(&["<Control><Shift>v"])),
                (PP_APP_RULES, s("{}")),
            ],
        ),
        (
            catalog::schema_id("url_cleaner"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (UC_SHOW_IN_PANEL, SettingValue::Bool(true)),
                (UC_CUSTOM_PARAMETERS, list(&[])),
                (UC_SITE_PARAMETERS, list(&[])),
                (UC_DISABLED_PARAMETERS, list(&[])),
            ],
        ),
        (
            catalog::schema_id("shelf"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (SH_SHORTCUT_ENABLED, SettingValue::Bool(true)),
                (SH_SHORTCUT, list(&["<Control><Alt><Super>d"])),
                (SH_SHAKE_TO_OPEN, SettingValue::Bool(true)),
                (SH_DROP_ZONE, SettingValue::Bool(true)),
                (SH_DROP_ZONE_PLACEMENT, s("indicator")),
                (SH_EXCLUDED_APPS, list(&[])),
                (SH_REMOVE_AFTER_DROP, SettingValue::Bool(true)),
                (SH_CLOSE_AFTER_DROP, SettingValue::Bool(false)),
                (SH_CLEAR_ON_CLOSE, SettingValue::Bool(false)),
            ],
        ),
        (
            catalog::schema_id("nautilus_cut_paste"),
            vec![(KEY_ENABLED, SettingValue::Bool(true))],
        ),
        (
            catalog::schema_id("package_installer"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (PI_WATCH_DOWNLOADS, SettingValue::Bool(true)),
                (PI_TRASH_AFTER_INSTALL, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("quick_launcher"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (QL_SHORTCUT_ENABLED, SettingValue::Bool(true)),
                (QL_SHORTCUT, list(&["<Control><Super>v"])),
                (QL_ITEM_ORDER, list(&[])),
                (QL_HIDDEN_ITEMS, list(&[])),
                (QL_SHOW_IN_PANEL, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("quick_toggles"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (QT_SHOW_EMPTY_TRASH, SettingValue::Bool(true)),
                (QT_SHOW_EJECT_DISKS, SettingValue::Bool(true)),
                (QT_SHOW_HIDDEN_FILES, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("cleaning_mode"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (CM_KEEP_SCREEN_VISIBLE, SettingValue::Bool(false)),
                (CM_AUTO_UNLOCK_MINUTES, SettingValue::U32(5)),
                (CM_SHOW_IN_PANEL, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("scratchpad"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (SP_SHORTCUT_ENABLED, SettingValue::Bool(false)),
                (SP_SHORTCUT, list(&["<Control><Alt><Super>n"])),
                (SP_RETENTION, s("never")),
                (SP_CLOSE_ON_CLICK_OUTSIDE, SettingValue::Bool(true)),
                (SP_BACKGROUND_OPACITY, SettingValue::U32(0)),
                (SP_TEXT_SIZE, SettingValue::U32(13)),
                (SP_SHOW_IN_PANEL, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("port_manager"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (PM_SHOW_UDP, SettingValue::Bool(false)),
                (APP_MGMT_SHOW_IN_PANEL, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("kill_process"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (KP_GROUP_RELATED, SettingValue::Bool(true)),
                (KP_SORT_COLUMN, s("cpu")),
                (KP_ONLY_MINE, SettingValue::Bool(false)),
            ],
        ),
        (
            catalog::schema_id("app_updates"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (AU_BACKGROUND_CHECK, s("off")),
                (AU_NOTIFY, SettingValue::Bool(true)),
                (AU_SKIPPED_VERSIONS, list(&[])),
                (AU_IGNORED, list(&[])),
                (APP_MGMT_SHOW_IN_PANEL, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("package_manager"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (PKG_SEARCH_KIND, s("all")),
                (PKG_ALL_PACKAGES, SettingValue::Bool(false)),
                (APP_MGMT_SHOW_IN_PANEL, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("uninstaller"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (APP_MGMT_SHOW_IN_PANEL, SettingValue::Bool(true)),
            ],
        ),
        (
            catalog::schema_id("cleaner"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (CL_SCHEDULE, s("off")),
                (CL_SCHEDULE_HOUR, SettingValue::U32(9)),
                (CL_SCHEDULE_MINUTE, SettingValue::U32(0)),
                (CL_SCHEDULE_WEEKDAY, SettingValue::U32(1)),
                (CL_NOTIFY_WHEN_DONE, SettingValue::Bool(true)),
                (CL_SCREENSHOT_AGE_DAYS, SettingValue::U32(30)),
                (APP_MGMT_SHOW_IN_PANEL, SettingValue::Bool(true)),
            ],
        ),
    ]
}

/// The `<range>` of an unsigned key, if the schema declares one.
pub fn u32_range(schema: &str, key: &str) -> Option<(u32, u32)> {
    if schema == MONITOR_SCHEMA {
        return match key {
            MON_INTERVAL => Some((1, 5)),
            MON_COOLDOWN => Some((2, 60)),
            MON_BAR_MEDIUM => Some((1, 99)),
            MON_BAR_HIGH => Some((2, 100)),
            _ => None,
        };
    }
    let feature = |id: &str| schema == catalog::schema_id(id);
    if feature("monitor_cpu") {
        match key {
            ALERT_USAGE_THRESHOLD => return Some((50, 100)),
            ALERT_TEMPERATURE_THRESHOLD => return Some((70, 105)),
            _ => {}
        }
    }
    if feature("monitor_disk") && key == ALERT_FREE_PERCENT {
        return Some((5, 30));
    }
    if feature("monitor_power") {
        match key {
            ALERT_BATTERY_PERCENT => return Some((5, 50)),
            ALERT_BATTERY_TEMPERATURE_THRESHOLD => return Some((30, 50)),
            _ => {}
        }
    }
    if schema == catalog::schema_id("keep_awake") && key == KEEP_AWAKE_DURATION {
        return Some((0, 1440));
    }
    if schema == catalog::schema_id("mixer") && key == MIXER_DISCONNECT_PERCENT {
        return Some((10, 100));
    }
    if schema == catalog::schema_id("clipboard_history") {
        match key {
            CH_LIMIT => return Some((0, 10000)),
            CH_WINDOW_WIDTH | CH_WINDOW_HEIGHT => return Some((0, 4096)),
            CH_TOPBAR_PREVIEW_LENGTH => return Some((5, 50)),
            CH_AUTO_CLEAR_DELAY_SECONDS => return Some((5, 3600)),
            _ => {}
        }
    }
    if schema == catalog::schema_id("cleaning_mode") && key == CM_AUTO_UNLOCK_MINUTES {
        return Some((1, 60));
    }
    if schema == catalog::schema_id("scratchpad") {
        match key {
            SP_BACKGROUND_OPACITY => return Some((0, 100)),
            SP_TEXT_SIZE => return Some((10, 22)),
            _ => {}
        }
    }
    if schema == catalog::schema_id("cleaner") {
        match key {
            CL_SCHEDULE_HOUR => return Some((0, 23)),
            CL_SCHEDULE_MINUTE => return Some((0, 59)),
            CL_SCHEDULE_WEEKDAY => return Some((1, 7)),
            CL_SCREENSHOT_AGE_DAYS => return Some((0, 90)),
            _ => {}
        }
    }
    None
}

/// The `<choices>` of a string key, if the schema declares them (§5.3).
pub fn str_choices(schema: &str, key: &str) -> Option<&'static [&'static str]> {
    if schema == ROOT_SCHEMA && key == KEY_LANGUAGE {
        return Some(LANGUAGES);
    }
    if schema == catalog::schema_id("shelf") && key == SH_DROP_ZONE_PLACEMENT {
        return Some(&["indicator", "top-center"]);
    }
    if schema == catalog::schema_id("scratchpad") && key == SP_RETENTION {
        return Some(&["never", "day", "week", "month"]);
    }
    let id = |f: &str| schema == catalog::schema_id(f);
    if id("kill_process") && key == KP_SORT_COLUMN {
        return Some(&["cpu", "memory", "pid", "name"]);
    }
    if (id("app_updates") && key == AU_BACKGROUND_CHECK) || (id("cleaner") && key == CL_SCHEDULE) {
        return Some(&["off", "daily", "weekly"]);
    }
    if id("package_manager") && key == PKG_SEARCH_KIND {
        return Some(&["all", "apt", "snap", "flatpak"]);
    }
    if schema != MONITOR_SCHEMA {
        return None;
    }
    Some(match key {
        MON_TEMPERATURE_UNIT => &["celsius", "fahrenheit"],
        MON_SPEED_UNIT => &["bytes", "bits"],
        MON_MEMORY_METRIC => &["used", "app"],
        MON_APPEARANCE => &["values", "bars"],
        MON_SPACING => &["compact", "standard"],
        MON_MEMORY_STYLE => &["percent", "dot", "both"],
        MON_DISK_STYLE => &["percent", "free", "used"],
        _ => return None,
    })
}

/// What a string key holding JSON must parse to. Checked on import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonShape {
    Object,
}

pub fn json_shape(schema: &str, key: &str) -> Option<JsonShape> {
    let mixer_object = schema == catalog::schema_id("mixer")
        && matches!(
            key,
            MIXER_APP_VOLUMES | MIXER_APP_OUTPUTS | MIXER_HIDDEN_APPS | MIXER_ARRANGEMENT
        );
    let priority_object =
        schema == catalog::schema_id("audio_priority") && key == PRIORITY_DEVICE_NAMES;
    let paste_rules = schema == catalog::schema_id("paste_plain") && key == PP_APP_RULES;
    (mixer_object || priority_object || paste_rules).then_some(JsonShape::Object)
}

pub fn get_str(b: &dyn SettingsBackend, schema: &str, key: &str) -> Option<String> {
    match b.get(schema, key) {
        Some(SettingValue::Str(v)) => Some(v),
        _ => None,
    }
}

pub fn get_str_list(b: &dyn SettingsBackend, schema: &str, key: &str) -> Option<Vec<String>> {
    match b.get(schema, key) {
        Some(SettingValue::StrList(v)) => Some(v),
        _ => None,
    }
}

pub fn get_bool(b: &dyn SettingsBackend, schema: &str, key: &str) -> Option<bool> {
    match b.get(schema, key) {
        Some(SettingValue::Bool(v)) => Some(v),
        _ => None,
    }
}

pub fn get_u32(b: &dyn SettingsBackend, schema: &str, key: &str) -> Option<u32> {
    match b.get(schema, key) {
        Some(SettingValue::U32(v)) => Some(v),
        _ => None,
    }
}

pub fn installed(b: &dyn SettingsBackend) -> Vec<String> {
    match b.get(ROOT_SCHEMA, KEY_INSTALLED) {
        Some(SettingValue::StrList(v)) => v,
        _ => Vec::new(),
    }
}

/// A feature's own on/off switch. Features without a schema are always on.
pub fn feature_enabled(b: &dyn SettingsBackend, id: &str) -> bool {
    get_bool(b, &catalog::schema_id(id), KEY_ENABLED).unwrap_or(true)
}

/// In-memory backend with the shipped defaults, for tests.
#[derive(Clone, Debug)]
pub struct MemoryBackend {
    data: BTreeMap<String, BTreeMap<String, SettingValue>>,
    order: Vec<String>,
}

impl MemoryBackend {
    pub fn with_defaults() -> Self {
        let mut data = BTreeMap::new();
        let mut order = Vec::new();
        for (schema, keys) in schema_defaults() {
            order.push(schema.clone());
            data.insert(
                schema,
                keys.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            );
        }
        MemoryBackend { data, order }
    }
}

impl SettingsBackend for MemoryBackend {
    fn schemas(&self) -> Vec<String> {
        self.order.clone()
    }

    fn keys(&self, schema: &str) -> Vec<String> {
        self.data
            .get(schema)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn key_type(&self, schema: &str, key: &str) -> Option<KeyType> {
        self.data.get(schema)?.get(key).map(SettingValue::key_type)
    }

    fn get(&self, schema: &str, key: &str) -> Option<SettingValue> {
        self.data.get(schema)?.get(key).cloned()
    }

    fn set(&mut self, schema: &str, key: &str, value: SettingValue) -> Result<(), SettingsError> {
        let slot = self
            .data
            .get_mut(schema)
            .and_then(|m| m.get_mut(key))
            .ok_or_else(|| SettingsError::UnknownKey {
                schema: schema.into(),
                key: key.into(),
            })?;
        if slot.key_type() != value.key_type() {
            return Err(SettingsError::TypeMismatch {
                schema: schema.into(),
                key: key.into(),
            });
        }
        *slot = value;
        Ok(())
    }

    fn range_check(&self, schema: &str, key: &str, value: &SettingValue) -> bool {
        match (u32_range(schema, key), str_choices(schema, key), value) {
            (Some((min, max)), _, SettingValue::U32(n)) => (min..=max).contains(n),
            (_, Some(choices), SettingValue::Str(s)) => choices.contains(&s.as_str()),
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ka() -> String {
        catalog::schema_id("keep_awake")
    }

    #[test]
    fn defaults_are_loaded() {
        let b = MemoryBackend::with_defaults();
        assert_eq!(installed(&b), Vec::<String>::new());
        assert_eq!(get_bool(&b, ROOT_SCHEMA, KEY_HAS_ONBOARDED), Some(false));
        assert_eq!(get_u32(&b, &ka(), KEEP_AWAKE_DURATION), Some(0));
        assert_eq!(
            b.key_type(ROOT_SCHEMA, KEY_INSTALLED),
            Some(KeyType::StrList)
        );
        assert_eq!(
            b.schemas(),
            vec![
                ROOT_SCHEMA.to_string(),
                ka(),
                catalog::schema_id("mixer"),
                catalog::schema_id("sound_output_switcher"),
                catalog::schema_id("audio_priority"),
                catalog::schema_id("mic_mute"),
                MONITOR_SCHEMA.to_string(),
                catalog::schema_id("monitor_cpu"),
                catalog::schema_id("monitor_gpu"),
                catalog::schema_id("monitor_memory"),
                catalog::schema_id("monitor_network"),
                catalog::schema_id("monitor_disk"),
                catalog::schema_id("monitor_power"),
                catalog::schema_id("connected_devices"),
                catalog::schema_id("clipboard_history"),
                catalog::schema_id("paste_plain"),
                catalog::schema_id("url_cleaner"),
                catalog::schema_id("shelf"),
                catalog::schema_id("nautilus_cut_paste"),
                catalog::schema_id("package_installer"),
                catalog::schema_id("quick_launcher"),
                catalog::schema_id("quick_toggles"),
                catalog::schema_id("cleaning_mode"),
                catalog::schema_id("scratchpad"),
                catalog::schema_id("port_manager"),
                catalog::schema_id("kill_process"),
                catalog::schema_id("app_updates"),
                catalog::schema_id("package_manager"),
                catalog::schema_id("uninstaller"),
                catalog::schema_id("cleaner"),
            ]
        );
        assert_eq!(
            b.keys(ROOT_SCHEMA),
            vec![
                "has-onboarded",
                "installed-features",
                "language",
                "last-preset",
                "preset-offered"
            ]
        );
        assert_eq!(
            get_str(&b, ROOT_SCHEMA, KEY_LANGUAGE),
            Some("system".into())
        );
        assert_eq!(
            str_choices(ROOT_SCHEMA, KEY_LANGUAGE),
            Some(&["system", "tr", "en"][..])
        );
        assert!(!b.range_check(ROOT_SCHEMA, KEY_LANGUAGE, &SettingValue::Str("de".into())));
        let total: usize = b.schemas().iter().map(|s| b.keys(s).len()).sum();
        assert_eq!(total, 175);
        assert_eq!(b.keys(MONITOR_SCHEMA).len(), 34);
    }

    #[test]
    fn phase_eight_ranges_and_choices() {
        let id = catalog::schema_id;
        let cleaner = id("cleaner");
        assert_eq!(u32_range(&cleaner, CL_SCHEDULE_HOUR), Some((0, 23)));
        assert_eq!(u32_range(&cleaner, CL_SCHEDULE_MINUTE), Some((0, 59)));
        assert_eq!(u32_range(&cleaner, CL_SCHEDULE_WEEKDAY), Some((1, 7)));
        assert_eq!(u32_range(&cleaner, CL_SCREENSHOT_AGE_DAYS), Some((0, 90)));
        assert_eq!(
            str_choices(&id("kill_process"), KP_SORT_COLUMN),
            Some(&["cpu", "memory", "pid", "name"][..])
        );
        let off_daily_weekly = Some(&["off", "daily", "weekly"][..]);
        assert_eq!(
            str_choices(&id("app_updates"), AU_BACKGROUND_CHECK),
            off_daily_weekly
        );
        assert_eq!(str_choices(&cleaner, CL_SCHEDULE), off_daily_weekly);
        assert_eq!(
            str_choices(&id("package_manager"), PKG_SEARCH_KIND),
            Some(&["all", "apt", "snap", "flatpak"][..])
        );
        let defaults = schema_defaults();
        let keys = |f: &str| {
            defaults
                .iter()
                .find(|(s, _)| *s == id(f))
                .map(|(_, k)| k.len())
        };
        assert_eq!(
            [
                keys("port_manager"),
                keys("kill_process"),
                keys("app_updates"),
                keys("package_manager"),
                keys("uninstaller"),
                keys("cleaner")
            ],
            [Some(3), Some(4), Some(6), Some(4), Some(2), Some(8)]
        );
    }

    #[test]
    fn phase_six_schemas_have_their_ranges_and_choices() {
        let id = catalog::schema_id;
        assert_eq!(
            u32_range(&id("cleaning_mode"), CM_AUTO_UNLOCK_MINUTES),
            Some((1, 60))
        );
        assert_eq!(
            u32_range(&id("scratchpad"), SP_BACKGROUND_OPACITY),
            Some((0, 100))
        );
        assert_eq!(u32_range(&id("scratchpad"), SP_TEXT_SIZE), Some((10, 22)));
        assert_eq!(
            str_choices(&id("scratchpad"), SP_RETENTION),
            Some(&["never", "day", "week", "month"][..])
        );
        let defaults = schema_defaults();
        let keys = |f: &str| {
            defaults
                .iter()
                .find(|(s, _)| *s == id(f))
                .map(|(_, k)| k.len())
        };
        assert_eq!(
            (
                keys("quick_launcher"),
                keys("quick_toggles"),
                keys("cleaning_mode"),
                keys("scratchpad")
            ),
            (Some(6), Some(4), Some(4), Some(8))
        );
    }

    #[test]
    fn monitor_defaults_match_the_spec() {
        let b = MemoryBackend::with_defaults();
        let m = MONITOR_SCHEMA;
        assert_eq!(get_u32(&b, m, MON_INTERVAL), Some(2));
        assert_eq!(
            get_str(&b, m, MON_TEMPERATURE_UNIT).as_deref(),
            Some("celsius")
        );
        assert_eq!(get_str(&b, m, MON_SPEED_UNIT).as_deref(), Some("bytes"));
        assert_eq!(get_str(&b, m, MON_MEMORY_METRIC).as_deref(), Some("used"));
        for key in MON_GRAPH_KEYS {
            assert_eq!(get_bool(&b, m, key), Some(true), "{key}");
        }
        assert_eq!(
            get_str_list(&b, m, MON_SECTION_ORDER),
            Some(vec![
                "system".into(),
                "network".into(),
                "disk".into(),
                "power".into()
            ])
        );
        assert_eq!(get_str_list(&b, m, MON_READOUTS), Some(vec![]));
        assert_eq!(get_str_list(&b, m, MON_READOUT_ORDER).unwrap().len(), 14);
        assert_eq!(get_str(&b, m, MON_BAR_NORMAL).as_deref(), Some("#64D2FF"));
        assert_eq!(get_u32(&b, m, MON_BAR_MEDIUM), Some(70));
        assert_eq!(get_u32(&b, m, MON_BAR_HIGH), Some(90));
        assert_eq!(get_bool(&b, m, MON_COMBINE_TEMPS), Some(true));
        assert_eq!(get_str(&b, m, MON_SPACING).as_deref(), Some("compact"));
        assert_eq!(get_u32(&b, m, MON_COOLDOWN), Some(15));
        let cpu = catalog::schema_id("monitor_cpu");
        assert_eq!(get_bool(&b, &cpu, ALERT_USAGE), Some(false));
        assert_eq!(get_u32(&b, &cpu, ALERT_USAGE_THRESHOLD), Some(90));
        assert_eq!(get_u32(&b, &cpu, ALERT_TEMPERATURE_THRESHOLD), Some(90));
        let disk = catalog::schema_id("monitor_disk");
        assert_eq!(get_u32(&b, &disk, ALERT_FREE_PERCENT), Some(10));
        assert_eq!(get_str_list(&b, &disk, DISK_EJECT_EXCLUDED), Some(vec![]));
        let power = catalog::schema_id("monitor_power");
        assert_eq!(get_u32(&b, &power, ALERT_BATTERY_PERCENT), Some(15));
        assert_eq!(
            get_u32(&b, &power, ALERT_BATTERY_TEMPERATURE_THRESHOLD),
            Some(40)
        );
        assert_eq!(
            b.keys(&catalog::schema_id("connected_devices")),
            vec!["enabled"]
        );
    }

    #[test]
    fn monitor_ranges_and_choices_are_checked() {
        let b = MemoryBackend::with_defaults();
        let m = MONITOR_SCHEMA;
        assert_eq!(u32_range(m, MON_INTERVAL), Some((1, 5)));
        assert_eq!(u32_range(m, MON_COOLDOWN), Some((2, 60)));
        assert_eq!(u32_range(m, MON_BAR_MEDIUM), Some((1, 99)));
        assert_eq!(u32_range(m, MON_BAR_HIGH), Some((2, 100)));
        let cpu = catalog::schema_id("monitor_cpu");
        assert_eq!(
            u32_range(&cpu, ALERT_TEMPERATURE_THRESHOLD),
            Some((70, 105))
        );
        assert_eq!(
            u32_range(&catalog::schema_id("monitor_power"), ALERT_BATTERY_PERCENT),
            Some((5, 50))
        );
        assert!(!b.range_check(m, MON_INTERVAL, &SettingValue::U32(6)));
        // In range but not one of 1/2/5: allowed by the schema, cleaned on read (§5.3).
        assert!(b.range_check(m, MON_INTERVAL, &SettingValue::U32(3)));
        assert_eq!(
            str_choices(m, MON_DISK_STYLE),
            Some(&["percent", "free", "used"][..])
        );
        assert_eq!(str_choices(m, MON_BAR_NORMAL), None);
        assert!(!b.range_check(m, MON_TEMPERATURE_UNIT, &SettingValue::Str("kelvin".into())));
        assert!(b.range_check(
            m,
            MON_TEMPERATURE_UNIT,
            &SettingValue::Str("fahrenheit".into())
        ));
    }

    #[test]
    fn sound_defaults_match_the_spec() {
        let b = MemoryBackend::with_defaults();
        let mixer = catalog::schema_id("mixer");
        assert_eq!(
            get_str(&b, &mixer, MIXER_APP_VOLUMES).as_deref(),
            Some("{}")
        );
        assert_eq!(get_u32(&b, &mixer, MIXER_DISCONNECT_PERCENT), Some(25));
        assert_eq!(get_bool(&b, &mixer, MIXER_HIDE_INACTIVE), Some(false));
        let sw = catalog::schema_id("sound_output_switcher");
        assert_eq!(
            get_str_list(&b, &sw, SWITCHER_SHORTCUT),
            Some(vec!["<Control><Alt><Super>s".to_string()])
        );
        assert_eq!(get_bool(&b, &sw, SWITCHER_SHORTCUT_ENABLED), Some(false));
        let mic = catalog::schema_id("mic_mute");
        assert_eq!(
            get_str_list(&b, &mic, MIC_SHORTCUT),
            Some(vec!["<Control><Alt><Super>m".to_string()])
        );
        assert_eq!(get_bool(&b, &mic, MIC_SHOW_INDICATOR), Some(true));
        let pr = catalog::schema_id("audio_priority");
        assert_eq!(get_bool(&b, &pr, PRIORITY_INPUT_ENABLED), Some(true));
        assert_eq!(get_str_list(&b, &pr, PRIORITY_OUTPUT_DEVICES), Some(vec![]));
        assert_eq!(
            get_str_list(&b, ROOT_SCHEMA, KEY_PRESET_OFFERED),
            Some(vec![])
        );
    }

    #[test]
    fn headphone_percent_has_a_range_and_json_keys_have_a_shape() {
        let b = MemoryBackend::with_defaults();
        let mixer = catalog::schema_id("mixer");
        assert_eq!(u32_range(&mixer, MIXER_DISCONNECT_PERCENT), Some((10, 100)));
        assert!(!b.range_check(&mixer, MIXER_DISCONNECT_PERCENT, &SettingValue::U32(5)));
        assert!(b.range_check(&mixer, MIXER_DISCONNECT_PERCENT, &SettingValue::U32(100)));
        for key in [
            MIXER_APP_VOLUMES,
            MIXER_APP_OUTPUTS,
            MIXER_HIDDEN_APPS,
            MIXER_ARRANGEMENT,
        ] {
            assert_eq!(json_shape(&mixer, key), Some(JsonShape::Object), "{key}");
        }
        assert_eq!(
            json_shape(&catalog::schema_id("audio_priority"), PRIORITY_DEVICE_NAMES),
            Some(JsonShape::Object)
        );
        assert_eq!(json_shape(&mixer, MIXER_PREFERRED_INPUT), None);
        assert_eq!(json_shape(ROOT_SCHEMA, KEY_LAST_PRESET), None);
    }

    #[test]
    fn set_validates_key_and_type() {
        let mut b = MemoryBackend::with_defaults();
        b.set(
            ROOT_SCHEMA,
            KEY_INSTALLED,
            SettingValue::StrList(vec!["keep_awake".into()]),
        )
        .unwrap();
        assert_eq!(installed(&b), vec!["keep_awake"]);
        assert!(matches!(
            b.set(ROOT_SCHEMA, "nope", SettingValue::Bool(true)),
            Err(SettingsError::UnknownKey { .. })
        ));
        assert!(matches!(
            b.set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::Bool(true)),
            Err(SettingsError::TypeMismatch { .. })
        ));
    }

    #[test]
    fn feature_enabled_defaults_to_true_without_schema() {
        let mut b = MemoryBackend::with_defaults();
        assert!(feature_enabled(&b, "mixer"));
        assert!(feature_enabled(&b, "keep_awake"));
        b.set(&ka(), KEY_ENABLED, SettingValue::Bool(false))
            .unwrap();
        assert!(!feature_enabled(&b, "keep_awake"));
    }

    #[test]
    fn range_check_uses_schema_ranges() {
        let b = MemoryBackend::with_defaults();
        assert!(b.range_check(&ka(), KEEP_AWAKE_DURATION, &SettingValue::U32(1440)));
        assert!(!b.range_check(&ka(), KEEP_AWAKE_DURATION, &SettingValue::U32(1441)));
        assert!(b.range_check(ROOT_SCHEMA, KEY_HAS_ONBOARDED, &SettingValue::Bool(true)));
    }

    #[test]
    fn json_round_trip_and_type_errors() {
        for v in [
            SettingValue::Bool(true),
            SettingValue::U32(30),
            SettingValue::Str("x".into()),
            SettingValue::StrList(vec!["a".into(), "b".into()]),
        ] {
            assert_eq!(
                SettingValue::from_json(v.key_type(), &v.to_json()),
                Some(v.clone())
            );
        }
        assert_eq!(SettingValue::from_json(KeyType::U32, &json!(-1)), None);
        assert_eq!(
            SettingValue::from_json(KeyType::U32, &json!(5_000_000_000u64)),
            None
        );
        assert_eq!(
            SettingValue::from_json(KeyType::StrList, &json!(["a", 1])),
            None
        );
        assert_eq!(SettingValue::from_json(KeyType::Bool, &json!("true")), None);
    }

    #[test]
    fn gvariant_type_strings() {
        assert_eq!(KeyType::from_gvariant("b"), Some(KeyType::Bool));
        assert_eq!(KeyType::from_gvariant("u"), Some(KeyType::U32));
        assert_eq!(KeyType::from_gvariant("s"), Some(KeyType::Str));
        assert_eq!(KeyType::from_gvariant("as"), Some(KeyType::StrList));
        assert_eq!(KeyType::from_gvariant("i"), None);
    }

    #[test]
    fn clipboard_files_defaults_match_the_spec() {
        let b = MemoryBackend::with_defaults();
        let ch = catalog::schema_id("clipboard_history");
        assert_eq!(b.keys(&ch).len(), 19);
        assert_eq!(get_bool(&b, &ch, KEY_ENABLED), Some(true));
        assert_eq!(get_bool(&b, &ch, CH_SAVE_HISTORY), Some(true));
        assert_eq!(get_u32(&b, &ch, CH_LIMIT), Some(50));
        assert_eq!(get_bool(&b, &ch, CH_SKIP_SENSITIVE), Some(true));
        assert_eq!(get_bool(&b, &ch, CH_INCLUDE_IMAGES_FILES), Some(true));
        assert_eq!(get_str_list(&b, &ch, CH_IGNORED_APPS), Some(vec![]));
        assert_eq!(get_bool(&b, &ch, CH_SHORTCUT_ENABLED), Some(true));
        assert_eq!(
            get_str_list(&b, &ch, CH_SHORTCUT),
            Some(vec!["<Super>v".to_string()])
        );
        assert_eq!(get_bool(&b, &ch, CH_QUICK_PREVIEW), Some(false));
        assert_eq!(get_u32(&b, &ch, CH_WINDOW_WIDTH), Some(0));
        assert_eq!(get_u32(&b, &ch, CH_WINDOW_HEIGHT), Some(0));
        assert_eq!(get_bool(&b, &ch, CH_TOPBAR_PREVIEW), Some(false));
        assert_eq!(get_u32(&b, &ch, CH_TOPBAR_PREVIEW_LENGTH), Some(20));
        assert_eq!(get_bool(&b, &ch, CH_SHOW_IN_PANEL), Some(true));
        assert_eq!(get_bool(&b, &ch, CH_AUTO_CLEAR_DELAY), Some(false));
        assert_eq!(get_u32(&b, &ch, CH_AUTO_CLEAR_DELAY_SECONDS), Some(20));
        for key in [
            CH_AUTO_CLEAR_ON_SLEEP,
            CH_AUTO_CLEAR_ON_SCREEN_OFF,
            CH_AUTO_CLEAR_ON_LOCK,
        ] {
            assert_eq!(get_bool(&b, &ch, key), Some(false), "{key}");
        }
        let pp = catalog::schema_id("paste_plain");
        assert_eq!(b.keys(&pp).len(), 3);
        assert_eq!(
            get_str_list(&b, &pp, PP_SHORTCUT),
            Some(vec!["<Control><Shift>v".to_string()])
        );
        assert_eq!(get_str(&b, &pp, PP_APP_RULES).as_deref(), Some("{}"));
        let uc = catalog::schema_id("url_cleaner");
        assert_eq!(b.keys(&uc).len(), 5);
        assert_eq!(get_bool(&b, &uc, UC_SHOW_IN_PANEL), Some(true));
        for key in [
            UC_CUSTOM_PARAMETERS,
            UC_SITE_PARAMETERS,
            UC_DISABLED_PARAMETERS,
        ] {
            assert_eq!(get_str_list(&b, &uc, key), Some(vec![]), "{key}");
        }
        let sh = catalog::schema_id("shelf");
        assert_eq!(b.keys(&sh).len(), 10);
        assert_eq!(get_bool(&b, &sh, SH_SHORTCUT_ENABLED), Some(true));
        assert_eq!(
            get_str_list(&b, &sh, SH_SHORTCUT),
            Some(vec!["<Control><Alt><Super>d".to_string()])
        );
        assert_eq!(get_bool(&b, &sh, SH_SHAKE_TO_OPEN), Some(true));
        assert_eq!(get_bool(&b, &sh, SH_DROP_ZONE), Some(true));
        assert_eq!(
            get_str(&b, &sh, SH_DROP_ZONE_PLACEMENT).as_deref(),
            Some("indicator")
        );
        assert_eq!(get_str_list(&b, &sh, SH_EXCLUDED_APPS), Some(vec![]));
        assert_eq!(get_bool(&b, &sh, SH_REMOVE_AFTER_DROP), Some(true));
        assert_eq!(get_bool(&b, &sh, SH_CLOSE_AFTER_DROP), Some(false));
        assert_eq!(get_bool(&b, &sh, SH_CLEAR_ON_CLOSE), Some(false));
        assert_eq!(
            b.keys(&catalog::schema_id("nautilus_cut_paste")),
            vec!["enabled"]
        );
        let pi = catalog::schema_id("package_installer");
        assert_eq!(b.keys(&pi).len(), 3);
        assert_eq!(get_bool(&b, &pi, PI_WATCH_DOWNLOADS), Some(true));
        assert_eq!(get_bool(&b, &pi, PI_TRASH_AFTER_INSTALL), Some(true));
    }

    #[test]
    fn clipboard_files_ranges_choices_and_shapes() {
        let b = MemoryBackend::with_defaults();
        let ch = catalog::schema_id("clipboard_history");
        assert_eq!(u32_range(&ch, CH_LIMIT), Some((0, 10000)));
        assert_eq!(u32_range(&ch, CH_WINDOW_WIDTH), Some((0, 4096)));
        assert_eq!(u32_range(&ch, CH_WINDOW_HEIGHT), Some((0, 4096)));
        assert_eq!(u32_range(&ch, CH_TOPBAR_PREVIEW_LENGTH), Some((5, 50)));
        assert_eq!(u32_range(&ch, CH_AUTO_CLEAR_DELAY_SECONDS), Some((5, 3600)));
        assert!(!b.range_check(&ch, CH_AUTO_CLEAR_DELAY_SECONDS, &SettingValue::U32(4)));
        assert!(b.range_check(&ch, CH_LIMIT, &SettingValue::U32(7)));
        assert!(!b.range_check(&ch, CH_LIMIT, &SettingValue::U32(10001)));
        let sh = catalog::schema_id("shelf");
        assert_eq!(
            str_choices(&sh, SH_DROP_ZONE_PLACEMENT),
            Some(&["indicator", "top-center"][..])
        );
        assert!(!b.range_check(
            &sh,
            SH_DROP_ZONE_PLACEMENT,
            &SettingValue::Str("bottom".into())
        ));
        assert_eq!(str_choices(&ch, CH_SAVE_HISTORY), None);
        assert_eq!(
            json_shape(&catalog::schema_id("paste_plain"), PP_APP_RULES),
            Some(JsonShape::Object)
        );
        assert_eq!(json_shape(&ch, CH_IGNORED_APPS), None);
    }
}

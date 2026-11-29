// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings search: the index of every searchable setting, and the pure
//! matching, ranking and grouping behind the sidebar search field.
//!
//! To make a new page's settings searchable, add one `SearchEntry` per row
//! to `ENTRIES` (titles are the same msgids the page passes to `gettext`)
//! and give the row the same widget name (`.name("<row id>")`).

use gettextrs::gettext;
use ubikit_core::catalog::n_;
pub use ubikit_core::text::fold;

use crate::client::{self, Catalog};
use crate::window::sidebar_entries;

/// One searchable setting row on a page.
#[derive(Clone, Copy, Debug)]
pub struct SearchEntry {
    /// Sidebar page id the row lives on ("general", "keep_awake", …).
    pub page: &'static str,
    /// Stable widget name of the row (kebab-case, unique), used to find it.
    pub row: &'static str,
    /// Untranslated msgid of the row title, as the page uses it.
    pub title: &'static str,
    /// Untranslated msgid of the row subtitle, or "".
    pub subtitle: &'static str,
    /// Untranslated, comma-separated extra search words, or "".
    pub keywords: &'static str,
}

/// Every searchable row, page by page in sidebar order.
pub const ENTRIES: &[SearchEntry] = &[
    // Features hub
    SearchEntry {
        page: "hub",
        row: "hub-presets",
        title: n_("Presets"),
        subtitle: n_(
            "A starting point. Applying one installs its features and uninstalls the rest; their settings are kept.",
        ),
        keywords: n_("profile, setup"),
    },
    // General
    SearchEntry {
        page: "general",
        row: "language",
        title: n_("Language"),
        subtitle: "",
        keywords: n_("language, dil, türkçe, english"),
    },
    SearchEntry {
        page: "general",
        row: "language-restart",
        title: n_("Restart Ubikit to apply"),
        subtitle: "",
        keywords: "",
    },
    SearchEntry {
        page: "general",
        row: "general-backup",
        title: n_("Back Up Settings"),
        subtitle: n_("Move your Ubikit setup to another computer or restore it later."),
        keywords: n_("backup, restore, JSON"),
    },
    SearchEntry {
        page: "general",
        row: "general-export",
        title: n_("Export Settings"),
        subtitle: n_("Save every Ubikit setting to a JSON file."),
        keywords: "",
    },
    SearchEntry {
        page: "general",
        row: "general-import",
        title: n_("Import Settings"),
        subtitle: n_(
            "Replace your settings with a saved file. A file that is not valid changes nothing.",
        ),
        keywords: "",
    },
    // Keep Awake
    SearchEntry {
        page: "keep_awake",
        row: "keep-awake-enabled",
        title: n_("Enabled"),
        subtitle: n_("When off, Keep Awake stays installed but does nothing."),
        keywords: "",
    },
    SearchEntry {
        page: "keep_awake",
        row: "keep-awake-duration",
        title: n_("Default Duration"),
        subtitle: n_("Minutes. 0 keeps the computer awake until you turn it off."),
        keywords: n_("timer, time"),
    },
    SearchEntry {
        page: "keep_awake",
        row: "keep-awake-prevent-idle",
        title: n_("Prevent Screen Dimming"),
        subtitle: n_("Keep the screen on and unlocked."),
        keywords: n_("idle, lock screen, display, screensaver"),
    },
    SearchEntry {
        page: "keep_awake",
        row: "keep-awake-prevent-suspend",
        title: n_("Prevent Suspend"),
        subtitle: n_("Keep the computer from going to sleep."),
        keywords: n_("sleep, hibernate"),
    },
    // Output Switcher
    SearchEntry {
        page: "sound_output_switcher",
        row: "switcher-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: "",
    },
    SearchEntry {
        page: "sound_output_switcher",
        row: "switcher-shortcut-enabled",
        title: n_("Switch outputs with shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "sound_output_switcher",
        row: "switcher-shortcut",
        title: n_("Shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "sound_output_switcher",
        row: "switcher-outputs",
        title: n_("Outputs in cycle"),
        subtitle: n_("Choose outputs; the shortcut moves to the next available one."),
        keywords: n_("speakers, headphones, devices"),
    },
    // Audio Device Priority
    SearchEntry {
        page: "audio_priority",
        row: "priority-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: "",
    },
    SearchEntry {
        page: "audio_priority",
        row: "priority-output",
        title: n_("Output priority"),
        subtitle: n_("Switch to the highest-priority output automatically"),
        keywords: n_("speakers, headphones, devices"),
    },
    SearchEntry {
        page: "audio_priority",
        row: "priority-input",
        title: n_("Microphone priority"),
        subtitle: n_("Switch to the highest-priority microphone automatically"),
        keywords: n_("input, mic"),
    },
    // Mute Microphone
    SearchEntry {
        page: "mic_mute",
        row: "mic-mute-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: "",
    },
    SearchEntry {
        page: "mic_mute",
        row: "mic-mute-indicator",
        title: n_("Show in the top bar while muted"),
        subtitle: n_(
            "While this feature mutes the microphone, a red, crossed-out microphone appears next to the Ubikit icon.",
        ),
        keywords: n_("indicator, icon, panel"),
    },
    SearchEntry {
        page: "mic_mute",
        row: "mic-mute-shortcut-enabled",
        title: n_("Global shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "mic_mute",
        row: "mic-mute-shortcut",
        title: n_("Shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    // Volume Mixer
    SearchEntry {
        page: "mixer",
        row: "mixer-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: "",
    },
    SearchEntry {
        page: "mixer",
        row: "mixer-output",
        title: n_("Output"),
        subtitle: "",
        keywords: n_("speakers, headphones, volume"),
    },
    SearchEntry {
        page: "mixer",
        row: "mixer-microphone",
        title: n_("Microphone"),
        subtitle: "",
        keywords: n_("input, mic"),
    },
    SearchEntry {
        page: "mixer",
        row: "mixer-apps",
        title: n_("Apps"),
        subtitle: "",
        keywords: n_("applications, per-app volume"),
    },
    SearchEntry {
        page: "mixer",
        row: "mixer-hide-inactive",
        title: n_("Hide inactive apps"),
        subtitle: "",
        keywords: "",
    },
    SearchEntry {
        page: "mixer",
        row: "mixer-lower-on-disconnect",
        title: n_("Lower volume when headphones disconnect"),
        subtitle: n_("Sets the output volume when wired or Bluetooth headphones disconnect."),
        keywords: n_("unplug"),
    },
    SearchEntry {
        page: "mixer",
        row: "mixer-disconnect-volume",
        title: n_("Volume after disconnect"),
        subtitle: "",
        keywords: n_("unplug"),
    },
    SearchEntry {
        page: "mixer",
        row: "mixer-app-list",
        title: n_("Apps in the list"),
        subtitle: "",
        keywords: n_("hidden apps"),
    },
    // System Monitor
    SearchEntry {
        page: "monitor",
        row: "monitor-topbar",
        title: n_("In the Top Bar"),
        subtitle: n_("Choose what appears next to the Ubikit icon."),
        keywords: n_("readouts, indicator, panel"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-readout-appearance",
        title: n_("Usage Display"),
        subtitle: n_("Bars apply to CPU, GPU, memory and disk usage. Other readings stay numeric."),
        keywords: n_("bars, values, style"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-bar-colors",
        title: n_("Bar Colors and Thresholds"),
        subtitle: "",
        keywords: n_("color, threshold"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-combine",
        title: n_("Combine Usage and Temperature"),
        subtitle: "",
        keywords: "",
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-separate",
        title: n_("Separate Readouts"),
        subtitle: n_("Show each reading as its own top bar item."),
        keywords: n_("split"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-spacing",
        title: n_("Top Bar Spacing"),
        subtitle: "",
        keywords: n_("compact, standard, width"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-hide-icon",
        title: n_("Hide the App Icon While Showing Readings"),
        subtitle: "",
        keywords: "",
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-panel",
        title: n_("In the Panel"),
        subtitle: n_("Drag sections to reorder them; show or hide them with the eye."),
        keywords: n_("sections, blocks, order, hide"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-panel-reset",
        title: n_("Reset"),
        subtitle: "",
        keywords: n_("default order, layout"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-memory-dot",
        title: n_("Memory pressure dot"),
        subtitle: "",
        keywords: n_("RAM"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-upload-first",
        title: n_("Show upload first"),
        subtitle: "",
        keywords: n_("network"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-disk-style",
        title: n_("Disk display"),
        subtitle: "",
        keywords: n_("free, used, space"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-graphs",
        title: n_("Graphs"),
        subtitle: "",
        keywords: n_("history, chart"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-graph-cpu",
        title: n_("CPU"),
        subtitle: "",
        keywords: n_("graph"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-graph-gpu",
        title: n_("GPU"),
        subtitle: "",
        keywords: n_("graph"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-graph-memory",
        title: n_("Memory"),
        subtitle: "",
        keywords: n_("graph"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-graph-network",
        title: n_("Network"),
        subtitle: "",
        keywords: n_("graph"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-graph-disk",
        title: n_("Disk activity"),
        subtitle: "",
        keywords: n_("graph"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-graph-power",
        title: n_("System power"),
        subtitle: "",
        keywords: n_("graph"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-graph-battery",
        title: n_("Battery"),
        subtitle: "",
        keywords: n_("graph"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-graph-scale",
        title: n_("Show Graph Scale"),
        subtitle: "",
        keywords: n_("ceiling, axis"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-readings",
        title: n_("Readings"),
        subtitle: "",
        keywords: "",
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-interval",
        title: n_("Update Interval"),
        subtitle: "",
        keywords: n_("refresh, frequency, seconds"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-temperature-unit",
        title: n_("Temperatures"),
        subtitle: "",
        keywords: n_("celsius, fahrenheit"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-speed-unit",
        title: n_("Network Speed Unit"),
        subtitle: "",
        keywords: n_("bits, bytes, Mbps"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-memory-metric",
        title: n_("Measure Memory As"),
        subtitle: "",
        keywords: n_("RAM, used, app"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-alerts",
        title: n_("Alerts"),
        subtitle: n_("Ubikit checks these while the feature runs and sends a GNOME notification. The same alert repeats only after the time below."),
        keywords: n_("notification, warning"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-alert-permission",
        title: n_("Open Notification Settings"),
        subtitle: "",
        keywords: n_("do not disturb, banners"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-alert-cpu",
        title: n_("High CPU"),
        subtitle: "",
        keywords: n_("alert"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-alert-cpu-temperature",
        title: n_("High CPU Temperature"),
        subtitle: "",
        keywords: n_("alert"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-alert-memory",
        title: n_("Critical Memory Pressure"),
        subtitle: "",
        keywords: n_("alert"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-alert-disk",
        title: n_("Low Disk Space"),
        subtitle: "",
        keywords: n_("alert"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-alert-battery",
        title: n_("Low Battery"),
        subtitle: "",
        keywords: n_("alert"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-alert-battery-temperature",
        title: n_("High Battery Temperature"),
        subtitle: "",
        keywords: n_("alert"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-alert-repeat",
        title: n_("Repeat the Same Alert After"),
        subtitle: "",
        keywords: n_("cooldown"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-features",
        title: n_("Features"),
        subtitle: "",
        keywords: n_("enable, access, permission"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-access-system-power",
        title: n_("System power"),
        subtitle: "",
        keywords: n_("permission, RAPL, watts"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-access-disk-health",
        title: n_("Disk health (SMART details)"),
        subtitle: "",
        keywords: n_("permission, smartctl"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-access-gpu-usage",
        title: n_("GPU usage"),
        subtitle: "",
        keywords: n_("nouveau"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-access-network-apps",
        title: n_("Network use per app"),
        subtitle: "",
        keywords: n_("eBPF"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-access-energy-impact",
        title: n_("Energy use per app"),
        subtitle: "",
        keywords: n_("energy impact"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-speed-test-note",
        title: n_("Speed Test"),
        subtitle: n_("The speed test connects to speed.cloudflare.com only when you start it. Cloudflare sees your IP address; Ubikit sends nothing else and keeps no results."),
        keywords: n_("cloudflare, privacy"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-eject-excluded",
        title: n_("Excluded Drives"),
        subtitle: n_("Drives on this list are never ejected by Eject All."),
        keywords: n_("eject, disk"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-helper",
        title: n_("Administrator Helper"),
        subtitle: n_("Some readings need administrator permission. Ubikit reads them only after you allow it, through a read-only helper."),
        keywords: n_("root, polkit, pkexec, permission"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-helper-status",
        title: n_("Status"),
        subtitle: "",
        keywords: n_("installed, out of date"),
    },
    SearchEntry {
        page: "monitor",
        row: "monitor-helper-remove",
        title: n_("Remove Administrator Helper"),
        subtitle: "",
        keywords: n_("uninstall"),
    },
    // Clipboard History
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-save",
        title: n_("Save clipboard history"),
        subtitle: n_(
            "Keeps what you copy so you can use it again later. Everything stays on this computer and can be cleared at any time.",
        ),
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-limit",
        title: n_("Limit"),
        subtitle: n_("Pinned items don't count toward the limit."),
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-images",
        title: n_("Also save copied images and files"),
        subtitle: "",
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-sensitive",
        title: n_("Skip text that looks sensitive"),
        subtitle: n_(
            "Text that looks like a password, key or token is not saved. Copies marked by password managers are always skipped.",
        ),
        keywords: n_("privacy, clear, password"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-ignored-apps",
        title: n_("Apps to skip"),
        subtitle: n_("Nothing you copy in these apps is saved to the history."),
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-shortcut-enabled",
        title: n_("History shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-shortcut",
        title: n_("Shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-show-in-panel",
        title: n_("Show in panel"),
        subtitle: "",
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-topbar-preview",
        title: n_("Show latest copy in the top bar"),
        subtitle: "",
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-topbar-length",
        title: n_("Characters to show"),
        subtitle: "",
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-auto-clear-delay",
        title: n_("Auto clear clipboard after a delay"),
        subtitle: "",
        keywords: n_("privacy, clear, password"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-auto-clear-sleep",
        title: n_("Clear clipboard when the computer sleeps"),
        subtitle: "",
        keywords: n_("privacy, clear, password"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-auto-clear-screen-off",
        title: n_("Clear clipboard when the screen turns off"),
        subtitle: "",
        keywords: n_("privacy, clear, password"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-auto-clear-lock",
        title: n_("Clear clipboard on screen lock"),
        subtitle: "",
        keywords: n_("privacy, clear, password"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-stats",
        title: n_("Saved items"),
        subtitle: "",
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "clipboard_history",
        row: "clipboard-history-storage",
        title: n_("Storage location"),
        subtitle: n_("Not encrypted; only your account can read it."),
        keywords: n_("clipboard, copy, paste, history"),
    },
    // Paste as Plain Text
    SearchEntry {
        page: "paste_plain",
        row: "paste-plain-enabled",
        title: n_("Paste as plain text"),
        subtitle: if crate::paste_plain::RESTORES_ALL_FORMATS {
            n_("Pastes what you copied without color, font or formatting. The original stays on the clipboard.")
        } else {
            n_("Pastes what you copied without color, font or formatting. The original text stays on the clipboard.")
        },
        keywords: n_("clipboard, copy, paste, history"),
    },
    SearchEntry {
        page: "paste_plain",
        row: "paste-plain-shortcut",
        title: n_("Shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "paste_plain",
        row: "paste-plain-app-rules",
        title: n_("App rules"),
        subtitle: n_("These apps use their own plain paste shortcut; the clipboard does not change."),
        keywords: n_("clipboard, copy, paste, history"),
    },
    // Clean URL
    SearchEntry {
        page: "url_cleaner",
        row: "url-cleaner-enabled",
        title: n_("Clean URLs as you copy them"),
        subtitle: n_(
            "Removes tracking parameters from a link the moment it reaches the clipboard. Runs locally and uses no network.",
        ),
        keywords: n_("tracking, link, utm"),
    },
    SearchEntry {
        page: "url_cleaner",
        row: "url-cleaner-last",
        title: n_("Last cleaned"),
        subtitle: "",
        keywords: n_("tracking, link, utm"),
    },
    SearchEntry {
        page: "url_cleaner",
        row: "url-cleaner-clean-now",
        title: n_("Clean now"),
        subtitle: "",
        keywords: n_("tracking, link, utm"),
    },
    SearchEntry {
        page: "url_cleaner",
        row: "url-cleaner-show-in-panel",
        title: n_("Show in panel"),
        subtitle: n_("Adds a link cleaning card to the Tools tab of the Ubikit menu."),
        keywords: n_("tracking, link, utm"),
    },
    SearchEntry {
        page: "url_cleaner",
        row: "url-cleaner-rules",
        title: n_("Cleaning rules"),
        subtitle: n_(
            "A site adds these parameters to its own share links to track where a link came from. A name you turn off stays in the link.",
        ),
        keywords: n_("tracking, link, utm"),
    },
    SearchEntry {
        page: "url_cleaner",
        row: "url-cleaner-add-name",
        title: n_("Add a name"),
        subtitle: n_("Write the name to the left of the = sign, for example utm_source."),
        keywords: n_("tracking, link, utm"),
    },
    SearchEntry {
        page: "url_cleaner",
        row: "url-cleaner-add-site",
        title: n_("Add a site"),
        subtitle: n_("A host, a www. address or a whole link."),
        keywords: n_("tracking, link, utm"),
    },
    // Files Shortcuts
    SearchEntry {
        page: "nautilus_cut_paste",
        row: "nautilus-cut-paste-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: n_("Nautilus, Files, context menu"),
    },
    SearchEntry {
        page: "nautilus_cut_paste",
        row: "nautilus-extension",
        title: n_("Files extension"),
        subtitle: "",
        keywords: n_("Nautilus, Files, context menu, python3-nautilus"),
    },
    SearchEntry {
        page: "nautilus_cut_paste",
        row: "nautilus-paste-image",
        title: n_("Paste copied images as files"),
        subtitle: n_("In Files, right-click an empty area → Paste image from clipboard here."),
        keywords: n_("Nautilus, Files, context menu, screenshot, PNG"),
    },
    SearchEntry {
        page: "nautilus_cut_paste",
        row: "nautilus-add-to-shelf",
        title: n_("Add to Shelf"),
        subtitle: n_("In Files, right-click the selected items → Add to Shelf."),
        keywords: n_("Nautilus, Files, context menu, drag, drop"),
    },
    SearchEntry {
        page: "nautilus_cut_paste",
        row: "nautilus-rename-note",
        title: n_("Rename"),
        subtitle: n_("Files already renames with F2."),
        keywords: n_("Nautilus, Files, context menu, F2"),
    },
    // Package Installer
    SearchEntry {
        page: "package_installer",
        row: "package-installer-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: n_("deb, AppImage, install, apt"),
    },
    SearchEntry {
        page: "package_installer",
        row: "package-installer-watch",
        title: n_("Watch the Downloads folder"),
        subtitle: n_(
            "When a new .deb or AppImage is downloaded, you are asked whether to install it. Nothing is installed by itself.",
        ),
        keywords: n_("deb, AppImage, install, apt"),
    },
    SearchEntry {
        page: "package_installer",
        row: "package-installer-trash",
        title: n_("Move the download to Trash after installing"),
        subtitle: n_("Only for .deb packages."),
        keywords: n_("deb, AppImage, install, apt"),
    },
    SearchEntry {
        page: "package_installer",
        row: "package-installer-choose",
        title: n_("Choose a file and install…"),
        subtitle: "",
        keywords: n_("deb, AppImage, install, apt"),
    },
    SearchEntry {
        page: "package_installer",
        row: "package-installer-appimage-dir",
        title: n_("AppImage location"),
        subtitle: "",
        keywords: n_("deb, AppImage, install, apt"),
    },
    SearchEntry {
        page: "package_installer",
        row: "package-installer-requirements",
        title: n_("Requirements"),
        subtitle: "",
        keywords: n_("deb, AppImage, install, apt"),
    },
    // Shelf
    SearchEntry {
        page: "shelf",
        row: "shelf-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: n_("drag, drop, files"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-open",
        title: n_("Open the shelf now"),
        subtitle: "",
        keywords: n_("drag, drop, files"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-shortcut-enabled",
        title: n_("Shelf shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-shortcut",
        title: n_("Shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-shake",
        title: n_("Shake while dragging to open"),
        subtitle: "",
        keywords: n_("drag, drop, files"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-drop-zone",
        title: n_("Keep dragged files in the top bar"),
        subtitle: "",
        keywords: n_("drag, drop, files"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-drop-zone-placement",
        title: n_("Position"),
        subtitle: "",
        keywords: n_("drag, drop, files"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-excluded-apps",
        title: n_("Automatic exceptions"),
        subtitle: n_(
            "The shelf does not open by itself while you drag from these apps. The shortcut and the panel work everywhere.",
        ),
        keywords: n_("drag, drop, files"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-remove-after-drop",
        title: n_("Remove items after dragging them out"),
        subtitle: n_("Pinned items always stay."),
        keywords: n_("drag, drop, files"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-close-after-drop",
        title: n_("Close after dragging out"),
        subtitle: "",
        keywords: n_("drag, drop, files"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-clear-on-close",
        title: n_("Clear when closed"),
        subtitle: n_("Only the close button; pinned items stay."),
        keywords: n_("drag, drop, files"),
    },
    SearchEntry {
        page: "shelf",
        row: "shelf-dnd-note",
        title: n_("Opening while dragging"),
        subtitle: n_(
            "In GNOME 46 a window that opens during a drag cannot receive the drop. Open the shelf with the shortcut or from the panel, then drag items onto it.",
        ),
        keywords: n_("drag, drop, files"),
    },
    // Cleaning Mode
    SearchEntry {
        page: "cleaning_mode",
        row: "cleaning-mode-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: n_("clean, keyboard, lock, wipe"),
    },
    SearchEntry {
        page: "cleaning_mode",
        row: "cleaning-mode-lock-now",
        title: n_("Lock keyboard now"),
        subtitle: n_(
            "Press Escape 5 times or click Unlock to unlock.",
        ),
        keywords: n_("clean, keyboard, lock, wipe"),
    },
    SearchEntry {
        page: "cleaning_mode",
        row: "cleaning-mode-keep-visible",
        title: n_("Keep screen visible"),
        subtitle: n_(
            "Shows a discreet indicator in the corner of the screen instead of blacking out content. Clicks stay blocked.",
        ),
        keywords: n_("clean, keyboard, lock, wipe"),
    },
    SearchEntry {
        page: "cleaning_mode",
        row: "cleaning-mode-visible-note",
        title: n_("Keep screen visible"),
        subtitle: n_(
            "On GNOME 46 clicks can't be blocked safely while the screen stays visible, so the screen goes dark while you clean.",
        ),
        keywords: n_("clean, keyboard, lock, wipe"),
    },
    SearchEntry {
        page: "cleaning_mode",
        row: "cleaning-mode-auto-unlock",
        title: n_("Unlock automatically after"),
        subtitle: n_(
            "A safety net in case the keyboard and mouse both stop responding.",
        ),
        keywords: n_("clean, keyboard, lock, wipe"),
    },
    SearchEntry {
        page: "cleaning_mode",
        row: "cleaning-mode-show-in-panel",
        title: n_("Show in panel"),
        subtitle: "",
        keywords: n_("clean, keyboard, lock, wipe"),
    },
    SearchEntry {
        page: "cleaning_mode",
        row: "cleaning-mode-limits",
        title: n_("What can't be blocked"),
        subtitle: n_(
            "Ctrl+Alt+F1–F12 (console switching) and the power button can't be blocked. Switching to a console ends cleaning mode.",
        ),
        keywords: n_("clean, keyboard, lock, wipe"),
    },
    // Quick Panel
    SearchEntry {
        page: "quick_launcher",
        row: "quick-launcher-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: n_("launcher, tools, grid, palette"),
    },
    SearchEntry {
        page: "quick_launcher",
        row: "quick-launcher-open",
        title: n_("Open quick panel"),
        subtitle: n_(
            "A floating panel with your favorite tools, summoned by a shortcut from anywhere.",
        ),
        keywords: n_("launcher, tools, grid, palette"),
    },
    SearchEntry {
        page: "quick_launcher",
        row: "quick-launcher-edit-hint",
        title: n_("Arrange tools"),
        subtitle: n_(
            "Use the tune button to choose, hide and drag the tools around.",
        ),
        keywords: n_("launcher, tools, grid, palette"),
    },
    SearchEntry {
        page: "quick_launcher",
        row: "quick-launcher-shortcut-enabled",
        title: n_("Quick panel shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "quick_launcher",
        row: "quick-launcher-shortcut",
        title: n_("Shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "quick_launcher",
        row: "quick-launcher-show-in-panel",
        title: n_("Show in panel"),
        subtitle: "",
        keywords: n_("launcher, tools, grid, palette"),
    },
    // Quick Toggles
    SearchEntry {
        page: "quick_toggles",
        row: "quick-toggles-enabled",
        title: n_("Enabled"),
        subtitle: n_(
            "One-click actions that GNOME's quick settings don't have, in the Controls tab and the quick panel.",
        ),
        keywords: n_("trash, eject, disk, USB, hidden files, dotfiles"),
    },
    SearchEntry {
        page: "quick_toggles",
        row: "quick-toggles-show-empty-trash",
        title: n_("Empty the Trash"),
        subtitle: n_("Always asks first. This can't be undone."),
        keywords: n_("trash, eject, disk, USB, hidden files, dotfiles"),
    },
    SearchEntry {
        page: "quick_toggles",
        row: "quick-toggles-show-eject",
        title: n_("Eject all disks"),
        subtitle: "",
        keywords: n_("trash, eject, disk, USB, hidden files, dotfiles"),
    },
    SearchEntry {
        page: "quick_toggles",
        row: "quick-toggles-show-hidden-files",
        title: n_("Show or hide hidden files"),
        subtitle: n_("Files and file dialogs follow it right away."),
        keywords: n_("trash, eject, disk, USB, hidden files, dotfiles"),
    },
    SearchEntry {
        page: "quick_toggles",
        row: "quick-toggles-eject-excluded",
        title: n_("Excluded Drives"),
        subtitle: n_("Drives on this list are never ejected by Eject All."),
        keywords: n_("trash, eject, disk, USB, hidden files, dotfiles"),
    },
    // Scratchpad
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: n_("notes, notepad, memo, markdown, text"),
    },
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-open",
        title: n_("Open scratchpad"),
        subtitle: n_(
            "Floating pads for short-lived notes.",
        ),
        keywords: n_("notes, notepad, memo, markdown, text"),
    },
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-shortcut-enabled",
        title: n_("Scratchpad shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-shortcut",
        title: n_("Shortcut"),
        subtitle: "",
        keywords: n_("keyboard, hotkey"),
    },
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-retention",
        title: n_("Clear on its own"),
        subtitle: n_(
            "Empties a pad's text, not the pad, when it opens.",
        ),
        keywords: n_("notes, notepad, memo, markdown, text"),
    },
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-close-outside",
        title: n_("Close when I click outside"),
        subtitle: n_(
            "The pin button changes this until the scratchpad closes.",
        ),
        keywords: n_("notes, notepad, memo, markdown, text"),
    },
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-opacity",
        title: n_("Background"),
        subtitle: "",
        keywords: n_("notes, notepad, memo, markdown, text"),
    },
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-text-size",
        title: n_("Text size"),
        subtitle: "",
        keywords: n_("notes, notepad, memo, markdown, text"),
    },
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-show-in-panel",
        title: n_("Show in panel"),
        subtitle: "",
        keywords: n_("notes, notepad, memo, markdown, text"),
    },
    SearchEntry {
        page: "scratchpad",
        row: "scratchpad-storage",
        title: n_("Storage location"),
        subtitle: n_(
            "Not encrypted; only your account can read it. Not included in settings export.",
        ),
        keywords: n_("notes, notepad, memo, markdown, text"),
    },
    // Port Manager
    SearchEntry {
        page: "port_manager",
        row: "port-manager-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: n_("port, listening, socket, network, server, localhost"),
    },
    SearchEntry {
        page: "port_manager",
        row: "port-manager-list",
        title: n_("Listening ports"),
        subtitle: "",
        keywords: n_("port, listening, socket, network, server, localhost"),
    },
    SearchEntry {
        page: "port_manager",
        row: "port-manager-show-udp",
        title: n_("Show UDP sockets"),
        subtitle: "",
        keywords: n_("port, listening, socket, network, server, localhost"),
    },
    SearchEntry {
        page: "port_manager",
        row: "port-manager-show-in-panel",
        title: n_("Show in panel"),
        subtitle: "",
        keywords: n_("port, listening, socket, network, server, localhost"),
    },
    SearchEntry {
        page: "port_manager",
        row: "port-manager-others-note",
        title: n_("Other users' ports"),
        subtitle: n_(
            "Other users' and the system's ports are shown read-only. A port that belongs to a systemd service can be stopped.",
        ),
        keywords: n_("port, listening, socket, network, server, localhost"),
    },
    // Kill Process
    SearchEntry {
        page: "kill_process",
        row: "kill-process-enabled",
        title: n_("Enabled"),
        subtitle: "",
        keywords: n_("process, kill, task manager, force quit, pid, cpu"),
    },
    SearchEntry {
        page: "kill_process",
        row: "kill-process-list",
        title: n_("Processes"),
        subtitle: "",
        keywords: n_("process, kill, task manager, force quit, pid, cpu"),
    },
    SearchEntry {
        page: "kill_process",
        row: "kill-process-group",
        title: n_("Group related processes"),
        subtitle: "",
        keywords: n_("process, kill, task manager, force quit, pid, cpu"),
    },
    SearchEntry {
        page: "kill_process",
        row: "kill-process-only-mine",
        title: n_("Only my processes"),
        subtitle: "",
        keywords: n_("process, kill, task manager, force quit, pid, cpu"),
    },
    SearchEntry {
        page: "kill_process",
        row: "kill-process-unresponsive-note",
        title: n_("Frozen windows"),
        subtitle: n_("For a window that stops responding, GNOME itself offers to “Force Quit” it."),
        keywords: n_("process, kill, task manager, force quit, pid, cpu"),
    },
    SearchEntry {
        page: "kill_process",
        row: "kill-process-others-note",
        title: n_("Other users' processes"),
        subtitle: n_(
            "Other users' and the system's processes are shown read-only. System services can be stopped through systemd's own authorization prompt; use System Monitor for the others.",
        ),
        keywords: n_("process, kill, task manager, force quit, pid, cpu"),
    },
];

/// Something search can find: a page (`row` is `None`) or a row on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub page: String,
    pub row: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub keywords: Vec<String>,
}

/// Results for one page: the page itself, then its matching rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// Index of the page item.
    pub page: usize,
    /// Indices of the matching row items, best first.
    pub children: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    pub groups: Vec<Group>,
    /// The best match, selected when the query changes.
    pub best: Option<usize>,
}

/// 0 equal, 1 prefix, 2 at a word start, 3 anywhere; `None`: not found.
fn quality(field: &str, query: &str) -> Option<u32> {
    if field == query {
        return Some(0);
    }
    if field.starts_with(query) {
        return Some(1);
    }
    let mut found = None;
    for (i, _) in field.char_indices() {
        if !field[i..].starts_with(query) {
            continue;
        }
        let word_start = field[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        if word_start {
            return Some(2);
        }
        found = Some(3);
    }
    found
}

/// Rank of `item` for an already folded, non-empty query: lower is better,
/// `None` when it does not match. Title matches (0–3) beat keyword matches
/// (4–6), which beat subtitle matches (7–9): Vorssaint searches titles and
/// keywords only, and descriptions here come last so they only add results
/// (a feature found by what it does). A query whose words only match apart,
/// in any field, ranks last (10).
pub fn rank(item: &Item, query: &str) -> Option<u32> {
    let title = fold(&item.title);
    let subtitle = fold(&item.subtitle);
    let keywords: Vec<String> = item.keywords.iter().map(|k| fold(k)).collect();
    if let Some(q) = quality(&title, query) {
        return Some(q);
    }
    // Below the title an exact match counts as a prefix match.
    if let Some(q) = keywords.iter().filter_map(|k| quality(k, query)).min() {
        return Some(3 + q.max(1));
    }
    if let Some(q) = quality(&subtitle, query) {
        return Some(6 + q.max(1));
    }
    let fields = || std::iter::once(&title).chain([&subtitle]).chain(&keywords);
    let words: Vec<&str> = query.split(' ').collect();
    (words.len() > 1 && words.iter().all(|w| fields().any(|f| f.contains(w)))).then_some(10)
}

/// Matching items grouped by page, groups in order of their best match.
/// Rows whose title repeats one already in the group are left out.
pub fn search(items: &[Item], query: &str) -> Results {
    let query = fold(query);
    if query.is_empty() {
        return Results::default();
    }
    let mut ranked: Vec<(u32, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| rank(item, &query).map(|r| (r, i)))
        .collect();
    ranked.sort_by_key(|&(r, _)| r);

    let mut results = Results::default();
    for (_, i) in ranked {
        let item = &items[i];
        let Some(page) = items
            .iter()
            .position(|p| p.row.is_none() && p.page == item.page)
        else {
            continue;
        };
        let group = match results.groups.iter().position(|g| g.page == page) {
            Some(g) => g,
            None => {
                results.groups.push(Group {
                    page,
                    children: Vec::new(),
                });
                results.groups.len() - 1
            }
        };
        if item.row.is_some() {
            let title = fold(&item.title);
            let children = &mut results.groups[group].children;
            if children.iter().any(|&c| fold(&items[c].title) == title) {
                continue;
            }
            children.push(i);
        }
        results.best.get_or_insert(i);
    }
    results
}

/// How a key moves the selected result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Up/Down: one row, wrapping around the ends.
    Step(i32),
    /// Page Up/Page Down: this many rows, stopping at the ends.
    Page(i32),
}

/// The row to select among `count` results after `step`, from `current`
/// (none selected: Down starts at the top, Up at the bottom).
pub fn moved(count: usize, current: Option<usize>, step: Move) -> Option<usize> {
    let count = i64::try_from(count).ok().filter(|&c| c > 0)?;
    let next = match (current, step) {
        (Some(i), Move::Step(n)) => (i as i64 + i64::from(n)).rem_euclid(count),
        (Some(i), Move::Page(n)) => (i as i64 + i64::from(n)).clamp(0, count - 1),
        (None, Move::Step(n) | Move::Page(n)) if n > 0 => 0,
        (None, _) => count - 1,
    };
    usize::try_from(next).ok()
}

/// The row to select after the results were rebuilt: with `keep`, the one
/// that was selected if it is still there; otherwise the best match.
pub fn reselect<T: PartialEq>(
    targets: &[T],
    previous: Option<&T>,
    best: Option<&T>,
    keep: bool,
) -> Option<usize> {
    let find = |wanted: Option<&T>| wanted.and_then(|w| targets.iter().position(|t| t == w));
    keep.then(|| find(previous))
        .flatten()
        .or_else(|| find(best))
}

/// Every item search can find right now: the sidebar pages, catalog
/// features without a page of their own (they live on the hub, in rows
/// named `feature:<id>`) and the rows of `ENTRIES` whose page is in the
/// sidebar. Texts are translated.
pub fn items(catalog: Option<&Catalog>) -> Vec<Item> {
    let pages = sidebar_entries(catalog);
    let shown = |page: &str| pages.iter().any(|(id, _)| id == page);
    let feature = |id: &str| catalog.and_then(|c| c.features.iter().find(|f| f.id == id));
    let mut out: Vec<Item> = pages
        .iter()
        .map(|(id, title)| Item {
            page: id.clone(),
            row: None,
            title: title.clone(),
            subtitle: feature(id)
                .map(|f| f.description.clone())
                .unwrap_or_default(),
            keywords: Vec::new(),
        })
        .collect();
    for f in catalog.iter().flat_map(|c| &c.features) {
        if client::is_monitor(&f.id) && f.installed && f.implemented {
            // Found on the shared page, at the feature's own row.
            out.push(Item {
                page: client::MONITOR_PAGE.into(),
                row: Some(crate::monitor::feature_row(&f.id)),
                title: f.name.clone(),
                subtitle: f.description.clone(),
                keywords: Vec::new(),
            });
        } else if !shown(&f.id) {
            out.push(Item {
                page: "hub".into(),
                row: Some(format!("feature:{}", f.id)),
                title: f.name.clone(),
                subtitle: f.description.clone(),
                keywords: Vec::new(),
            });
        }
    }
    out.extend(ENTRIES.iter().filter(|e| shown(e.page)).map(entry_item));
    out
}

/// `gettext("")` would return the catalog header, so "" stays "".
fn translate(msgid: &str) -> String {
    if msgid.is_empty() {
        String::new()
    } else {
        gettext(msgid)
    }
}

fn entry_item(entry: &SearchEntry) -> Item {
    Item {
        page: entry.page.to_string(),
        row: Some(entry.row.to_string()),
        title: translate(entry.title),
        subtitle: translate(entry.subtitle),
        keywords: translate(entry.keywords)
            .split(',')
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use ubikit_core::runtime::Runtime;
    use ubikit_core::settings::MemoryBackend;

    fn item(page: &str, row: Option<&str>, title: &str, subtitle: &str, kw: &[&str]) -> Item {
        Item {
            page: page.into(),
            row: row.map(Into::into),
            title: title.into(),
            subtitle: subtitle.into(),
            keywords: kw.iter().map(|k| k.to_string()).collect(),
        }
    }

    #[test]
    fn ranks_title_before_keywords_before_subtitle() {
        let q = fold("sleep");
        let title = item("p", Some("a"), "Sleep", "", &[]);
        let sub = item("p", Some("b"), "Other", "Sleep timer", &[]);
        let kw = item("p", Some("c"), "Other", "", &["sleep"]);
        let none = item("p", Some("d"), "Other", "Nothing", &["else"]);
        let (t, s, k) = (rank(&title, &q), rank(&sub, &q), rank(&kw, &q));
        assert!(t.unwrap() < k.unwrap() && k.unwrap() < s.unwrap());
        assert_eq!(rank(&none, &q), None);
    }

    #[test]
    fn ranks_exact_then_prefix_then_word_start_then_substring() {
        let q = fold("mute");
        let ranks: Vec<_> = ["Mute", "Mute Microphone", "Global Mute", "Unmuted"]
            .iter()
            .map(|t| rank(&item("p", None, t, "", &[]), &q).unwrap())
            .collect();
        assert!(ranks.windows(2).all(|w| w[0] < w[1]), "{ranks:?}");
    }

    #[test]
    fn matches_case_and_accent_insensitively() {
        let it = item("p", None, "Mikrofonu Sessize Al", "Kısayol", &["gürültü"]);
        assert!(rank(&it, &fold("SESSİZ")).is_some());
        assert!(rank(&it, &fold("kisayol")).is_some());
        assert!(rank(&it, &fold("GURULTU")).is_some());
    }

    #[test]
    fn multi_word_queries_match_words_anywhere_but_rank_last() {
        let it = item("p", None, "Global shortcut", "Mute Microphone", &[]);
        let contiguous = rank(&it, &fold("global short")).unwrap();
        let scattered = rank(&it, &fold("mic short")).unwrap();
        assert!(contiguous < scattered);
        assert_eq!(rank(&it, &fold("mic volume")), None);
    }

    #[test]
    fn groups_rows_under_their_page_in_order_of_best_match() {
        let items = vec![
            item("hub", None, "Features", "", &[]),
            item("keep_awake", None, "Keep Awake", "", &[]),
            item(
                "keep_awake",
                Some("ka-sleep"),
                "Prevent Suspend",
                "",
                &["sleep"],
            ),
            item("mixer", None, "Volume Mixer", "", &[]),
            item("mixer", Some("mx-sleep"), "Sleep Volume", "", &[]),
            item("hub", Some("feature:sleep_timer"), "Sleep Timer", "", &[]),
        ];
        let results = search(&items, "sleep");
        // Title prefix matches (mixer row, hub feature) beat the keyword one.
        assert_eq!(
            results.groups,
            vec![
                Group {
                    page: 3,
                    children: vec![4]
                },
                Group {
                    page: 0,
                    children: vec![5]
                },
                Group {
                    page: 1,
                    children: vec![2]
                },
            ]
        );
        assert_eq!(results.best, Some(4));
    }

    #[test]
    fn a_matching_page_shows_without_rows_and_can_be_best() {
        let items = vec![
            item("mixer", None, "Volume Mixer", "", &[]),
            item("mixer", Some("mx-x"), "Hide inactive apps", "", &[]),
        ];
        let results = search(&items, "  MIXER ");
        assert_eq!(
            results.groups,
            vec![Group {
                page: 0,
                children: vec![]
            }]
        );
        assert_eq!(results.best, Some(0));
    }

    #[test]
    fn duplicate_titles_in_a_group_show_once() {
        let items = vec![
            item("mixer", None, "Volume Mixer", "", &[]),
            item("mixer", Some("a"), "Output", "", &[]),
            item("mixer", Some("b"), "output", "", &[]),
        ];
        assert_eq!(search(&items, "out").groups[0].children, vec![1]);
    }

    #[test]
    fn blank_or_unmatched_queries_find_nothing() {
        let items = vec![item("general", None, "General", "", &[])];
        assert_eq!(search(&items, "   "), Results::default());
        assert_eq!(search(&items, "zzz"), Results::default());
    }

    fn page_source(page: &str) -> String {
        match page {
            "hub" => include_str!("hub.rs").to_string(),
            "general" => include_str!("general.rs").to_string(),
            "keep_awake" => include_str!("keep_awake.rs").to_string(),
            "sound_output_switcher" => include_str!("output_switcher.rs").to_string(),
            "audio_priority" => include_str!("audio_priority.rs").to_string(),
            "mic_mute" => include_str!("mic_mute.rs").to_string(),
            "url_cleaner" => include_str!("url_cleaner.rs").to_string(),
            "clipboard_history" => include_str!("clipboard_history.rs").to_string(),
            "paste_plain" => include_str!("paste_plain.rs").to_string(),
            "nautilus_cut_paste" => include_str!("nautilus_cut_paste.rs").to_string(),
            "package_installer" => include_str!("package_installer.rs").to_string(),
            "shelf" => include_str!("shelf.rs").to_string(),
            "cleaning_mode" => include_str!("cleaning_mode.rs").to_string(),
            "quick_launcher" => include_str!("quick_launcher.rs").to_string(),
            "port_manager" => include_str!("port_manager.rs").to_string(),
            "kill_process" => include_str!("kill_process.rs").to_string(),
            "quick_toggles" => include_str!("quick_toggles.rs").to_string(),
            "scratchpad" => include_str!("scratchpad.rs").to_string(),
            "mixer" => include_str!("mixer.rs").to_string(),
            "monitor" => [
                include_str!("monitor/mod.rs"),
                include_str!("monitor/topbar.rs"),
                include_str!("monitor/panel_layout.rs"),
                include_str!("monitor/readings.rs"),
                include_str!("monitor/alerts.rs"),
                include_str!("monitor/features.rs"),
                include_str!("monitor/access.rs"),
                include_str!("monitor/helper_install.rs"),
            ]
            .concat(),
            other => panic!("no source registered for page {other}"),
        }
    }

    /// The literals a source passes to `gettext(…)`, whitespace allowed.
    fn gettext_literals(source: &str) -> HashSet<String> {
        // Spelled apart so po/check-extraction.sh does not take it for a msgid.
        const CALL: &str = concat!("gettext", "(");
        source
            .split(CALL)
            .skip(1)
            .filter_map(|rest| {
                let rest = rest.trim_start().strip_prefix('"')?;
                Some(rest[..rest.find('"')?].to_string())
            })
            .collect()
    }

    #[test]
    fn every_entry_names_a_real_page_and_a_unique_row() {
        let mut rows = HashSet::new();
        for entry in ENTRIES {
            assert!(
                matches!(entry.page, "hub" | "general") || crate::client::has_page(entry.page),
                "unknown page {}",
                entry.page
            );
            assert!(rows.insert(entry.row), "duplicate row id {}", entry.row);
            assert!(
                !entry.row.is_empty()
                    && entry
                        .row
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "row id {} is not kebab-case",
                entry.row
            );
            assert!(!entry.title.is_empty());
        }
    }

    #[test]
    fn every_entry_matches_its_page_source() {
        for entry in ENTRIES {
            let source = &page_source(entry.page);
            assert!(
                named_widgets(source).contains(entry.row),
                "{} does not name a widget {} with .name(\"…\"), set_widget_name(\"…\") or a row-name arm",
                entry.page, entry.row
            );
            let texts = gettext_literals(source);
            for msgid in [entry.title, entry.subtitle] {
                assert!(
                    msgid.is_empty() || texts.contains(msgid),
                    "{}: {msgid:?} is not a msgid of the page",
                    entry.row
                );
            }
        }
    }

    /// The literal widget names a source gives with `.name("…")`,
    /// `set_widget_name("…")` or a row-name match arm (`=> "…"`).
    fn named_widgets(source: &str) -> HashSet<String> {
        [".name(", "set_widget_name(", "=> "]
            .iter()
            .flat_map(|call| source.split(call).skip(1))
            .filter_map(|rest| {
                let rest = rest.trim_start().strip_prefix('"')?;
                Some(rest[..rest.find('"')?].to_string())
            })
            .collect()
    }

    #[test]
    fn every_named_row_of_a_settings_page_has_an_entry() {
        let pages: Vec<&str> = ENTRIES.iter().fold(Vec::new(), |mut v, e| {
            if !v.contains(&e.page) {
                v.push(e.page);
            }
            v
        });
        for page in pages {
            let entries: Vec<&SearchEntry> = ENTRIES.iter().filter(|e| e.page == page).collect();
            // Names in the page's own row id scheme ("monitor-…"); match
            // arms also return icon names and setting values.
            let prefixes: HashSet<String> = entries
                .iter()
                .filter_map(|e| e.row.split('-').next())
                .map(|p| format!("{p}-"))
                .collect();
            for name in named_widgets(&page_source(page)) {
                let row_like = name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
                if !row_like || !prefixes.iter().any(|p| name.starts_with(p.as_str())) {
                    continue;
                }
                assert!(
                    entries.iter().any(|e| e.row == name),
                    "{page}: the row {name} has no search entry"
                );
            }
        }
    }

    #[test]
    fn every_feature_page_has_entries() {
        let mut pages = vec!["general", "hub"];
        for id in ubikit_core::catalog::CATALOG
            .iter()
            .map(|e| e.id)
            .filter(|id| crate::client::has_page(id))
        {
            // The seven monitors share one page.
            let page = crate::client::page_of(id);
            if !pages.contains(&page) {
                pages.push(page);
            }
        }
        assert!(pages.contains(&"monitor"));
        for page in pages {
            assert!(
                ENTRIES.iter().any(|e| e.page == page),
                "page {page} has no search entries"
            );
        }
    }

    fn catalog(installed: &[&str]) -> Catalog {
        let mut v = Runtime::new(MemoryBackend::with_defaults(), Vec::new())
            .catalog_json(&|s: &str| s.to_string());
        for f in v["features"].as_array_mut().unwrap() {
            if installed.contains(&f["id"].as_str().unwrap()) {
                f["installed"] = true.into();
                f["implemented"] = true.into();
            }
        }
        Catalog::parse(&v.to_string()).unwrap()
    }

    #[test]
    fn items_cover_pages_hub_features_and_rows_of_shown_pages() {
        let catalog = catalog(&["keep_awake"]);
        let items = items(Some(&catalog));
        let pages: Vec<_> = items
            .iter()
            .filter(|i| i.row.is_none())
            .map(|i| i.page.as_str())
            .collect();
        assert_eq!(pages, ["hub", "general", "keep_awake"]);
        // An installed feature with a page is found as that page...
        assert!(!items
            .iter()
            .any(|i| i.row.as_deref() == Some("feature:keep_awake")));
        // ...the others as their row on the hub.
        let mixer = items
            .iter()
            .find(|i| i.row.as_deref() == Some("feature:mixer"))
            .unwrap();
        assert_eq!(mixer.page, "hub");
        assert_eq!(mixer.title, "Volume Mixer");
        assert!(!mixer.subtitle.is_empty());
        // Rows of pages that are not in the sidebar are left out.
        assert!(items
            .iter()
            .any(|i| i.page == "keep_awake" && i.row.is_some()));
        assert!(!items.iter().any(|i| i.page == "mixer"));
        // Without a catalog: only the always-present pages and their rows.
        assert!(super::items(None)
            .iter()
            .all(|i| i.page == "hub" || i.page == "general"));
        for hidden in [
            "window_layout",
            "super_key",
            "wallpaper",
            "nautilus_rename",
            "extra_brightness",
        ] {
            let row = format!("feature:{hidden}");
            assert!(
                !items.iter().any(|i| i.row.as_deref() == Some(row.as_str())),
                "{hidden}"
            );
        }
    }

    #[test]
    fn installed_monitors_are_found_on_their_shared_page() {
        let items = items(Some(&catalog(&["monitor_cpu"])));
        assert!(items.iter().any(|i| i.page == "monitor" && i.row.is_none()));
        let cpu = items
            .iter()
            .find(|i| i.row.as_deref() == Some("monitor-feature-cpu"))
            .unwrap();
        assert_eq!(cpu.page, "monitor");
        assert!(items
            .iter()
            .any(|i| i.row.as_deref() == Some("feature:monitor_gpu") && i.page == "hub"));
    }

    #[test]
    fn up_and_down_wrap_page_keys_stop_at_the_ends() {
        assert_eq!(moved(3, Some(0), Move::Step(1)), Some(1));
        assert_eq!(moved(3, Some(2), Move::Step(1)), Some(0));
        assert_eq!(moved(3, Some(0), Move::Step(-1)), Some(2));
        assert_eq!(moved(3, None, Move::Step(1)), Some(0));
        assert_eq!(moved(3, None, Move::Step(-1)), Some(2));
        assert_eq!(moved(10, Some(2), Move::Page(5)), Some(7));
        assert_eq!(moved(10, Some(7), Move::Page(5)), Some(9));
        assert_eq!(moved(10, Some(3), Move::Page(-5)), Some(0));
        assert_eq!(moved(10, None, Move::Page(-5)), Some(9));
        assert_eq!(moved(0, Some(0), Move::Step(1)), None);
    }

    #[test]
    fn rebuilt_results_keep_the_selection_or_take_the_best() {
        let targets = ["a", "b", "c"];
        assert_eq!(reselect(&targets, Some(&"c"), Some(&"a"), true), Some(2));
        assert_eq!(reselect(&targets, Some(&"c"), Some(&"a"), false), Some(0));
        // The selected one is gone: the best match again.
        assert_eq!(reselect(&targets, Some(&"x"), Some(&"b"), true), Some(1));
        assert_eq!(reselect(&targets, None, Some(&"b"), true), Some(1));
        assert_eq!(reselect::<&str>(&[], Some(&"a"), Some(&"a"), true), None);
    }

    #[test]
    fn keywords_split_on_commas() {
        let entry = SearchEntry {
            page: "general",
            row: "x",
            title: "T",
            subtitle: "",
            keywords: "backup, restore ,, json",
        };
        assert_eq!(entry_item(&entry).keywords, ["backup", "restore", "json"]);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The feature catalog: every feature the Features hub knows about. IDs are
//! persisted in settings, so entries can be added but never renamed.

use serde::Serialize;

/// Root GSettings schema id.
pub const ROOT_SCHEMA: &str = "io.github.furkan.Ubikit";

/// Marks a static string for translation without translating it.
/// xgettext extracts it with `--keyword=n_`; callers translate at runtime.
pub const fn n_(s: &'static str) -> &'static str {
    s
}

/// Hub sections, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    WindowsDock,
    MouseKeyboard,
    ClipboardFiles,
    Sound,
    EnergyDisplay,
    Tools,
    DynamicIsland,
    Monitor,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::WindowsDock,
        Group::MouseKeyboard,
        Group::ClipboardFiles,
        Group::Sound,
        Group::EnergyDisplay,
        Group::Tools,
        Group::DynamicIsland,
        Group::Monitor,
    ];

    /// Untranslated display name.
    pub fn name(self) -> &'static str {
        match self {
            Group::WindowsDock => n_("Windows and Dock"),
            Group::MouseKeyboard => n_("Keyboard and Mouse"),
            Group::ClipboardFiles => n_("Clipboard and Files"),
            Group::Sound => n_("Sound"),
            Group::EnergyDisplay => n_("Energy and Display"),
            Group::Tools => n_("Tools"),
            Group::DynamicIsland => n_("Dynamic Island"),
            Group::Monitor => n_("System Monitor"),
        }
    }
}

/// Where a feature's code runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Shell,
    Daemon,
    Both,
}

/// What a feature keeps alive while it is on. Static and honest, not measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Energy {
    Idle,
    Polling,
    Input,
    Pointer,
    Capture,
}

/// Linux permissions a feature needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    InputGroup,
    Uinput,
    I2c,
    Polkit,
    PortalScreencast,
    Camera,
}

/// How much of the macOS feature Ubuntu can offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    Full,
    Partial,
    None,
}

/// Top bar panel tab that shows the feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelTab {
    Mixer,
    System,
    Controls,
    Tools,
}

/// Roadmap phases the user decided not to build (Phase 5 spec §2, Phase 6 spec §2).
pub const DROPPED_PHASES: &[u8] = &[3, 4, 10];
/// Single features dropped from a phase that is still built (Phase 6 spec §2).
pub const DROPPED_IDS: &[&str] = &["radial_menu", "command_bar", "wallpaper"];

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub id: &'static str,
    pub group: Group,
    pub side: Side,
    pub energy: Energy,
    pub permissions: &'static [Permission],
    pub support: Support,
    pub phase: u8,
    pub implemented: bool,
    pub panel_tab: Option<PanelTab>,
    pub name: &'static str,
    pub description: &'static str,
}

impl Entry {
    const fn done(self) -> Entry {
        Entry {
            implemented: true,
            ..self
        }
    }

    /// Still on the roadmap: neither its phase nor the feature itself was dropped.
    pub fn planned(&self) -> bool {
        !DROPPED_PHASES.contains(&self.phase) && !DROPPED_IDS.contains(&self.id)
    }

    /// Shown to the user anywhere: planned and supported on Ubuntu.
    pub fn visible(&self) -> bool {
        self.planned() && self.support != Support::None
    }
}

/// The entries every user-facing surface lists, in catalog order.
pub fn visible() -> impl Iterator<Item = &'static Entry> {
    CATALOG.iter().filter(|e| e.visible())
}

#[allow(clippy::too_many_arguments)]
const fn f(
    id: &'static str,
    group: Group,
    side: Side,
    energy: Energy,
    permissions: &'static [Permission],
    support: Support,
    phase: u8,
    panel_tab: Option<PanelTab>,
    name: &'static str,
    description: &'static str,
) -> Entry {
    Entry {
        id,
        group,
        side,
        energy,
        permissions,
        support,
        phase,
        implemented: false,
        panel_tab,
        name,
        description,
    }
}

const WD: Group = Group::WindowsDock;
const MK: Group = Group::MouseKeyboard;
const CF: Group = Group::ClipboardFiles;
const SO: Group = Group::Sound;
const ED: Group = Group::EnergyDisplay;
const TO: Group = Group::Tools;
const DI: Group = Group::DynamicIsland;
const MO: Group = Group::Monitor;

const SHELL: Side = Side::Shell;
const DAEMON: Side = Side::Daemon;
const BOTH: Side = Side::Both;

const IDLE: Energy = Energy::Idle;
const POLLING: Energy = Energy::Polling;
const INPUT: Energy = Energy::Input;
const POINTER: Energy = Energy::Pointer;
const CAPTURE: Energy = Energy::Capture;

const FULL: Support = Support::Full;
const PARTIAL: Support = Support::Partial;
const NO_SUPPORT: Support = Support::None;

const NO_PERM: &[Permission] = &[];
const EVDEV: &[Permission] = &[Permission::InputGroup, Permission::Uinput];
const POLKIT: &[Permission] = &[Permission::Polkit];
const I2C: &[Permission] = &[Permission::I2c];
const SCREENCAST: &[Permission] = &[Permission::PortalScreencast];
const CAMERA: &[Permission] = &[Permission::Camera];

const T_MIXER: Option<PanelTab> = Some(PanelTab::Mixer);
const T_SYSTEM: Option<PanelTab> = Some(PanelTab::System);
const T_CONTROLS: Option<PanelTab> = Some(PanelTab::Controls);
const T_TOOLS: Option<PanelTab> = Some(PanelTab::Tools);
const T_NONE: Option<PanelTab> = None;

pub static CATALOG: &[Entry] = &[
    // Windows and Dock
    f(
        "switcher",
        WD,
        SHELL,
        IDLE,
        NO_PERM,
        FULL,
        3,
        T_CONTROLS,
        n_("App Switcher"),
        n_("Switch between apps and windows with live previews and search."),
    ),
    f(
        "dock_preview",
        WD,
        SHELL,
        POINTER,
        NO_PERM,
        PARTIAL,
        3,
        T_CONTROLS,
        n_("Dock Preview"),
        n_("Hover over Ubuntu Dock icons to preview and manage windows."),
    ),
    f(
        "dock_click",
        WD,
        SHELL,
        IDLE,
        NO_PERM,
        PARTIAL,
        3,
        T_CONTROLS,
        n_("Dock Clicks"),
        n_("Click an active app's Dock icon to minimize, hide or cycle its windows."),
    ),
    f(
        "window_maximizer",
        WD,
        SHELL,
        IDLE,
        NO_PERM,
        NO_SUPPORT,
        3,
        T_NONE,
        n_("Maximize Windows"),
        n_("GNOME already maximizes without creating a new workspace."),
    ),
    f(
        "window_layout",
        WD,
        SHELL,
        POINTER,
        NO_PERM,
        FULL,
        3,
        T_CONTROLS,
        n_("Window Layout"),
        n_("Snap windows into layouts, move them between displays and restore earlier positions."),
    ),
    f(
        "auto_quit",
        WD,
        SHELL,
        IDLE,
        NO_PERM,
        FULL,
        3,
        T_NONE,
        n_("Quit on Close"),
        n_("Quit selected apps when their last window closes."),
    ),
    f(
        "spaces_order",
        WD,
        SHELL,
        IDLE,
        NO_PERM,
        NO_SUPPORT,
        3,
        T_NONE,
        n_("Fixed Workspace Order"),
        n_("GNOME workspaces already keep a fixed order."),
    ),
    // Keyboard and Mouse
    f(
        "scroll_inverter",
        MK,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        4,
        T_NONE,
        n_("Scroll Direction"),
        n_("Invert mouse scrolling independently of the touchpad."),
    ),
    f(
        "scroll_horizontal",
        MK,
        DAEMON,
        INPUT,
        EVDEV,
        FULL,
        4,
        T_NONE,
        n_("Sideways Scrolling"),
        n_("Turn vertical wheel movement into horizontal scrolling while holding a key."),
    ),
    f(
        "focus_follows_mouse",
        MK,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        4,
        T_NONE,
        n_("Focus Follows Mouse"),
        n_("Focus the window under the pointer after a short pause."),
    ),
    f(
        "smooth_scroll",
        MK,
        DAEMON,
        INPUT,
        EVDEV,
        PARTIAL,
        4,
        T_NONE,
        n_("Smooth Scrolling"),
        n_("Give the mouse wheel a fluid glide with adjustable speed."),
    ),
    f(
        "linear_scroll",
        MK,
        DAEMON,
        INPUT,
        EVDEV,
        PARTIAL,
        4,
        T_NONE,
        n_("Linear Scrolling"),
        n_("Scroll the same distance for every wheel notch."),
    ),
    f(
        "mouse_acceleration",
        MK,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        4,
        T_NONE,
        n_("Pointer Acceleration"),
        n_("Turn off mouse acceleration and restore it when disabled."),
    ),
    f(
        "mouse_navigation",
        MK,
        DAEMON,
        INPUT,
        EVDEV,
        FULL,
        4,
        T_NONE,
        n_("Side Buttons"),
        n_("Use mouse Back and Forward buttons in more apps."),
    ),
    f(
        "mouse_button_shortcuts",
        MK,
        DAEMON,
        INPUT,
        EVDEV,
        FULL,
        4,
        T_NONE,
        n_("Mouse Button Shortcuts"),
        n_("Assign keys and gestures to extra mouse buttons."),
    ),
    f(
        "middle_click",
        MK,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        4,
        T_NONE,
        n_("Middle Click"),
        n_("Turn a three-finger touchpad tap into a middle click."),
    ),
    f(
        "mouse_click_debounce",
        MK,
        DAEMON,
        INPUT,
        EVDEV,
        FULL,
        4,
        T_NONE,
        n_("Extra Click Filter"),
        n_("Ignore accidental double clicks from a worn mouse button."),
    ),
    f(
        "keyboard_debounce",
        MK,
        DAEMON,
        INPUT,
        EVDEV,
        FULL,
        4,
        T_NONE,
        n_("Key Debounce"),
        n_("Filter repeated letters caused by a worn keyboard."),
    ),
    f(
        "text_snippets",
        MK,
        BOTH,
        INPUT,
        EVDEV,
        PARTIAL,
        4,
        T_TOOLS,
        n_("Text Snippets"),
        n_("Expand short triggers into text or insert snippets from a menu."),
    ),
    f(
        "super_key",
        MK,
        DAEMON,
        INPUT,
        EVDEV,
        FULL,
        4,
        T_NONE,
        n_("Super Key"),
        n_("Use Caps Lock or a right-side modifier as a shortcut key."),
    ),
    f(
        "quit_window_protection",
        MK,
        SHELL,
        IDLE,
        NO_PERM,
        PARTIAL,
        3,
        T_NONE,
        n_("Quit and Close Protection"),
        n_("Prevent accidental Ctrl+Q or Ctrl+W with a hold or double press."),
    ),
    // Clipboard and Files
    f(
        "clipboard_history",
        CF,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        5,
        T_TOOLS,
        n_("Clipboard History"),
        n_("Keep a local history of what you copy."),
    )
    .done(),
    f(
        "paste_plain",
        CF,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        5,
        T_NONE,
        n_("Paste as Plain Text"),
        n_("Paste text without formatting."),
    )
    .done(),
    f(
        "nautilus_cut_paste",
        CF,
        DAEMON,
        IDLE,
        NO_PERM,
        PARTIAL,
        5,
        T_NONE,
        n_("Files Shortcuts"),
        n_("Paste copied images as PNG files in Files."),
    )
    .done(),
    f(
        "nautilus_rename",
        CF,
        DAEMON,
        IDLE,
        NO_PERM,
        NO_SUPPORT,
        5,
        T_NONE,
        n_("Rename with F2"),
        n_("Files already renames with F2."),
    ),
    f(
        "shelf",
        CF,
        BOTH,
        POINTER,
        NO_PERM,
        FULL,
        5,
        T_TOOLS,
        n_("Shelf"),
        n_("Drop files on the top bar to hold them."),
    )
    .done(),
    f(
        "url_cleaner",
        CF,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        5,
        T_TOOLS,
        n_("Clean URL"),
        n_("Copied links lose their tracking junk."),
    )
    .done(),
    f(
        "package_installer",
        CF,
        DAEMON,
        IDLE,
        POLKIT,
        PARTIAL,
        5,
        T_NONE,
        n_("Package Installer"),
        n_("Install downloaded .deb and AppImage files with one click."),
    )
    .done(),
    // Sound
    f(
        "mixer",
        SO,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        1,
        T_MIXER,
        n_("Volume Mixer"),
        n_("Per-app volume, pinning and custom order."),
    )
    .done(),
    f(
        "sound_output_switcher",
        SO,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        1,
        T_MIXER,
        n_("Output Switcher"),
        n_("Cycle sound outputs with a shortcut."),
    )
    .done(),
    f(
        "audio_priority",
        SO,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        1,
        T_MIXER,
        n_("Audio Device Priority"),
        n_("Automatically use your preferred audio devices."),
    )
    .done(),
    f(
        "mic_mute",
        SO,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        1,
        T_CONTROLS,
        n_("Mute Microphone"),
        n_("Mute the microphone from anywhere."),
    )
    .done(),
    f(
        "music_block",
        SO,
        DAEMON,
        IDLE,
        NO_PERM,
        NO_SUPPORT,
        1,
        T_NONE,
        n_("Music App Blocker"),
        n_("Specific to Apple Music on macOS."),
    ),
    // Energy and Display
    f(
        "keep_awake",
        ED,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        0,
        T_CONTROLS,
        n_("Keep Awake"),
        n_("Keep the computer awake on a timer or until you turn it off."),
    )
    .done(),
    f(
        "brightness",
        ED,
        DAEMON,
        IDLE,
        I2C,
        FULL,
        9,
        T_CONTROLS,
        n_("Displays"),
        n_("Control brightness per display, including external monitors over DDC."),
    ),
    f(
        "extra_brightness",
        ED,
        DAEMON,
        IDLE,
        NO_PERM,
        NO_SUPPORT,
        9,
        T_NONE,
        n_("Extra Brightness"),
        n_("Requires a MacBook Pro XDR display."),
    ),
    f(
        "bluetooth_sleep",
        ED,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        9,
        T_NONE,
        n_("Bluetooth on Sleep"),
        n_("Turn Bluetooth off during sleep and restore it on wake."),
    ),
    // Tools
    f(
        "quick_launcher",
        TO,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        6,
        T_TOOLS,
        n_("Quick Panel"),
        n_("A floating panel with your favorite tools, summoned by a shortcut from anywhere."),
    )
    .done(),
    f(
        "quick_toggles",
        TO,
        BOTH,
        IDLE,
        NO_PERM,
        PARTIAL,
        6,
        T_CONTROLS,
        n_("Quick Toggles"),
        n_("One-click actions like emptying the Trash and ejecting disks."),
    )
    .done(),
    f(
        "color_picker",
        TO,
        SHELL,
        IDLE,
        NO_PERM,
        FULL,
        7,
        T_TOOLS,
        n_("Color Picker"),
        n_("Copy any screen color as HEX, RGB or HSL."),
    ),
    f(
        "screen_ocr",
        TO,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        7,
        T_TOOLS,
        n_("Copy Text from Screen"),
        n_("Recognize text offline from any screen area, or read a QR code."),
    ),
    f(
        "cleaning_mode",
        TO,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        6,
        T_TOOLS,
        n_("Cleaning Mode"),
        n_("Locks the keyboard so you can clean safely."),
    )
    .done(),
    f(
        "media_tools",
        TO,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        7,
        T_TOOLS,
        n_("Media Tools"),
        n_("Compress videos, convert images, make GIFs and add watermarks locally."),
    ),
    f(
        "cleaner",
        TO,
        DAEMON,
        IDLE,
        POLKIT,
        FULL,
        8,
        T_TOOLS,
        n_("Cleaner"),
        n_("Remove caches, logs and leftovers manually or on a schedule."),
    ),
    f(
        "uninstaller",
        TO,
        DAEMON,
        IDLE,
        POLKIT,
        FULL,
        8,
        T_TOOLS,
        n_("Uninstaller"),
        n_("Remove apps and review their leftover files before deleting."),
    ),
    f(
        "package_manager",
        TO,
        DAEMON,
        IDLE,
        POLKIT,
        FULL,
        8,
        T_TOOLS,
        n_("Package Manager"),
        n_("Search, install and remove apt, Snap and Flatpak packages."),
    ),
    f(
        "app_updates",
        TO,
        DAEMON,
        POLLING,
        POLKIT,
        FULL,
        8,
        T_TOOLS,
        n_("App Updates"),
        n_("Check apt, Snap and Flatpak updates in one list."),
    ),
    f(
        "screenshot",
        TO,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        7,
        T_TOOLS,
        n_("Screenshot"),
        n_("Capture an area, window or screen, then annotate, crop and redact."),
    ),
    f(
        "camera_preview",
        TO,
        DAEMON,
        CAPTURE,
        CAMERA,
        FULL,
        7,
        T_TOOLS,
        n_("Camera Preview"),
        n_("Check your camera in a floating mirror before a call."),
    ),
    f(
        "radial_menu",
        TO,
        SHELL,
        IDLE,
        NO_PERM,
        FULL,
        6,
        T_NONE,
        n_("Radial Menu"),
        n_("Open a wheel of apps, files and tools around the pointer."),
    ),
    f(
        "scratchpad",
        TO,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        6,
        T_TOOLS,
        n_("Scratchpad"),
        n_("Floating pads for short-lived notes."),
    )
    .done(),
    f(
        "command_bar",
        TO,
        SHELL,
        IDLE,
        NO_PERM,
        FULL,
        6,
        T_NONE,
        n_("Command Bar"),
        n_("Search apps, windows, files, clipboard and snippets, calculate and convert units."),
    ),
    f(
        "screen_recorder",
        TO,
        DAEMON,
        CAPTURE,
        SCREENCAST,
        FULL,
        7,
        T_TOOLS,
        n_("Screen Recording"),
        n_("Record the screen with separate system audio and microphone tracks."),
    ),
    f(
        "wallpaper",
        TO,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        6,
        T_NONE,
        n_("Wallpaper"),
        n_("Change and rotate desktop wallpapers."),
    ),
    f(
        "kill_process",
        TO,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        8,
        T_NONE,
        n_("Kill Process"),
        n_("Find and stop unresponsive or heavy processes."),
    ),
    f(
        "port_manager",
        TO,
        DAEMON,
        IDLE,
        NO_PERM,
        FULL,
        8,
        T_TOOLS,
        n_("Port Manager"),
        n_("Find processes listening on network ports and stop them."),
    ),
    // Dynamic Island
    f(
        "island",
        DI,
        SHELL,
        IDLE,
        NO_PERM,
        PARTIAL,
        10,
        T_NONE,
        n_("Dynamic Island"),
        n_("Show music, notifications, timers and controls in a pill at the top center."),
    ),
    f(
        "island_calendar",
        DI,
        BOTH,
        POLLING,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Island Calendar"),
        n_("Show upcoming events in the Dynamic Island."),
    ),
    f(
        "island_notifications",
        DI,
        SHELL,
        IDLE,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Island Notifications"),
        n_("Show incoming notifications in the Dynamic Island."),
    ),
    f(
        "island_gestures",
        DI,
        SHELL,
        POINTER,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Island Gestures"),
        n_("Swipe and scroll on the Dynamic Island to control media and volume."),
    ),
    f(
        "island_timer",
        DI,
        SHELL,
        IDLE,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Island Timer"),
        n_("Run timers and a stopwatch in the Dynamic Island."),
    ),
    f(
        "island_accessories",
        DI,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Island Accessories"),
        n_("Show battery levels of connected Bluetooth devices."),
    ),
    f(
        "island_lyrics",
        DI,
        BOTH,
        POLLING,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Island Lyrics"),
        n_("Show synced lyrics for the playing song."),
    ),
    f(
        "island_queue",
        DI,
        SHELL,
        IDLE,
        NO_PERM,
        PARTIAL,
        10,
        T_NONE,
        n_("Island Queue"),
        n_("Show what plays next when the player shares it."),
    ),
    f(
        "island_live_equalizer",
        DI,
        BOTH,
        CAPTURE,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Live Equalizer"),
        n_("Animate the Dynamic Island with the music's levels."),
    ),
    f(
        "island_downloads",
        DI,
        BOTH,
        IDLE,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Island Downloads"),
        n_("Track finished downloads in the Dynamic Island."),
    ),
    f(
        "island_agents",
        DI,
        BOTH,
        POLLING,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("AI Agents"),
        n_("Follow Claude, Codex, OpenCode and Copilot usage and limits."),
    ),
    f(
        "island_watch",
        DI,
        BOTH,
        POLLING,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Island Watch"),
        n_("Watch a screen area and get notified when it changes."),
    ),
    f(
        "island_mascot",
        DI,
        SHELL,
        IDLE,
        NO_PERM,
        FULL,
        10,
        T_NONE,
        n_("Island Mascot"),
        n_("A small animated companion that lives in the Dynamic Island."),
    ),
    // System Monitor
    f(
        "monitor_cpu",
        MO,
        DAEMON,
        POLLING,
        NO_PERM,
        FULL,
        2,
        T_SYSTEM,
        n_("CPU"),
        n_("Processor usage and temperature."),
    )
    .done(),
    f(
        "monitor_gpu",
        MO,
        DAEMON,
        POLLING,
        NO_PERM,
        PARTIAL,
        2,
        T_SYSTEM,
        n_("GPU"),
        n_("Graphics usage and temperature."),
    )
    .done(),
    f(
        "monitor_memory",
        MO,
        DAEMON,
        POLLING,
        NO_PERM,
        FULL,
        2,
        T_SYSTEM,
        n_("Memory"),
        n_("Memory use and pressure."),
    )
    .done(),
    f(
        "monitor_network",
        MO,
        DAEMON,
        POLLING,
        NO_PERM,
        PARTIAL,
        2,
        T_SYSTEM,
        n_("Network"),
        n_("Network speed and usage."),
    )
    .done(),
    f(
        "monitor_disk",
        MO,
        DAEMON,
        POLLING,
        NO_PERM,
        FULL,
        2,
        T_SYSTEM,
        n_("Disks"),
        n_("Disk space and activity."),
    )
    .done(),
    f(
        "monitor_power",
        MO,
        DAEMON,
        POLLING,
        NO_PERM,
        PARTIAL,
        2,
        T_SYSTEM,
        n_("Power"),
        n_("Battery, power and charging."),
    )
    .done(),
    f(
        "connected_devices",
        MO,
        DAEMON,
        POLLING,
        NO_PERM,
        FULL,
        2,
        T_SYSTEM,
        n_("Connected Devices"),
        n_("Count connected external USB peripherals."),
    )
    .done(),
    f(
        "fan_control",
        MO,
        DAEMON,
        POLLING,
        POLKIT,
        PARTIAL,
        9,
        T_SYSTEM,
        n_("Fan Control"),
        n_("Set fan speeds or temperature curves (experimental)."),
    ),
];

pub fn find(id: &str) -> Option<&'static Entry> {
    CATALOG.iter().find(|e| e.id == id)
}

/// GSettings schema id of a feature: `keep_awake` → `io.github.furkan.Ubikit.keep-awake`.
pub fn schema_id(id: &str) -> String {
    format!("{ROOT_SCHEMA}.{}", id.replace('_', "-"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_snake_case() {
        let mut seen = HashSet::new();
        for e in CATALOG {
            assert!(seen.insert(e.id), "duplicate id {}", e.id);
            assert!(
                e.id.chars().next().unwrap().is_ascii_lowercase()
                    && e.id
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "bad id {}",
                e.id
            );
        }
        assert_eq!(CATALOG.len(), 77);
    }

    #[test]
    fn every_group_has_features() {
        for g in Group::ALL {
            assert!(CATALOG.iter().any(|e| e.group == g), "empty group {g:?}");
        }
    }

    #[test]
    fn entries_are_consistent() {
        for e in CATALOG {
            assert!(e.phase <= 10, "{} phase", e.id);
            assert!(
                !e.name.is_empty() && !e.description.is_empty(),
                "{} text",
                e.id
            );
            if e.implemented {
                assert_ne!(
                    e.support,
                    Support::None,
                    "{} implemented but unsupported",
                    e.id
                );
            }
            if e.support == Support::None {
                assert!(e.panel_tab.is_none(), "{} unsupported but has a tab", e.id);
            }
        }
    }

    #[test]
    fn dynamic_island_is_the_last_phase() {
        for e in CATALOG {
            if e.group == Group::DynamicIsland {
                assert_eq!(e.phase, 10, "{} must be phase 10", e.id);
            } else {
                assert_ne!(e.phase, 10, "{} must not be phase 10", e.id);
            }
        }
    }

    #[test]
    fn implemented_set_matches_phase_six() {
        let implemented: Vec<_> = CATALOG
            .iter()
            .filter(|e| e.implemented)
            .map(|e| e.id)
            .collect();
        assert_eq!(
            implemented,
            vec![
                "clipboard_history",
                "paste_plain",
                "nautilus_cut_paste",
                "shelf",
                "url_cleaner",
                "package_installer",
                "mixer",
                "sound_output_switcher",
                "audio_priority",
                "mic_mute",
                "keep_awake",
                "quick_launcher",
                "quick_toggles",
                "cleaning_mode",
                "scratchpad",
                "monitor_cpu",
                "monitor_gpu",
                "monitor_memory",
                "monitor_network",
                "monitor_disk",
                "monitor_power",
                "connected_devices",
            ]
        );
        assert!(!find("nautilus_rename").unwrap().implemented);
        let ka = find("keep_awake").unwrap();
        assert_eq!(ka.phase, 0);
        assert_eq!(ka.panel_tab, Some(PanelTab::Controls));
    }

    #[test]
    fn monitor_entries_match_phase_two() {
        let expected = [
            (
                "monitor_cpu",
                Support::Full,
                "CPU",
                "Processor usage and temperature.",
            ),
            (
                "monitor_gpu",
                Support::Partial,
                "GPU",
                "Graphics usage and temperature.",
            ),
            (
                "monitor_memory",
                Support::Full,
                "Memory",
                "Memory use and pressure.",
            ),
            (
                "monitor_network",
                Support::Partial,
                "Network",
                "Network speed and usage.",
            ),
            (
                "monitor_disk",
                Support::Full,
                "Disks",
                "Disk space and activity.",
            ),
            (
                "monitor_power",
                Support::Partial,
                "Power",
                "Battery, power and charging.",
            ),
            (
                "connected_devices",
                Support::Full,
                "Connected Devices",
                "Count connected external USB peripherals.",
            ),
        ];
        for (id, support, name, description) in expected {
            let e = find(id).unwrap();
            assert_eq!(e.support, support, "{id}");
            assert_eq!((e.name, e.description), (name, description), "{id}");
            assert_eq!(e.side, Side::Daemon, "{id}");
            assert_eq!(e.energy, Energy::Polling, "{id}");
            assert_eq!(e.panel_tab, Some(PanelTab::System), "{id}");
            assert!(e.permissions.is_empty(), "{id}");
            assert_eq!(e.phase, 2, "{id}");
        }
        let fan = find("fan_control").unwrap();
        assert!(!fan.implemented);
        assert_eq!(fan.phase, 9);
    }

    #[test]
    fn sound_entries_match_phase_one() {
        let mic = find("mic_mute").unwrap();
        assert_eq!(mic.panel_tab, Some(PanelTab::Controls));
        assert_eq!(mic.side, Side::Both);
        assert_eq!(mic.name, "Mute Microphone");
        let sw = find("sound_output_switcher").unwrap();
        assert_eq!(sw.side, Side::Both);
        assert_eq!(sw.panel_tab, Some(PanelTab::Mixer));
        assert_eq!(
            find("audio_priority").unwrap().name,
            "Audio Device Priority"
        );
        assert_eq!(find("mixer").unwrap().side, Side::Daemon);
        assert!(!find("music_block").unwrap().implemented);
        for id in [
            "mixer",
            "sound_output_switcher",
            "audio_priority",
            "mic_mute",
        ] {
            let e = find(id).unwrap();
            assert_eq!(e.energy, Energy::Idle, "{id}");
            assert!(e.permissions.is_empty(), "{id}");
        }
    }

    #[test]
    fn schema_ids_use_kebab_case() {
        assert_eq!(
            schema_id("keep_awake"),
            "io.github.furkan.Ubikit.keep-awake"
        );
        assert!(find("nope").is_none());
    }

    #[test]
    fn enums_serialize_snake_case() {
        assert_eq!(
            serde_json::to_value(Group::WindowsDock).unwrap(),
            "windows_dock"
        );
        assert_eq!(
            serde_json::to_value(Permission::PortalScreencast).unwrap(),
            "portal_screencast"
        );
        assert_eq!(serde_json::to_value(Support::None).unwrap(), "none");
    }

    /// §2.1, every reason group in table order.
    const HIDDEN: [&str; 40] = [
        "switcher",
        "dock_preview",
        "dock_click",
        "window_maximizer",
        "window_layout",
        "auto_quit",
        "spaces_order",
        "quit_window_protection",
        "scroll_inverter",
        "scroll_horizontal",
        "focus_follows_mouse",
        "smooth_scroll",
        "linear_scroll",
        "mouse_acceleration",
        "mouse_navigation",
        "mouse_button_shortcuts",
        "middle_click",
        "mouse_click_debounce",
        "keyboard_debounce",
        "text_snippets",
        "super_key",
        "island",
        "island_calendar",
        "island_notifications",
        "island_gestures",
        "island_timer",
        "island_accessories",
        "island_lyrics",
        "island_queue",
        "island_live_equalizer",
        "island_downloads",
        "island_agents",
        "island_watch",
        "island_mascot",
        "radial_menu",
        "command_bar",
        "wallpaper",
        "nautilus_rename",
        "music_block",
        "extra_brightness",
    ];

    #[test]
    fn hidden_entries_are_reserved() {
        assert_eq!(DROPPED_PHASES, &[3, 4, 10]);
        assert_eq!(DROPPED_IDS, &["radial_menu", "command_bar", "wallpaper"]);
        let mut hidden: Vec<_> = CATALOG
            .iter()
            .filter(|e| !e.visible())
            .map(|e| e.id)
            .collect();
        let mut expected = HIDDEN.to_vec();
        hidden.sort();
        expected.sort();
        assert_eq!(hidden, expected);
        for id in HIDDEN {
            assert!(!find(id).unwrap().implemented, "{id}");
        }
        assert_eq!(visible().count(), 37);
        for preset in crate::presets::PRESETS {
            for id in preset.features {
                assert!(find(id).unwrap().visible(), "{} lists {id}", preset.id);
            }
        }
    }

    #[test]
    fn tools_entries_match_phase_six() {
        let expected = [
            (
                "quick_launcher",
                Side::Both,
                Support::Full,
                Some(PanelTab::Tools),
                "Quick Panel",
                "A floating panel with your favorite tools, summoned by a shortcut from anywhere.",
            ),
            (
                "quick_toggles",
                Side::Both,
                Support::Partial,
                Some(PanelTab::Controls),
                "Quick Toggles",
                "One-click actions like emptying the Trash and ejecting disks.",
            ),
            (
                "cleaning_mode",
                Side::Both,
                Support::Full,
                Some(PanelTab::Tools),
                "Cleaning Mode",
                "Locks the keyboard so you can clean safely.",
            ),
            (
                "scratchpad",
                Side::Both,
                Support::Full,
                Some(PanelTab::Tools),
                "Scratchpad",
                "Floating pads for short-lived notes.",
            ),
        ];
        for (id, side, support, tab, name, description) in expected {
            let e = find(id).unwrap();
            assert_eq!(
                (e.side, e.energy, e.support, e.panel_tab),
                (side, Energy::Idle, support, tab),
                "{id}"
            );
            assert!(e.permissions.is_empty(), "{id}");
            assert_eq!((e.name, e.description), (name, description), "{id}");
            assert!(e.visible() && e.implemented && e.phase == 6, "{id}");
        }
    }

    #[test]
    fn clipboard_entries_match_phase_five() {
        let expected = [
            (
                "clipboard_history",
                Side::Both,
                Energy::Idle,
                Support::Full,
                Some(PanelTab::Tools),
                &[][..],
                "Clipboard History",
                "Keep a local history of what you copy.",
            ),
            (
                "paste_plain",
                Side::Both,
                Energy::Idle,
                Support::Full,
                None,
                &[][..],
                "Paste as Plain Text",
                "Paste text without formatting.",
            ),
            (
                "url_cleaner",
                Side::Both,
                Energy::Idle,
                Support::Full,
                Some(PanelTab::Tools),
                &[][..],
                "Clean URL",
                "Copied links lose their tracking junk.",
            ),
            (
                "shelf",
                Side::Both,
                Energy::Pointer,
                Support::Full,
                Some(PanelTab::Tools),
                &[][..],
                "Shelf",
                "Drop files on the top bar to hold them.",
            ),
            (
                "nautilus_cut_paste",
                Side::Daemon,
                Energy::Idle,
                Support::Partial,
                None,
                &[][..],
                "Files Shortcuts",
                "Paste copied images as PNG files in Files.",
            ),
            (
                "package_installer",
                Side::Daemon,
                Energy::Idle,
                Support::Partial,
                None,
                &[Permission::Polkit][..],
                "Package Installer",
                "Install downloaded .deb and AppImage files with one click.",
            ),
        ];
        for (id, side, energy, support, tab, permissions, name, description) in expected {
            let e = find(id).unwrap();
            assert_eq!(e.group, Group::ClipboardFiles, "{id}");
            assert_eq!(e.side, side, "{id}");
            assert_eq!(e.energy, energy, "{id}");
            assert_eq!(e.support, support, "{id}");
            assert_eq!(e.panel_tab, tab, "{id}");
            assert_eq!(e.permissions, permissions, "{id}");
            assert_eq!((e.name, e.description), (name, description), "{id}");
            assert_eq!(e.phase, 5, "{id}");
            assert!(e.planned(), "{id}");
        }
        let rename = find("nautilus_rename").unwrap();
        assert_eq!(rename.support, Support::None);
        assert!(!rename.implemented);
    }
}

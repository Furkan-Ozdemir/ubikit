# Ubikit Aşama 0 (Temel) Uygulama Planı

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ubuntu 24.04 / GNOME 46 için Ubikit'in temelini kurmak: özellik kataloğu, runtime, D-Bus servisi, GNOME Shell paneli, GTK4 Ayarlar uygulaması (Özellik Merkezi + sihirbaz + dışa/içe aktarma), TR/EN, kurulum betikleri ve uçtan uca çalışan tek özellik olarak Keep Awake.

**Architecture:** Saf Rust `ubikit-core` (katalog, ön ayarlar, ayar modeli, runtime durum makinesi, dışa/içe aktarma) üzerine kurulu iki ikili: `ubikitd` (GLib ana döngüsü + zbus, D-Bus aktivasyonlu systemd user servisi) ve `ubikit-settings` (gtk4-rs + libadwaita). GNOME Shell eklentisi (GJS) servise D-Bus ile bağlanır. Ayarlar GSettings'te; `installed-features`'ı yalnızca servis yazar.

**Tech Stack:** Rust 1.93 (edition 2021), zbus 5.19, glib/gio 0.22, glib-unix 0.22, gtk4 0.11 (`v4_14`), libadwaita 0.9 (`v1_5`), serde/serde_json, thiserror 2, async-trait, async-channel 2, futures 0.3, tracing + tracing-journald, gettext-rs 0.8 (`gettext-system`), roxmltree 0.21 (test); GJS 1.80 (ESM), ESLint 9; gettext araçları; cargo-deb.

**Spec:** `docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md`

## Global Constraints

- Hedef: Ubuntu 24.04 LTS, GNOME Shell 46, Wayland. `metadata.json` `shell-version`: `["46","47","48"]`.
- Lisans GPL-3.0-or-later; **her kaynak dosyanın ilk satırı** dile uygun yorumla `SPDX-License-Identifier: GPL-3.0-or-later`.
- Vorssaint adı, logosu, ikonları kullanılmaz. Uygulama kimliği `io.github.furkan.Ubikit`; D-Bus adı/arayüzü `io.github.furkan.Ubikit1`, nesne yolu `/io/github/furkan/Ubikit`; eklenti UUID `ubikit@furkan.github.io`; gettext alanı `ubikit`.
- Kök GSettings şeması `io.github.furkan.Ubikit` (yol `/io/github/furkan/Ubikit/`); özellik şemaları `io.github.furkan.Ubikit.<id-kebab>` (yol `/io/github/furkan/Ubikit/features/<id-kebab>/`).
- `installed-features` yalnızca `ubikitd` tarafından yazılır.
- Katalog ID'leri kalıcıdır: eklenir, asla yeniden adlandırılmaz.
- Servis tokio KULLANMAZ: GLib ana döngüsü + zbus varsayılan (`async-io`) özellikleri.
- Kaynak dil İngilizce; kullanıcıya görünen her dizgi çevrilebilir (`gettext`, statiklerde `n_()`, JS'te `_()`).
- Ağ erişimi yok, telemetri yok.
- `make check` (fmt + clippy `-D warnings` + tüm testler + eslint + gjs testleri) her görevin sonunda temiz geçmelidir (henüz var olmayan hedefler hariç).
- Derleme bağımlılıkları: `pkg-config libgtk-4-dev libadwaita-1-dev libclang-dev gettext` (kullanıcı `sudo apt` ile kurar; görevler sudo çalıştırmaz).

## Dosya haritası

```
Cargo.toml                                   workspace + ortak bağımlılık sürümleri
Makefile                                     build, schemas, test, lint, check, pot, locale, install, deb, nested-shell
package.json, eslint.config.js               eklenti lint
LICENSE, README.md, .gitignore
crates/ubikit-core/
  src/lib.rs            modül listesi
  src/catalog.rs        Group/Side/Energy/Permission/Support/PanelTab, Entry, CATALOG, find, schema_id, n_
  src/presets.rs        Preset, PRESETS, find
  src/settings.rs       SettingValue, KeyType, SettingsBackend, MemoryBackend, schema_defaults, u32_range, yardımcılar
  src/feature.rs        Feature trait, FeatureCtx, InvokeError
  src/runtime.rs        Runtime, Status, Event, RuntimeError
  src/transfer.rs       export, plan_import, ImportPlan, ImportReport
  src/paths.rs          locale_dir
  tests/schema_xml.rs   gschema.xml ↔ schema_defaults eşleşme testi
crates/ubikitd/
  src/main.rs           giriş: logging, i18n, ana döngü, çıkış kodu
  src/app.rs            kurulum + mesaj döngüsü (Msg, Call)
  src/api.rs            zbus arayüzü (Api), ApiError
  src/gio_backend.rs    GioBackend: SettingsBackend
  src/launcher.rs       ubikit-settings başlatma, sihirbaz kararı
  src/logging.rs, src/i18n.rs
  src/features/mod.rs, src/features/keep_awake.rs, src/features/gnome.rs
  tests/dbus_api.rs     dbus-run-session entegrasyon testleri
crates/ubikit-settings/
  src/main.rs, src/request.rs, src/i18n.rs, src/client.rs, src/labels.rs
  src/window.rs, src/hub.rs, src/general.rs, src/keep_awake.rs, src/wizard.rs
extension/ubikit@furkan.github.io/
  metadata.json, extension.js, stylesheet.css
  dbus/client.js, panel/model.js, panel/indicator.js
tests/extension/run.js                       gjs model testleri
data/
  io.github.furkan.Ubikit.gschema.xml
  io.github.furkan.Ubikit1.service.in, ubikitd.service.in, io.github.furkan.Ubikit.desktop.in
  icons/io.github.furkan.Ubikit.svg, icons/ubikit-symbolic.svg
po/POTFILES, po/LINGUAS, po/tr.po
packaging/install.sh, packaging/uninstall.sh, packaging/deb-assets.sh
```

---

### Task 1: Workspace, katalog ve ön ayarlar

**Files:**
- Create: `Cargo.toml`, `LICENSE`, `Makefile`, `crates/ubikit-core/Cargo.toml`, `crates/ubikit-core/src/lib.rs`, `crates/ubikit-core/src/catalog.rs`, `crates/ubikit-core/src/presets.rs`
- Modify: `.gitignore`

**Interfaces:**
- Produces:
  - `ubikit_core::catalog::{ROOT_SCHEMA: &str, n_(&'static str) -> &'static str, Group, Side, Energy, Permission, Support, PanelTab, Entry, CATALOG: &[Entry], find(&str) -> Option<&'static Entry>, schema_id(&str) -> String}`
  - `Group::ALL: [Group; 8]`, `Group::name(self) -> &'static str`; tüm enum'lar `Serialize` (snake_case).
  - `Entry { id, group, side, energy, permissions: &'static [Permission], support, phase: u8, implemented: bool, panel_tab: Option<PanelTab>, name, description }`
  - `ubikit_core::presets::{Preset { id, name, description, features: &'static [&'static str] }, PRESETS: &[Preset], find(&str) -> Option<&'static Preset>}`

- [ ] **Step 1: Workspace dosyalarını oluştur**

`Cargo.toml`:
```toml
[workspace]
resolver = "2"
members = ["crates/ubikit-core", "crates/ubikitd", "crates/ubikit-settings"]

[workspace.package]
version = "0.1.0"
edition = "2021"
license = "GPL-3.0-or-later"
rust-version = "1.85"

[workspace.dependencies]
ubikit-core = { path = "crates/ubikit-core" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
async-trait = "0.1"
async-channel = "2"
futures-channel = "0.3"
futures-util = "0.3"
futures-executor = "0.3"
zbus = "5.19"
gio = "0.22"
glib = "0.22"
glib-unix = "0.22"
gtk = { package = "gtk4", version = "0.11", features = ["v4_14"] }
adw = { package = "libadwaita", version = "0.9", features = ["v1_5"] }
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }
tracing-journald = "0.3"
gettext-rs = { version = "0.8", features = ["gettext-system"] }
anyhow = "1"
roxmltree = "0.21"
```

Bu görevde `ubikitd` ve `ubikit-settings` henüz yok; workspace'in derlenmesi için ikisine geçici iskelet ekle:

`crates/ubikitd/Cargo.toml`:
```toml
[package]
name = "ubikitd"
version.workspace = true
edition.workspace = true
license.workspace = true
rust-version.workspace = true

[dependencies]
ubikit-core.workspace = true
```
`crates/ubikitd/src/main.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {}
```
`crates/ubikit-settings/Cargo.toml` (aynı biçimde, `name = "ubikit-settings"`) ve `crates/ubikit-settings/src/main.rs` (aynı içerik).

`crates/ubikit-core/Cargo.toml`:
```toml
[package]
name = "ubikit-core"
version.workspace = true
edition.workspace = true
license.workspace = true
rust-version.workspace = true

[dependencies]
serde.workspace = true
serde_json.workspace = true
thiserror.workspace = true
async-trait.workspace = true

[dev-dependencies]
futures-executor.workspace = true
roxmltree.workspace = true
```

`crates/ubikit-core/src/lib.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! UI- and D-Bus-independent core of Ubikit.

pub mod catalog;
pub mod presets;
```

`.gitignore` (tamamen değiştir):
```
/target/
/node_modules/
*.mo
gschemas.compiled
```

`LICENSE`: GPL-3.0 tam metni:
```bash
curl -fsSL https://www.gnu.org/licenses/gpl-3.0.txt -o LICENSE
```
(Ağ yoksa: `cp /usr/share/common-licenses/GPL-3 LICENSE`.)

`Makefile` (bu görevde yalnızca Rust hedefleri; sonraki görevler genişletir — girinti TAB):
```make
# SPDX-License-Identifier: GPL-3.0-or-later
.PHONY: build test lint check

build:
	cargo build --release

test:
	cargo test --workspace

lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings

check: lint test
```

- [ ] **Step 2: Katalog bütünlük testlerini yaz (başarısız olacak)**

`crates/ubikit-core/src/catalog.rs` dosyasını yalnızca test modülüyle başlat — implementasyon Step 4'te testlerin ÜSTÜNE eklenecek:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later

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
                    && e.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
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
            assert!(e.phase <= 9, "{} phase", e.id);
            assert!(!e.name.is_empty() && !e.description.is_empty(), "{} text", e.id);
            if e.implemented {
                assert_ne!(e.support, Support::None, "{} implemented but unsupported", e.id);
            }
            if e.support == Support::None {
                assert!(e.panel_tab.is_none(), "{} unsupported but has a tab", e.id);
            }
        }
    }

    #[test]
    fn only_keep_awake_is_implemented_in_phase_zero() {
        let implemented: Vec<_> = CATALOG.iter().filter(|e| e.implemented).map(|e| e.id).collect();
        assert_eq!(implemented, vec!["keep_awake"]);
        let ka = find("keep_awake").unwrap();
        assert_eq!(ka.phase, 0);
        assert_eq!(ka.panel_tab, Some(PanelTab::Controls));
    }

    #[test]
    fn schema_ids_use_kebab_case() {
        assert_eq!(schema_id("keep_awake"), "io.github.furkan.Ubikit.keep-awake");
        assert!(find("nope").is_none());
    }

    #[test]
    fn enums_serialize_snake_case() {
        assert_eq!(serde_json::to_value(Group::WindowsDock).unwrap(), "windows_dock");
        assert_eq!(serde_json::to_value(Permission::PortalScreencast).unwrap(), "portal_screencast");
        assert_eq!(serde_json::to_value(Support::None).unwrap(), "none");
    }
}
```

`crates/ubikit-core/src/presets.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    #[test]
    fn presets_reference_existing_features() {
        assert_eq!(PRESETS.len(), 3);
        for p in PRESETS {
            for id in p.features {
                assert!(catalog::find(id).is_some(), "preset {} has unknown {}", p.id, id);
            }
        }
    }

    #[test]
    fn find_by_id() {
        assert_eq!(find("essential").unwrap().features.len(), 8);
        assert!(find("nope").is_none());
    }
}
```

`lib.rs` zaten iki modülü bildiriyor.

- [ ] **Step 3: Testlerin derlenmediğini doğrula**

Run: `cargo test -p ubikit-core`
Expected: FAIL — `cannot find value CATALOG`, `cannot find type Group` vb.

- [ ] **Step 4: Kataloğu uygula**

`crates/ubikit-core/src/catalog.rs` içinde SPDX satırından sonra, test modülünün ÜSTÜNE ekle:

```rust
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
        Entry { implemented: true, ..self }
    }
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
    Entry { id, group, side, energy, permissions, support, phase, implemented: false, panel_tab, name, description }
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
    f("switcher", WD, SHELL, IDLE, NO_PERM, FULL, 3, T_CONTROLS, n_("App Switcher"), n_("Switch between apps and windows with live previews and search.")),
    f("dock_preview", WD, SHELL, POINTER, NO_PERM, PARTIAL, 3, T_CONTROLS, n_("Dock Preview"), n_("Hover over Ubuntu Dock icons to preview and manage windows.")),
    f("dock_click", WD, SHELL, IDLE, NO_PERM, PARTIAL, 3, T_CONTROLS, n_("Dock Clicks"), n_("Click an active app's Dock icon to minimize, hide or cycle its windows.")),
    f("window_maximizer", WD, SHELL, IDLE, NO_PERM, NO_SUPPORT, 3, T_NONE, n_("Maximize Windows"), n_("GNOME already maximizes without creating a new workspace.")),
    f("window_layout", WD, SHELL, POINTER, NO_PERM, FULL, 3, T_CONTROLS, n_("Window Layout"), n_("Snap windows into layouts, move them between displays and restore earlier positions.")),
    f("auto_quit", WD, SHELL, IDLE, NO_PERM, FULL, 3, T_NONE, n_("Quit on Close"), n_("Quit selected apps when their last window closes.")),
    f("spaces_order", WD, SHELL, IDLE, NO_PERM, NO_SUPPORT, 3, T_NONE, n_("Fixed Workspace Order"), n_("GNOME workspaces already keep a fixed order.")),
    // Keyboard and Mouse
    f("scroll_inverter", MK, DAEMON, IDLE, NO_PERM, FULL, 4, T_NONE, n_("Scroll Direction"), n_("Invert mouse scrolling independently of the touchpad.")),
    f("scroll_horizontal", MK, DAEMON, INPUT, EVDEV, FULL, 4, T_NONE, n_("Sideways Scrolling"), n_("Turn vertical wheel movement into horizontal scrolling while holding a key.")),
    f("focus_follows_mouse", MK, DAEMON, IDLE, NO_PERM, FULL, 4, T_NONE, n_("Focus Follows Mouse"), n_("Focus the window under the pointer after a short pause.")),
    f("smooth_scroll", MK, DAEMON, INPUT, EVDEV, PARTIAL, 4, T_NONE, n_("Smooth Scrolling"), n_("Give the mouse wheel a fluid glide with adjustable speed.")),
    f("linear_scroll", MK, DAEMON, INPUT, EVDEV, PARTIAL, 4, T_NONE, n_("Linear Scrolling"), n_("Scroll the same distance for every wheel notch.")),
    f("mouse_acceleration", MK, DAEMON, IDLE, NO_PERM, FULL, 4, T_NONE, n_("Pointer Acceleration"), n_("Turn off mouse acceleration and restore it when disabled.")),
    f("mouse_navigation", MK, DAEMON, INPUT, EVDEV, FULL, 4, T_NONE, n_("Side Buttons"), n_("Use mouse Back and Forward buttons in more apps.")),
    f("mouse_button_shortcuts", MK, DAEMON, INPUT, EVDEV, FULL, 4, T_NONE, n_("Mouse Button Shortcuts"), n_("Assign keys and gestures to extra mouse buttons.")),
    f("middle_click", MK, DAEMON, IDLE, NO_PERM, FULL, 4, T_NONE, n_("Middle Click"), n_("Turn a three-finger touchpad tap into a middle click.")),
    f("mouse_click_debounce", MK, DAEMON, INPUT, EVDEV, FULL, 4, T_NONE, n_("Extra Click Filter"), n_("Ignore accidental double clicks from a worn mouse button.")),
    f("keyboard_debounce", MK, DAEMON, INPUT, EVDEV, FULL, 4, T_NONE, n_("Key Debounce"), n_("Filter repeated letters caused by a worn keyboard.")),
    f("text_snippets", MK, BOTH, INPUT, EVDEV, PARTIAL, 4, T_TOOLS, n_("Text Snippets"), n_("Expand short triggers into text or insert snippets from a menu.")),
    f("super_key", MK, DAEMON, INPUT, EVDEV, FULL, 4, T_NONE, n_("Super Key"), n_("Use Caps Lock or a right-side modifier as a shortcut key.")),
    f("quit_window_protection", MK, SHELL, IDLE, NO_PERM, PARTIAL, 3, T_NONE, n_("Quit and Close Protection"), n_("Prevent accidental Ctrl+Q or Ctrl+W with a hold or double press.")),
    // Clipboard and Files
    f("clipboard_history", CF, BOTH, IDLE, NO_PERM, FULL, 5, T_TOOLS, n_("Clipboard History"), n_("Search text, image and file history, pin favorites and paste again.")),
    f("paste_plain", CF, SHELL, IDLE, NO_PERM, FULL, 5, T_NONE, n_("Paste as Plain Text"), n_("Paste without formatting while keeping the original clipboard.")),
    f("nautilus_cut_paste", CF, DAEMON, IDLE, NO_PERM, PARTIAL, 5, T_NONE, n_("Files Shortcuts"), n_("Paste copied images as PNG files in Files.")),
    f("nautilus_rename", CF, DAEMON, IDLE, NO_PERM, NO_SUPPORT, 5, T_NONE, n_("Rename with F2"), n_("Files already renames with F2.")),
    f("shelf", CF, BOTH, POINTER, NO_PERM, FULL, 5, T_TOOLS, n_("Shelf"), n_("Park files, text and links near the pointer while dragging.")),
    f("url_cleaner", CF, DAEMON, IDLE, NO_PERM, FULL, 5, T_NONE, n_("Clean URL"), n_("Remove tracking parameters from copied links.")),
    f("package_installer", CF, DAEMON, IDLE, POLKIT, PARTIAL, 5, T_NONE, n_("Package Installer"), n_("Install downloaded .deb and AppImage files with one click.")),
    // Sound
    f("mixer", SO, DAEMON, IDLE, NO_PERM, FULL, 1, T_MIXER, n_("Volume Mixer"), n_("Set volume per app and boost quiet audio past 100%.")),
    f("sound_output_switcher", SO, DAEMON, IDLE, NO_PERM, FULL, 1, T_MIXER, n_("Output Switcher"), n_("Switch audio outputs with a shortcut and lower the volume when headphones disconnect.")),
    f("audio_priority", SO, DAEMON, IDLE, NO_PERM, FULL, 1, T_MIXER, n_("Per App Output"), n_("Send each app's sound to a different output device.")),
    f("mic_mute", SO, DAEMON, IDLE, NO_PERM, FULL, 1, T_MIXER, n_("Microphone Tools"), n_("Pick a preferred input, adjust its level and mute every microphone with one shortcut.")),
    f("music_block", SO, DAEMON, IDLE, NO_PERM, NO_SUPPORT, 1, T_NONE, n_("Music App Blocker"), n_("Specific to Apple Music on macOS.")),
    // Energy and Display
    f("keep_awake", ED, DAEMON, IDLE, NO_PERM, FULL, 0, T_CONTROLS, n_("Keep Awake"), n_("Keep the computer awake on a timer or until you turn it off.")).done(),
    f("brightness", ED, DAEMON, IDLE, I2C, FULL, 9, T_CONTROLS, n_("Displays"), n_("Control brightness per display, including external monitors over DDC.")),
    f("extra_brightness", ED, DAEMON, IDLE, NO_PERM, NO_SUPPORT, 9, T_NONE, n_("Extra Brightness"), n_("Requires a MacBook Pro XDR display.")),
    f("bluetooth_sleep", ED, DAEMON, IDLE, NO_PERM, FULL, 9, T_NONE, n_("Bluetooth on Sleep"), n_("Turn Bluetooth off during sleep and restore it on wake.")),
    // Tools
    f("quick_launcher", TO, SHELL, IDLE, NO_PERM, FULL, 6, T_TOOLS, n_("Quick Panel"), n_("Open a floating palette of favorite tools with a shortcut.")),
    f("quick_toggles", TO, BOTH, IDLE, NO_PERM, FULL, 6, T_CONTROLS, n_("Quick Toggles"), n_("Switch dark mode, hide desktop icons, eject disks, empty the trash and more.")),
    f("color_picker", TO, SHELL, IDLE, NO_PERM, FULL, 7, T_TOOLS, n_("Color Picker"), n_("Copy any screen color as HEX, RGB or HSL.")),
    f("screen_ocr", TO, BOTH, IDLE, NO_PERM, FULL, 7, T_TOOLS, n_("Copy Text from Screen"), n_("Recognize text offline from any screen area, or read a QR code.")),
    f("cleaning_mode", TO, SHELL, IDLE, NO_PERM, FULL, 6, T_TOOLS, n_("Cleaning Mode"), n_("Lock keyboard input while you clean the screen and keyboard.")),
    f("media_tools", TO, DAEMON, IDLE, NO_PERM, FULL, 7, T_TOOLS, n_("Media Tools"), n_("Compress videos, convert images, make GIFs and add watermarks locally.")),
    f("cleaner", TO, DAEMON, IDLE, POLKIT, FULL, 8, T_TOOLS, n_("Cleaner"), n_("Remove caches, logs and leftovers manually or on a schedule.")),
    f("uninstaller", TO, DAEMON, IDLE, POLKIT, FULL, 8, T_TOOLS, n_("Uninstaller"), n_("Remove apps and review their leftover files before deleting.")),
    f("package_manager", TO, DAEMON, IDLE, POLKIT, FULL, 8, T_TOOLS, n_("Package Manager"), n_("Search, install and remove apt, Snap and Flatpak packages.")),
    f("app_updates", TO, DAEMON, POLLING, POLKIT, FULL, 8, T_TOOLS, n_("App Updates"), n_("Check apt, Snap and Flatpak updates in one list.")),
    f("screenshot", TO, BOTH, IDLE, NO_PERM, FULL, 7, T_TOOLS, n_("Screenshot"), n_("Capture an area, window or screen, then annotate, crop and redact.")),
    f("camera_preview", TO, DAEMON, CAPTURE, CAMERA, FULL, 7, T_TOOLS, n_("Camera Preview"), n_("Check your camera in a floating mirror before a call.")),
    f("radial_menu", TO, SHELL, IDLE, NO_PERM, FULL, 6, T_NONE, n_("Radial Menu"), n_("Open a wheel of apps, files and tools around the pointer.")),
    f("scratchpad", TO, BOTH, IDLE, NO_PERM, FULL, 6, T_TOOLS, n_("Scratchpad"), n_("Keep autosaved notes in tabs with Markdown preview.")),
    f("command_bar", TO, SHELL, IDLE, NO_PERM, FULL, 6, T_NONE, n_("Command Bar"), n_("Search apps, windows, files, clipboard and snippets, calculate and convert units.")),
    f("screen_recorder", TO, DAEMON, CAPTURE, SCREENCAST, FULL, 7, T_TOOLS, n_("Screen Recording"), n_("Record the screen with separate system audio and microphone tracks.")),
    f("wallpaper", TO, DAEMON, IDLE, NO_PERM, FULL, 6, T_NONE, n_("Wallpaper"), n_("Change and rotate desktop wallpapers.")),
    f("kill_process", TO, DAEMON, IDLE, NO_PERM, FULL, 8, T_NONE, n_("Kill Process"), n_("Find and stop unresponsive or heavy processes.")),
    f("port_manager", TO, DAEMON, IDLE, NO_PERM, FULL, 8, T_TOOLS, n_("Port Manager"), n_("Find processes listening on network ports and stop them.")),
    // Dynamic Island
    f("island", DI, SHELL, IDLE, NO_PERM, PARTIAL, 6, T_NONE, n_("Dynamic Island"), n_("Show music, notifications, timers and controls in a pill at the top center.")),
    f("island_calendar", DI, BOTH, POLLING, NO_PERM, FULL, 6, T_NONE, n_("Island Calendar"), n_("Show upcoming events in the Dynamic Island.")),
    f("island_notifications", DI, SHELL, IDLE, NO_PERM, FULL, 6, T_NONE, n_("Island Notifications"), n_("Show incoming notifications in the Dynamic Island.")),
    f("island_gestures", DI, SHELL, POINTER, NO_PERM, FULL, 6, T_NONE, n_("Island Gestures"), n_("Swipe and scroll on the Dynamic Island to control media and volume.")),
    f("island_timer", DI, SHELL, IDLE, NO_PERM, FULL, 6, T_NONE, n_("Island Timer"), n_("Run timers and a stopwatch in the Dynamic Island.")),
    f("island_accessories", DI, BOTH, IDLE, NO_PERM, FULL, 6, T_NONE, n_("Island Accessories"), n_("Show battery levels of connected Bluetooth devices.")),
    f("island_lyrics", DI, BOTH, POLLING, NO_PERM, FULL, 6, T_NONE, n_("Island Lyrics"), n_("Show synced lyrics for the playing song.")),
    f("island_queue", DI, SHELL, IDLE, NO_PERM, PARTIAL, 6, T_NONE, n_("Island Queue"), n_("Show what plays next when the player shares it.")),
    f("island_live_equalizer", DI, BOTH, CAPTURE, NO_PERM, FULL, 6, T_NONE, n_("Live Equalizer"), n_("Animate the Dynamic Island with the music's levels.")),
    f("island_downloads", DI, BOTH, IDLE, NO_PERM, FULL, 6, T_NONE, n_("Island Downloads"), n_("Track finished downloads in the Dynamic Island.")),
    f("island_agents", DI, BOTH, POLLING, NO_PERM, FULL, 6, T_NONE, n_("AI Agents"), n_("Follow Claude, Codex, OpenCode and Copilot usage and limits.")),
    f("island_watch", DI, BOTH, POLLING, NO_PERM, FULL, 6, T_NONE, n_("Island Watch"), n_("Watch a screen area and get notified when it changes.")),
    f("island_mascot", DI, SHELL, IDLE, NO_PERM, FULL, 6, T_NONE, n_("Island Mascot"), n_("A small animated companion that lives in the Dynamic Island.")),
    // System Monitor
    f("monitor_cpu", MO, DAEMON, POLLING, NO_PERM, FULL, 2, T_SYSTEM, n_("CPU"), n_("Processor usage, temperature and per-core history.")),
    f("monitor_gpu", MO, DAEMON, POLLING, NO_PERM, PARTIAL, 2, T_SYSTEM, n_("GPU"), n_("Graphics usage and temperature for NVIDIA, AMD and Intel.")),
    f("monitor_memory", MO, DAEMON, POLLING, NO_PERM, FULL, 2, T_SYSTEM, n_("Memory"), n_("Memory and swap usage with pressure history.")),
    f("monitor_network", MO, DAEMON, POLLING, NO_PERM, FULL, 2, T_SYSTEM, n_("Network"), n_("Live traffic, session totals, local IP and speed test.")),
    f("monitor_disk", MO, DAEMON, POLLING, NO_PERM, FULL, 2, T_SYSTEM, n_("Disk"), n_("Disk space and read and write activity.")),
    f("monitor_power", MO, DAEMON, POLLING, NO_PERM, FULL, 2, T_SYSTEM, n_("Battery and Power"), n_("Battery health, charge time and power draw.")),
    f("connected_devices", MO, DAEMON, POLLING, NO_PERM, FULL, 2, T_SYSTEM, n_("Connected Devices"), n_("Battery levels of Bluetooth mice, keyboards and headphones.")),
    f("fan_control", MO, DAEMON, POLLING, POLKIT, PARTIAL, 9, T_SYSTEM, n_("Fan Control"), n_("Set fan speeds or temperature curves (experimental).")),
];

pub fn find(id: &str) -> Option<&'static Entry> {
    CATALOG.iter().find(|e| e.id == id)
}

/// GSettings schema id of a feature: `keep_awake` → `io.github.furkan.Ubikit.keep-awake`.
pub fn schema_id(id: &str) -> String {
    format!("{ROOT_SCHEMA}.{}", id.replace('_', "-"))
}
```

`CATALOG` satırları uzundur; `rustfmt` bunları çok satıra bölecektir — sorun değil. Kaynakta tek satır tutmak için dosyanın başına `#[rustfmt::skip]` EKLEME; `cargo fmt` ile biçimlendir.

- [ ] **Step 5: Ön ayarları uygula**

`crates/ubikit-core/src/presets.rs` içinde test modülünün ÜSTÜNE:

```rust
//! One-click starting points for the Features hub. Applying a preset installs
//! its implemented features and uninstalls the rest; settings are kept.

use crate::catalog::n_;

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub features: &'static [&'static str],
}

pub static PRESETS: &[Preset] = &[
    Preset {
        id: "essential",
        name: n_("Essential"),
        description: n_("Volume mixer, Keep Awake and the system monitor."),
        features: &[
            "mixer",
            "keep_awake",
            "monitor_cpu",
            "monitor_gpu",
            "monitor_memory",
            "monitor_network",
            "monitor_disk",
            "monitor_power",
        ],
    },
    Preset {
        id: "windows",
        name: n_("Windows"),
        description: n_("App switcher, window layout and Dock tools."),
        features: &["switcher", "window_layout", "dock_preview", "dock_click"],
    },
    Preset {
        id: "battery",
        name: n_("Battery"),
        description: n_("A lean monitor with nothing that listens to input."),
        features: &["monitor_cpu", "monitor_memory", "monitor_power"],
    },
];

pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}
```

- [ ] **Step 6: Testleri ve lint'i çalıştır**

Run: `cargo fmt --all && make check`
Expected: tüm `ubikit-core` testleri PASS (8 test), clippy uyarısız.

- [ ] **Step 7: Commit**

```bash
git add -A
git commit -m "feat(core): add workspace, feature catalog and presets"
```

### Task 2: Ayar modeli, bellek arka ucu, GSettings şeması ve yerel dizin yolu

**Files:**
- Create: `crates/ubikit-core/src/settings.rs`, `crates/ubikit-core/src/paths.rs`, `crates/ubikit-core/tests/schema_xml.rs`, `data/io.github.furkan.Ubikit.gschema.xml`
- Modify: `crates/ubikit-core/src/lib.rs`, `Makefile`

**Interfaces:**
- Consumes: `catalog::{ROOT_SCHEMA, schema_id, find}`
- Produces:
  - `settings::{SettingValue::{Bool(bool), U32(u32), Str(String), StrList(Vec<String>)}, KeyType::{Bool, U32, Str, StrList}, SettingsError, SettingsBackend, MemoryBackend}`
  - `SettingValue::{key_type(&self) -> KeyType, to_json(&self) -> Value, from_json(KeyType, &Value) -> Option<SettingValue>}`
  - `KeyType::{from_gvariant(&str) -> Option<KeyType>, describe(self) -> &'static str}`
  - `trait SettingsBackend { fn schemas(&self) -> Vec<String>; fn keys(&self, schema: &str) -> Vec<String>; fn key_type(&self, schema: &str, key: &str) -> Option<KeyType>; fn get(&self, schema: &str, key: &str) -> Option<SettingValue>; fn set(&mut self, schema: &str, key: &str, value: SettingValue) -> Result<(), SettingsError>; fn range_check(&self, schema: &str, key: &str, value: &SettingValue) -> bool { true } }`
  - Sabitler: `KEY_INSTALLED = "installed-features"`, `KEY_HAS_ONBOARDED = "has-onboarded"`, `KEY_LAST_PRESET = "last-preset"`, `KEY_ENABLED = "enabled"`, `KEEP_AWAKE_DURATION = "default-duration-minutes"`, `KEEP_AWAKE_PREVENT_IDLE = "prevent-idle"`, `KEEP_AWAKE_PREVENT_SUSPEND = "prevent-suspend"`
  - `schema_defaults() -> Vec<(String, Vec<(&'static str, SettingValue)>)>`, `u32_range(schema: &str, key: &str) -> Option<(u32, u32)>`
  - Yardımcılar: `installed(&dyn SettingsBackend) -> Vec<String>`, `feature_enabled(&dyn SettingsBackend, id: &str) -> bool`, `get_bool(&dyn SettingsBackend, schema, key) -> Option<bool>`, `get_u32(&dyn SettingsBackend, schema, key) -> Option<u32>`
  - `MemoryBackend::with_defaults() -> MemoryBackend`
  - `paths::locale_dir(exe: Option<&Path>, home: Option<&Path>, override_dir: Option<OsString>) -> PathBuf`
  - Makefile hedefi `schemas` → `target/schemas/gschemas.compiled`

- [ ] **Step 1: GSettings şemasını yaz**

`data/io.github.furkan.Ubikit.gschema.xml`:
```xml
<?xml version="1.0" encoding="UTF-8"?>
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<schemalist gettext-domain="ubikit">
  <schema id="io.github.furkan.Ubikit" path="/io/github/furkan/Ubikit/">
    <key name="installed-features" type="as">
      <default>[]</default>
      <summary>Installed features</summary>
      <description>Feature IDs installed from the Features hub. Written only by ubikitd.</description>
    </key>
    <key name="has-onboarded" type="b">
      <default>false</default>
      <summary>First-run setup finished</summary>
    </key>
    <key name="last-preset" type="s">
      <default>''</default>
      <summary>Last applied preset</summary>
    </key>
  </schema>
  <schema id="io.github.furkan.Ubikit.keep-awake" path="/io/github/furkan/Ubikit/features/keep-awake/">
    <key name="enabled" type="b">
      <default>true</default>
      <summary>Keep Awake is on</summary>
    </key>
    <key name="default-duration-minutes" type="u">
      <range min="0" max="1440"/>
      <default>0</default>
      <summary>Default duration in minutes</summary>
      <description>Used when Keep Awake is turned on from the panel. 0 keeps it on until turned off.</description>
    </key>
    <key name="prevent-idle" type="b">
      <default>true</default>
      <summary>Prevent screen dimming and locking</summary>
    </key>
    <key name="prevent-suspend" type="b">
      <default>true</default>
      <summary>Prevent automatic suspend</summary>
    </key>
  </schema>
</schemalist>
```

`Makefile`'a ekle (`.PHONY` satırına `schemas` ekle; `test` hedefi şemaya bağımlı olsun):
```make
schemas:
	mkdir -p target/schemas
	glib-compile-schemas --strict --targetdir=target/schemas data

test: schemas
	cargo test --workspace
```

Run: `make schemas`
Expected: hata yok, `target/schemas/gschemas.compiled` oluşur.

- [ ] **Step 2: Başarısız testleri yaz**

`crates/ubikit-core/src/lib.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! UI- and D-Bus-independent core of Ubikit.

pub mod catalog;
pub mod paths;
pub mod presets;
pub mod settings;
```

`crates/ubikit-core/src/settings.rs` (önce yalnızca testler):
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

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
        assert_eq!(b.key_type(ROOT_SCHEMA, KEY_INSTALLED), Some(KeyType::StrList));
        assert_eq!(b.schemas(), vec![ROOT_SCHEMA.to_string(), ka()]);
        assert_eq!(b.keys(ROOT_SCHEMA), vec!["has-onboarded", "installed-features", "last-preset"]);
    }

    #[test]
    fn set_validates_key_and_type() {
        let mut b = MemoryBackend::with_defaults();
        b.set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::StrList(vec!["keep_awake".into()])).unwrap();
        assert_eq!(installed(&b), vec!["keep_awake"]);
        assert!(matches!(b.set(ROOT_SCHEMA, "nope", SettingValue::Bool(true)), Err(SettingsError::UnknownKey { .. })));
        assert!(matches!(b.set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::Bool(true)), Err(SettingsError::TypeMismatch { .. })));
    }

    #[test]
    fn feature_enabled_defaults_to_true_without_schema() {
        let mut b = MemoryBackend::with_defaults();
        assert!(feature_enabled(&b, "mixer"));
        assert!(feature_enabled(&b, "keep_awake"));
        b.set(&ka(), KEY_ENABLED, SettingValue::Bool(false)).unwrap();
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
            assert_eq!(SettingValue::from_json(v.key_type(), &v.to_json()), Some(v.clone()));
        }
        assert_eq!(SettingValue::from_json(KeyType::U32, &json!(-1)), None);
        assert_eq!(SettingValue::from_json(KeyType::U32, &json!(5_000_000_000u64)), None);
        assert_eq!(SettingValue::from_json(KeyType::StrList, &json!(["a", 1])), None);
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
}
```

`crates/ubikit-core/src/paths.rs` (önce yalnızca testler):
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn override_wins() {
        let d = locale_dir(Some(Path::new("/usr/bin/x")), None, Some("/tmp/loc".into()));
        assert_eq!(d, PathBuf::from("/tmp/loc"));
    }

    #[test]
    fn user_install_uses_home_share() {
        let d = locale_dir(Some(Path::new("/home/u/.local/bin/ubikitd")), Some(Path::new("/home/u")), None);
        assert_eq!(d, PathBuf::from("/home/u/.local/share/locale"));
    }

    #[test]
    fn system_install_uses_usr_share() {
        let d = locale_dir(Some(Path::new("/usr/bin/ubikitd")), Some(Path::new("/home/u")), None);
        assert_eq!(d, PathBuf::from("/usr/share/locale"));
        assert_eq!(locale_dir(None, None, None), PathBuf::from("/usr/share/locale"));
    }
}
```

`crates/ubikit-core/tests/schema_xml.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The shipped gschema.xml must match `settings::schema_defaults()` exactly.

use std::collections::BTreeMap;
use std::path::Path;
use ubikit_core::settings::{schema_defaults, u32_range, SettingValue};

type Key = (String, String);
type Spec = (String, String, Option<(u32, u32)>);

fn gvariant_text(v: &SettingValue) -> (String, String) {
    match v {
        SettingValue::Bool(b) => ("b".into(), b.to_string()),
        SettingValue::U32(n) => ("u".into(), n.to_string()),
        SettingValue::Str(s) => ("s".into(), format!("'{s}'")),
        SettingValue::StrList(l) => (
            "as".into(),
            format!("[{}]", l.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(", ")),
        ),
    }
}

#[test]
fn schema_xml_matches_defaults() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/io.github.furkan.Ubikit.gschema.xml");
    let text = std::fs::read_to_string(path).expect("read gschema.xml");
    let doc = roxmltree::Document::parse(&text).expect("parse gschema.xml");

    let mut xml: BTreeMap<Key, Spec> = BTreeMap::new();
    for schema in doc.descendants().filter(|n| n.has_tag_name("schema")) {
        let id = schema.attribute("id").unwrap().to_string();
        let expected_path = if id == "io.github.furkan.Ubikit" {
            "/io/github/furkan/Ubikit/".to_string()
        } else {
            format!("/io/github/furkan/Ubikit/features/{}/", id.trim_start_matches("io.github.furkan.Ubikit."))
        };
        assert_eq!(schema.attribute("path"), Some(expected_path.as_str()), "path of {id}");
        for key in schema.children().filter(|n| n.has_tag_name("key")) {
            let name = key.attribute("name").unwrap().to_string();
            let ty = key.attribute("type").unwrap().to_string();
            let default = key
                .children()
                .find(|n| n.has_tag_name("default"))
                .and_then(|n| n.text())
                .unwrap()
                .trim()
                .to_string();
            let range = key.children().find(|n| n.has_tag_name("range")).map(|r| {
                (r.attribute("min").unwrap().parse().unwrap(), r.attribute("max").unwrap().parse().unwrap())
            });
            xml.insert((id.clone(), name), (ty, default, range));
        }
    }

    let mut expected: BTreeMap<Key, Spec> = BTreeMap::new();
    for (schema, keys) in schema_defaults() {
        for (key, value) in keys {
            let (ty, default) = gvariant_text(&value);
            expected.insert((schema.clone(), key.to_string()), (ty, default, u32_range(&schema, key)));
        }
    }
    assert_eq!(xml, expected);
}
```

- [ ] **Step 3: Başarısız olduğunu doğrula**

Run: `cargo test -p ubikit-core`
Expected: FAIL — `MemoryBackend`, `locale_dir`, `schema_defaults` bulunamıyor.

- [ ] **Step 4: `settings.rs`'i uygula** (test modülünün ÜSTÜNE)

```rust
//! Typed settings model shared by the daemon (GSettings) and tests (memory).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::catalog::{self, ROOT_SCHEMA};

pub const KEY_INSTALLED: &str = "installed-features";
pub const KEY_HAS_ONBOARDED: &str = "has-onboarded";
pub const KEY_LAST_PRESET: &str = "last-preset";
pub const KEY_ENABLED: &str = "enabled";
pub const KEEP_AWAKE_DURATION: &str = "default-duration-minutes";
pub const KEEP_AWAKE_PREVENT_IDLE: &str = "prevent-idle";
pub const KEEP_AWAKE_PREVENT_SUSPEND: &str = "prevent-suspend";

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
            (KeyType::U32, Value::Number(n)) => n.as_u64().and_then(|n| u32::try_from(n).ok()).map(SettingValue::U32),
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
    vec![
        (
            ROOT_SCHEMA.to_string(),
            vec![
                (KEY_HAS_ONBOARDED, SettingValue::Bool(false)),
                (KEY_INSTALLED, SettingValue::StrList(Vec::new())),
                (KEY_LAST_PRESET, SettingValue::Str(String::new())),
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
    ]
}

/// The `<range>` of an unsigned key, if the schema declares one.
pub fn u32_range(schema: &str, key: &str) -> Option<(u32, u32)> {
    (schema == catalog::schema_id("keep_awake") && key == KEEP_AWAKE_DURATION).then_some((0, 1440))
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
            data.insert(schema, keys.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        }
        MemoryBackend { data, order }
    }
}

impl SettingsBackend for MemoryBackend {
    fn schemas(&self) -> Vec<String> {
        self.order.clone()
    }

    fn keys(&self, schema: &str) -> Vec<String> {
        self.data.get(schema).map(|m| m.keys().cloned().collect()).unwrap_or_default()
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
            .ok_or_else(|| SettingsError::UnknownKey { schema: schema.into(), key: key.into() })?;
        if slot.key_type() != value.key_type() {
            return Err(SettingsError::TypeMismatch { schema: schema.into(), key: key.into() });
        }
        *slot = value;
        Ok(())
    }

    fn range_check(&self, schema: &str, key: &str, value: &SettingValue) -> bool {
        match (u32_range(schema, key), value) {
            (Some((min, max)), SettingValue::U32(n)) => (min..=max).contains(n),
            _ => true,
        }
    }
}
```

- [ ] **Step 5: `paths.rs`'i uygula** (test modülünün ÜSTÜNE)

```rust
//! Filesystem locations shared by both binaries.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Where compiled translations live. `UBIKIT_LOCALEDIR` wins; a user install
/// under `~/.local/bin` uses `~/.local/share/locale`; otherwise the system dir.
pub fn locale_dir(exe: Option<&Path>, home: Option<&Path>, override_dir: Option<OsString>) -> PathBuf {
    if let Some(dir) = override_dir {
        return PathBuf::from(dir);
    }
    if let (Some(exe), Some(home)) = (exe, home) {
        if exe.starts_with(home.join(".local/bin")) {
            return home.join(".local/share/locale");
        }
    }
    PathBuf::from("/usr/share/locale")
}
```

- [ ] **Step 6: Testleri çalıştır**

Run: `cargo fmt --all && make check`
Expected: PASS — önceki 8 + settings 6 + paths 3 + schema_xml 1 = 18 test.

- [ ] **Step 7: Commit**

```bash
git add -A
git commit -m "feat(core): add settings model, memory backend and GSettings schema"
```

### Task 3: Feature sözleşmesi ve runtime durum makinesi

**Files:**
- Create: `crates/ubikit-core/src/feature.rs`, `crates/ubikit-core/src/runtime.rs`
- Modify: `crates/ubikit-core/src/lib.rs`

**Interfaces:**
- Consumes: `catalog::{CATALOG, Group, find}`, `presets::{PRESETS, find}`, `settings::{SettingsBackend, SettingValue, SettingsError, installed, feature_enabled, KEY_INSTALLED, KEY_LAST_PRESET}`, `catalog::ROOT_SCHEMA`
- Produces:
  - `feature::FeatureCtx<'a> { pub settings: &'a dyn SettingsBackend }`
  - `feature::InvokeError::{UnknownAction(String), InvalidArgs(String), Failed(String)}`
  - `#[async_trait(?Send)] trait Feature { fn id(&self) -> &'static str; async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String>; async fn stop(&mut self); async fn invoke(&mut self, ctx: &FeatureCtx<'_>, action: &str, args: Value) -> Result<Value, InvokeError>; async fn settings_changed(&mut self, _ctx: &FeatureCtx<'_>) {} fn state(&self) -> Map<String, Value>; }`
  - `runtime::Event::{StateChanged { feature: String, state: Value }, CatalogChanged}`
  - `runtime::RuntimeError::{UnknownFeature(String), NotImplemented(String), NotRunning(String), InvalidArgs(String), InvalidImport(String), Failed(String), Settings(SettingsError)}`
  - `runtime::Runtime<B: SettingsBackend + 'static>`: `new(B, Vec<Box<dyn Feature>>) -> Self`, `backend(&self) -> &B`, `async reconcile(&mut self) -> Vec<Event>`, `async settings_changed(&mut self) -> Vec<Event>`, `async set_installed(&mut self, &str, bool) -> Result<Vec<Event>, RuntimeError>`, `async apply_preset(&mut self, &str) -> Result<Vec<Event>, RuntimeError>`, `async invoke(&mut self, &str, &str, Value) -> Result<(Value, Vec<Event>), RuntimeError>`, `state(&self, &str) -> Result<Value, RuntimeError>`, `catalog_json(&self, tr: &dyn Fn(&str) -> String) -> Value`, `async stop_all(&mut self) -> Vec<Event>`
  - Durum JSON'u: `{"status": "stopped"|"running"|"error", "message"?: string, ...özelliğe özgü alanlar (yalnızca running iken)}`
  - `invoke(id, "retry", _)`: hata durumundaki özelliği yeniden başlatmayı dener.

- [ ] **Step 1: `feature.rs`'i yaz** (yalnızca tip tanımı; davranışı runtime testleri doğrular)

`crates/ubikit-core/src/feature.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract every daemon-side feature implements. Everything runs on the
//! daemon's main thread, so futures need not be `Send`.

use async_trait::async_trait;
use serde_json::{Map, Value};

use crate::settings::SettingsBackend;

/// What a feature may read while it runs.
pub struct FeatureCtx<'a> {
    pub settings: &'a dyn SettingsBackend,
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum InvokeError {
    #[error("unknown action: {0}")]
    UnknownAction(String),
    #[error("invalid arguments: {0}")]
    InvalidArgs(String),
    #[error("{0}")]
    Failed(String),
}

#[async_trait(?Send)]
pub trait Feature {
    /// Catalog id; must match an implemented catalog entry.
    fn id(&self) -> &'static str;
    /// Called when the feature becomes installed and enabled.
    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String>;
    /// Called when it is uninstalled, disabled or the daemon stops. Must release
    /// every system resource.
    async fn stop(&mut self);
    async fn invoke(&mut self, ctx: &FeatureCtx<'_>, action: &str, args: Value) -> Result<Value, InvokeError>;
    /// Called for running features after any setting changes.
    async fn settings_changed(&mut self, _ctx: &FeatureCtx<'_>) {}
    /// Feature-specific state fields; the runtime adds `status` and `message`.
    fn state(&self) -> Map<String, Value>;
}
```

`lib.rs`'e `pub mod feature;` ve `pub mod runtime;` ekle (alfabetik sırayla).

- [ ] **Step 2: Runtime testlerini yaz (başarısız)**

`crates/ubikit-core/src/runtime.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{self, MemoryBackend, KEY_ENABLED};
    use futures_executor::block_on;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Default)]
    struct Probe {
        log: RefCell<Vec<String>>,
        fail_start: Cell<bool>,
    }

    struct Fake {
        id: &'static str,
        probe: Rc<Probe>,
        count: u32,
    }

    #[async_trait::async_trait(?Send)]
    impl Feature for Fake {
        fn id(&self) -> &'static str {
            self.id
        }
        async fn start(&mut self, _ctx: &FeatureCtx<'_>) -> Result<(), String> {
            self.probe.log.borrow_mut().push("start".into());
            if self.probe.fail_start.get() {
                return Err("boom".into());
            }
            Ok(())
        }
        async fn stop(&mut self) {
            self.probe.log.borrow_mut().push("stop".into());
        }
        async fn invoke(&mut self, _ctx: &FeatureCtx<'_>, action: &str, _args: Value) -> Result<Value, InvokeError> {
            match action {
                "bump" => {
                    self.count += 1;
                    Ok(json!({ "count": self.count }))
                }
                "fail" => Err(InvokeError::Failed("nope".into())),
                other => Err(InvokeError::UnknownAction(other.into())),
            }
        }
        async fn settings_changed(&mut self, _ctx: &FeatureCtx<'_>) {
            self.probe.log.borrow_mut().push("settings".into());
        }
        fn state(&self) -> Map<String, Value> {
            let mut m = Map::new();
            m.insert("count".into(), json!(self.count));
            m
        }
    }

    fn runtime() -> (Runtime<MemoryBackend>, Rc<Probe>) {
        let probe = Rc::new(Probe::default());
        let features: Vec<Box<dyn Feature>> = vec![
            Box::new(Fake { id: "keep_awake", probe: probe.clone(), count: 0 }),
            // In the catalog but not implemented: must never become installable.
            Box::new(Fake { id: "mixer", probe: Rc::new(Probe::default()), count: 0 }),
        ];
        (Runtime::new(MemoryBackend::with_defaults(), features), probe)
    }

    fn status(rt: &Runtime<MemoryBackend>, id: &str) -> String {
        rt.state(id).unwrap()["status"].as_str().unwrap().to_string()
    }

    #[test]
    fn nothing_runs_before_install() {
        let (mut rt, probe) = runtime();
        assert!(block_on(rt.reconcile()).is_empty());
        assert_eq!(status(&rt, "keep_awake"), "stopped");
        assert!(probe.log.borrow().is_empty());
    }

    #[test]
    fn install_starts_and_uninstall_stops() {
        let (mut rt, probe) = runtime();
        let events = block_on(rt.set_installed("keep_awake", true)).unwrap();
        assert_eq!(
            events,
            vec![
                Event::StateChanged { feature: "keep_awake".into(), state: json!({"status": "running", "count": 0}) },
                Event::CatalogChanged,
            ]
        );
        assert_eq!(settings::installed(rt.backend()), vec!["keep_awake"]);
        assert!(block_on(rt.set_installed("keep_awake", true)).unwrap().is_empty());

        let events = block_on(rt.set_installed("keep_awake", false)).unwrap();
        assert_eq!(events.last(), Some(&Event::CatalogChanged));
        assert_eq!(status(&rt, "keep_awake"), "stopped");
        assert_eq!(*probe.log.borrow(), vec!["start", "stop"]);
    }

    #[test]
    fn install_rejects_unknown_and_unimplemented() {
        let (mut rt, _) = runtime();
        assert_eq!(block_on(rt.set_installed("nope", true)), Err(RuntimeError::UnknownFeature("nope".into())));
        assert_eq!(block_on(rt.set_installed("mixer", true)), Err(RuntimeError::NotImplemented("mixer".into())));
        assert_eq!(block_on(rt.set_installed("switcher", true)), Err(RuntimeError::NotImplemented("switcher".into())));
        assert_eq!(block_on(rt.set_installed("mixer", false)), Ok(vec![]));
    }

    #[test]
    fn disabled_feature_waits_until_enabled() {
        let (mut rt, probe) = runtime();
        let ka = crate::catalog::schema_id("keep_awake");
        rt.backend_mut_for_tests().set(&ka, KEY_ENABLED, SettingValue::Bool(false)).unwrap();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        assert_eq!(status(&rt, "keep_awake"), "stopped");

        rt.backend_mut_for_tests().set(&ka, KEY_ENABLED, SettingValue::Bool(true)).unwrap();
        let events = block_on(rt.settings_changed());
        assert_eq!(status(&rt, "keep_awake"), "running");
        assert_eq!(events.last(), Some(&Event::CatalogChanged));
        assert_eq!(*probe.log.borrow(), vec!["start"]);

        // A change that does not touch installed/enabled only notifies the feature.
        let events = block_on(rt.settings_changed());
        assert!(events.is_empty());
        assert_eq!(*probe.log.borrow(), vec!["start", "settings"]);
    }

    #[test]
    fn start_failure_is_isolated_and_retryable() {
        let (mut rt, probe) = runtime();
        probe.fail_start.set(true);
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        assert_eq!(rt.state("keep_awake").unwrap(), json!({"status": "error", "message": "boom"}));
        assert_eq!(block_on(rt.invoke("keep_awake", "bump", json!({}))), Err(RuntimeError::NotRunning("keep_awake".into())));

        probe.fail_start.set(false);
        let (state, events) = block_on(rt.invoke("keep_awake", "retry", json!({}))).unwrap();
        assert_eq!(state["status"], "running");
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn invoke_routes_actions_and_reports_changes() {
        let (mut rt, _) = runtime();
        assert_eq!(block_on(rt.invoke("nope", "bump", json!({}))), Err(RuntimeError::UnknownFeature("nope".into())));
        assert_eq!(block_on(rt.invoke("switcher", "bump", json!({}))), Err(RuntimeError::NotImplemented("switcher".into())));
        block_on(rt.set_installed("keep_awake", true)).unwrap();

        let (result, events) = block_on(rt.invoke("keep_awake", "bump", json!({}))).unwrap();
        assert_eq!(result, json!({"count": 1}));
        assert_eq!(
            events,
            vec![Event::StateChanged { feature: "keep_awake".into(), state: json!({"status": "running", "count": 1}) }]
        );
        assert_eq!(
            block_on(rt.invoke("keep_awake", "dance", json!({}))),
            Err(RuntimeError::InvalidArgs("unknown action: dance".into()))
        );
        assert_eq!(block_on(rt.invoke("keep_awake", "fail", json!({}))), Err(RuntimeError::Failed("nope".into())));
    }

    #[test]
    fn presets_install_only_implemented_features() {
        let (mut rt, _) = runtime();
        let events = block_on(rt.apply_preset("essential")).unwrap();
        assert_eq!(events.last(), Some(&Event::CatalogChanged));
        assert_eq!(settings::installed(rt.backend()), vec!["keep_awake"]);
        assert_eq!(
            rt.backend().get(crate::catalog::ROOT_SCHEMA, crate::settings::KEY_LAST_PRESET),
            Some(SettingValue::Str("essential".into()))
        );
        block_on(rt.apply_preset("battery")).unwrap();
        assert!(settings::installed(rt.backend()).is_empty());
        assert_eq!(status(&rt, "keep_awake"), "stopped");
        assert_eq!(block_on(rt.apply_preset("nope")), Err(RuntimeError::InvalidArgs("unknown preset: nope".into())));
    }

    #[test]
    fn catalog_json_describes_everything() {
        let (mut rt, _) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        let tr = |s: &str| format!("tr:{s}");
        let c = rt.catalog_json(&tr);
        assert_eq!(c["groups"].as_array().unwrap().len(), 8);
        assert_eq!(c["groups"][0], json!({"id": "windows_dock", "name": "tr:Windows and Dock"}));
        assert_eq!(c["presets"].as_array().unwrap().len(), 3);
        let features = c["features"].as_array().unwrap();
        assert_eq!(features.len(), crate::catalog::CATALOG.len());
        let ka = features.iter().find(|f| f["id"] == "keep_awake").unwrap();
        assert_eq!(ka["implemented"], true);
        assert_eq!(ka["installed"], true);
        assert_eq!(ka["enabled"], true);
        assert_eq!(ka["panel_tab"], "controls");
        assert_eq!(ka["name"], "tr:Keep Awake");
        assert_eq!(ka["state"]["status"], "running");
        let mixer = features.iter().find(|f| f["id"] == "mixer").unwrap();
        assert_eq!(mixer["implemented"], false);
        assert_eq!(mixer["state"], json!({"status": "stopped"}));
        let maximizer = features.iter().find(|f| f["id"] == "window_maximizer").unwrap();
        assert_eq!(maximizer["support"], "none");
        assert_eq!(maximizer["panel_tab"], Value::Null);
    }

    #[test]
    fn stop_all_stops_running_features() {
        let (mut rt, probe) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        let events = block_on(rt.stop_all());
        assert_eq!(events.len(), 1);
        assert_eq!(status(&rt, "keep_awake"), "stopped");
        assert_eq!(*probe.log.borrow(), vec!["start", "stop"]);
    }
}
```

- [ ] **Step 3: Başarısız olduğunu doğrula**

Run: `cargo test -p ubikit-core runtime`
Expected: FAIL — `Runtime`, `Event` vb. bulunamıyor.

- [ ] **Step 4: Runtime'ı uygula** (test modülünün ÜSTÜNE)

```rust
//! Starts and stops features so that "running" always equals
//! "installed and enabled", and reports every observable change as an Event.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::catalog::{self, Group, CATALOG, ROOT_SCHEMA};
use crate::feature::{Feature, FeatureCtx, InvokeError};
use crate::presets::{self, PRESETS};
use crate::settings::{self, SettingValue, SettingsBackend, SettingsError, KEY_INSTALLED, KEY_LAST_PRESET};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Stopped,
    Running,
    Error,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Stopped => "stopped",
            Status::Running => "running",
            Status::Error => "error",
        }
    }
}

struct Slot {
    feature: Box<dyn Feature>,
    status: Status,
    message: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    StateChanged { feature: String, state: Value },
    CatalogChanged,
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum RuntimeError {
    #[error("unknown feature: {0}")]
    UnknownFeature(String),
    #[error("feature is not available yet: {0}")]
    NotImplemented(String),
    #[error("feature is not running: {0}")]
    NotRunning(String),
    #[error("{0}")]
    InvalidArgs(String),
    #[error("{0}")]
    InvalidImport(String),
    #[error("{0}")]
    Failed(String),
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

/// Installed ids plus every feature's enabled flag: when this changes, clients
/// must reload the catalog.
type Fingerprint = (Vec<String>, Vec<bool>);

pub struct Runtime<B: SettingsBackend + 'static> {
    backend: B,
    slots: BTreeMap<&'static str, Slot>,
    fingerprint: Fingerprint,
}

impl<B: SettingsBackend + 'static> Runtime<B> {
    pub fn new(backend: B, features: Vec<Box<dyn Feature>>) -> Self {
        let slots = features
            .into_iter()
            .map(|feature| (feature.id(), Slot { feature, status: Status::Stopped, message: None }))
            .collect();
        let mut rt = Runtime { backend, slots, fingerprint: (Vec::new(), Vec::new()) };
        rt.fingerprint = rt.fingerprint();
        rt
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    #[cfg(test)]
    pub(crate) fn backend_mut_for_tests(&mut self) -> &mut B {
        &mut self.backend
    }

    fn installable(&self, id: &str) -> bool {
        catalog::find(id).is_some_and(|e| e.implemented) && self.slots.contains_key(id)
    }

    fn fingerprint(&self) -> Fingerprint {
        (
            settings::installed(&self.backend),
            CATALOG.iter().map(|e| settings::feature_enabled(&self.backend, e.id)).collect(),
        )
    }

    fn desired(&self, id: &str) -> bool {
        settings::installed(&self.backend).iter().any(|i| i == id) && settings::feature_enabled(&self.backend, id)
    }

    fn state_of(slot: &Slot) -> Value {
        let mut map = if slot.status == Status::Running { slot.feature.state() } else { Map::new() };
        map.insert("status".into(), json!(slot.status.as_str()));
        if let Some(message) = &slot.message {
            map.insert("message".into(), json!(message));
        }
        Value::Object(map)
    }

    fn snapshot(&self) -> BTreeMap<&'static str, Value> {
        self.slots.iter().map(|(id, slot)| (*id, Self::state_of(slot))).collect()
    }

    fn diff(&self, before: BTreeMap<&'static str, Value>) -> Vec<Event> {
        self.slots
            .iter()
            .filter_map(|(id, slot)| {
                let now = Self::state_of(slot);
                (before.get(id) != Some(&now)).then(|| Event::StateChanged { feature: (*id).to_string(), state: now })
            })
            .collect()
    }

    async fn reconcile_inner(&mut self) {
        let ids: Vec<&'static str> = self.slots.keys().copied().collect();
        for id in ids {
            let desired = self.desired(id);
            let ctx = FeatureCtx { settings: &self.backend };
            let slot = self.slots.get_mut(id).expect("slot exists");
            match (desired, slot.status) {
                (true, Status::Stopped) => match slot.feature.start(&ctx).await {
                    Ok(()) => {
                        slot.status = Status::Running;
                        slot.message = None;
                    }
                    Err(message) => {
                        slot.status = Status::Error;
                        slot.message = Some(message);
                    }
                },
                (true, Status::Running) => slot.feature.settings_changed(&ctx).await,
                (false, Status::Running) => {
                    slot.feature.stop().await;
                    slot.status = Status::Stopped;
                }
                (false, Status::Error) => {
                    slot.status = Status::Stopped;
                    slot.message = None;
                }
                (true, Status::Error) | (false, Status::Stopped) => {}
            }
        }
    }

    pub async fn reconcile(&mut self) -> Vec<Event> {
        let before = self.snapshot();
        self.reconcile_inner().await;
        self.diff(before)
    }

    /// Call after any setting changed outside the runtime.
    pub async fn settings_changed(&mut self) -> Vec<Event> {
        let mut events = self.reconcile().await;
        let fingerprint = self.fingerprint();
        if fingerprint != self.fingerprint {
            self.fingerprint = fingerprint;
            events.push(Event::CatalogChanged);
        }
        events
    }

    fn write_installed(&mut self, ids: &[String]) -> Result<(), RuntimeError> {
        // Catalog order keeps the stored list stable.
        let ordered: Vec<String> =
            CATALOG.iter().filter(|e| ids.iter().any(|i| i == e.id)).map(|e| e.id.to_string()).collect();
        self.backend.set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::StrList(ordered))?;
        Ok(())
    }

    async fn after_catalog_write(&mut self) -> Vec<Event> {
        let mut events = self.reconcile().await;
        self.fingerprint = self.fingerprint();
        events.push(Event::CatalogChanged);
        events
    }

    pub async fn set_installed(&mut self, id: &str, installed: bool) -> Result<Vec<Event>, RuntimeError> {
        if catalog::find(id).is_none() {
            return Err(RuntimeError::UnknownFeature(id.into()));
        }
        if installed && !self.installable(id) {
            return Err(RuntimeError::NotImplemented(id.into()));
        }
        let mut list = settings::installed(&self.backend);
        if list.iter().any(|i| i == id) == installed {
            return Ok(Vec::new());
        }
        if installed {
            list.push(id.to_string());
        } else {
            list.retain(|i| i != id);
        }
        self.write_installed(&list)?;
        Ok(self.after_catalog_write().await)
    }

    pub async fn apply_preset(&mut self, id: &str) -> Result<Vec<Event>, RuntimeError> {
        let preset = presets::find(id).ok_or_else(|| RuntimeError::InvalidArgs(format!("unknown preset: {id}")))?;
        let list: Vec<String> =
            preset.features.iter().filter(|f| self.installable(f)).map(|f| f.to_string()).collect();
        self.write_installed(&list)?;
        self.backend.set(ROOT_SCHEMA, KEY_LAST_PRESET, SettingValue::Str(id.to_string()))?;
        Ok(self.after_catalog_write().await)
    }

    pub async fn invoke(&mut self, id: &str, action: &str, args: Value) -> Result<(Value, Vec<Event>), RuntimeError> {
        if catalog::find(id).is_none() {
            return Err(RuntimeError::UnknownFeature(id.into()));
        }
        if !self.installable(id) {
            return Err(RuntimeError::NotImplemented(id.into()));
        }
        let before = self.snapshot();
        if action == "retry" {
            if let Some(slot) = self.slots.get_mut(id) {
                if slot.status == Status::Error {
                    slot.status = Status::Stopped;
                    slot.message = None;
                }
            }
            self.reconcile_inner().await;
            let events = self.diff(before);
            return Ok((self.state(id)?, events));
        }
        let ctx = FeatureCtx { settings: &self.backend };
        let slot = self.slots.get_mut(id).expect("installable implies a slot");
        if slot.status != Status::Running {
            return Err(RuntimeError::NotRunning(id.into()));
        }
        let result = slot.feature.invoke(&ctx, action, args).await.map_err(|e| match e {
            InvokeError::UnknownAction(a) => RuntimeError::InvalidArgs(format!("unknown action: {a}")),
            InvokeError::InvalidArgs(m) => RuntimeError::InvalidArgs(m),
            InvokeError::Failed(m) => RuntimeError::Failed(m),
        })?;
        Ok((result, self.diff(before)))
    }

    pub fn state(&self, id: &str) -> Result<Value, RuntimeError> {
        if catalog::find(id).is_none() {
            return Err(RuntimeError::UnknownFeature(id.into()));
        }
        Ok(match self.slots.get(id) {
            Some(slot) if self.installable(id) => Self::state_of(slot),
            _ => json!({ "status": "stopped" }),
        })
    }

    /// The full catalog for clients, with names translated by `tr`.
    pub fn catalog_json(&self, tr: &dyn Fn(&str) -> String) -> Value {
        let installed = settings::installed(&self.backend);
        let groups: Vec<Value> = Group::ALL.iter().map(|g| json!({ "id": g, "name": tr(g.name()) })).collect();
        let presets: Vec<Value> = PRESETS
            .iter()
            .map(|p| json!({ "id": p.id, "name": tr(p.name), "description": tr(p.description), "features": p.features }))
            .collect();
        let features: Vec<Value> = CATALOG
            .iter()
            .map(|e| {
                json!({
                    "id": e.id,
                    "group": e.group,
                    "side": e.side,
                    "energy": e.energy,
                    "permissions": e.permissions,
                    "support": e.support,
                    "phase": e.phase,
                    "implemented": self.installable(e.id),
                    "panel_tab": e.panel_tab,
                    "name": tr(e.name),
                    "description": tr(e.description),
                    "installed": installed.iter().any(|i| i == e.id),
                    "enabled": settings::feature_enabled(&self.backend, e.id),
                    "state": self.state(e.id).unwrap_or(Value::Null),
                })
            })
            .collect();
        json!({ "groups": groups, "presets": presets, "features": features })
    }

    pub async fn stop_all(&mut self) -> Vec<Event> {
        let before = self.snapshot();
        for slot in self.slots.values_mut() {
            if slot.status == Status::Running {
                slot.feature.stop().await;
            }
            slot.status = Status::Stopped;
            slot.message = None;
        }
        self.diff(before)
    }
}
```

Core bilerek log bağımlılığı taşımaz: başlatma hatası durum JSON'unda (`message`) görünür; daemon bunu `FeatureStateChanged` yayınlarken loglar (Task 5).

- [ ] **Step 5: Testleri çalıştır**

Run: `cargo fmt --all && make check`
Expected: PASS — 18 + 9 runtime = 27 test.

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "feat(core): add feature contract and runtime state machine"
```

### Task 4: Ayarları dışa ve içe aktarma

**Files:**
- Create: `crates/ubikit-core/src/transfer.rs`
- Modify: `crates/ubikit-core/src/lib.rs`, `crates/ubikit-core/src/runtime.rs`

**Interfaces:**
- Consumes: `SettingsBackend` (`schemas`, `keys`, `key_type`, `get`, `range_check`), `SettingValue::{to_json, from_json}`, `KeyType::describe`, `KEY_INSTALLED`, `ROOT_SCHEMA`, `Runtime::{write_installed, after_catalog_write, installable}`
- Produces:
  - `transfer::{FORMAT = "ubikit-settings", VERSION = 1, export(&dyn SettingsBackend) -> Value, plan_import(&dyn SettingsBackend, &str, &dyn Fn(&str) -> bool) -> Result<ImportPlan, String>}`
  - `transfer::ImportPlan { values: Vec<(String, String, SettingValue)>, installed: Option<Vec<String>>, skipped: Vec<String> }`
  - `transfer::ImportReport { applied: usize, skipped: Vec<String> }` (`Serialize`)
  - `Runtime::export(&self) -> Value`, `Runtime::import(&mut self, &str) -> Result<(ImportReport, Vec<Event>), RuntimeError>` (geçersiz dosya → `RuntimeError::InvalidImport`)
  - Dosya biçimi: `{"format":"ubikit-settings","version":1,"keys":{"<schema>/<key>": <json>}}`

- [ ] **Step 1: Başarısız testleri yaz**

`lib.rs`'e `pub mod transfer;` ekle.

`crates/ubikit-core/src/transfer.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::schema_id;
    use crate::settings::{MemoryBackend, KEEP_AWAKE_DURATION, KEY_HAS_ONBOARDED};
    use serde_json::json;

    fn yes(_: &str) -> bool {
        true
    }

    #[test]
    fn export_lists_every_key() {
        let mut b = MemoryBackend::with_defaults();
        b.set(&schema_id("keep_awake"), KEEP_AWAKE_DURATION, SettingValue::U32(30)).unwrap();
        let out = export(&b);
        assert_eq!(out["format"], "ubikit-settings");
        assert_eq!(out["version"], 1);
        assert_eq!(out["keys"].as_object().unwrap().len(), 7);
        assert_eq!(out["keys"]["io.github.furkan.Ubikit.keep-awake/default-duration-minutes"], 30);
        assert_eq!(out["keys"]["io.github.furkan.Ubikit/installed-features"], json!([]));
    }

    #[test]
    fn round_trip_restores_values() {
        let mut src = MemoryBackend::with_defaults();
        src.set(&schema_id("keep_awake"), KEEP_AWAKE_DURATION, SettingValue::U32(45)).unwrap();
        src.set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::StrList(vec!["keep_awake".into()])).unwrap();
        let text = export(&src).to_string();

        let dst = MemoryBackend::with_defaults();
        let plan = plan_import(&dst, &text, &yes).unwrap();
        assert!(plan.skipped.is_empty());
        assert_eq!(plan.installed, Some(vec!["keep_awake".to_string()]));
        assert!(plan.values.contains(&(schema_id("keep_awake"), KEEP_AWAKE_DURATION.to_string(), SettingValue::U32(45))));
        assert_eq!(plan.values.len(), 6);
    }

    #[test]
    fn rejects_foreign_or_broken_files() {
        let b = MemoryBackend::with_defaults();
        assert!(plan_import(&b, "not json", &yes).unwrap_err().contains("JSON"));
        assert_eq!(plan_import(&b, "{}", &yes).unwrap_err(), "not a Ubikit settings file");
        assert_eq!(
            plan_import(&b, r#"{"format":"ubikit-settings","version":2,"keys":{}}"#, &yes).unwrap_err(),
            "unsupported settings file version"
        );
        assert_eq!(
            plan_import(&b, r#"{"format":"ubikit-settings","version":1}"#, &yes).unwrap_err(),
            "missing \"keys\" object"
        );
    }

    #[test]
    fn wrong_type_or_range_rejects_everything() {
        let b = MemoryBackend::with_defaults();
        let wrong = json!({"format": FORMAT, "version": 1, "keys": {
            "io.github.furkan.Ubikit/has-onboarded": "yes"
        }});
        assert_eq!(
            plan_import(&b, &wrong.to_string(), &yes).unwrap_err(),
            "io.github.furkan.Ubikit/has-onboarded: expected a boolean"
        );
        let range = json!({"format": FORMAT, "version": 1, "keys": {
            "io.github.furkan.Ubikit.keep-awake/default-duration-minutes": 5000
        }});
        assert_eq!(
            plan_import(&b, &range.to_string(), &yes).unwrap_err(),
            "io.github.furkan.Ubikit.keep-awake/default-duration-minutes: value out of range"
        );
    }

    #[test]
    fn unknown_keys_and_features_are_skipped() {
        let b = MemoryBackend::with_defaults();
        let text = json!({"format": FORMAT, "version": 1, "keys": {
            "io.github.furkan.Ubikit/has-onboarded": true,
            "io.github.furkan.Ubikit/removed-key": 1,
            "no-slash": 1,
            "io.github.furkan.Ubikit/installed-features": ["keep_awake", "mixer"]
        }})
        .to_string();
        let plan = plan_import(&b, &text, &|id| id == "keep_awake").unwrap();
        assert_eq!(plan.values, vec![(ROOT_SCHEMA.to_string(), KEY_HAS_ONBOARDED.to_string(), SettingValue::Bool(true))]);
        assert_eq!(plan.installed, Some(vec!["keep_awake".to_string()]));
        assert_eq!(
            plan.skipped,
            vec![
                "io.github.furkan.Ubikit/installed-features:mixer".to_string(),
                "io.github.furkan.Ubikit/removed-key".to_string(),
                "no-slash".to_string(),
            ]
        );
    }
}
```

`crates/ubikit-core/src/runtime.rs` test modülünün sonuna ekle:
```rust
    #[test]
    fn import_applies_settings_and_installs() {
        let (mut rt, probe) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        let exported = rt.export().to_string();
        block_on(rt.set_installed("keep_awake", false)).unwrap();

        let (report, events) = block_on(rt.import(&exported)).unwrap();
        assert_eq!(report.applied, 7);
        assert!(report.skipped.is_empty());
        assert_eq!(events.last(), Some(&Event::CatalogChanged));
        assert_eq!(status(&rt, "keep_awake"), "running");
        assert_eq!(*probe.log.borrow(), vec!["start", "stop", "start"]);

        assert_eq!(
            block_on(rt.import("{}")).unwrap_err(),
            RuntimeError::InvalidImport("not a Ubikit settings file".into())
        );
    }
```

- [ ] **Step 2: Başarısız olduğunu doğrula**

Run: `cargo test -p ubikit-core`
Expected: FAIL — `export`, `plan_import`, `Runtime::import` bulunamıyor.

- [ ] **Step 3: `transfer.rs`'i uygula** (test modülünün ÜSTÜNE)

```rust
//! Settings backup files. Imports are validated completely before anything is
//! written, so a bad file changes nothing.

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::catalog::ROOT_SCHEMA;
use crate::settings::{SettingValue, SettingsBackend, KEY_INSTALLED};

pub const FORMAT: &str = "ubikit-settings";
pub const VERSION: u64 = 1;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImportReport {
    pub applied: usize,
    pub skipped: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct ImportPlan {
    /// Values to write directly, in file order.
    pub values: Vec<(String, String, SettingValue)>,
    /// The installed list to apply through the runtime, if the file has one.
    pub installed: Option<Vec<String>>,
    /// `schema/key` names (or `installed-features:<id>`) that were ignored.
    pub skipped: Vec<String>,
}

pub fn export(b: &dyn SettingsBackend) -> Value {
    let mut keys = Map::new();
    for schema in b.schemas() {
        for key in b.keys(&schema) {
            if let Some(value) = b.get(&schema, &key) {
                keys.insert(format!("{schema}/{key}"), value.to_json());
            }
        }
    }
    json!({ "format": FORMAT, "version": VERSION, "keys": keys })
}

/// Validates `text` against the backend's schemas. `installable` filters the
/// installed list down to features this build can run.
pub fn plan_import(
    b: &dyn SettingsBackend,
    text: &str,
    installable: &dyn Fn(&str) -> bool,
) -> Result<ImportPlan, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    if root.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("not a Ubikit settings file".into());
    }
    if root.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return Err("unsupported settings file version".into());
    }
    let keys = root.get("keys").and_then(Value::as_object).ok_or_else(|| "missing \"keys\" object".to_string())?;

    let mut plan = ImportPlan { values: Vec::new(), installed: None, skipped: Vec::new() };
    for (name, raw) in keys {
        let Some((schema, key)) = name.split_once('/') else {
            plan.skipped.push(name.clone());
            continue;
        };
        let Some(kind) = b.key_type(schema, key) else {
            plan.skipped.push(name.clone());
            continue;
        };
        let value = SettingValue::from_json(kind, raw).ok_or_else(|| format!("{name}: expected {}", kind.describe()))?;
        if !b.range_check(schema, key, &value) {
            return Err(format!("{name}: value out of range"));
        }
        match value {
            SettingValue::StrList(ids) if schema == ROOT_SCHEMA && key == KEY_INSTALLED => {
                let (keep, drop): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| installable(id));
                plan.skipped.extend(drop.into_iter().map(|id| format!("{name}:{id}")));
                plan.installed = Some(keep);
            }
            value => plan.values.push((schema.to_string(), key.to_string(), value)),
        }
    }
    plan.skipped.sort();
    Ok(plan)
}
```

- [ ] **Step 4: `Runtime`'a export/import ekle**

`runtime.rs` başındaki `use` bloğuna ekle:
```rust
use crate::transfer::{self, ImportReport};
```
`impl<B: SettingsBackend + 'static> Runtime<B>` içine (`stop_all`'dan önce) ekle:
```rust
    pub fn export(&self) -> Value {
        transfer::export(&self.backend)
    }

    /// Validates the whole file first; nothing changes when it is rejected.
    pub async fn import(&mut self, text: &str) -> Result<(ImportReport, Vec<Event>), RuntimeError> {
        let plan = transfer::plan_import(&self.backend, text, &|id| self.installable(id))
            .map_err(RuntimeError::InvalidImport)?;
        for (schema, key, value) in &plan.values {
            self.backend.set(schema, key, value.clone())?;
        }
        if let Some(list) = &plan.installed {
            self.write_installed(list)?;
        }
        let report = ImportReport {
            applied: plan.values.len() + usize::from(plan.installed.is_some()),
            skipped: plan.skipped,
        };
        Ok((report, self.after_catalog_write().await))
    }
```

- [ ] **Step 5: Testleri çalıştır**

Run: `cargo fmt --all && make check`
Expected: PASS — 27 + 5 transfer + 1 runtime import = 33 test.

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "feat(core): add settings export and validated import"
```

### Task 5: ubikitd servisi — GSettings arka ucu, D-Bus arayüzü, mesaj döngüsü

**Files:**
- Create: `crates/ubikitd/src/{app,api,gio_backend,launcher,logging,i18n}.rs`, `crates/ubikitd/src/features/mod.rs`, `crates/ubikitd/tests/dbus_api.rs`
- Modify: `crates/ubikitd/Cargo.toml`, `crates/ubikitd/src/main.rs`, `Makefile`

**Interfaces:**
- Consumes: `Runtime` ve tüm metotları (Task 3–4), `SettingsBackend`, `schema_defaults`, `paths::locale_dir`, `settings::{get_bool, KEY_HAS_ONBOARDED}`
- Produces:
  - `api::{BUS_NAME = "io.github.furkan.Ubikit1", INTERFACE = "io.github.furkan.Ubikit1", OBJECT_PATH = "/io/github/furkan/Ubikit", API_VERSION = 1, Api, ApiError}`
  - D-Bus metotları (spec §7): `GetCatalog() → s`, `SetInstalled(s, b)`, `ApplyPreset(s)`, `Invoke(s, s, s) → s`, `GetState(s) → s`, `OpenSettings(s)`, `ExportSettings() → s`, `ImportSettings(s) → s`; sinyaller `FeatureStateChanged(s, s)`, `CatalogChanged()`; özellik `ApiVersion: u`
  - Hata adları `io.github.furkan.Ubikit1.Error.{UnknownFeature,NotImplemented,NotRunning,InvalidArgs,InvalidImport,Failed}`
  - `app::Msg::{Call(Call), SettingsChanged, Internal { feature: &'static str, action: &'static str, args: Value }, Shutdown}` — Task 6'daki zamanlayıcı `Msg::Internal` gönderir
  - `features::all(conn: &zbus::Connection, tx: &async_channel::Sender<Msg>) -> Vec<Box<dyn Feature>>` (bu görevde boş liste döner)
  - `gio_backend::GioBackend::new(on_change: impl Fn() + 'static) -> Result<GioBackend, String>`
  - `launcher::{open_settings(&str) -> io::Result<()>, maybe_start_wizard(&dyn SettingsBackend), should_start_wizard(Option<bool>, bool) -> bool, settings_args(&str) -> io::Result<Vec<String>>}`
  - Ortam değişkenleri: `UBIKIT_LOG` (filtre, varsayılan `info`), `UBIKIT_NO_WIZARD` (sihirbazı kapatır), `UBIKIT_LOCALEDIR`, `UBIKIT_TEST_BUS` (entegrasyon testlerini açar)
  - Makefile `test` hedefi entegrasyon testlerini `dbus-run-session` içinde çalıştırır

- [ ] **Step 1: Bağımlılıkları ekle**

`crates/ubikitd/Cargo.toml`:
```toml
[package]
name = "ubikitd"
description = "Ubikit session service"
version.workspace = true
edition.workspace = true
license.workspace = true
rust-version.workspace = true

[dependencies]
ubikit-core.workspace = true
anyhow.workspace = true
async-channel.workspace = true
async-trait.workspace = true
futures-channel.workspace = true
gettext-rs.workspace = true
gio.workspace = true
glib.workspace = true
glib-unix.workspace = true
serde_json.workspace = true
tracing.workspace = true
tracing-journald.workspace = true
tracing-subscriber.workspace = true
zbus.workspace = true

[dev-dependencies]
futures-executor.workspace = true
```

- [ ] **Step 2: Entegrasyon testlerini yaz (başarısız)**

`crates/ubikitd/tests/dbus_api.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end tests against a real ubikitd on a private session bus.
//! Run them with `make test` (wraps them in dbus-run-session); a plain
//! `cargo test` skips them so it never touches the desktop session.

use std::path::Path;
use std::process::{Child, Command};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

static SERIAL: Mutex<()> = Mutex::new(());

const ERR: &str = "io.github.furkan.Ubikit1.Error";

#[zbus::proxy(
    interface = "io.github.furkan.Ubikit1",
    default_service = "io.github.furkan.Ubikit1",
    default_path = "/io/github/furkan/Ubikit"
)]
trait Ubikit {
    fn get_catalog(&self) -> zbus::Result<String>;
    fn set_installed(&self, id: &str, installed: bool) -> zbus::Result<()>;
    fn apply_preset(&self, preset: &str) -> zbus::Result<()>;
    fn invoke(&self, feature: &str, action: &str, args_json: &str) -> zbus::Result<String>;
    fn get_state(&self, feature: &str) -> zbus::Result<String>;
    fn open_settings(&self, page: &str) -> zbus::Result<()>;
    fn export_settings(&self) -> zbus::Result<String>;
    fn import_settings(&self, json: &str) -> zbus::Result<String>;
    #[zbus(signal)]
    fn feature_state_changed(&self, feature: String, state: String) -> zbus::Result<()>;
    #[zbus(signal)]
    fn catalog_changed(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn api_version(&self) -> zbus::Result<u32>;
}

struct Daemon {
    child: Child,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

macro_rules! guard {
    () => {
        if std::env::var_os("UBIKIT_TEST_BUS").is_none() {
            eprintln!("skipped: run through `make test`");
            return;
        }
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    };
}

fn start() -> (Daemon, zbus::blocking::Connection) {
    let schemas = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/schemas");
    assert!(schemas.join("gschemas.compiled").exists(), "run `make schemas` first");
    let child = Command::new(env!("CARGO_BIN_EXE_ubikitd"))
        .env("GSETTINGS_SCHEMA_DIR", &schemas)
        .env("GSETTINGS_BACKEND", "memory")
        .env("UBIKIT_NO_WIZARD", "1")
        .env("UBIKIT_LOG", "debug")
        .spawn()
        .expect("spawn ubikitd");
    let daemon = Daemon { child };
    let conn = zbus::blocking::Connection::session().expect("session bus");
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dbus.name_has_owner("io.github.furkan.Ubikit1".try_into().unwrap()).unwrap() {
        assert!(Instant::now() < deadline, "ubikitd did not appear on the bus");
        std::thread::sleep(Duration::from_millis(50));
    }
    (daemon, conn)
}

fn proxy(conn: &zbus::blocking::Connection) -> UbikitProxyBlocking<'static> {
    UbikitProxyBlocking::new(conn).unwrap()
}

fn error_name(e: zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        other => panic!("unexpected error {other:?}"),
    }
}

fn parse(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

fn catalog(p: &UbikitProxyBlocking) -> Value {
    parse(p.get_catalog().unwrap())
}

fn feature(c: &Value, id: &str) -> Value {
    c["features"].as_array().unwrap().iter().find(|f| f["id"] == id).unwrap().clone()
}

fn state(p: &UbikitProxyBlocking, id: &str) -> Value {
    parse(p.get_state(id).unwrap())
}

#[test]
fn catalog_and_api_version() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    assert_eq!(p.api_version().unwrap(), 1);
    let c = catalog(&p);
    assert_eq!(c["features"].as_array().unwrap().len(), ubikit_core::catalog::CATALOG.len());
    assert_eq!(c["groups"].as_array().unwrap().len(), 8);
    assert_eq!(c["presets"].as_array().unwrap().len(), 3);
    assert_eq!(feature(&c, "mixer")["implemented"], false);
    assert_eq!(state(&p, "mixer"), json!({"status": "stopped"}));
}

#[test]
fn errors_have_stable_names() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    assert_eq!(error_name(p.set_installed("nope", true).unwrap_err()), format!("{ERR}.UnknownFeature"));
    assert_eq!(error_name(p.set_installed("mixer", true).unwrap_err()), format!("{ERR}.NotImplemented"));
    assert_eq!(error_name(p.get_state("nope").unwrap_err()), format!("{ERR}.UnknownFeature"));
    assert_eq!(error_name(p.invoke("mixer", "x", "{").unwrap_err()), format!("{ERR}.InvalidArgs"));
    assert_eq!(error_name(p.apply_preset("nope").unwrap_err()), format!("{ERR}.InvalidArgs"));
    assert_eq!(error_name(p.import_settings("{}").unwrap_err()), format!("{ERR}.InvalidImport"));
    assert_eq!(error_name(p.open_settings("--wizard").unwrap_err()), format!("{ERR}.Failed"));
}

#[test]
fn export_import_round_trip() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let exported = parse(p.export_settings().unwrap());
    assert_eq!(exported["format"], "ubikit-settings");

    let mut edited = exported.clone();
    edited["keys"]["io.github.furkan.Ubikit.keep-awake/default-duration-minutes"] = json!(90);
    let report = parse(p.import_settings(&edited.to_string()).unwrap());
    assert_eq!(report["applied"], 7);
    assert_eq!(report["skipped"], json!([]));

    let again = parse(p.export_settings().unwrap());
    assert_eq!(again["keys"]["io.github.furkan.Ubikit.keep-awake/default-duration-minutes"], 90);
}
```

`Makefile`'daki `test` hedefini değiştir:
```make
test: schemas
	cargo test --workspace
	UBIKIT_TEST_BUS=1 dbus-run-session -- cargo test -p ubikitd --test dbus_api -- --test-threads=1
```

Not: `serde_json` entegrasyon testinde kullanılıyor; `[dependencies]`'de olduğu için ayrıca dev-dependency gerekmez. `ubikit_core` da öyle.

- [ ] **Step 3: Başarısız olduğunu doğrula**

Run: `make schemas && UBIKIT_TEST_BUS=1 dbus-run-session -- cargo test -p ubikitd --test dbus_api -- --test-threads=1`
Expected: FAIL — `ubikitd did not appear on the bus` (main boş).

- [ ] **Step 4: `logging.rs` ve `i18n.rs`**

`crates/ubikitd/src/logging.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! journald when started by systemd, stderr otherwise. Filter: `UBIKIT_LOG`.

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

pub fn init() {
    let filter = EnvFilter::try_from_env("UBIKIT_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let journald = std::env::var_os("JOURNAL_STREAM").and_then(|_| tracing_journald::layer().ok());
    let stderr = journald.is_none().then(|| tracing_subscriber::fmt::layer().with_writer(std::io::stderr));
    tracing_subscriber::registry().with(filter).with(journald).with(stderr).init();
}
```

`crates/ubikitd/src/i18n.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

use gettextrs::{bind_textdomain_codeset, bindtextdomain, setlocale, textdomain, LocaleCategory};

pub const DOMAIN: &str = "ubikit";

pub fn init() {
    let exe = std::env::current_exe().ok();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let dir = ubikit_core::paths::locale_dir(exe.as_deref(), home.as_deref(), std::env::var_os("UBIKIT_LOCALEDIR"));
    setlocale(LocaleCategory::LcAll, "");
    if let Err(e) = bindtextdomain(DOMAIN, dir) {
        tracing::warn!("cannot bind translations: {e}");
    }
    let _ = bind_textdomain_codeset(DOMAIN, "UTF-8");
    let _ = textdomain(DOMAIN);
}
```

- [ ] **Step 5: `gio_backend.rs` (birim testiyle)**

`crates/ubikitd/src/gio_backend.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! SettingsBackend over GSettings. Change notifications need the GLib main
//! loop, which the daemon runs.

use std::collections::BTreeMap;
use std::rc::Rc;

use gio::prelude::*;
use ubikit_core::settings::{schema_defaults, KeyType, SettingValue, SettingsBackend, SettingsError};

pub struct GioBackend {
    order: Vec<String>,
    entries: BTreeMap<String, (gio::Settings, gio::SettingsSchema)>,
}

impl GioBackend {
    /// Opens every shipped schema; fails when one is not installed.
    pub fn new(on_change: impl Fn() + 'static) -> Result<Self, String> {
        let source = gio::SettingsSchemaSource::default().ok_or("no GSettings schemas are installed")?;
        let on_change = Rc::new(on_change);
        let mut order = Vec::new();
        let mut entries = BTreeMap::new();
        for (id, _) in schema_defaults() {
            let schema = source.lookup(&id, true).ok_or_else(|| format!("GSettings schema {id} is not installed"))?;
            let settings = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
            let notify = on_change.clone();
            settings.connect_changed(None, move |_, _| notify());
            order.push(id.clone());
            entries.insert(id, (settings, schema));
        }
        Ok(GioBackend { order, entries })
    }
}

fn to_variant(value: &SettingValue) -> glib::Variant {
    match value {
        SettingValue::Bool(b) => b.to_variant(),
        SettingValue::U32(n) => n.to_variant(),
        SettingValue::Str(s) => s.to_variant(),
        SettingValue::StrList(l) => l.to_variant(),
    }
}

impl SettingsBackend for GioBackend {
    fn schemas(&self) -> Vec<String> {
        self.order.clone()
    }

    fn keys(&self, schema: &str) -> Vec<String> {
        let mut keys: Vec<String> = self
            .entries
            .get(schema)
            .map(|(_, s)| s.list_keys().iter().map(|k| k.to_string()).collect())
            .unwrap_or_default();
        keys.sort();
        keys
    }

    fn key_type(&self, schema: &str, key: &str) -> Option<KeyType> {
        let (_, s) = self.entries.get(schema)?;
        if !s.has_key(key) {
            return None;
        }
        KeyType::from_gvariant(s.key(key).value_type().as_str())
    }

    fn get(&self, schema: &str, key: &str) -> Option<SettingValue> {
        let kind = self.key_type(schema, key)?;
        let value = self.entries[schema].0.value(key);
        match kind {
            KeyType::Bool => value.get::<bool>().map(SettingValue::Bool),
            KeyType::U32 => value.get::<u32>().map(SettingValue::U32),
            KeyType::Str => value.get::<String>().map(SettingValue::Str),
            KeyType::StrList => value.get::<Vec<String>>().map(SettingValue::StrList),
        }
    }

    fn set(&mut self, schema: &str, key: &str, value: SettingValue) -> Result<(), SettingsError> {
        let kind = self
            .key_type(schema, key)
            .ok_or_else(|| SettingsError::UnknownKey { schema: schema.into(), key: key.into() })?;
        if kind != value.key_type() {
            return Err(SettingsError::TypeMismatch { schema: schema.into(), key: key.into() });
        }
        self.entries[schema].0.set_value(key, &to_variant(&value)).map_err(|e| SettingsError::Backend(e.to_string()))
    }

    fn range_check(&self, schema: &str, key: &str, value: &SettingValue) -> bool {
        match self.entries.get(schema) {
            Some((_, s)) if s.has_key(key) => s.key(key).range_check(&to_variant(value)),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use ubikit_core::catalog::{schema_id, ROOT_SCHEMA};
    use ubikit_core::settings::{MemoryBackend, KEEP_AWAKE_DURATION, KEY_INSTALLED};

    #[test]
    fn matches_the_memory_backend_and_validates_writes() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/schemas");
        assert!(dir.join("gschemas.compiled").exists(), "run `make schemas` first");
        // Only this test touches GIO in the unit-test binary.
        std::env::set_var("GSETTINGS_SCHEMA_DIR", &dir);
        std::env::set_var("GSETTINGS_BACKEND", "memory");

        let mut b = GioBackend::new(|| {}).unwrap();
        let mem = MemoryBackend::with_defaults();
        assert_eq!(b.schemas(), mem.schemas());
        for schema in mem.schemas() {
            assert_eq!(b.keys(&schema), mem.keys(&schema));
            for key in mem.keys(&schema) {
                assert_eq!(b.get(&schema, &key), mem.get(&schema, &key), "{schema}/{key}");
                assert_eq!(b.key_type(&schema, &key), mem.key_type(&schema, &key));
            }
        }

        b.set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::StrList(vec!["keep_awake".into()])).unwrap();
        assert_eq!(b.get(ROOT_SCHEMA, KEY_INSTALLED), Some(SettingValue::StrList(vec!["keep_awake".into()])));
        assert!(matches!(b.set(ROOT_SCHEMA, "nope", SettingValue::Bool(true)), Err(SettingsError::UnknownKey { .. })));
        assert!(matches!(
            b.set(ROOT_SCHEMA, KEY_INSTALLED, SettingValue::Bool(true)),
            Err(SettingsError::TypeMismatch { .. })
        ));
        let ka = schema_id("keep_awake");
        assert!(b.range_check(&ka, KEEP_AWAKE_DURATION, &SettingValue::U32(60)));
        assert!(!b.range_check(&ka, KEEP_AWAKE_DURATION, &SettingValue::U32(2000)));
        assert!(!b.range_check(&ka, "nope", &SettingValue::U32(1)));
    }
}
```

- [ ] **Step 6: `launcher.rs` (birim testleriyle)**

`crates/ubikitd/src/launcher.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Starts ubikit-settings, including the first-run wizard.

use std::io;
use std::path::PathBuf;
use std::process::Command;

use ubikit_core::catalog::ROOT_SCHEMA;
use ubikit_core::settings::{get_bool, SettingsBackend, KEY_HAS_ONBOARDED};

/// `ubikit-settings` next to this binary, or from PATH.
fn settings_binary() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("ubikit-settings")))
        .filter(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from("ubikit-settings"))
}

/// Arguments for a settings page. Page names are catalog-style ids, which
/// also keeps callers from passing arbitrary flags.
pub fn settings_args(page: &str) -> io::Result<Vec<String>> {
    if page.is_empty() {
        return Ok(Vec::new());
    }
    if !page.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("invalid settings page {page:?}")));
    }
    Ok(vec![format!("--page={page}")])
}

fn spawn(args: &[String]) -> io::Result<()> {
    let mut child = Command::new(settings_binary()).args(args).spawn()?;
    // Reap the child so it never lingers as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn open_settings(page: &str) -> io::Result<()> {
    spawn(&settings_args(page)?)
}

pub fn should_start_wizard(onboarded: Option<bool>, disabled_by_env: bool) -> bool {
    !disabled_by_env && onboarded == Some(false)
}

pub fn maybe_start_wizard(settings: &dyn SettingsBackend) {
    let disabled = std::env::var_os("UBIKIT_NO_WIZARD").is_some();
    if should_start_wizard(get_bool(settings, ROOT_SCHEMA, KEY_HAS_ONBOARDED), disabled) {
        if let Err(e) = spawn(&["--wizard".to_string()]) {
            tracing::warn!("cannot start the setup wizard: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_arguments_are_validated() {
        assert_eq!(settings_args("").unwrap(), Vec::<String>::new());
        assert_eq!(settings_args("keep_awake").unwrap(), vec!["--page=keep_awake"]);
        assert!(settings_args("--wizard").is_err());
        assert!(settings_args("a b").is_err());
    }

    #[test]
    fn wizard_only_before_onboarding() {
        assert!(should_start_wizard(Some(false), false));
        assert!(!should_start_wizard(Some(true), false));
        assert!(!should_start_wizard(Some(false), true));
        assert!(!should_start_wizard(None, false));
    }
}
```

- [ ] **Step 7: `api.rs`**

`crates/ubikitd/src/api.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The io.github.furkan.Ubikit1 D-Bus interface. Methods run on zbus's
//! executor thread and forward work to the main thread through `Msg`.

use futures_channel::oneshot;
use serde_json::Value;
use ubikit_core::runtime::RuntimeError;

use crate::app::{Call, Msg, Reply};
use crate::launcher;

pub const BUS_NAME: &str = "io.github.furkan.Ubikit1";
pub const INTERFACE: &str = "io.github.furkan.Ubikit1";
pub const OBJECT_PATH: &str = "/io/github/furkan/Ubikit";
pub const API_VERSION: u32 = 1;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "io.github.furkan.Ubikit1.Error")]
pub enum ApiError {
    #[zbus(error)]
    ZBus(zbus::Error),
    UnknownFeature(String),
    NotImplemented(String),
    NotRunning(String),
    InvalidArgs(String),
    InvalidImport(String),
    Failed(String),
}

impl From<RuntimeError> for ApiError {
    fn from(e: RuntimeError) -> Self {
        let message = e.to_string();
        match e {
            RuntimeError::UnknownFeature(_) => ApiError::UnknownFeature(message),
            RuntimeError::NotImplemented(_) => ApiError::NotImplemented(message),
            RuntimeError::NotRunning(_) => ApiError::NotRunning(message),
            RuntimeError::InvalidArgs(_) => ApiError::InvalidArgs(message),
            RuntimeError::InvalidImport(_) => ApiError::InvalidImport(message),
            RuntimeError::Failed(_) | RuntimeError::Settings(_) => ApiError::Failed(message),
        }
    }
}

pub struct Api {
    tx: async_channel::Sender<Msg>,
}

impl Api {
    pub fn new(tx: async_channel::Sender<Msg>) -> Self {
        Api { tx }
    }

    async fn call<T>(&self, make: impl FnOnce(Reply<T>) -> Call) -> Result<T, ApiError> {
        let (reply, response) = oneshot::channel();
        let closed = || ApiError::Failed("the service is shutting down".into());
        self.tx.send(Msg::Call(make(reply))).await.map_err(|_| closed())?;
        response.await.map_err(|_| closed())?.map_err(ApiError::from)
    }
}

#[zbus::interface(name = "io.github.furkan.Ubikit1")]
impl Api {
    async fn get_catalog(&self) -> Result<String, ApiError> {
        self.call(Call::GetCatalog).await
    }

    async fn set_installed(&self, id: String, installed: bool) -> Result<(), ApiError> {
        self.call(|reply| Call::SetInstalled { id, installed, reply }).await
    }

    async fn apply_preset(&self, preset: String) -> Result<(), ApiError> {
        self.call(|reply| Call::ApplyPreset { id: preset, reply }).await
    }

    async fn invoke(&self, feature: String, action: String, args_json: String) -> Result<String, ApiError> {
        let args = if args_json.trim().is_empty() {
            Value::Object(Default::default())
        } else {
            serde_json::from_str(&args_json)
                .map_err(|e| ApiError::InvalidArgs(format!("arguments are not valid JSON: {e}")))?
        };
        self.call(|reply| Call::Invoke { feature, action, args, reply }).await
    }

    async fn get_state(&self, feature: String) -> Result<String, ApiError> {
        self.call(|reply| Call::GetState { feature, reply }).await
    }

    async fn open_settings(&self, page: String) -> Result<(), ApiError> {
        launcher::open_settings(&page).map_err(|e| ApiError::Failed(format!("cannot open settings: {e}")))
    }

    async fn export_settings(&self) -> Result<String, ApiError> {
        self.call(Call::Export).await
    }

    async fn import_settings(&self, json: String) -> Result<String, ApiError> {
        self.call(|reply| Call::Import { text: json, reply }).await
    }

    #[zbus(property)]
    async fn api_version(&self) -> u32 {
        API_VERSION
    }
}
```

- [ ] **Step 8: `app.rs`, `features/mod.rs`, `main.rs`**

`crates/ubikitd/src/features/mod.rs` (Task 6 genişletir):
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

use ubikit_core::feature::Feature;

use crate::app::Msg;

pub fn all(_conn: &zbus::Connection, _tx: &async_channel::Sender<Msg>) -> Vec<Box<dyn Feature>> {
    Vec::new()
}
```

`crates/ubikitd/src/app.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Service setup and the main-thread message loop that owns the runtime.

use std::cell::Cell;
use std::rc::Rc;

use futures_channel::oneshot;
use serde_json::Value;
use ubikit_core::runtime::{Event, Runtime, RuntimeError};

use crate::api::{self, Api};
use crate::features;
use crate::gio_backend::GioBackend;
use crate::launcher;

pub type Reply<T> = oneshot::Sender<Result<T, RuntimeError>>;

pub enum Call {
    GetCatalog(Reply<String>),
    SetInstalled { id: String, installed: bool, reply: Reply<()> },
    ApplyPreset { id: String, reply: Reply<()> },
    Invoke { feature: String, action: String, args: Value, reply: Reply<String> },
    GetState { feature: String, reply: Reply<String> },
    Export(Reply<String>),
    Import { text: String, reply: Reply<String> },
}

pub enum Msg {
    Call(Call),
    SettingsChanged,
    /// Sent by a feature's own timers back to itself.
    #[allow(dead_code)] // first constructed by Keep Awake's timer (Task 6)
    Internal { feature: &'static str, action: &'static str, args: Value },
    Shutdown,
}

const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

pub async fn run(main_loop: glib::MainLoop, exit_code: Rc<Cell<u8>>) {
    if let Err(e) = serve().await {
        tracing::error!("ubikitd stopped: {e:#}");
        exit_code.set(1);
    }
    main_loop.quit();
}

async fn serve() -> anyhow::Result<()> {
    let (tx, rx) = async_channel::unbounded::<Msg>();
    let settings_tx = tx.clone();
    let backend = GioBackend::new(move || {
        let _ = settings_tx.try_send(Msg::SettingsChanged);
    })
    .map_err(anyhow::Error::msg)?;
    let conn = zbus::connection::Builder::session()?
        .name(api::BUS_NAME)?
        .serve_at(api::OBJECT_PATH, Api::new(tx.clone()))?
        .build()
        .await?;
    tracing::info!("serving {} on the session bus", api::BUS_NAME);

    let mut runtime = Runtime::new(backend, features::all(&conn, &tx));
    emit(&conn, runtime.reconcile().await).await;
    launcher::maybe_start_wizard(runtime.backend());
    for signum in [SIGINT, SIGTERM] {
        let tx = tx.clone();
        glib_unix::unix_signal_add_local(signum, move || {
            let _ = tx.try_send(Msg::Shutdown);
            glib::ControlFlow::Break
        });
    }

    while let Ok(msg) = rx.recv().await {
        match msg {
            Msg::Call(call) => handle_call(&mut runtime, &conn, call).await,
            Msg::SettingsChanged => {
                let events = runtime.settings_changed().await;
                emit(&conn, events).await;
            }
            Msg::Internal { feature, action, args } => match runtime.invoke(feature, action, args).await {
                Ok((_, events)) => emit(&conn, events).await,
                Err(e) => tracing::debug!("{feature}/{action} ignored: {e}"),
            },
            Msg::Shutdown => {
                tracing::info!("shutting down");
                let events = runtime.stop_all().await;
                emit(&conn, events).await;
                gio::Settings::sync();
                break;
            }
        }
    }
    Ok(())
}

async fn handle_call(rt: &mut Runtime<GioBackend>, conn: &zbus::Connection, call: Call) {
    match call {
        Call::GetCatalog(reply) => {
            let tr = |s: &str| gettextrs::gettext(s);
            let _ = reply.send(Ok(rt.catalog_json(&tr).to_string()));
        }
        Call::SetInstalled { id, installed, reply } => {
            let result = rt.set_installed(&id, installed).await;
            let _ = reply.send(finish(conn, result).await);
        }
        Call::ApplyPreset { id, reply } => {
            let result = rt.apply_preset(&id).await;
            let _ = reply.send(finish(conn, result).await);
        }
        Call::Invoke { feature, action, args, reply } => {
            let result = match rt.invoke(&feature, &action, args).await {
                Ok((value, events)) => {
                    emit(conn, events).await;
                    Ok(value.to_string())
                }
                Err(e) => Err(e),
            };
            let _ = reply.send(result);
        }
        Call::GetState { feature, reply } => {
            let _ = reply.send(rt.state(&feature).map(|v| v.to_string()));
        }
        Call::Export(reply) => {
            let _ = reply.send(Ok(rt.export().to_string()));
        }
        Call::Import { text, reply } => {
            let result = match rt.import(&text).await {
                Ok((report, events)) => {
                    emit(conn, events).await;
                    Ok(serde_json::to_string(&report).expect("report serializes"))
                }
                Err(e) => Err(e),
            };
            let _ = reply.send(result);
        }
    }
}

async fn finish(conn: &zbus::Connection, result: Result<Vec<Event>, RuntimeError>) -> Result<(), RuntimeError> {
    let events = result?;
    emit(conn, events).await;
    Ok(())
}

async fn emit(conn: &zbus::Connection, events: Vec<Event>) {
    for event in events {
        let sent = match &event {
            Event::StateChanged { feature, state } => {
                if state["status"] == "error" {
                    tracing::warn!("{feature} failed: {}", state["message"]);
                }
                conn.emit_signal(
                    None::<zbus::names::BusName<'_>>,
                    api::OBJECT_PATH,
                    api::INTERFACE,
                    "FeatureStateChanged",
                    &(feature.as_str(), state.to_string()),
                )
                .await
            }
            Event::CatalogChanged => {
                conn.emit_signal(None::<zbus::names::BusName<'_>>, api::OBJECT_PATH, api::INTERFACE, "CatalogChanged", &())
                    .await
            }
        };
        if let Err(e) = sent {
            tracing::warn!("cannot emit signal: {e}");
        }
    }
}
```

`crates/ubikitd/src/main.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikitd: the Ubikit session service.

mod api;
mod app;
mod features;
mod gio_backend;
mod i18n;
mod launcher;
mod logging;

use std::cell::Cell;
use std::process::ExitCode;
use std::rc::Rc;

fn main() -> ExitCode {
    logging::init();
    i18n::init();
    let main_loop = glib::MainLoop::new(None, false);
    let exit_code = Rc::new(Cell::new(0u8));
    glib::spawn_future_local(app::run(main_loop.clone(), exit_code.clone()));
    main_loop.run();
    ExitCode::from(exit_code.get())
}
```

- [ ] **Step 9: Testleri çalıştır**

Run: `cargo fmt --all && make check`
Expected: PASS — core 33 + ubikitd birim (gio_backend 1, launcher 2) + entegrasyon 3. Entegrasyon çıktısında `skipped` YAZMAMALI (dbus-run-session içinde çalışır).

Ayrıca elle: `UBIKIT_TEST_BUS=1 dbus-run-session -- cargo test -p ubikitd --test dbus_api -- --test-threads=1 --nocapture` → servis logunda `serving io.github.furkan.Ubikit1 on the session bus` görünür.

- [ ] **Step 10: Commit**

```bash
git add -A
git commit -m "feat(daemon): add ubikitd with GSettings backend and D-Bus API"
```

### Task 6: Keep Awake özelliği

**Files:**
- Create: `crates/ubikitd/src/features/keep_awake.rs`, `crates/ubikitd/src/features/gnome.rs`
- Modify: `crates/ubikitd/src/features/mod.rs`, `crates/ubikitd/tests/dbus_api.rs`

**Interfaces:**
- Consumes: `Feature`, `FeatureCtx`, `InvokeError`, `settings::{get_bool, get_u32, KEEP_AWAKE_*}`, `catalog::schema_id`, `app::Msg::Internal`
- Produces:
  - `keep_awake::{ID = "keep_awake", FLAG_SUSPEND = 4, FLAG_IDLE = 8, Inhibitor, Scheduler, KeepAwake<I, S>}`
  - `trait Inhibitor { async fn inhibit(&self, reason: &str, flags: u32) -> Result<u32, String>; async fn uninhibit(&self, cookie: u32) -> Result<(), String>; }` (`async_trait(?Send)`)
  - `trait Scheduler { fn schedule(&self, after: Duration, token: u64); }` → süre dolunca `invoke("keep_awake", "expire", {"token": token})`
  - Eylemler: `toggle`, `activate {minutes?: u64, seconds?: u64}` (`seconds` önceliklidir; 0 veya ikisi de yok + varsayılan 0 = süresiz), `deactivate`, `expire {token}`
  - Durum alanları: `{"active": bool, "until": unix_seconds | null}`
  - `gnome::{GnomeInhibitor::new(zbus::Connection), GlibScheduler::new(async_channel::Sender<Msg>, &'static str)}`

- [ ] **Step 1: Birim testlerini yaz (başarısız)**

`crates/ubikitd/src/features/keep_awake.rs` (önce yalnızca testler):
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod tests {
    use super::*;
    use futures_executor::block_on;
    use std::cell::RefCell;
    use std::rc::Rc;
    use ubikit_core::settings::{MemoryBackend, SettingValue, SettingsBackend};

    #[derive(Default)]
    struct Calls {
        log: RefCell<Vec<String>>,
        next: RefCell<u32>,
        fail: RefCell<bool>,
    }

    struct FakeInhibitor(Rc<Calls>);

    #[async_trait(?Send)]
    impl Inhibitor for FakeInhibitor {
        async fn inhibit(&self, _reason: &str, flags: u32) -> Result<u32, String> {
            if *self.0.fail.borrow() {
                return Err("no session manager".into());
            }
            let mut next = self.0.next.borrow_mut();
            *next += 1;
            self.0.log.borrow_mut().push(format!("inhibit {flags} -> {}", *next));
            Ok(*next)
        }
        async fn uninhibit(&self, cookie: u32) -> Result<(), String> {
            self.0.log.borrow_mut().push(format!("uninhibit {cookie}"));
            Ok(())
        }
    }

    type Timers = Rc<RefCell<Vec<(u64, u64)>>>;

    struct FakeScheduler(Timers);

    impl Scheduler for FakeScheduler {
        fn schedule(&self, after: Duration, token: u64) {
            self.0.borrow_mut().push((after.as_secs(), token));
        }
    }

    type Subject = KeepAwake<FakeInhibitor, FakeScheduler>;

    fn setup() -> (Subject, Rc<Calls>, Timers, MemoryBackend) {
        let calls = Rc::new(Calls::default());
        let timers: Timers = Rc::new(RefCell::new(Vec::new()));
        let ka = KeepAwake::with_clock(FakeInhibitor(calls.clone()), FakeScheduler(timers.clone()), || 1000);
        (ka, calls, timers, MemoryBackend::with_defaults())
    }

    fn ctx(b: &MemoryBackend) -> FeatureCtx<'_> {
        FeatureCtx { settings: b }
    }

    fn set(b: &mut MemoryBackend, key: &str, value: SettingValue) {
        b.set(&schema_id(ID), key, value).unwrap();
    }

    #[test]
    fn toggle_inhibits_idle_and_suspend_until_turned_off() {
        let (mut ka, calls, timers, b) = setup();
        let state = block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        assert_eq!(state, json!({"active": true, "until": null}));
        assert_eq!(*calls.log.borrow(), vec!["inhibit 12 -> 1"]);
        assert!(timers.borrow().is_empty());

        let state = block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        assert_eq!(state, json!({"active": false, "until": null}));
        assert_eq!(*calls.log.borrow(), vec!["inhibit 12 -> 1", "uninhibit 1"]);
    }

    #[test]
    fn timed_activation_expires_only_with_the_current_token() {
        let (mut ka, calls, timers, b) = setup();
        let state = block_on(ka.invoke(&ctx(&b), "activate", json!({"minutes": 15}))).unwrap();
        assert_eq!(state, json!({"active": true, "until": 1900}));
        assert_eq!(*timers.borrow(), vec![(900, 1)]);

        block_on(ka.invoke(&ctx(&b), "expire", json!({"token": 0}))).unwrap();
        assert_eq!(ka.state()["active"], true);

        let state = block_on(ka.invoke(&ctx(&b), "expire", json!({"token": 1}))).unwrap();
        assert_eq!(state["active"], false);
        assert_eq!(calls.log.borrow().last().unwrap(), "uninhibit 1");
    }

    #[test]
    fn seconds_win_and_default_duration_applies_to_toggle() {
        let (mut ka, _calls, timers, mut b) = setup();
        block_on(ka.invoke(&ctx(&b), "activate", json!({"seconds": 2, "minutes": 5}))).unwrap();
        assert_eq!(*timers.borrow(), vec![(2, 1)]);
        block_on(ka.invoke(&ctx(&b), "deactivate", json!({}))).unwrap();

        set(&mut b, KEEP_AWAKE_DURATION, SettingValue::U32(30));
        block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        assert_eq!(timers.borrow().last(), Some(&(1800, 3)));
    }

    #[test]
    fn reactivating_resets_the_timer_without_a_second_inhibitor() {
        let (mut ka, calls, timers, b) = setup();
        block_on(ka.invoke(&ctx(&b), "activate", json!({"minutes": 15}))).unwrap();
        let state = block_on(ka.invoke(&ctx(&b), "activate", json!({"minutes": 0}))).unwrap();
        assert_eq!(state, json!({"active": true, "until": null}));
        assert_eq!(calls.log.borrow().len(), 1);
        assert_eq!(timers.borrow().len(), 1);
    }

    #[test]
    fn follows_inhibit_settings() {
        let (mut ka, calls, _timers, mut b) = setup();
        set(&mut b, KEEP_AWAKE_PREVENT_IDLE, SettingValue::Bool(false));
        block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        assert_eq!(*calls.log.borrow(), vec!["inhibit 4 -> 1"]);

        set(&mut b, KEEP_AWAKE_PREVENT_IDLE, SettingValue::Bool(true));
        block_on(ka.settings_changed(&ctx(&b)));
        assert_eq!(*calls.log.borrow(), vec!["inhibit 4 -> 1", "inhibit 12 -> 2", "uninhibit 1"]);

        set(&mut b, KEEP_AWAKE_PREVENT_IDLE, SettingValue::Bool(false));
        set(&mut b, KEEP_AWAKE_PREVENT_SUSPEND, SettingValue::Bool(false));
        block_on(ka.settings_changed(&ctx(&b)));
        assert_eq!(calls.log.borrow().last().unwrap(), "uninhibit 2");
        assert_eq!(ka.state()["active"], false);

        assert!(matches!(block_on(ka.invoke(&ctx(&b), "toggle", json!({}))), Err(InvokeError::Failed(_))));
    }

    #[test]
    fn inhibitor_failure_is_reported() {
        let (mut ka, calls, _timers, b) = setup();
        *calls.fail.borrow_mut() = true;
        assert_eq!(
            block_on(ka.invoke(&ctx(&b), "toggle", json!({}))),
            Err(InvokeError::Failed("no session manager".into()))
        );
        assert_eq!(ka.state()["active"], false);
    }

    #[test]
    fn stop_releases_the_inhibitor() {
        let (mut ka, calls, _timers, b) = setup();
        block_on(ka.invoke(&ctx(&b), "toggle", json!({}))).unwrap();
        block_on(ka.stop());
        assert_eq!(calls.log.borrow().last().unwrap(), "uninhibit 1");
        assert_eq!(ka.state()["active"], false);
    }

    #[test]
    fn rejects_bad_arguments_and_actions() {
        let (mut ka, _calls, _timers, b) = setup();
        assert!(matches!(
            block_on(ka.invoke(&ctx(&b), "activate", json!({"minutes": -1}))),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert_eq!(
            block_on(ka.invoke(&ctx(&b), "dance", json!({}))),
            Err(InvokeError::UnknownAction("dance".into()))
        );
    }
}
```

`crates/ubikitd/src/features/mod.rs` başına `pub mod keep_awake;` ekle (geçici olarak, `all` henüz değişmeden).

- [ ] **Step 2: Başarısız olduğunu doğrula**

Run: `cargo test -p ubikitd keep_awake`
Expected: FAIL — `KeepAwake`, `Inhibitor`, `Scheduler` bulunamıyor.

- [ ] **Step 3: `keep_awake.rs`'i uygula** (test modülünün ÜSTÜNE)

```rust
//! Keep Awake: holds a GNOME session inhibitor while active. If the daemon
//! dies, GNOME drops the inhibitor with the D-Bus connection.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    get_bool, get_u32, KEEP_AWAKE_DURATION, KEEP_AWAKE_PREVENT_IDLE, KEEP_AWAKE_PREVENT_SUSPEND,
};

pub const ID: &str = "keep_awake";
/// org.gnome.SessionManager.Inhibit flags.
pub const FLAG_SUSPEND: u32 = 4;
pub const FLAG_IDLE: u32 = 8;
const REASON: &str = "Keep Awake is on";

#[async_trait(?Send)]
pub trait Inhibitor {
    async fn inhibit(&self, reason: &str, flags: u32) -> Result<u32, String>;
    async fn uninhibit(&self, cookie: u32) -> Result<(), String>;
}

/// Delivers `expire {token}` back to this feature once `after` has passed.
pub trait Scheduler {
    fn schedule(&self, after: Duration, token: u64);
}

pub struct KeepAwake<I, S> {
    inhibitor: I,
    scheduler: S,
    now: fn() -> u64,
    cookie: Option<u32>,
    flags: u32,
    until: Option<u64>,
    /// Bumped on every (de)activation so stale timers are ignored.
    token: u64,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl<I: Inhibitor, S: Scheduler> KeepAwake<I, S> {
    pub fn new(inhibitor: I, scheduler: S) -> Self {
        Self::with_clock(inhibitor, scheduler, unix_now)
    }

    pub fn with_clock(inhibitor: I, scheduler: S, now: fn() -> u64) -> Self {
        KeepAwake { inhibitor, scheduler, now, cookie: None, flags: 0, until: None, token: 0 }
    }

    fn wanted_flags(ctx: &FeatureCtx<'_>) -> u32 {
        let schema = schema_id(ID);
        let mut flags = 0;
        if get_bool(ctx.settings, &schema, KEEP_AWAKE_PREVENT_SUSPEND).unwrap_or(true) {
            flags |= FLAG_SUSPEND;
        }
        if get_bool(ctx.settings, &schema, KEEP_AWAKE_PREVENT_IDLE).unwrap_or(true) {
            flags |= FLAG_IDLE;
        }
        flags
    }

    /// Seconds to stay awake, `None` for "until turned off". `seconds` wins
    /// over `minutes`; without either, the default-duration setting applies.
    fn duration(ctx: &FeatureCtx<'_>, args: &Value) -> Result<Option<u64>, InvokeError> {
        let read = |name: &str| -> Result<Option<u64>, InvokeError> {
            match args.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => v
                    .as_u64()
                    .map(Some)
                    .ok_or_else(|| InvokeError::InvalidArgs(format!("{name} must be a non-negative integer"))),
            }
        };
        let seconds = match (read("seconds")?, read("minutes")?) {
            (Some(s), _) => s,
            (None, Some(m)) => m.saturating_mul(60),
            (None, None) => u64::from(get_u32(ctx.settings, &schema_id(ID), KEEP_AWAKE_DURATION).unwrap_or(0)) * 60,
        };
        Ok((seconds > 0).then_some(seconds))
    }

    async fn activate(&mut self, ctx: &FeatureCtx<'_>, duration: Option<u64>) -> Result<(), InvokeError> {
        if self.cookie.is_none() {
            let flags = Self::wanted_flags(ctx);
            if flags == 0 {
                return Err(InvokeError::Failed(
                    "Nothing to prevent: turn on screen or suspend prevention in Keep Awake settings.".into(),
                ));
            }
            self.cookie = Some(self.inhibitor.inhibit(REASON, flags).await.map_err(InvokeError::Failed)?);
            self.flags = flags;
        }
        self.token += 1;
        self.until = duration.map(|d| (self.now)().saturating_add(d));
        if let Some(d) = duration {
            self.scheduler.schedule(Duration::from_secs(d), self.token);
        }
        Ok(())
    }

    async fn deactivate(&mut self) {
        self.token += 1;
        self.until = None;
        if let Some(cookie) = self.cookie.take() {
            if let Err(e) = self.inhibitor.uninhibit(cookie).await {
                tracing::warn!("cannot release inhibitor {cookie}: {e}");
            }
        }
    }
}

#[async_trait(?Send)]
impl<I: Inhibitor, S: Scheduler> Feature for KeepAwake<I, S> {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, _ctx: &FeatureCtx<'_>) -> Result<(), String> {
        // Nothing runs until the user turns it on.
        Ok(())
    }

    async fn stop(&mut self) {
        self.deactivate().await;
    }

    async fn invoke(&mut self, ctx: &FeatureCtx<'_>, action: &str, args: Value) -> Result<Value, InvokeError> {
        match action {
            "toggle" => {
                if self.cookie.is_some() {
                    self.deactivate().await;
                } else {
                    let duration = Self::duration(ctx, &Value::Null)?;
                    self.activate(ctx, duration).await?;
                }
            }
            "activate" => {
                let duration = Self::duration(ctx, &args)?;
                self.activate(ctx, duration).await?;
            }
            "deactivate" => self.deactivate().await,
            "expire" => {
                if args.get("token").and_then(Value::as_u64) == Some(self.token) && self.cookie.is_some() {
                    self.deactivate().await;
                }
            }
            other => return Err(InvokeError::UnknownAction(other.into())),
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        let Some(old) = self.cookie else { return };
        let flags = Self::wanted_flags(ctx);
        if flags == self.flags {
            return;
        }
        if flags == 0 {
            self.deactivate().await;
            return;
        }
        // Take the new inhibitor before dropping the old one: no gap.
        match self.inhibitor.inhibit(REASON, flags).await {
            Ok(cookie) => {
                self.cookie = Some(cookie);
                self.flags = flags;
                if let Err(e) = self.inhibitor.uninhibit(old).await {
                    tracing::warn!("cannot release inhibitor {old}: {e}");
                }
            }
            Err(e) => tracing::warn!("cannot update the inhibitor: {e}"),
        }
    }

    fn state(&self) -> Map<String, Value> {
        let mut state = Map::new();
        state.insert("active".into(), json!(self.cookie.is_some()));
        state.insert("until".into(), json!(self.until));
        state
    }
}
```

- [ ] **Step 4: Birim testlerini çalıştır**

Run: `cargo test -p ubikitd keep_awake`
Expected: PASS — 8 test.

- [ ] **Step 5: GNOME inhibitor ve GLib zamanlayıcıyı ekle, özelliği kaydet**

`crates/ubikitd/src/features/gnome.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Real implementations of Keep Awake's ports: org.gnome.SessionManager and a
//! GLib timer that reports back through the daemon's message loop.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;

use super::keep_awake::{Inhibitor, Scheduler};
use crate::app::Msg;

#[zbus::proxy(
    interface = "org.gnome.SessionManager",
    default_service = "org.gnome.SessionManager",
    default_path = "/org/gnome/SessionManager"
)]
trait SessionManager {
    fn inhibit(&self, app_id: &str, toplevel_xid: u32, reason: &str, flags: u32) -> zbus::Result<u32>;
    fn uninhibit(&self, inhibit_cookie: u32) -> zbus::Result<()>;
}

pub struct GnomeInhibitor {
    conn: zbus::Connection,
}

impl GnomeInhibitor {
    pub fn new(conn: zbus::Connection) -> Self {
        GnomeInhibitor { conn }
    }

    async fn proxy(&self) -> Result<SessionManagerProxy<'static>, String> {
        SessionManagerProxy::builder(&self.conn)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(|e| e.to_string())
    }
}

#[async_trait(?Send)]
impl Inhibitor for GnomeInhibitor {
    async fn inhibit(&self, reason: &str, flags: u32) -> Result<u32, String> {
        self.proxy()
            .await?
            .inhibit("io.github.furkan.Ubikit", 0, reason, flags)
            .await
            .map_err(|e| format!("GNOME did not accept the request: {e}"))
    }

    async fn uninhibit(&self, cookie: u32) -> Result<(), String> {
        self.proxy().await?.uninhibit(cookie).await.map_err(|e| e.to_string())
    }
}

pub struct GlibScheduler {
    tx: async_channel::Sender<Msg>,
    feature: &'static str,
}

impl GlibScheduler {
    pub fn new(tx: async_channel::Sender<Msg>, feature: &'static str) -> Self {
        GlibScheduler { tx, feature }
    }
}

impl Scheduler for GlibScheduler {
    fn schedule(&self, after: Duration, token: u64) {
        let tx = self.tx.clone();
        let feature = self.feature;
        glib::spawn_future_local(async move {
            glib::timeout_future(after).await;
            let _ = tx.send(Msg::Internal { feature, action: "expire", args: json!({ "token": token }) }).await;
        });
    }
}
```

`crates/ubikitd/src/features/mod.rs` (tamamen değiştir):
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

pub mod gnome;
pub mod keep_awake;

use ubikit_core::feature::Feature;

use crate::app::Msg;

pub fn all(conn: &zbus::Connection, tx: &async_channel::Sender<Msg>) -> Vec<Box<dyn Feature>> {
    vec![Box::new(keep_awake::KeepAwake::new(
        gnome::GnomeInhibitor::new(conn.clone()),
        gnome::GlibScheduler::new(tx.clone(), keep_awake::ID),
    ))]
}
```

- [ ] **Step 6: Entegrasyon testlerini ekle**

`crates/ubikitd/src/app.rs` içinde `Msg::Internal` üzerindeki `#[allow(dead_code)] // first constructed by Keep Awake's timer (Task 6)` satırını sil (artık `GlibScheduler` oluşturuyor).

`crates/ubikitd/tests/dbus_api.rs` başındaki import'ları şununla değiştir:
```rust
use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
```
`struct Daemon { ... }` tanımının hemen altına ekle:
```rust
impl Daemon {
    /// Sends SIGTERM and waits for a clean exit.
    fn terminate(&mut self) -> ExitStatus {
        let status = Command::new("kill").arg("-TERM").arg(self.child.id().to_string()).status().unwrap();
        assert!(status.success());
        self.child.wait().unwrap()
    }
}
```
Dosyanın sonuna ekle:
```rust
/// Records calls a fake org.gnome.SessionManager receives.
struct FakeSessionManager {
    log: Arc<Mutex<Vec<String>>>,
    next: u32,
}

#[zbus::interface(name = "org.gnome.SessionManager")]
impl FakeSessionManager {
    fn inhibit(&mut self, app_id: String, _toplevel_xid: u32, _reason: String, flags: u32) -> u32 {
        self.next += 1;
        self.log.lock().unwrap().push(format!("inhibit {app_id} {flags}"));
        self.next
    }

    fn uninhibit(&self, cookie: u32) {
        self.log.lock().unwrap().push(format!("uninhibit {cookie}"));
    }
}

fn fake_session_manager() -> (zbus::blocking::Connection, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let conn = zbus::blocking::connection::Builder::session()
        .unwrap()
        .name("org.gnome.SessionManager")
        .unwrap()
        .serve_at("/org/gnome/SessionManager", FakeSessionManager { log: log.clone(), next: 0 })
        .unwrap()
        .build()
        .unwrap();
    (conn, log)
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn log_of(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    log.lock().unwrap().clone()
}

#[test]
fn keep_awake_inhibits_and_expires() {
    guard!();
    let (_sm, log) = fake_session_manager();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    assert_eq!(feature(&catalog(&p), "keep_awake")["implemented"], true);

    p.set_installed("keep_awake", true).unwrap();
    assert_eq!(state(&p, "keep_awake"), json!({"status": "running", "active": false, "until": null}));

    let result = parse(p.invoke("keep_awake", "activate", r#"{"seconds": 1}"#).unwrap());
    assert_eq!(result["active"], true);
    assert!(result["until"].as_u64().is_some());
    assert_eq!(log_of(&log), vec!["inhibit io.github.furkan.Ubikit 12"]);

    wait_until("expiry", || state(&p, "keep_awake")["active"] == false);
    assert_eq!(log_of(&log), vec!["inhibit io.github.furkan.Ubikit 12", "uninhibit 1"]);
}

#[test]
fn keep_awake_needs_install_and_signals_state() {
    guard!();
    let (_sm, _log) = fake_session_manager();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    assert_eq!(error_name(p.invoke("keep_awake", "toggle", "{}").unwrap_err()), format!("{ERR}.NotRunning"));

    p.set_installed("keep_awake", true).unwrap();
    let mut signals = p.receive_feature_state_changed().unwrap();
    p.invoke("keep_awake", "toggle", "{}").unwrap();
    let signal = signals.next().expect("a FeatureStateChanged signal");
    let args = signal.args().unwrap();
    assert_eq!(args.feature(), "keep_awake");
    assert_eq!(parse(args.state().clone())["active"], true);
}

#[test]
fn uninstall_and_shutdown_release_the_inhibitor() {
    guard!();
    let (_sm, log) = fake_session_manager();
    let (mut daemon, conn) = start();
    let p = proxy(&conn);
    p.set_installed("keep_awake", true).unwrap();
    p.invoke("keep_awake", "toggle", "{}").unwrap();
    p.set_installed("keep_awake", false).unwrap();
    assert_eq!(log_of(&log).last().unwrap(), "uninhibit 1");

    p.set_installed("keep_awake", true).unwrap();
    p.invoke("keep_awake", "toggle", "{}").unwrap();
    assert!(daemon.terminate().success(), "ubikitd must exit cleanly on SIGTERM");
    assert_eq!(log_of(&log).last().unwrap(), "uninhibit 2");
}
```

- [ ] **Step 7: Tüm testleri çalıştır**

Run: `cargo fmt --all && make check`
Expected: PASS — keep_awake 8 birim + entegrasyon 6 (3 eski + 3 yeni). `catalog_and_api_version` hâlâ geçer (`mixer` uygulanmamış).

- [ ] **Step 8: Commit**

```bash
git add -A
git commit -m "feat(daemon): add Keep Awake with GNOME session inhibitor"
```

### Task 7: Panel görünüm modeli (saf JS) ve eklenti lint düzeni

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/model.js`, `tests/extension/run.js`, `package.json`, `eslint.config.js`
- Modify: `Makefile`, `.gitignore` (değişmez; `node_modules` zaten var)

**Interfaces:**
- Produces:
  - `TABS = ['mixer', 'system', 'controls', 'tools']`, `DEFAULT_TAB = 'controls'`
  - `buildPanelModel(catalog | null, states: Map<string, object>, activeTab: string, health: {serviceDown: bool, versionMismatch: bool})` →
    `{kind: 'version-mismatch'}` | `{kind: 'service-down'}` | `{kind: 'ok', tab, tabs: [{id, count, active}], rows: [{id, name, state}], empty: bool}`
  - `formatUntil(unixSeconds | null | undefined) -> 'HH:MM' | null` (yerel saat)
  - Makefile: `node_modules`, `test-extension`; `lint` artık eslint de çalıştırır

- [ ] **Step 1: Lint araçlarını kur**

`package.json`:
```json
{
  "name": "ubikit-extension-tools",
  "private": true,
  "type": "module",
  "license": "GPL-3.0-or-later",
  "scripts": {
    "lint": "eslint extension tests/extension"
  },
  "devDependencies": {
    "@eslint/js": "^10.0.1",
    "eslint": "^10.12.0"
  }
}
```

`eslint.config.js`:
```js
// SPDX-License-Identifier: GPL-3.0-or-later
import js from '@eslint/js';

const gjsGlobals = {
    console: 'readonly',
    globalThis: 'readonly',
    log: 'readonly',
    logError: 'readonly',
    print: 'readonly',
    printerr: 'readonly',
};

export default [
    js.configs.recommended,
    {
        files: ['extension/**/*.js', 'tests/extension/**/*.js'],
        languageOptions: {ecmaVersion: 2022, sourceType: 'module', globals: gjsGlobals},
        rules: {'no-unused-vars': ['error', {argsIgnorePattern: '^_', varsIgnorePattern: '^_'}]},
    },
];
```

Run: `npm install`
Expected: `package-lock.json` oluşur, `node_modules/` git'e girmez.

`Makefile`'ı güncelle (`.PHONY`'ye `test-extension` ekle):
```make
node_modules: package.json
	npm install
	touch node_modules

lint: node_modules
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings
	npx --no-install eslint extension tests/extension

test-extension:
	gjs -m tests/extension/run.js

check: lint test test-extension
```

- [ ] **Step 2: Başarısız gjs testlerini yaz**

`tests/extension/run.js`:
```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Unit tests for the panel view model. Run: gjs -m tests/extension/run.js
import System from 'system';

import {buildPanelModel, formatUntil, TABS} from '../../extension/ubikit@furkan.github.io/panel/model.js';

let failures = 0;

function test(name, fn) {
    try {
        fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

function eq(actual, expected) {
    const a = JSON.stringify(actual);
    const b = JSON.stringify(expected);
    if (a !== b)
        throw new Error(`expected ${b}, got ${a}`);
}

const catalog = {
    features: [
        {id: 'keep_awake', name: 'Keep Awake', panel_tab: 'controls', installed: true,
            state: {status: 'running', active: false, until: null}},
        {id: 'mixer', name: 'Volume Mixer', panel_tab: 'mixer', installed: false, state: {status: 'stopped'}},
        {id: 'auto_quit', name: 'Quit on Close', panel_tab: null, installed: true, state: {status: 'stopped'}},
    ],
};
const healthy = {serviceDown: false, versionMismatch: false};

test('tab order is fixed', () => eq(TABS, ['mixer', 'system', 'controls', 'tools']));

test('version mismatch wins', () => {
    eq(buildPanelModel(catalog, new Map(), 'controls', {serviceDown: true, versionMismatch: true}),
        {kind: 'version-mismatch'});
});

test('service down or no catalog', () => {
    eq(buildPanelModel(catalog, new Map(), 'controls', {serviceDown: true, versionMismatch: false}).kind,
        'service-down');
    eq(buildPanelModel(null, new Map(), 'controls', healthy).kind, 'service-down');
});

test('tabs count installed features that have a tab', () => {
    const m = buildPanelModel(catalog, new Map(), 'controls', healthy);
    eq(m.tab, 'controls');
    eq(m.tabs, [
        {id: 'mixer', count: 0, active: false},
        {id: 'system', count: 0, active: false},
        {id: 'controls', count: 1, active: true},
        {id: 'tools', count: 0, active: false},
    ]);
    eq(m.rows, [{id: 'keep_awake', name: 'Keep Awake', state: {status: 'running', active: false, until: null}}]);
    eq(m.empty, false);
});

test('live states override catalog states', () => {
    const states = new Map([['keep_awake', {status: 'running', active: true, until: 10}]]);
    eq(buildPanelModel(catalog, states, 'controls', healthy).rows[0].state.active, true);
});

test('an empty tab says so', () => {
    const m = buildPanelModel(catalog, new Map(), 'mixer', healthy);
    eq(m.rows, []);
    eq(m.empty, true);
});

test('unknown tab falls back to controls', () => {
    eq(buildPanelModel(catalog, new Map(), 'nope', healthy).tab, 'controls');
});

test('formatUntil uses local HH:MM', () => {
    eq(formatUntil(null), null);
    eq(formatUntil(undefined), null);
    eq(formatUntil(new Date(2026, 0, 1, 9, 5).getTime() / 1000), '09:05');
});

if (failures > 0)
    System.exit(1);
```

Run: `make test-extension`
Expected: FAIL — `model.js` bulunamıyor (ImportError).

- [ ] **Step 3: `model.js`'i uygula**

`extension/ubikit@furkan.github.io/panel/model.js`:
```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Pure view model for the top bar menu. No GNOME imports, so gjs can test it.

export const TABS = ['mixer', 'system', 'controls', 'tools'];
export const DEFAULT_TAB = 'controls';

/**
 * @param {object|null} catalog parsed GetCatalog() result
 * @param {Map<string, object>} states live feature states from signals
 * @param {string} activeTab the tab the user picked
 * @param {{serviceDown: boolean, versionMismatch: boolean}} health
 */
export function buildPanelModel(catalog, states, activeTab, health) {
    if (health.versionMismatch)
        return {kind: 'version-mismatch'};
    if (health.serviceDown || !catalog)
        return {kind: 'service-down'};

    const tab = TABS.includes(activeTab) ? activeTab : DEFAULT_TAB;
    const shown = catalog.features.filter(f => f.installed && TABS.includes(f.panel_tab));
    const tabs = TABS.map(id => ({
        id,
        count: shown.filter(f => f.panel_tab === id).length,
        active: id === tab,
    }));
    const rows = shown
        .filter(f => f.panel_tab === tab)
        .map(f => ({id: f.id, name: f.name, state: states.get(f.id) ?? f.state}));
    return {kind: 'ok', tab, tabs, rows, empty: rows.length === 0};
}

/** Local wall-clock time for a unix timestamp, or null. */
export function formatUntil(until) {
    if (until === null || until === undefined)
        return null;
    const date = new Date(until * 1000);
    const pad = n => String(n).padStart(2, '0');
    return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
```

- [ ] **Step 4: Testleri çalıştır**

Run: `make test-extension && npx --no-install eslint extension tests/extension`
Expected: 8 satır `ok - ...`, çıkış kodu 0; eslint çıktısız.

- [ ] **Step 5: Tam kontrol ve commit**

Run: `make check`
Expected: PASS.

```bash
git add -A
git commit -m "feat(extension): add panel view model with gjs tests and eslint"
```

### Task 8: Veri dosyaları, ikonlar ve kullanıcı düzeyi kurulum

**Files:**
- Create: `data/io.github.furkan.Ubikit1.service.in`, `data/ubikitd.service.in`, `data/io.github.furkan.Ubikit.desktop.in`, `data/icons/io.github.furkan.Ubikit.svg`, `data/icons/ubikit-symbolic.svg`, `packaging/install.sh`, `packaging/uninstall.sh`
- Modify: `Makefile`

**Interfaces:**
- Consumes: `target/release/{ubikitd,ubikit-settings}`, `data/io.github.furkan.Ubikit.gschema.xml`, `extension/ubikit@furkan.github.io/`, `target/locale/<lang>/LC_MESSAGES/ubikit.mo` (Task 12'de üretilir; yoksa atlanır), `target/locale/io.github.furkan.Ubikit.desktop.in` (Task 12; yoksa `data/` sürümü)
- Produces:
  - Kurulum yerleşimi (PREFIX varsayılanı `~/.local`): `bin/{ubikitd,ubikit-settings}`, `share/glib-2.0/schemas/`, `share/gnome-shell/extensions/ubikit@furkan.github.io/` (+ `icons/ubikit-symbolic.svg`, `locale/`), `share/dbus-1/services/io.github.furkan.Ubikit1.service`, `share/applications/io.github.furkan.Ubikit.desktop`, `share/icons/hicolor/{scalable,symbolic}/apps/`, `~/.config/systemd/user/ubikitd.service`
  - Şablon yer tutucusu: `@BINDIR@`
  - Makefile: `install`, `uninstall`, `nested-shell`

- [ ] **Step 1: Servis şablonlarını yaz**

`data/io.github.furkan.Ubikit1.service.in`:
```ini
# SPDX-License-Identifier: GPL-3.0-or-later
[D-BUS Service]
Name=io.github.furkan.Ubikit1
Exec=@BINDIR@/ubikitd
SystemdService=ubikitd.service
```

`data/ubikitd.service.in`:
```ini
# SPDX-License-Identifier: GPL-3.0-or-later
[Unit]
Description=Ubikit service
PartOf=graphical-session.target
After=graphical-session.target
StartLimitIntervalSec=60
StartLimitBurst=5

[Service]
Type=dbus
BusName=io.github.furkan.Ubikit1
ExecStart=@BINDIR@/ubikitd
# "always": a clean SIGTERM exit (systemctl kill) must also bring it back.
Restart=always
RestartSec=1
```

`data/io.github.furkan.Ubikit.desktop.in`:
```ini
[Desktop Entry]
Type=Application
Name=Ubikit
Comment=Install and configure Ubikit features
Exec=@BINDIR@/ubikit-settings
Icon=io.github.furkan.Ubikit
Terminal=false
Categories=Settings;Utility;GTK;
Keywords=utilities;mixer;monitor;keep awake;
StartupNotify=true
```
(.desktop dosyalarında `#` yorumu geçerlidir ama `msgfmt --desktop` şablonunda sorun çıkarmaması için SPDX satırı burada YOK; lisans `LICENSE` ile kapsanır.)

- [ ] **Step 2: Özgün ikonları çiz**

`data/icons/ubikit-symbolic.svg` (16×16, üç kaydırıcı):
```svg
<?xml version="1.0" encoding="UTF-8"?>
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
  <g fill="#2e3436">
    <rect x="1" y="3.25" width="14" height="1.5" rx="0.75"/>
    <rect x="1" y="7.25" width="14" height="1.5" rx="0.75"/>
    <rect x="1" y="11.25" width="14" height="1.5" rx="0.75"/>
    <circle cx="5" cy="4" r="2.25"/>
    <circle cx="11" cy="8" r="2.25"/>
    <circle cx="7" cy="12" r="2.25"/>
  </g>
</svg>
```

`data/icons/io.github.furkan.Ubikit.svg` (128×128 uygulama ikonu):
```svg
<?xml version="1.0" encoding="UTF-8"?>
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#f6743a"/>
      <stop offset="1" stop-color="#c2410c"/>
    </linearGradient>
  </defs>
  <rect x="8" y="8" width="112" height="112" rx="26" fill="url(#bg)"/>
  <g fill="#fff">
    <rect x="26" y="34" width="76" height="8" rx="4" opacity="0.85"/>
    <rect x="26" y="60" width="76" height="8" rx="4" opacity="0.85"/>
    <rect x="26" y="86" width="76" height="8" rx="4" opacity="0.85"/>
    <circle cx="46" cy="38" r="11"/>
    <circle cx="82" cy="64" r="11"/>
    <circle cx="58" cy="90" r="11"/>
  </g>
</svg>
```

- [ ] **Step 3: `packaging/install.sh`**

```bash
#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Installs Ubikit for the current user, without sudo. Run `make install`.
set -euo pipefail
shopt -s nullglob

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BINDIR="$PREFIX/bin"
DATADIR="$PREFIX/share"
UNITDIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
UUID="ubikit@furkan.github.io"
EXTDIR="$DATADIR/gnome-shell/extensions/$UUID"
APP_ID="io.github.furkan.Ubikit"

render() { sed "s|@BINDIR@|$BINDIR|g" "$1" > "$2"; }

for bin in ubikitd ubikit-settings; do
    if [[ ! -x "$ROOT/target/release/$bin" ]]; then
        echo "Missing target/release/$bin. Run 'make build' first." >&2
        exit 1
    fi
done
for bin in ubikitd ubikit-settings; do
    install -Dm755 "$ROOT/target/release/$bin" "$BINDIR/$bin"
done

install -Dm644 "$ROOT/data/$APP_ID.gschema.xml" "$DATADIR/glib-2.0/schemas/$APP_ID.gschema.xml"
glib-compile-schemas "$DATADIR/glib-2.0/schemas"

rm -rf "$EXTDIR"
mkdir -p "$EXTDIR"
cp -r "$ROOT/extension/$UUID/." "$EXTDIR/"
install -Dm644 "$ROOT/data/icons/ubikit-symbolic.svg" "$EXTDIR/icons/ubikit-symbolic.svg"

for mo in "$ROOT"/target/locale/*/LC_MESSAGES/ubikit.mo; do
    lang="$(basename "$(dirname "$(dirname "$mo")")")"
    install -Dm644 "$mo" "$DATADIR/locale/$lang/LC_MESSAGES/ubikit.mo"
    install -Dm644 "$mo" "$EXTDIR/locale/$lang/LC_MESSAGES/ubikit.mo"
done

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
render "$ROOT/data/io.github.furkan.Ubikit1.service.in" "$tmp/dbus.service"
install -Dm644 "$tmp/dbus.service" "$DATADIR/dbus-1/services/io.github.furkan.Ubikit1.service"
render "$ROOT/data/ubikitd.service.in" "$tmp/ubikitd.service"
install -Dm644 "$tmp/ubikitd.service" "$UNITDIR/ubikitd.service"
desktop_in="$ROOT/data/$APP_ID.desktop.in"
if [[ -f "$ROOT/target/locale/$APP_ID.desktop.in" ]]; then
    desktop_in="$ROOT/target/locale/$APP_ID.desktop.in"
fi
render "$desktop_in" "$tmp/app.desktop"
install -Dm644 "$tmp/app.desktop" "$DATADIR/applications/$APP_ID.desktop"
install -Dm644 "$ROOT/data/icons/$APP_ID.svg" "$DATADIR/icons/hicolor/scalable/apps/$APP_ID.svg"
install -Dm644 "$ROOT/data/icons/ubikit-symbolic.svg" "$DATADIR/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"

systemctl --user daemon-reload
# Pick up a new binary if an older one is running.
systemctl --user try-restart ubikitd.service || true

# Make sure the extension is in the enabled list, for this and future sessions.
enabled="$(gsettings get org.gnome.shell enabled-extensions)"
if [[ "$enabled" != *"'$UUID'"* ]]; then
    if [[ "$enabled" == "@as []" || "$enabled" == "[]" ]]; then
        enabled="['$UUID']"
    else
        enabled="${enabled%]}, '$UUID']"
    fi
    gsettings set org.gnome.shell enabled-extensions "$enabled"
fi

if gnome-extensions info "$UUID" >/dev/null 2>&1; then
    gnome-extensions enable "$UUID" || true
    echo "Ubikit is installed."
else
    echo "Ubikit is installed. GNOME Shell on Wayland loads new extensions in a new session:"
    echo "log out and back in to see the Ubikit icon in the top bar."
fi
```

- [ ] **Step 4: `packaging/uninstall.sh`**

```bash
#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Removes a user-level Ubikit install. --purge also deletes settings and data.
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
BINDIR="$PREFIX/bin"
DATADIR="$PREFIX/share"
UNITDIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
UUID="ubikit@furkan.github.io"
APP_ID="io.github.furkan.Ubikit"
PURGE=0
if [[ "${1:-}" == "--purge" ]]; then
    PURGE=1
fi

gnome-extensions disable "$UUID" 2>/dev/null || true
systemctl --user stop ubikitd.service 2>/dev/null || true

if (( PURGE )); then
    dconf reset -f /io/github/furkan/Ubikit/
    rm -rf "$DATADIR/ubikit"
fi

rm -f "$BINDIR/ubikitd" "$BINDIR/ubikit-settings"
rm -rf "$DATADIR/gnome-shell/extensions/$UUID"
rm -f "$DATADIR/glib-2.0/schemas/$APP_ID.gschema.xml"
glib-compile-schemas "$DATADIR/glib-2.0/schemas" 2>/dev/null || true
rm -f "$DATADIR/dbus-1/services/io.github.furkan.Ubikit1.service" \
      "$UNITDIR/ubikitd.service" \
      "$DATADIR/applications/$APP_ID.desktop" \
      "$DATADIR/icons/hicolor/scalable/apps/$APP_ID.svg" \
      "$DATADIR/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"
rm -f "$DATADIR"/locale/*/LC_MESSAGES/ubikit.mo
systemctl --user daemon-reload
echo "Ubikit is removed."
```

Run: `chmod +x packaging/install.sh packaging/uninstall.sh && bash -n packaging/install.sh && bash -n packaging/uninstall.sh`
Expected: çıktı yok (sözdizimi geçerli). `shellcheck` kuruluysa: `shellcheck packaging/*.sh` uyarısız.

- [ ] **Step 5: Makefile hedefleri**

`.PHONY`'ye `install uninstall nested-shell` ekle:
```make
install: build
	./packaging/install.sh

uninstall:
	./packaging/uninstall.sh

nested-shell:
	MUTTER_DEBUG_DUMMY_MODE_SPECS=1280x800 dbus-run-session -- sh -c \
		'echo "Nested session bus: $$DBUS_SESSION_BUS_ADDRESS"; exec gnome-shell --nested --wayland'
```

- [ ] **Step 6: Gerçek oturumda servisi doğrula**

Run (sırayla):
```bash
make install
gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.GetState keep_awake
systemctl --user is-active ubikitd
gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.SetInstalled keep_awake true
gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.Invoke keep_awake toggle '{}'
gnome-session-inhibit --list
gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.Invoke keep_awake toggle '{}'
systemctl --user kill ubikitd; sleep 3; systemctl --user is-active ubikitd
journalctl --user -u ubikitd -n 20 --no-pager
```
Expected:
- `GetState` → `('{"status":"stopped"}',)` (D-Bus aktivasyonu servisi başlatır)
- `is-active` → `active`
- İlk `toggle` → `'{"active":true,"until":null}'`; `gnome-session-inhibit --list` çıktısında `io.github.furkan.Ubikit` ve `Keep Awake is on` görünür
- İkinci `toggle` → `active:false`
- `kill` sonrası → yine `active` (Restart=always)
- journal: `serving io.github.furkan.Ubikit1 on the session bus`, `shutting down`
- (Henüz `ubikit-settings` boş bir iskelet; sihirbaz açılmaz, sorun değil.)

Son olarak durumu temizle: `gdbus call ... SetInstalled keep_awake false`.

- [ ] **Step 7: Commit**

```bash
git add -A
git commit -m "feat: add service files, icons and user-level install scripts"
```

### Task 9: GNOME Shell paneli

**Files:**
- Create: `extension/ubikit@furkan.github.io/metadata.json`, `extension/ubikit@furkan.github.io/extension.js`, `extension/ubikit@furkan.github.io/stylesheet.css`, `extension/ubikit@furkan.github.io/dbus/client.js`, `extension/ubikit@furkan.github.io/panel/indicator.js`

**Interfaces:**
- Consumes: `buildPanelModel`, `formatUntil`, `DEFAULT_TAB` (Task 7); D-Bus `GetCatalog`, `Invoke`, `OpenSettings`, `FeatureStateChanged`, `CatalogChanged`, `ApiVersion` (Task 5); kurulu ikon `icons/ubikit-symbolic.svg` (Task 8)
- Produces:
  - `UbikitClient({onCatalog(catalog), onState(id, state), onHealth({serviceDown, versionMismatch}), onError(message)})` → `refresh()`, `invoke(feature, action, args = {})`, `openSettings(page)`, `destroy()`
  - `UbikitIndicator` (PanelMenu.Button): sekmeler, Keep Awake satırı (anahtar + 15 dk / 1 sa / 3 sa / süresiz), "Ubikit Settings" girdisi, servis hatası satırı + "Restart service", sürüm uyuşmazlığı satırı
  - CSS sınıfları: `ubikit-tabs`, `ubikit-tab`, `ubikit-tab-active`, `ubikit-indent`

- [ ] **Step 1: `metadata.json` ve `stylesheet.css`**

`extension/ubikit@furkan.github.io/metadata.json`:
```json
{
  "uuid": "ubikit@furkan.github.io",
  "name": "Ubikit",
  "description": "One top bar menu for the Ubikit features you install. Requires the ubikitd service.",
  "shell-version": ["46", "47", "48"],
  "gettext-domain": "ubikit",
  "version-name": "0.1.0"
}
```

`extension/ubikit@furkan.github.io/stylesheet.css`:
```css
/* SPDX-License-Identifier: GPL-3.0-or-later */
.ubikit-tabs {
    spacing: 4px;
}

.ubikit-tab {
    padding: 4px 10px;
    border-radius: 999px;
    font-size: 0.9em;
}

.ubikit-tab-active {
    font-weight: bold;
    background-color: rgba(255, 255, 255, 0.16);
}

.ubikit-indent {
    padding-left: 32px;
}
```

- [ ] **Step 2: `dbus/client.js`**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Talks to ubikitd. Starting the proxy (or calling a method) D-Bus-activates
// the service.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

const BUS_NAME = 'io.github.furkan.Ubikit1';
const OBJECT_PATH = '/io/github/furkan/Ubikit';
export const API_VERSION = 1;

const IFACE = `<node>
  <interface name="io.github.furkan.Ubikit1">
    <method name="GetCatalog"><arg type="s" direction="out"/></method>
    <method name="Invoke">
      <arg type="s" direction="in"/>
      <arg type="s" direction="in"/>
      <arg type="s" direction="in"/>
      <arg type="s" direction="out"/>
    </method>
    <method name="OpenSettings"><arg type="s" direction="in"/></method>
    <signal name="FeatureStateChanged"><arg type="s"/><arg type="s"/></signal>
    <signal name="CatalogChanged"/>
    <property name="ApiVersion" type="u" access="read"/>
  </interface>
</node>`;

const UbikitProxy = Gio.DBusProxy.makeProxyWrapper(IFACE);

// "GDBus.Error:io.github.furkan.Ubikit1.Error.Failed: text" → "text"
function messageOf(error) {
    if (error instanceof GLib.Error && Gio.DBusError.is_remote_error(error))
        Gio.DBusError.strip_remote_error(error);
    return error.message;
}

export class UbikitClient {
    constructor({onCatalog, onState, onHealth, onError}) {
        this._callbacks = {onCatalog, onState, onHealth, onError};
        this._destroyed = false;
        this._proxy = null;
        this._signalIds = [];
        this._ownerId = 0;
        this._cancellable = new Gio.Cancellable();
        // The wrapper builds the proxy asynchronously when given a callback.
        new UbikitProxy(Gio.DBus.session, BUS_NAME, OBJECT_PATH,
            (proxy, error) => this._onProxy(proxy, error), this._cancellable);
    }

    _onProxy(proxy, error) {
        if (this._destroyed)
            return;
        if (error) {
            console.warn(`Ubikit: cannot reach the service: ${error.message}`);
            this._setHealth(true, false);
            return;
        }
        this._proxy = proxy;
        this._signalIds.push(proxy.connectSignal('CatalogChanged', () => this.refresh()));
        this._signalIds.push(proxy.connectSignal('FeatureStateChanged', (_proxy, _sender, [feature, state]) => {
            try {
                this._callbacks.onState(feature, JSON.parse(state));
            } catch (e) {
                console.warn(`Ubikit: bad state for ${feature}: ${e.message}`);
            }
        }));
        this._ownerId = proxy.connect('notify::g-name-owner', () => {
            if (proxy.g_name_owner)
                this.refresh();
            else
                this._setHealth(true, false);
        });
        this.refresh();
    }

    _setHealth(serviceDown, versionMismatch) {
        if (!this._destroyed)
            this._callbacks.onHealth({serviceDown, versionMismatch});
    }

    _versionMismatch() {
        const version = this._proxy?.ApiVersion;
        return version !== null && version !== undefined && version !== API_VERSION;
    }

    async refresh() {
        const proxy = this._proxy;
        if (!proxy || this._destroyed)
            return;
        // A known, different version means no further calls at all.
        if (this._versionMismatch()) {
            this._setHealth(false, true);
            return;
        }
        try {
            const [json] = await proxy.GetCatalogAsync();
            if (this._destroyed)
                return;
            // The property cache fills once the service is up.
            if (this._versionMismatch()) {
                this._setHealth(false, true);
                return;
            }
            const catalog = JSON.parse(json);
            this._setHealth(false, false);
            this._callbacks.onCatalog(catalog);
        } catch (e) {
            if (!this._destroyed) {
                console.warn(`Ubikit: ${e.message}`);
                this._setHealth(true, false);
            }
        }
    }

    async invoke(feature, action, args = {}) {
        if (!this._proxy || this._versionMismatch())
            return;
        try {
            await this._proxy.InvokeAsync(feature, action, JSON.stringify(args));
        } catch (e) {
            if (this._destroyed)
                return;
            this._callbacks.onError(messageOf(e));
            this.refresh();
        }
    }

    openSettings(page) {
        if (!this._proxy)
            return;
        this._proxy.OpenSettingsAsync(page).catch(e => {
            if (!this._destroyed)
                this._callbacks.onError(messageOf(e));
        });
    }

    destroy() {
        this._destroyed = true;
        this._cancellable.cancel();
        if (this._proxy) {
            for (const id of this._signalIds)
                this._proxy.disconnectSignal(id);
            if (this._ownerId)
                this._proxy.disconnect(this._ownerId);
        }
        this._signalIds = [];
        this._proxy = null;
    }
}
```

- [ ] **Step 3: `panel/indicator.js`**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// The Ubikit top bar button and its tabbed menu.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {UbikitClient} from '../dbus/client.js';
import {buildPanelModel, DEFAULT_TAB, formatUntil} from './model.js';

// Functions, so gettext runs after the extension bound its domain.
const TAB_LABELS = {
    mixer: () => _('Mixer'),
    system: () => _('System'),
    controls: () => _('Controls'),
    tools: () => _('Tools'),
};

const DURATIONS = [
    [15, () => _('For 15 minutes')],
    [60, () => _('For 1 hour')],
    [180, () => _('For 3 hours')],
    [0, () => _('Until turned off')],
];

export const UbikitIndicator = GObject.registerClass(
class UbikitIndicator extends PanelMenu.Button {
    _init(extension) {
        super._init(0.5, 'Ubikit');
        this._activeTab = DEFAULT_TAB;
        this._catalog = null;
        this._states = new Map();
        this._health = {serviceDown: false, versionMismatch: false};
        this._renderId = 0;

        const gicon = Gio.icon_new_for_string(`${extension.path}/icons/ubikit-symbolic.svg`);
        this.add_child(new St.Icon({gicon, style_class: 'system-status-icon'}));

        this._tabItem = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false});
        this._tabBox = new St.BoxLayout({x_expand: true, style_class: 'ubikit-tabs'});
        this._tabItem.add_child(this._tabBox);
        this.menu.addMenuItem(this._tabItem);

        this._content = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._content);

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction(_('Ubikit Settings'), () => this._client?.openSettings(''));

        this._client = new UbikitClient({
            onCatalog: catalog => {
                this._catalog = catalog;
                this._states = new Map(catalog.features.map(f => [f.id, f.state]));
                this._queueRender();
            },
            onState: (id, state) => {
                this._states.set(id, state);
                this._queueRender();
            },
            onHealth: health => {
                this._health = health;
                this._queueRender();
            },
            onError: message => Main.notifyError(_('Ubikit'), message),
        });
        this.menu.connect('open-state-changed', (_menu, open) => {
            if (open)
                this._client?.refresh();
        });
        this._render();
    }

    // Rebuilding inside a click handler would destroy the clicked actor.
    _queueRender() {
        if (this._renderId)
            return;
        this._renderId = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._renderId = 0;
            this._render();
            return GLib.SOURCE_REMOVE;
        });
    }

    _render() {
        const model = buildPanelModel(this._catalog, this._states, this._activeTab, this._health);
        this._tabBox.destroy_all_children();
        this._content.removeAll();
        this._tabItem.visible = model.kind === 'ok';

        if (model.kind === 'service-down') {
            this._addInfo(_('Ubikit service is not running'));
            this._content.addAction(_('Restart service'), () => this._restartService());
            return;
        }
        if (model.kind === 'version-mismatch') {
            this._addInfo(_('Version mismatch: update Ubikit'));
            return;
        }

        this._activeTab = model.tab;
        for (const tab of model.tabs) {
            const name = TAB_LABELS[tab.id]();
            const button = new St.Button({
                label: tab.count > 0 ? `${name} ${tab.count}` : name,
                style_class: tab.active ? 'button ubikit-tab ubikit-tab-active' : 'button ubikit-tab',
                x_expand: true,
                can_focus: true,
            });
            button.connect('clicked', () => {
                this._activeTab = tab.id;
                this._queueRender();
            });
            this._tabBox.add_child(button);
        }

        if (model.empty) {
            this._content.addAction(_('Install features from the Features hub…'),
                () => this._client?.openSettings('hub'));
            return;
        }
        for (const row of model.rows) {
            if (row.id === 'keep_awake')
                this._renderKeepAwake(row);
            else
                this._content.addAction(row.name, () => this._client?.openSettings(row.id));
        }
    }

    _addInfo(text) {
        this._content.addMenuItem(new PopupMenu.PopupMenuItem(text, {reactive: false}));
    }

    _restartService() {
        try {
            Gio.Subprocess.new(['systemctl', '--user', 'restart', 'ubikitd.service'], Gio.SubprocessFlags.NONE);
        } catch (e) {
            logError(e, 'Ubikit: cannot restart the service');
        }
    }

    _renderKeepAwake(row) {
        const state = row.state ?? {};
        if (state.status === 'error') {
            this._addInfo(`${row.name}: ${state.message ?? ''}`);
            this._content.addAction(_('Try again'), () => this._client?.invoke('keep_awake', 'retry'));
            return;
        }
        const active = state.active === true;
        const toggle = new PopupMenu.PopupSwitchMenuItem(row.name, active);
        const until = formatUntil(state.until);
        if (active && until)
            toggle.label.text = `${row.name} · ${_('until %s').replace('%s', until)}`;
        toggle.connect('toggled', (_item, on) =>
            this._client?.invoke('keep_awake', on ? 'activate' : 'deactivate'));
        this._content.addMenuItem(toggle);
        if (state.status !== 'running') {
            // Installed but switched off in its settings.
            toggle.setSensitive(false);
            return;
        }
        for (const [minutes, label] of DURATIONS) {
            const item = new PopupMenu.PopupMenuItem(label(), {style_class: 'ubikit-indent'});
            item.connect('activate', () => this._client?.invoke('keep_awake', 'activate', {minutes}));
            this._content.addMenuItem(item);
        }
    }

    destroy() {
        if (this._renderId) {
            GLib.source_remove(this._renderId);
            this._renderId = 0;
        }
        this._client?.destroy();
        this._client = null;
        super.destroy();
    }
});
```

- [ ] **Step 4: `extension.js`**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {UbikitIndicator} from './panel/indicator.js';

export default class UbikitExtension extends Extension {
    enable() {
        this.initTranslations('ubikit');
        this._indicator = new UbikitIndicator(this);
        Main.panel.addToStatusArea(this.uuid, this._indicator);
    }

    disable() {
        this._indicator?.destroy();
        this._indicator = null;
    }
}
```

- [ ] **Step 5: Lint ve testler**

Run: `make check`
Expected: PASS (eslint yeni dosyalarda hatasız; `new UbikitProxy(...)` sonucu kullanılmadığı için `no-new` kuralı recommended setinde YOK).

- [ ] **Step 6: İç içe Shell'de elle doğrula**

```bash
make install
make nested-shell
```
İç içe pencerede (kendi D-Bus oturumu var; servis `Exec=` ile başlar, `org.gnome.SessionManager` YOKTUR):
- Üst barda üç kaydırıcılı ikon görünür. Tıklayınca dört sekme: **Mixer · System · Controls · Tools**; Controls boş → "Install features from the Features hub…".
- Ana oturumdaki bir terminalde DEĞİL, iç içe Shell'i başlattığın terminalin çıktısında `JS ERROR` / `Ubikit:` uyarısı olmamalı (servis bulunamazsa `Ubikit service is not running` satırı beklenir).
- `make nested-shell` çıktısının ilk satırı `Nested session bus: <adres>` olur. Başka bir terminalde o adresle Keep Awake'i kur:
  `DBUS_SESSION_BUS_ADDRESS='<adres>' gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.SetInstalled keep_awake true`
  → Controls sekmesi `Controls 1` olur, Keep Awake anahtarı ve 4 süre seçeneği görünür.
- Anahtarı aç → SessionManager olmadığı için GNOME bildirimi: "GNOME did not accept the request…" ve anahtar kapalıya döner (hata yolu doğrulanır). Gerçek inhibit Task 13'te gerçek oturumda doğrulanır.
- İç içe Shell'i kapat.

- [ ] **Step 7: Commit**

```bash
git add -A
git commit -m "feat(extension): add top bar panel with Keep Awake controls"
```

### Task 10: Ayarlar uygulaması — ana pencere, Özellik Merkezi, Genel ve Keep Awake sayfaları

**Files:**
- Create: `crates/ubikit-settings/src/{request,i18n,client,labels,schemas,window,hub,general,keep_awake}.rs`
- Modify: `crates/ubikit-settings/Cargo.toml`, `crates/ubikit-settings/src/main.rs`

**Interfaces:**
- Consumes: D-Bus `GetCatalog`, `SetInstalled`, `ApplyPreset`, `ExportSettings`, `ImportSettings`, `CatalogChanged`, `ApiVersion`; GSettings `io.github.furkan.Ubikit.keep-awake`; `ubikit_core::{catalog::schema_id, paths::locale_dir}`; testlerde `ubikit_core::runtime::Runtime` + `MemoryBackend`
- Produces:
  - `request::Request::{Wizard, Page(String)}`, `Request::parse(&[String]) -> Request` (`--wizard`, `--page=<id>`, varsayılan `hub`)
  - `client::{API_VERSION, UbikitProxy, Catalog { groups, presets, features }, GroupInfo { id, name }, PresetInfo { id, name, description }, FeatureInfo { id, group, energy, permissions, support, phase, implemented, name, description, installed, state }, ImportReport { applied, skipped }, connect() -> Result<UbikitProxy<'static>, String>, load_catalog(&UbikitProxy) -> Result<Catalog, String>, error_text(&zbus::Error) -> String, has_page(&str) -> bool}`
  - `Catalog::{parse(&str) -> Result<Catalog, String>, pages(&self) -> impl Iterator<Item = &FeatureInfo>}`, `FeatureInfo::error_message(&self) -> Option<&str>`
  - `labels::{energy(&str) -> String, permission(&str) -> String, phase(u8) -> String}`
  - `schemas::open(&str) -> Option<gio::Settings>`
  - `window::{present(&adw::Application, page: &str), sidebar_entries(Option<&Catalog>) -> Vec<(String, String)>}`
  - `hub::Hub::{new(&Catalog, UbikitProxy<'static>, &adw::ToastOverlay, Rc<dyn Fn()>) -> Hub, update(&self, &Catalog), widget(&self) -> gtk::Widget}`
  - `general::{build(UbikitProxy<'static>, &adw::ApplicationWindow, &adw::ToastOverlay) -> adw::PreferencesPage, import_summary(&str) -> (String, String)}`
  - `keep_awake::build() -> gtk::Widget`
  - Uygulama kimliği `io.github.furkan.Ubikit` (tek örnek; ikinci çağrı mevcut pencereye yönlenir)

- [ ] **Step 1: Bağımlılıklar**

`crates/ubikit-settings/Cargo.toml`:
```toml
[package]
name = "ubikit-settings"
description = "Ubikit settings and Features hub"
version.workspace = true
edition.workspace = true
license.workspace = true
rust-version.workspace = true

[dependencies]
ubikit-core.workspace = true
adw.workspace = true
futures-util.workspace = true
gettext-rs.workspace = true
gio.workspace = true
glib.workspace = true
gtk.workspace = true
serde.workspace = true
serde_json.workspace = true
zbus.workspace = true
```

- [ ] **Step 2: Saf modüllerin testlerini yaz (başarısız)**

`crates/ubikit-settings/src/request.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_pages_and_wizard() {
        assert_eq!(Request::parse(&args(&[])), Request::Page("hub".into()));
        assert_eq!(Request::parse(&args(&["--page=keep_awake"])), Request::Page("keep_awake".into()));
        assert_eq!(Request::parse(&args(&["--page="])), Request::Page("hub".into()));
        assert_eq!(Request::parse(&args(&["--wizard"])), Request::Wizard);
        assert_eq!(Request::parse(&args(&["--page=general", "--wizard"])), Request::Wizard);
    }
}
```

`crates/ubikit-settings/src/labels.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ids_get_labels_and_unknown_pass_through() {
        assert_eq!(energy("idle"), "Idle when unused");
        assert_eq!(permission("polkit"), "Administrator");
        assert_eq!(energy("future"), "future");
        assert_eq!(permission("future"), "future");
        assert_eq!(phase(3), "Coming soon · Phase 3");
    }
}
```
(Testler çeviri alanı bağlanmadan çalışır; `gettext` msgid'i döndürür.)

`crates/ubikit-settings/src/client.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use ubikit_core::runtime::Runtime;
    use ubikit_core::settings::MemoryBackend;

    /// The exact JSON ubikitd sends, built by the core itself.
    fn core_catalog() -> Value {
        Runtime::new(MemoryBackend::with_defaults(), Vec::new()).catalog_json(&|s: &str| s.to_string())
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
        assert_eq!(c.groups.len(), 8);
        assert_eq!(c.presets.len(), 3);
        assert_eq!(c.features.len(), ubikit_core::catalog::CATALOG.len());
        assert_eq!(c.pages().count(), 0);
        assert!(Catalog::parse("[]").is_err());
    }

    #[test]
    fn pages_need_install_implementation_and_a_page() {
        let c = edit("keep_awake", |f| {
            f["installed"] = json!(true);
            f["implemented"] = json!(true);
        });
        assert_eq!(c.pages().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["keep_awake"]);
        let c = edit("keep_awake", |f| f["installed"] = json!(true));
        assert_eq!(c.pages().count(), 0);
        assert!(has_page("keep_awake"));
        assert!(!has_page("mixer"));
    }

    #[test]
    fn error_message_only_in_error_state() {
        let c = edit("keep_awake", |f| f["state"] = json!({"status": "error", "message": "boom"}));
        let ka = c.features.iter().find(|f| f.id == "keep_awake").unwrap();
        assert_eq!(ka.error_message(), Some("boom"));
        let mixer = c.features.iter().find(|f| f.id == "mixer").unwrap();
        assert_eq!(mixer.error_message(), None);
    }
}
```

`crates/ubikit-settings/src/general.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_summary_lists_skipped_keys() {
        assert_eq!(
            import_summary(r#"{"applied": 7, "skipped": []}"#),
            ("Settings imported".to_string(), "Settings applied: 7".to_string())
        );
        let (_, body) = import_summary(r#"{"applied": 2, "skipped": ["a/b", "c/d"]}"#);
        assert!(body.starts_with("Settings applied: 2\n\n"));
        assert!(body.ends_with("a/b\nc/d"));
        assert_eq!(import_summary("nope").0, "Import failed");
    }
}
```

`crates/ubikit-settings/src/main.rs` (geçici olarak yalnızca modülleri derlemek için):
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-settings: the Features hub, feature settings and the first-run wizard.

mod client;
mod general;
mod labels;
mod request;

fn main() {}
```

Run: `cargo test -p ubikit-settings`
Expected: FAIL — `Request`, `energy`, `Catalog`, `import_summary` bulunamıyor.

- [ ] **Step 3: `request.rs`, `labels.rs`, `i18n.rs`, `schemas.rs`**

`request.rs` (test modülünün ÜSTÜNE):
```rust
//! Command-line requests, forwarded to the running instance by GApplication.

#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    Wizard,
    Page(String),
}

impl Request {
    pub fn parse(args: &[String]) -> Request {
        let mut request = Request::Page("hub".into());
        for arg in args {
            if arg == "--wizard" {
                return Request::Wizard;
            }
            if let Some(page) = arg.strip_prefix("--page=") {
                if !page.is_empty() {
                    request = Request::Page(page.to_string());
                }
            }
        }
        request
    }
}
```

`labels.rs` (test modülünün ÜSTÜNE):
```rust
//! Human labels for catalog enum values.

use gettextrs::gettext;

pub fn energy(id: &str) -> String {
    match id {
        "idle" => gettext("Idle when unused"),
        "polling" => gettext("Checks periodically"),
        "input" => gettext("Reads input events"),
        "pointer" => gettext("Follows the pointer"),
        "capture" => gettext("Captures while on"),
        other => other.to_string(),
    }
}

pub fn permission(id: &str) -> String {
    match id {
        "input_group" => gettext("Input devices"),
        "uinput" => gettext("Virtual input"),
        "i2c" => gettext("Display control"),
        "polkit" => gettext("Administrator"),
        "portal_screencast" => gettext("Screen capture"),
        "camera" => gettext("Camera"),
        other => other.to_string(),
    }
}

pub fn phase(phase: u8) -> String {
    gettext("Coming soon · Phase {}").replace("{}", &phase.to_string())
}
```

`i18n.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

use gettextrs::{bind_textdomain_codeset, bindtextdomain, setlocale, textdomain, LocaleCategory};

pub const DOMAIN: &str = "ubikit";

pub fn init() {
    let exe = std::env::current_exe().ok();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let dir = ubikit_core::paths::locale_dir(exe.as_deref(), home.as_deref(), std::env::var_os("UBIKIT_LOCALEDIR"));
    setlocale(LocaleCategory::LcAll, "");
    if let Err(e) = bindtextdomain(DOMAIN, dir) {
        eprintln!("ubikit-settings: cannot bind translations: {e}");
    }
    let _ = bind_textdomain_codeset(DOMAIN, "UTF-8");
    let _ = textdomain(DOMAIN);
}
```

`schemas.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later

/// Opens an installed GSettings schema; `None` instead of aborting when it is missing.
pub fn open(schema_id: &str) -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(schema_id, true)?;
    Some(gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None))
}
```

- [ ] **Step 4: `client.rs`** (test modülünün ÜSTÜNE)

```rust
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
    #[zbus(signal)]
    fn catalog_changed(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn api_version(&self) -> zbus::Result<u32>;
}

#[derive(Clone, Debug, Deserialize)]
pub struct Catalog {
    pub groups: Vec<GroupInfo>,
    pub presets: Vec<PresetInfo>,
    pub features: Vec<FeatureInfo>,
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
    pub fn parse(text: &str) -> Result<Catalog, String> {
        serde_json::from_str(text).map_err(|e| format!("{}: {e}", gettext("Unexpected reply from the Ubikit service")))
    }

    /// Installed, implemented features that have their own settings page.
    pub fn pages(&self) -> impl Iterator<Item = &FeatureInfo> {
        self.features.iter().filter(|f| f.installed && f.implemented && has_page(&f.id))
    }
}

impl FeatureInfo {
    /// The start error the service reported, if any.
    pub fn error_message(&self) -> Option<&str> {
        (self.state["status"] == "error").then(|| self.state["message"].as_str().unwrap_or_default())
    }
}

/// Features with a page in this app.
pub fn has_page(id: &str) -> bool {
    matches!(id, "keep_awake")
}

/// Connects to ubikitd (D-Bus activating it) and checks the API version.
pub async fn connect() -> Result<UbikitProxy<'static>, String> {
    let unreachable = |e: &dyn std::fmt::Display| format!("{}: {e}", gettext("Cannot reach the Ubikit service"));
    let conn = zbus::Connection::session().await.map_err(|e| unreachable(&e))?;
    let proxy = UbikitProxy::new(&conn).await.map_err(|e| unreachable(&e))?;
    match proxy.api_version().await {
        Ok(API_VERSION) => Ok(proxy),
        Ok(other) => Err(gettext("The Ubikit service uses API version {}, but this app needs version {}.")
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
```

- [ ] **Step 5: `general.rs`** (test modülünün ÜSTÜNE)

```rust
//! General page: export and import settings.

use adw::prelude::*;
use gettextrs::gettext;

use crate::client::{self, ImportReport, UbikitProxy};

pub fn build(
    proxy: UbikitProxy<'static>,
    window: &adw::ApplicationWindow,
    toast: &adw::ToastOverlay,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Back Up Settings"))
        .description(gettext("Move your Ubikit setup to another computer or restore it later."))
        .build();

    let export = button_row(
        &group,
        &gettext("Export Settings"),
        &gettext("Save every Ubikit setting to a JSON file."),
        &gettext("Export…"),
    );
    let (weak, export_proxy, toast) = (window.downgrade(), proxy.clone(), toast.clone());
    export.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            export_to_file(&window, export_proxy.clone(), toast.clone());
        }
    });

    let import = button_row(
        &group,
        &gettext("Import Settings"),
        &gettext("Replace your settings with a saved file. A file that is not valid changes nothing."),
        &gettext("Import…"),
    );
    let weak = window.downgrade();
    import.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            import_from_file(&window, proxy.clone());
        }
    });

    page.add(&group);
    page
}

fn button_row(group: &adw::PreferencesGroup, title: &str, subtitle: &str, label: &str) -> gtk::Button {
    let row = adw::ActionRow::builder().title(title).subtitle(subtitle).use_markup(false).build();
    let button = gtk::Button::builder().label(label).valign(gtk::Align::Center).build();
    row.add_suffix(&button);
    group.add(&row);
    button
}

fn json_filter() -> gtk::FileFilter {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(&gettext("Ubikit settings (JSON)")));
    filter.add_pattern("*.json");
    filter
}

fn export_to_file(window: &adw::ApplicationWindow, proxy: UbikitProxy<'static>, toast: adw::ToastOverlay) {
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Export Settings"))
        .initial_name("ubikit-settings.json")
        .default_filter(&json_filter())
        .modal(true)
        .build();
    dialog.save(Some(window), gio::Cancellable::NONE, move |result| {
        // Cancelling the dialog is not an error.
        let Some(path) = result.ok().and_then(|file| file.path()) else { return };
        glib::spawn_future_local(async move {
            let outcome = match proxy.export_settings().await {
                Ok(json) => std::fs::write(&path, json).map_err(|e| e.to_string()),
                Err(e) => Err(client::error_text(&e)),
            };
            let text = match outcome {
                Ok(()) => gettext("Settings exported"),
                Err(e) => format!("{}: {e}", gettext("Export failed")),
            };
            toast.add_toast(adw::Toast::new(&glib::markup_escape_text(&text)));
        });
    });
}

fn import_from_file(window: &adw::ApplicationWindow, proxy: UbikitProxy<'static>) {
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Import Settings"))
        .default_filter(&json_filter())
        .modal(true)
        .build();
    let weak = window.downgrade();
    dialog.open(Some(window), gio::Cancellable::NONE, move |result| {
        let Some(path) = result.ok().and_then(|file| file.path()) else { return };
        glib::spawn_future_local(async move {
            let (heading, body) = match std::fs::read_to_string(&path) {
                Err(e) => (gettext("Import failed"), e.to_string()),
                Ok(text) => match proxy.import_settings(&text).await {
                    Ok(report) => import_summary(&report),
                    Err(e) => (gettext("Import failed"), client::error_text(&e)),
                },
            };
            let alert = adw::AlertDialog::new(Some(&heading), Some(&body));
            alert.add_response("close", &gettext("Close"));
            alert.present(weak.upgrade().as_ref());
        });
    });
}

/// Heading and body for the import result dialog.
pub fn import_summary(report_json: &str) -> (String, String) {
    let report: ImportReport = match serde_json::from_str(report_json) {
        Ok(report) => report,
        Err(e) => return (gettext("Import failed"), e.to_string()),
    };
    let applied = gettext("Settings applied: {}").replace("{}", &report.applied.to_string());
    let body = if report.skipped.is_empty() {
        applied
    } else {
        format!(
            "{applied}\n\n{}\n{}",
            gettext("Skipped because this version does not know them:"),
            report.skipped.join("\n")
        )
    };
    (gettext("Settings imported"), body)
}
```

- [ ] **Step 6: Saf testleri çalıştır**

`main.rs`'deki modül listesine `mod i18n; mod schemas;` ekle (`fn main() {}` hâlâ duruyor).

Run: `cargo test -p ubikit-settings`
Expected: PASS — request 1, labels 1, client 3, general 1 = 6 test. (Henüz kullanılmayan öğeler için `dead_code` uyarıları bu adımda normaldir; Step 9'da kaybolur.)

- [ ] **Step 7: `keep_awake.rs` ve `hub.rs`**

`crates/ubikit-settings/src/keep_awake.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Keep Awake settings, bound straight to GSettings; ubikitd follows changes.

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::catalog::schema_id;

use crate::schemas;

pub fn build() -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id("keep_awake")) else {
        return adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title(gettext("Settings Are Missing"))
            .description(gettext("Reinstall Ubikit to restore its settings."))
            .build()
            .upcast();
    };
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Keep Awake"))
        .description(gettext("Turn it on from the Controls tab of the Ubikit menu in the top bar."))
        .build();

    let enabled = adw::SwitchRow::builder()
        .title(gettext("Enabled"))
        .subtitle(gettext("When off, Keep Awake stays installed but does nothing."))
        .build();
    settings.bind("enabled", &enabled, "active").build();

    let duration = adw::SpinRow::builder()
        .title(gettext("Default Duration"))
        .subtitle(gettext("Minutes. 0 keeps the computer awake until you turn it off."))
        .adjustment(&gtk::Adjustment::new(0.0, 0.0, 1440.0, 5.0, 30.0, 0.0))
        .build();
    settings.bind("default-duration-minutes", &duration, "value").build();

    let idle = adw::SwitchRow::builder()
        .title(gettext("Prevent Screen Dimming"))
        .subtitle(gettext("Keep the screen on and unlocked."))
        .build();
    settings.bind("prevent-idle", &idle, "active").build();

    let suspend = adw::SwitchRow::builder()
        .title(gettext("Prevent Suspend"))
        .subtitle(gettext("Keep the computer from going to sleep."))
        .build();
    settings.bind("prevent-suspend", &suspend, "active").build();

    group.add(&enabled);
    group.add(&duration);
    group.add(&idle);
    group.add(&suspend);
    let page = adw::PreferencesPage::new();
    page.add(&group);
    page.upcast()
}
```

`crates/ubikit-settings/src/hub.rs`:
```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The Features hub: presets and an install switch for every feature.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;

use crate::client::{self, Catalog, FeatureInfo, UbikitProxy};
use crate::labels;

type Installed = Rc<RefCell<HashMap<String, bool>>>;

pub struct Hub {
    page: adw::PreferencesPage,
    rows: HashMap<String, (adw::ActionRow, gtk::Switch)>,
    /// What the service last reported (or what we just asked for). Switch
    /// handlers ignore changes that only mirror it.
    installed: Installed,
}

impl Hub {
    pub fn new(
        catalog: &Catalog,
        proxy: UbikitProxy<'static>,
        toast: &adw::ToastOverlay,
        reload: Rc<dyn Fn()>,
    ) -> Hub {
        let page = adw::PreferencesPage::new();
        page.add(&presets_group(catalog, &proxy, toast));
        let installed: Installed = Rc::new(RefCell::new(HashMap::new()));
        let mut rows = HashMap::new();
        for group in &catalog.groups {
            let section = adw::PreferencesGroup::builder().title(group.name.as_str()).build();
            for feature in catalog.features.iter().filter(|f| f.group == group.id) {
                let row = adw::ActionRow::builder()
                    .title(feature.name.as_str())
                    .subtitle(feature.description.as_str())
                    .use_markup(false)
                    .build();
                if feature.support == "none" {
                    row.set_sensitive(false);
                    row.add_suffix(&badge(&gettext("Not available on Ubuntu"), "dim-label"));
                } else {
                    row.add_suffix(&badges(feature));
                    if feature.implemented {
                        let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
                        connect_install(&switch, &feature.id, &proxy, toast, &installed, &reload);
                        row.add_suffix(&switch);
                        row.set_activatable_widget(Some(&switch));
                        rows.insert(feature.id.clone(), (row.clone(), switch));
                    } else {
                        row.add_suffix(&badge(&labels::phase(feature.phase), "accent"));
                    }
                }
                section.add(&row);
            }
            page.add(&section);
        }
        let hub = Hub { page, rows, installed };
        hub.update(catalog);
        hub
    }

    pub fn widget(&self) -> gtk::Widget {
        self.page.clone().upcast()
    }

    /// Mirrors installed states and start errors without rebuilding the page,
    /// so the scroll position survives.
    pub fn update(&self, catalog: &Catalog) {
        for feature in &catalog.features {
            let Some((row, switch)) = self.rows.get(&feature.id) else { continue };
            self.installed.borrow_mut().insert(feature.id.clone(), feature.installed);
            switch.set_active(feature.installed);
            match feature.error_message() {
                Some(message) => row.set_subtitle(&format!("{} — {message}", feature.description)),
                None => row.set_subtitle(&feature.description),
            }
        }
    }
}

fn connect_install(
    switch: &gtk::Switch,
    id: &str,
    proxy: &UbikitProxy<'static>,
    toast: &adw::ToastOverlay,
    installed: &Installed,
    reload: &Rc<dyn Fn()>,
) {
    let (id, proxy, toast, installed, reload) =
        (id.to_string(), proxy.clone(), toast.clone(), installed.clone(), reload.clone());
    switch.connect_state_set(move |_, on| {
        if installed.borrow().get(&id) == Some(&on) {
            return glib::Propagation::Proceed;
        }
        installed.borrow_mut().insert(id.clone(), on);
        let (id, proxy, toast, reload) = (id.clone(), proxy.clone(), toast.clone(), reload.clone());
        glib::spawn_future_local(async move {
            // Success arrives as CatalogChanged; on failure, show why and resync.
            if let Err(e) = proxy.set_installed(&id, on).await {
                toast.add_toast(adw::Toast::new(&glib::markup_escape_text(&client::error_text(&e))));
                reload();
            }
        });
        glib::Propagation::Proceed
    });
}

fn presets_group(catalog: &Catalog, proxy: &UbikitProxy<'static>, toast: &adw::ToastOverlay) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Presets"))
        .description(gettext(
            "A starting point. Applying one installs its features and uninstalls the rest; their settings are kept.",
        ))
        .build();
    for preset in &catalog.presets {
        let row = adw::ActionRow::builder()
            .title(preset.name.as_str())
            .subtitle(preset.description.as_str())
            .use_markup(false)
            .build();
        let apply = gtk::Button::builder().label(gettext("Apply")).valign(gtk::Align::Center).build();
        let (id, proxy, toast) = (preset.id.clone(), proxy.clone(), toast.clone());
        apply.connect_clicked(move |_| {
            let (id, proxy, toast) = (id.clone(), proxy.clone(), toast.clone());
            glib::spawn_future_local(async move {
                let text = match proxy.apply_preset(&id).await {
                    Ok(()) => gettext("Preset applied"),
                    Err(e) => client::error_text(&e),
                };
                toast.add_toast(adw::Toast::new(&glib::markup_escape_text(&text)));
            });
        });
        row.add_suffix(&apply);
        group.add(&row);
    }
    group
}

fn badge(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder().label(text).css_classes(["caption", class]).valign(gtk::Align::Center).build()
}

fn badges(feature: &FeatureInfo) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_valign(gtk::Align::Center);
    row.append(&badge(&labels::energy(&feature.energy), "dim-label"));
    for permission in &feature.permissions {
        row.append(&badge(&labels::permission(permission), "warning"));
    }
    row
}
```

- [ ] **Step 8: `window.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The main window: a sidebar of pages and the selected page.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use futures_util::StreamExt;
use gettextrs::gettext;

use crate::client::{self, Catalog, UbikitProxy};
use crate::{general, hub, keep_awake};

thread_local! {
    static WINDOW: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct State {
    proxy: Option<UbikitProxy<'static>>,
    catalog: Option<Catalog>,
    error: Option<String>,
    page: String,
}

pub struct Ui {
    window: adw::ApplicationWindow,
    toast: adw::ToastOverlay,
    split: adw::NavigationSplitView,
    sidebar: gtk::ListBox,
    content: adw::NavigationPage,
    body: adw::ToolbarView,
    hub: RefCell<Option<hub::Hub>>,
    state: RefCell<State>,
}

/// Shows the main window on `page`, creating it on first use.
pub fn present(app: &adw::Application, page: &str) {
    let ui = WINDOW.with(|w| w.borrow().clone()).unwrap_or_else(|| {
        let ui = Ui::new(app);
        WINDOW.with(|w| *w.borrow_mut() = Some(ui.clone()));
        ui.connect();
        ui
    });
    ui.state.borrow_mut().page = page.to_string();
    ui.render();
    ui.window.present();
}

/// Sidebar pages: the hub, General, then each installed feature with settings.
pub fn sidebar_entries(catalog: Option<&Catalog>) -> Vec<(String, String)> {
    let mut entries = vec![("hub".to_string(), gettext("Features")), ("general".to_string(), gettext("General"))];
    if let Some(catalog) = catalog {
        entries.extend(catalog.pages().map(|f| (f.id.clone(), f.name.clone())));
    }
    entries
}

impl Ui {
    fn new(app: &adw::Application) -> Rc<Ui> {
        let sidebar = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_top_bar(&adw::HeaderBar::new());
        sidebar_view.set_content(Some(&gtk::ScrolledWindow::builder().child(&sidebar).vexpand(true).build()));
        let sidebar_page = adw::NavigationPage::builder().title("Ubikit").child(&sidebar_view).build();

        let body = adw::ToolbarView::new();
        body.add_top_bar(&adw::HeaderBar::new());
        let content = adw::NavigationPage::builder().title(gettext("Features")).child(&body).build();

        let split = adw::NavigationSplitView::builder().sidebar(&sidebar_page).content(&content).build();
        let toast = adw::ToastOverlay::new();
        toast.set_child(Some(&split));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Ubikit")
            .default_width(920)
            .default_height(680)
            .content(&toast)
            .build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            600.0,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        window.add_breakpoint(narrow);

        let ui = Rc::new(Ui {
            window,
            toast,
            split,
            sidebar,
            content,
            body,
            hub: RefCell::new(None),
            state: RefCell::new(State::default()),
        });
        let weak = Rc::downgrade(&ui);
        ui.sidebar.connect_row_activated(move |_, row| {
            let Some(ui) = weak.upgrade() else { return };
            ui.state.borrow_mut().page = row.widget_name().to_string();
            ui.split.set_show_content(true);
            ui.schedule_render();
        });
        ui.window.connect_close_request(|_| {
            WINDOW.with(|w| w.borrow_mut().take());
            glib::Propagation::Proceed
        });
        ui
    }

    /// Connects to ubikitd, loads the catalog and follows CatalogChanged.
    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let proxy = match client::connect().await {
                Ok(proxy) => proxy,
                Err(e) => {
                    if let Some(ui) = weak.upgrade() {
                        ui.state.borrow_mut().error = Some(e);
                        ui.render();
                    }
                    return;
                }
            };
            if let Some(ui) = weak.upgrade() {
                ui.state.borrow_mut().proxy = Some(proxy.clone());
                ui.reload().await;
            }
            let Ok(mut changes) = proxy.receive_catalog_changed().await else { return };
            while changes.next().await.is_some() {
                let Some(ui) = weak.upgrade() else { break };
                ui.reload().await;
            }
        });
    }

    async fn reload(self: &Rc<Self>) {
        let Some(proxy) = self.state.borrow().proxy.clone() else { return };
        let result = client::load_catalog(&proxy).await;
        {
            let mut state = self.state.borrow_mut();
            match result {
                Ok(catalog) => {
                    state.catalog = Some(catalog);
                    state.error = None;
                }
                Err(e) => state.error = Some(e),
            }
        }
        self.render();
    }

    fn reloader(self: &Rc<Self>) -> Rc<dyn Fn()> {
        let weak = Rc::downgrade(self);
        Rc::new(move || {
            if let Some(ui) = weak.upgrade() {
                glib::spawn_future_local(async move { ui.reload().await });
            }
        })
    }

    /// Re-renders after the current signal handler returns, so the widget
    /// that triggered it is not destroyed mid-emission.
    fn schedule_render(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(ui) = weak.upgrade() {
                ui.render();
            }
        });
    }

    fn render(self: &Rc<Self>) {
        let (proxy, catalog, error, requested) = {
            let s = self.state.borrow();
            (s.proxy.clone(), s.catalog.clone(), s.error.clone(), s.page.clone())
        };
        let entries = sidebar_entries(catalog.as_ref());
        let page = if entries.iter().any(|(id, _)| *id == requested) { requested } else { "hub".to_string() };

        self.sidebar.remove_all();
        for (id, title) in &entries {
            let label = gtk::Label::builder()
                .label(title.as_str())
                .xalign(0.0)
                .margin_top(10)
                .margin_bottom(10)
                .margin_start(6)
                .build();
            let row = gtk::ListBoxRow::builder().name(id.as_str()).child(&label).build();
            self.sidebar.append(&row);
            if *id == page {
                self.sidebar.select_row(Some(&row));
            }
        }
        let title = entries.iter().find(|(id, _)| *id == page).map(|(_, t)| t.clone()).unwrap_or_default();
        self.content.set_title(&title);

        let widget = match (error, proxy, catalog) {
            (Some(message), _, _) => self.error_page(&message),
            (None, Some(proxy), Some(catalog)) => self.page_widget(&page, proxy, &catalog),
            _ => gtk::Spinner::builder()
                .spinning(true)
                .width_request(32)
                .height_request(32)
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .build()
                .upcast(),
        };
        self.body.set_content(Some(&widget));
    }

    fn page_widget(self: &Rc<Self>, page: &str, proxy: UbikitProxy<'static>, catalog: &Catalog) -> gtk::Widget {
        match page {
            "general" => general::build(proxy, &self.window, &self.toast).upcast(),
            "keep_awake" => keep_awake::build(),
            _ => {
                let mut slot = self.hub.borrow_mut();
                let hub = slot.get_or_insert_with(|| hub::Hub::new(catalog, proxy, &self.toast, self.reloader()));
                hub.update(catalog);
                hub.widget()
            }
        }
    }

    fn error_page(self: &Rc<Self>, message: &str) -> gtk::Widget {
        let retry = gtk::Button::builder()
            .label(gettext("Try Again"))
            .css_classes(["pill", "suggested-action"])
            .halign(gtk::Align::Center)
            .build();
        let weak = Rc::downgrade(self);
        retry.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let has_proxy = {
                let mut state = ui.state.borrow_mut();
                state.error = None;
                state.proxy.is_some()
            };
            ui.schedule_render();
            if has_proxy {
                glib::spawn_future_local(async move { ui.reload().await });
            } else {
                ui.connect();
            }
        });
        adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title(gettext("Ubikit Service Unavailable"))
            .description(glib::markup_escape_text(message))
            .child(&retry)
            .build()
            .upcast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ubikit_core::runtime::Runtime;
    use ubikit_core::settings::MemoryBackend;

    #[test]
    fn sidebar_lists_hub_general_and_feature_pages() {
        let ids = |c: Option<&Catalog>| sidebar_entries(c).into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        assert_eq!(ids(None), ["hub", "general"]);

        let mut v = Runtime::new(MemoryBackend::with_defaults(), Vec::new()).catalog_json(&|s: &str| s.to_string());
        for f in v["features"].as_array_mut().unwrap() {
            if f["id"] == "keep_awake" {
                f["installed"] = true.into();
                f["implemented"] = true.into();
            }
        }
        let catalog = Catalog::parse(&v.to_string()).unwrap();
        assert_eq!(ids(Some(&catalog)), ["hub", "general", "keep_awake"]);
    }
}
```

- [ ] **Step 9: `main.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-settings: the Features hub, feature settings and the first-run wizard.

mod client;
mod general;
mod hub;
mod i18n;
mod keep_awake;
mod labels;
mod request;
mod schemas;
mod window;

use adw::prelude::*;

use request::Request;

const APP_ID: &str = "io.github.furkan.Ubikit";

fn main() -> glib::ExitCode {
    i18n::init();
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_command_line(|app, cmdline| {
        let args: Vec<String> =
            cmdline.arguments().iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        match Request::parse(&args) {
            // Shown as the hub until the wizard exists.
            Request::Wizard => window::present(app, "hub"),
            Request::Page(page) => window::present(app, &page),
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}
```

- [ ] **Step 10: Testler ve lint**

Run: `cargo fmt --all && make check`
Expected: PASS — ubikit-settings 7 test (request 1, labels 1, client 3, general 1, window 1), clippy uyarısız.

- [ ] **Step 11: Elle doğrula (gerçek oturum)**

```bash
make install
ubikit-settings
```
Expected:
- Pencere: kenar çubuğunda **Features**, **General**. Features sayfasında üstte 3 ön ayar, altında 8 grup. Keep Awake satırında anahtar; `Mixer` gibi satırlarda "Coming soon · Phase 1"; `Maximize Windows` gri ve "Not available on Ubuntu". Rozetler: enerji (gri) ve izin (sarı).
- Keep Awake anahtarını aç → kenar çubuğuna **Keep Awake** eklenir; `gdbus call ... GetState keep_awake` → `running`. Sayfa kaydırma konumu korunur.
- Keep Awake sayfası: dört satır; "Default Duration"ı 30 yap → `gsettings get io.github.furkan.Ubikit.keep-awake default-duration-minutes` → `uint32 30`.
- General → Export… → dosya kaydedilir, "Settings exported" bildirimi. Import… → aynı dosya → "Settings imported / Settings applied: 7".
- Pencere açıkken ikinci kez `ubikit-settings --page=general` → mevcut pencere General'e geçer (yeni pencere açılmaz).
- `systemctl --user stop ubikitd` sonrası yeni `ubikit-settings` → D-Bus aktivasyonu servisi yeniden başlatır, pencere normal açılır.

- [ ] **Step 12: Commit**

```bash
git add -A
git commit -m "feat(settings): add main window, Features hub and settings pages"
```

### Task 11: İlk kurulum sihirbazı

**Files:**
- Create: `crates/ubikit-settings/src/wizard.rs`
- Modify: `crates/ubikit-settings/src/client.rs`, `crates/ubikit-settings/src/main.rs`

**Interfaces:**
- Consumes: `client::{connect, load_catalog, error_text, Catalog}`, `labels::permission`, `schemas::open`, `window::present`, `ROOT_SCHEMA`, `KEY_HAS_ONBOARDED`
- Produces:
  - `PresetInfo.features: Vec<String>`, `Catalog::preset_permissions(&self, preset: &str) -> Vec<String>` (önayarın UYGULANMIŞ özelliklerinin izinleri, katalog sırasıyla, tekrarsız)
  - `wizard::present(&adw::Application)`: Hoş geldin → Başlangıç seçimi → (gerekirse) İzinler → Bitti; Bitti'de `has-onboarded = true`; "Kendim seçeceğim" seçildiyse ana pencere `hub` sayfasında açılır

- [ ] **Step 1: `preset_permissions` testini yaz (başarısız)**

`client.rs` test modülüne ekle:
```rust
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
```

Run: `cargo test -p ubikit-settings preset_permissions`
Expected: FAIL — `preset_permissions` bulunamıyor.

- [ ] **Step 2: Uygula**

`client.rs` içinde `PresetInfo`'ya alan ekle:
```rust
    pub features: Vec<String>,
```
`impl Catalog` içine ekle:
```rust
    /// Permissions the preset's implemented features need, catalog order, no repeats.
    pub fn preset_permissions(&self, preset: &str) -> Vec<String> {
        let Some(preset) = self.presets.iter().find(|p| p.id == preset) else { return Vec::new() };
        let mut out: Vec<String> = Vec::new();
        for feature in self.features.iter().filter(|f| f.implemented && preset.features.contains(&f.id)) {
            for permission in &feature.permissions {
                if !out.contains(permission) {
                    out.push(permission.clone());
                }
            }
        }
        out
    }
```

Run: `cargo test -p ubikit-settings`
Expected: PASS (8 test).

- [ ] **Step 3: `wizard.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! First-run wizard: welcome, a starting preset, permissions (only when the
//! choice needs any), done.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::catalog::ROOT_SCHEMA;
use ubikit_core::settings::KEY_HAS_ONBOARDED;

use crate::client::{self, Catalog, UbikitProxy};
use crate::{labels, schemas, window, APP_ID};

struct Wizard {
    app: adw::Application,
    window: adw::Window,
    nav: adw::NavigationView,
    toast: adw::ToastOverlay,
    proxy: RefCell<Option<UbikitProxy<'static>>>,
    catalog: RefCell<Option<Catalog>>,
    /// The chosen preset; `None` means "I'll choose myself".
    choice: RefCell<Option<String>>,
}

pub fn present(app: &adw::Application) {
    let nav = adw::NavigationView::new();
    let toast = adw::ToastOverlay::new();
    toast.set_child(Some(&nav));
    let window = adw::Window::builder()
        .application(app)
        .title(gettext("Welcome to Ubikit"))
        .default_width(560)
        .default_height(600)
        .content(&toast)
        .build();
    let wizard = Rc::new(Wizard {
        app: app.clone(),
        window: window.clone(),
        nav,
        toast,
        proxy: RefCell::new(None),
        catalog: RefCell::new(None),
        choice: RefCell::new(None),
    });
    wizard.nav.add(&wizard.welcome_page());
    window.present();

    let weak = Rc::downgrade(&wizard);
    glib::spawn_future_local(async move {
        let Ok(proxy) = client::connect().await else { return };
        let catalog = client::load_catalog(&proxy).await.ok();
        if let Some(wizard) = weak.upgrade() {
            *wizard.proxy.borrow_mut() = Some(proxy);
            *wizard.catalog.borrow_mut() = catalog;
        }
    });
}

/// One wizard step: content with a single action button underneath.
fn step(
    tag: &str,
    title: &str,
    content: &impl IsA<gtk::Widget>,
    action: &str,
    on_action: impl Fn() + 'static,
) -> adw::NavigationPage {
    let button = gtk::Button::builder()
        .label(action)
        .css_classes(["pill", "suggested-action"])
        .halign(gtk::Align::Center)
        .margin_top(12)
        .margin_bottom(24)
        .build();
    button.connect_clicked(move |_| on_action());
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(content));
    view.add_bottom_bar(&button);
    adw::NavigationPage::builder().tag(tag).title(title).child(&view).build()
}

impl Wizard {
    fn welcome_page(self: &Rc<Self>) -> adw::NavigationPage {
        let status = adw::StatusPage::builder()
            .icon_name(APP_ID)
            .title(gettext("Welcome to Ubikit"))
            .description(gettext(
                "One top bar menu for the tools you choose. Install only what you use; nothing leaves your computer.",
            ))
            .build();
        let weak = Rc::downgrade(self);
        step("welcome", &gettext("Welcome"), &status, &gettext("Get Started"), move || {
            if let Some(wizard) = weak.upgrade() {
                wizard.nav.push(&wizard.preset_page());
            }
        })
    }

    fn preset_page(self: &Rc<Self>) -> adw::NavigationPage {
        let mut options: Vec<(Option<String>, String, String)> = self
            .catalog
            .borrow()
            .as_ref()
            .map(|c| c.presets.iter().map(|p| (Some(p.id.clone()), p.name.clone(), p.description.clone())).collect())
            .unwrap_or_default();
        options.push((
            None,
            gettext("I'll Choose Myself"),
            gettext("Start empty and pick features in the Features hub."),
        ));
        *self.choice.borrow_mut() = options[0].0.clone();

        let group = adw::PreferencesGroup::builder()
            .title(gettext("How do you want to start?"))
            .description(gettext("You can install or remove any feature later."))
            .build();
        let mut leader: Option<gtk::CheckButton> = None;
        for (id, title, subtitle) in options {
            let check = gtk::CheckButton::builder().valign(gtk::Align::Center).build();
            if let Some(first) = leader.as_ref() {
                check.set_group(Some(first));
            } else {
                check.set_active(true);
                leader = Some(check.clone());
            }
            let weak = Rc::downgrade(self);
            check.connect_toggled(move |button| {
                if let (true, Some(wizard)) = (button.is_active(), weak.upgrade()) {
                    *wizard.choice.borrow_mut() = id.clone();
                }
            });
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(subtitle)
                .use_markup(false)
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            group.add(&row);
        }
        let page = adw::PreferencesPage::new();
        page.add(&group);
        let weak = Rc::downgrade(self);
        step("preset", &gettext("Choose a Start"), &page, &gettext("Continue"), move || {
            if let Some(wizard) = weak.upgrade() {
                glib::spawn_future_local(wizard.apply_choice());
            }
        })
    }

    async fn apply_choice(self: Rc<Self>) {
        let choice = self.choice.borrow().clone();
        let proxy = self.proxy.borrow().clone();
        match (&choice, proxy) {
            (Some(id), Some(proxy)) => {
                if let Err(e) = proxy.apply_preset(id).await {
                    self.toast.add_toast(adw::Toast::new(&glib::markup_escape_text(&client::error_text(&e))));
                    return;
                }
            }
            (Some(_), None) => {
                self.toast.add_toast(adw::Toast::new(&gettext(
                    "The Ubikit service is not running. Try again, or choose “I'll Choose Myself”.",
                )));
                return;
            }
            (None, _) => {}
        }
        let permissions = match (&choice, self.catalog.borrow().as_ref()) {
            (Some(id), Some(catalog)) => catalog.preset_permissions(id),
            _ => Vec::new(),
        };
        let next = if permissions.is_empty() { self.done_page() } else { self.permissions_page(&permissions) };
        self.nav.push(&next);
    }

    fn permissions_page(self: &Rc<Self>, permissions: &[String]) -> adw::NavigationPage {
        let list = permissions.iter().map(|p| format!("• {}", labels::permission(p))).collect::<Vec<_>>().join("\n");
        let text = format!(
            "{}\n\n{list}",
            gettext("These features need extra access. Ubikit asks for each one when you turn the feature on.")
        );
        let status = adw::StatusPage::builder()
            .icon_name("security-medium-symbolic")
            .title(gettext("Permissions"))
            .description(glib::markup_escape_text(&text))
            .build();
        let weak = Rc::downgrade(self);
        step("permissions", &gettext("Permissions"), &status, &gettext("Continue"), move || {
            if let Some(wizard) = weak.upgrade() {
                wizard.nav.push(&wizard.done_page());
            }
        })
    }

    fn done_page(self: &Rc<Self>) -> adw::NavigationPage {
        let status = adw::StatusPage::builder()
            .icon_name("emblem-ok-symbolic")
            .title(gettext("All Set"))
            .description(gettext(
                "Ubikit lives in the top bar. Open its menu to use your features, or open Ubikit Settings to install more.",
            ))
            .build();
        let weak = Rc::downgrade(self);
        step("done", &gettext("All Set"), &status, &gettext("Finish"), move || {
            if let Some(wizard) = weak.upgrade() {
                wizard.finish();
            }
        })
    }

    fn finish(&self) {
        if let Some(settings) = schemas::open(ROOT_SCHEMA) {
            if let Err(e) = settings.set_boolean(KEY_HAS_ONBOARDED, true) {
                eprintln!("ubikit-settings: cannot save the setup state: {e}");
            }
            gio::Settings::sync();
        }
        // Open the hub before closing so the app keeps a window.
        if self.choice.borrow().is_none() {
            window::present(&self.app, "hub");
        }
        self.window.close();
    }
}
```

- [ ] **Step 4: `main.rs`'i bağla**

`mod wizard;` ekle (alfabetik, `mod window;`'dan sonra) ve eşleşmeyi değiştir:
```rust
        match Request::parse(&args) {
            Request::Wizard => wizard::present(app),
            Request::Page(page) => window::present(app, &page),
        }
```

- [ ] **Step 5: Testler ve lint**

Run: `cargo fmt --all && make check`
Expected: PASS.

- [ ] **Step 6: Elle doğrula**

```bash
make install
gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.ApplyPreset battery
gsettings set io.github.furkan.Ubikit has-onboarded false
systemctl --user restart ubikitd
```
Expected:
- Servis yeniden başlayınca sihirbaz kendiliğinden açılır: Welcome → Get Started → 4 seçenek (Essential seçili) → Continue → (izin adımı atlanır; Keep Awake izin istemez) → All Set → Finish.
- `gsettings get io.github.furkan.Ubikit has-onboarded` → `true`; `gsettings get io.github.furkan.Ubikit installed-features` → `['keep_awake']`; `last-preset` → `'essential'`.
- `systemctl --user restart ubikitd` → sihirbaz AÇILMAZ.
- `ubikit-settings --wizard` → "I'll Choose Myself" → Finish → ana pencere Features sayfasında açılır.

- [ ] **Step 7: Commit**

```bash
git add -A
git commit -m "feat(settings): add first-run wizard"
```

### Task 12: Türkçe çeviri ve gettext düzeni

**Files:**
- Create: `po/POTFILES`, `po/LINGUAS`, `po/ubikit.pot` (üretilir), `po/tr.po`
- Modify: `Makefile`, `crates/ubikitd/src/features/keep_awake.rs`, `crates/ubikitd/src/features/gnome.rs`

**Interfaces:**
- Consumes: kaynaklardaki `gettext(...)` (Rust), `n_(...)` (Rust statikleri), `_(...)` (JS), `.desktop.in` `Name`/`Comment`/`Keywords`
- Produces:
  - `target/locale/tr/LC_MESSAGES/ubikit.mo`, `target/locale/io.github.furkan.Ubikit.desktop.in` (çevrilmiş şablon; Task 8 install.sh bunu tercih eder)
  - Makefile: `pot`, `locale`, `check-po` (`check`'e dahil); `install` artık `locale`'e bağımlı

- [ ] **Step 1: Servisin kullanıcıya görünen iki metnini çevrilebilir yap**

`crates/ubikitd/src/features/keep_awake.rs`:
- `use` bloğuna ekle: `use gettextrs::gettext;` ve `use ubikit_core::catalog::n_;` (mevcut `use ubikit_core::catalog::schema_id;` satırını `use ubikit_core::catalog::{n_, schema_id};` yap)
- `const REASON: &str = "Keep Awake is on";` → `const REASON: &str = n_("Keep Awake is on");`
- `activate` içindeki inhibit çağrısı: `self.inhibitor.inhibit(&gettext(REASON), flags)`; `settings_changed` içindeki: `self.inhibitor.inhibit(&gettext(REASON), flags)`
- Hata metni:
```rust
                return Err(InvokeError::Failed(gettext(
                    "Nothing to prevent: turn on screen or suspend prevention in Keep Awake settings.",
                )));
```

`crates/ubikitd/src/features/gnome.rs`: `use gettextrs::gettext;` ekle ve
```rust
            .map_err(|e| format!("{}: {e}", gettext("GNOME did not accept the request")))
```

Run: `cargo test -p ubikitd`
Expected: PASS (birim testleri metin karşılaştırmıyor; çeviri alanı bağlı olmadığında `gettext` msgid'i döndürür).

- [ ] **Step 2: POTFILES, LINGUAS ve Makefile hedefleri**

`po/LINGUAS`:
```
tr
```

`po/POTFILES` (bilgi amaçlı liste; Makefile aynı dosyaları kullanır):
```
crates/ubikit-core/src/catalog.rs
crates/ubikit-core/src/presets.rs
crates/ubikitd/src/features/keep_awake.rs
crates/ubikitd/src/features/gnome.rs
crates/ubikit-settings/src/client.rs
crates/ubikit-settings/src/general.rs
crates/ubikit-settings/src/hub.rs
crates/ubikit-settings/src/keep_awake.rs
crates/ubikit-settings/src/labels.rs
crates/ubikit-settings/src/window.rs
crates/ubikit-settings/src/wizard.rs
extension/ubikit@furkan.github.io/panel/indicator.js
data/io.github.furkan.Ubikit.desktop.in
```

`Makefile`'a ekle (`.PHONY`'ye `pot locale check-po`):
```make
RUST_I18N := $(filter %.rs,$(shell cat po/POTFILES))
JS_I18N := $(filter %.js,$(shell cat po/POTFILES))
DESKTOP_I18N := $(filter %.desktop.in,$(shell cat po/POTFILES))
LINGUAS := $(shell cat po/LINGUAS)

# Ubuntu 24.04 ships gettext 0.21 without a Rust parser; the C lexer reads
# our simple string literals correctly.
pot:
	xgettext --from-code=UTF-8 --package-name=ubikit --language=C \
		--keyword=gettext --keyword=n_ -o po/ubikit.pot $(RUST_I18N)
	xgettext --from-code=UTF-8 --language=JavaScript --keyword=_ -j -o po/ubikit.pot $(JS_I18N)
	xgettext --from-code=UTF-8 --language=Desktop -j -o po/ubikit.pot $(DESKTOP_I18N)

locale:
	for lang in $(LINGUAS); do \
		mkdir -p target/locale/$$lang/LC_MESSAGES && \
		msgfmt --check -o target/locale/$$lang/LC_MESSAGES/ubikit.mo po/$$lang.po || exit 1; \
	done
	msgfmt --desktop --template=data/io.github.furkan.Ubikit.desktop.in -d po \
		-o target/locale/io.github.furkan.Ubikit.desktop.in

check-po: pot
	for lang in $(LINGUAS); do \
		msgmerge --quiet --update --backup=none po/$$lang.po po/ubikit.pot || exit 1; \
		stats="$$(LC_ALL=C msgfmt --check --statistics -o /dev/null po/$$lang.po 2>&1)"; \
		echo "$$lang: $$stats"; \
		case "$$stats" in *untranslated*|*fuzzy*) echo "po/$$lang.po is incomplete" >&2; exit 1;; esac; \
	done
```
`check` ve `install` hedeflerini güncelle:
```make
check: lint test test-extension check-po

install: build locale
	./packaging/install.sh
```

Run: `make pot && grep -c '^msgid ' po/ubikit.pot`
Expected: ≥ 240. Örnek kontroller (hepsi çıktı vermeli):
```bash
grep -n 'msgid "Keep the computer awake on a timer or until you turn it off."' po/ubikit.pot
grep -n 'msgid "Coming soon · Phase {}"' po/ubikit.pot
grep -n 'msgid "Install features from the Features hub…"' po/ubikit.pot
grep -n 'msgid "Install and configure Ubikit features"' po/ubikit.pot
grep -n 'msgid "Keep Awake is on"' po/ubikit.pot
```
Bir dizgi eksikse: aynı satırda `'static` gibi bir yaşam süresi C lexer'ını şaşırtıyordur — o çağrıyı ayrı satıra taşı ve `make pot`'u tekrarla.

- [ ] **Step 3: `po/tr.po`'yu oluştur ve tamamen çevir**

Run: `msginit --no-translator --locale=tr_TR.UTF-8 -i po/ubikit.pot -o po/tr.po`

Ardından `po/tr.po` başlığında `"Language: tr\n"` ve `"Plural-Forms: nplurals=2; plural=(n != 1);\n"` olduğundan emin ol; **her** `msgstr ""` girdisini Türkçeye çevir. Kurallar:
- Yer tutucuları aynen koru: `{}` ve `%s` (sayı ve sıra değişmemeli).
- `…`, `·`, `—`, `“ ”` karakterlerini koru.
- Kalıcı sözlük (tutarlılık için):

| İngilizce | Türkçe |
|---|---|
| Feature / Features | Özellik / Özellikler |
| Features hub | Özellik Merkezi |
| Keep Awake | Uyanık Tut |
| Preset / Presets | Ön ayar / Ön Ayarlar |
| Install / Uninstall | Kur / Kaldır |
| Settings | Ayarlar |
| Ubikit Settings | Ubikit Ayarları |
| Mixer · System · Controls · Tools | Mikser · Sistem · Kontroller · Araçlar |
| Coming soon · Phase {} | Yakında · Aşama {} |
| Not available on Ubuntu | Ubuntu'da kullanılamıyor |
| Dynamic Island | Dinamik Ada |
| Dock | Dock |
| Workspace | Çalışma alanı |
| Clipboard | Pano |
| Text Snippets | Metin Kısaltmaları |
| Essential / Windows / Battery | Temel / Pencereler / Pil |
| Export / Import | Dışa Aktar / İçe Aktar |
| Administrator | Yönetici |
| Until turned off | Kapatılana kadar |
| until %s | %s'e kadar |

Örnek girdiler:
```po
msgid "Keep the computer awake on a timer or until you turn it off."
msgstr "Bilgisayarı bir süre boyunca ya da siz kapatana kadar uyanık tutun."

msgid "Coming soon · Phase {}"
msgstr "Yakında · Aşama {}"

msgid "until %s"
msgstr "%s'e kadar"
```

- [ ] **Step 4: Eksiksiz olduğunu doğrula ve derle**

Run: `make check-po && make locale`
Expected: `tr: N translated messages.` (untranslated / fuzzy YOK); `target/locale/tr/LC_MESSAGES/ubikit.mo` ve `target/locale/io.github.furkan.Ubikit.desktop.in` oluşur; ikincisinde `Comment[tr]=` satırı bulunur:
```bash
grep 'Comment\[tr\]' target/locale/io.github.furkan.Ubikit.desktop.in
```

- [ ] **Step 5: Türkçe arayüzü doğrula**

```bash
make install
LANGUAGE=tr ubikit-settings
```
Servis systemd altında çalıştığı için dilini systemd ortamıyla doğrula:
```bash
systemctl --user set-environment LANGUAGE=tr
systemctl --user restart ubikitd
gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.GetCatalog | grep -o '"name":"Uyanık Tut"'
systemctl --user unset-environment LANGUAGE
systemctl --user restart ubikitd
```
Expected: Ayarlar penceresi Türkçe ("Özellikler", "Genel", "Ön Ayarlar"); `grep` `"name":"Uyanık Tut"` yazar. Panel dili Task 13'te oturum yeniden açılınca doğrulanır.

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "feat(i18n): add gettext tooling and Turkish translation"
```

### Task 13: .deb paketi, README ve Aşama 0 kabul testi

**Files:**
- Create: `packaging/deb-assets.sh`, `README.md`
- Modify: `crates/ubikitd/Cargo.toml`, `Makefile`

**Interfaces:**
- Consumes: Task 8 şablonları, Task 12 `target/locale/`, her iki release ikilisi
- Produces:
  - `make deb` → `target/debian/ubikit_0.1.0-1_amd64.deb` (sistem geneli: `/usr/bin`, `/usr/share/...`, `/usr/lib/systemd/user/`)
  - Spec §15'teki 7 kabul kriterinin doğrulanmış olması

- [ ] **Step 1: `packaging/deb-assets.sh`**

```bash
#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Prepares system-wide (/usr) files under target/deb for cargo-deb.
set -euo pipefail
shopt -s nullglob

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/target/deb"
UUID="ubikit@furkan.github.io"
APP_ID="io.github.furkan.Ubikit"

render() { sed "s|@BINDIR@|/usr/bin|g" "$1" > "$2"; }

rm -rf "$OUT"
mkdir -p "$OUT/extension/icons"
render "$ROOT/data/io.github.furkan.Ubikit1.service.in" "$OUT/io.github.furkan.Ubikit1.service"
render "$ROOT/data/ubikitd.service.in" "$OUT/ubikitd.service"
desktop_in="$ROOT/data/$APP_ID.desktop.in"
if [[ -f "$ROOT/target/locale/$APP_ID.desktop.in" ]]; then
    desktop_in="$ROOT/target/locale/$APP_ID.desktop.in"
fi
render "$desktop_in" "$OUT/$APP_ID.desktop"
cp -r "$ROOT/extension/$UUID/." "$OUT/extension/"
cp "$ROOT/data/icons/ubikit-symbolic.svg" "$OUT/extension/icons/"
for mo in "$ROOT"/target/locale/*/LC_MESSAGES/ubikit.mo; do
    lang="$(basename "$(dirname "$(dirname "$mo")")")"
    install -Dm644 "$mo" "$OUT/extension/locale/$lang/LC_MESSAGES/ubikit.mo"
    install -Dm644 "$mo" "$OUT/locale/$lang/LC_MESSAGES/ubikit.mo"
done
```
Run: `chmod +x packaging/deb-assets.sh`

- [ ] **Step 2: cargo-deb meta verisi**

`crates/ubikitd/Cargo.toml` sonuna ekle:
```toml
[package.metadata.deb]
name = "ubikit"
maintainer = "Furkan Ozdemir <ozthefur@gmail.com>"
copyright = "2026, Furkan Ozdemir"
license-file = ["../../LICENSE", "0"]
extended-description = """\
Ubikit puts the utilities you choose behind one GNOME top bar menu. \
Phase 0 ships the Features hub and Keep Awake."""
depends = "$auto, gnome-shell (>= 46)"
section = "utils"
priority = "optional"
assets = [
    ["target/release/ubikitd", "usr/bin/", "755"],
    ["target/release/ubikit-settings", "usr/bin/", "755"],
    ["../../data/io.github.furkan.Ubikit.gschema.xml", "usr/share/glib-2.0/schemas/", "644"],
    ["../../target/deb/io.github.furkan.Ubikit1.service", "usr/share/dbus-1/services/", "644"],
    ["../../target/deb/ubikitd.service", "usr/lib/systemd/user/", "644"],
    ["../../target/deb/io.github.furkan.Ubikit.desktop", "usr/share/applications/", "644"],
    ["../../data/icons/io.github.furkan.Ubikit.svg", "usr/share/icons/hicolor/scalable/apps/", "644"],
    ["../../data/icons/ubikit-symbolic.svg", "usr/share/icons/hicolor/symbolic/apps/io.github.furkan.Ubikit-symbolic.svg", "644"],
    ["../../target/deb/extension/**/*", "usr/share/gnome-shell/extensions/ubikit@furkan.github.io/", "644"],
    ["../../target/deb/locale/**/*", "usr/share/locale/", "644"],
]
```
(`/usr/share/glib-2.0/schemas` için şema derleme dpkg tetikleyicisi otomatik çalışır; postinst gerekmez.)

`Makefile` (`.PHONY`'ye `deb`):
```make
deb: build locale
	./packaging/deb-assets.sh
	cargo deb -p ubikitd --no-build
```

- [ ] **Step 3: Paketi üret ve içeriğini doğrula**

Run:
```bash
cargo install cargo-deb
make deb
dpkg-deb -c target/debian/ubikit_*.deb | awk '{print $6}' | sort
dpkg-deb -I target/debian/ubikit_*.deb | grep -E 'Package|Depends'
```
Expected listede en az şunlar:
```
./usr/bin/ubikit-settings
./usr/bin/ubikitd
./usr/lib/systemd/user/ubikitd.service
./usr/share/applications/io.github.furkan.Ubikit.desktop
./usr/share/dbus-1/services/io.github.furkan.Ubikit1.service
./usr/share/glib-2.0/schemas/io.github.furkan.Ubikit.gschema.xml
./usr/share/gnome-shell/extensions/ubikit@furkan.github.io/dbus/client.js
./usr/share/gnome-shell/extensions/ubikit@furkan.github.io/extension.js
./usr/share/gnome-shell/extensions/ubikit@furkan.github.io/icons/ubikit-symbolic.svg
./usr/share/gnome-shell/extensions/ubikit@furkan.github.io/locale/tr/LC_MESSAGES/ubikit.mo
./usr/share/gnome-shell/extensions/ubikit@furkan.github.io/metadata.json
./usr/share/gnome-shell/extensions/ubikit@furkan.github.io/panel/indicator.js
./usr/share/gnome-shell/extensions/ubikit@furkan.github.io/panel/model.js
./usr/share/locale/tr/LC_MESSAGES/ubikit.mo
```
ve `Depends:` içinde `gnome-shell (>= 46)` ile `libgtk-4-1`, `libadwaita-1-0`. `dbus-1/services` dosyasında `Exec=/usr/bin/ubikitd` olmalı:
```bash
dpkg-deb --fsys-tarfile target/debian/ubikit_*.deb | tar -xO ./usr/share/dbus-1/services/io.github.furkan.Ubikit1.service
```
Eklenti alt dizinleri düz bir dizine yığılmışsa (ör. `.../ubikit@furkan.github.io/client.js`), cargo-deb glob'u alt yolu korumuyor demektir: o durumda `extension/**/*` girdisini her alt dizin için ayrı girdiye böl (`target/deb/extension/*.js|json|css` → kök, `target/deb/extension/dbus/*` → `dbus/`, `panel/*` → `panel/`, `icons/*` → `icons/`, `locale/tr/LC_MESSAGES/*` → `locale/tr/LC_MESSAGES/`) ve doğrulamayı tekrarla. Paketi bu görevde KURMA (kullanıcı düzeyi kurulumla çakışır; README'de anlatılır).

- [ ] **Step 4: README.md**

````markdown
# Ubikit

One GNOME top bar menu for the utilities you choose, for Ubuntu 24.04 (GNOME 46, Wayland).
Install only what you use. No account, no telemetry, nothing leaves your computer.

Ubikit is an independent Linux port inspired by [Vorssaint](https://github.com/vorssaint/vorssaint-utils).
It is not affiliated with or endorsed by the Vorssaint project and uses none of its names, logos or icons.

## Status

**Phase 0 (foundation).** The Features hub lists every planned feature; Keep Awake works today.
The roadmap lives in `docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md`.

## Build

```bash
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libclang-dev gettext nodejs npm
make build
```

## Install (current user)

```bash
make install
```

Log out and back in once so GNOME Shell loads the extension, then open the Ubikit icon in the top bar.
Remove it with `make uninstall` (`./packaging/uninstall.sh --purge` also deletes settings).

## Install (system-wide .deb)

```bash
cargo install cargo-deb
make deb
sudo apt install ./target/debian/ubikit_*.deb
```

Do not mix both installs: run `make uninstall` before installing the package.

## How it fits together

- `crates/ubikit-core` — feature catalog, presets, settings model, runtime, settings backup. No UI, no D-Bus.
- `crates/ubikitd` — session service on `io.github.furkan.Ubikit1`, started by D-Bus activation through systemd.
- `crates/ubikit-settings` — GTK 4 / libadwaita app: Features hub, feature pages, first-run wizard.
- `extension/ubikit@furkan.github.io` — GNOME Shell extension: the top bar menu.

Logs: `journalctl --user -u ubikitd`.

## Develop

```bash
make check         # fmt, clippy, unit + D-Bus integration tests, eslint, gjs tests, translations
make nested-shell  # try the extension in a nested GNOME Shell
```

## License

GPL-3.0-or-later. See `LICENSE`.
````

- [ ] **Step 5: Aşama 0 kabul testi (spec §15) — gerçek oturumda**

```bash
make check
make install
```
Oturumu kapatıp aç. Sonra sırayla:

1. **Panel:** Üst barda Ubikit ikonu görünür (`gnome-extensions info ubikit@furkan.github.io` → `State: ACTIVE`).
2. **Sihirbaz:**
   ```bash
   gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.ApplyPreset battery
   gsettings set io.github.furkan.Ubikit has-onboarded false
   systemctl --user restart ubikitd
   ```
   Sihirbaz açılır → Essential → Finish → `gsettings get io.github.furkan.Ubikit installed-features` → `['keep_awake']`.
3. **Özellik Merkezi:** `ubikit-settings` → tüm katalog; Keep Awake kaldır/kur çalışır; diğerleri "Coming soon · Phase N" (dil Türkçeyse "Yakında · Aşama N").
4. **Keep Awake:** Panel → Controls → Keep Awake anahtarını aç → `gnome-session-inhibit --list` içinde `io.github.furkan.Ubikit` görünür. "For 15 minutes" → anahtar etiketinde saat görünür. Kısa süre testi:
   ```bash
   gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.Invoke keep_awake activate '{"seconds": 5}'
   sleep 7; gnome-session-inhibit --list
   ```
   → Ubikit girdisi artık yok; panel anahtarı kapalı.
5. **Servis düşmesi:** `systemctl --user kill ubikitd` → panel menüsü kısa süre "Ubikit service is not running" gösterir, ~1 sn içinde normale döner; `systemctl --user is-active ubikitd` → `active`.
6. **Yedekleme:** Ayarlar → General → Export… → dosya. `dconf reset -f /io/github/furkan/Ubikit/ && systemctl --user restart ubikitd` → Import… aynı dosya → `installed-features` ve Keep Awake ayarları geri gelir.
7. **Kontroller:** `make check` temiz.

Herhangi bir adım başarısızsa düzelt, ilgili testi ekle ve bu adımı baştan çalıştır.

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "feat: add Debian packaging and README; Phase 0 complete"
```

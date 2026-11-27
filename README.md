# Ubikit

One GNOME top bar menu for the utilities you choose, for Ubuntu 24.04 (GNOME 46, Wayland).
Install only what you use. No account, no telemetry, nothing leaves your computer.

Ubikit is an independent Linux port inspired by [Vorssaint](https://github.com/vorssaint/vorssaint-utils).
It is not affiliated with or endorsed by the Vorssaint project and uses none of its names, logos or icons.

## Status

**Phase 1 (Sound).** The Features hub lists every planned feature. Volume Mixer, Output Switcher,
Audio Device Priority and Mute Microphone work today, next to Keep Awake.
The roadmap lives in `docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md`; the sound design is in
`docs/superpowers/specs/2026-10-13-ubikit-asama1-ses-design.md`.

**Phase 2 (System):** CPU, GPU, Memory, Network, Disks, Power and Connected Devices monitors — System tab
with graphs, top bar readouts, alerts, optional read-only administrator helper. The system design is in
`docs/superpowers/specs/2026-10-13-ubikit-asama2-sistem-design.md`.

**Phase 5 (Clipboard and Files):** Clipboard History (Super+V), Paste as Plain Text, Clean URL, the Shelf,
Files Shortcuts and the Package Installer. Phase 4 is not planned. The design is in
`docs/superpowers/specs/2026-10-14-ubikit-asama5-pano-dosyalar-design.md`.

Phase 6 (Daily Tools) is in progress; Phases 7, 8 and 9 come next. Phase 3 is not planned.

Ubikit can be shown in Turkish or English while the rest of the system keeps its language: Settings → General →
Language (System language / Türkçe / English), then "Apply now".

### Known differences from the macOS app

- Volume boost above 100% has no limiter, so loud passages can clip.
- An app appears in the mixer only while it has an open playback stream. Apps that close their stream when
  idle (some browsers) are not listed until they play; their saved settings and order are kept.
- Switching a jack (port) on the same sound card lowers the volume when headphones are unplugged, but does
  not restore the speaker level when they are plugged back in.
- There is no network use per app: Linux would need counting rules or an eBPF program in the kernel, which the
  read-only helper does not add.
- Energy impact is not measured per app; the list adds up each app's share of CPU and GPU time (the macOS app
  does the same).
- GPU usage is not available with the `nouveau` driver (temperature is shown). On Intel only your own
  processes' GPU work is counted; the NVIDIA driver gives no per-app GPU use.
- System power while plugged in needs the administrator helper (RAPL); without it only the CPU package is
  shown. The adapter rating appears only when USB-C PD reports it.
- Battery health is the raw full/design capacity, not macOS's smoothed "Maximum Capacity".
- Memory has no wired/purgeable breakdown; compressed memory appears only with zram/zswap, and pressure is
  derived from PSI.
- The extra SMART fields (power cycles, totals, health) need smartmontools and administrator permission.
- Performance/efficiency core classes appear only on Intel hybrid CPUs.
- The GNOME Shell clipboard holds one format per copy for Ubikit: after a plain-text paste only the text comes
  back, file items are written in one format, and a batch paste that includes images pastes only the text.
- There is no "Paste and Match Style" menu discovery; a fixed list of app rules decides how each app gets
  plain text.
- Super+V is taken over from GNOME's notification list shortcut (Super+M keeps working) and given back when
  Clipboard History is removed. Removing the system `.deb` cannot give it back for each user; the package
  prints the `gsettings reset org.gnome.shell.keybindings toggle-message-tray` command to run.
  While the GNOME Shell extension is disabled (or after an upgrade, until you log out and back in), Super+V
  does nothing: GNOME's binding is moved but Ubikit's is not active. Uninstalling, or running
  `ubikitd --restore-keybindings`, gives it back.
- The source app of a copy is the app that had focus; copies made by background tools (such as `wl-copy`) may
  be credited to it. There is no clipboard from other devices.
- Linux has no separate URL type on the clipboard, so scheme-less `//host` links are not normalized.
- The computer can go to sleep before the clipboard is cleared; it is cleared right after waking up.
- Clipboard History, Clean URL, plain paste and automatic clearing need the GNOME Shell extension to be on.
- The Shelf window can appear in Alt+Tab and the Activities overview (GNOME 46 has no layer-shell) and may take
  focus when it opens. Opening it by shaking a drag or with the top bar drop zone depends on what the dragging
  app offers; there is no screen-edge trigger, no file promises, no Share menu and no macOS bookmarks.
- Files gets context menu items instead of pasting an image with Ctrl+V; they need `python3-nautilus` and a
  restart of Files. There is no cut HUD (Files has its own cut and move).
- The Package Installer installs `.deb` packages and AppImages, not DMGs. A `.deb` asks for your administrator
  password every time; the FUSE 2 and AppArmor problems of AppImages are explained but not fixed, and there is
  no Gatekeeper-style signature check.
- The quick window has no Cards layout and no image editor.

## Build

```bash
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libclang-dev gettext libpulse-dev \
    libgtksourceview-5-dev
make build
```

The Scratchpad editor uses GtkSourceView 5 (`libgtksourceview-5-dev`); `make build` and `make install` need
it. Without it, the Scratchpad can use a plain GTK text view instead. Build and install by hand then, since
`make install` rebuilds with the default features (`packaging/install.sh` accepts either build):

```bash
cargo build --release --workspace --exclude ubikit-scratchpad
cargo build --release -p ubikit-scratchpad --no-default-features
make locale
./packaging/install.sh
```

At runtime the sound features need PipeWire with pipewire-pulse and WirePlumber (Ubuntu's default)
and `pw-metadata` from `pipewire-bin`.

Running `make check` (development only) also needs Node.js >= 20.19 for ESLint. Ubuntu 24.04's
`nodejs` package is version 18, so install a newer one with [nvm](https://github.com/nvm-sh/nvm)
or NodeSource instead of `apt`.

## Install (current user)

```bash
make install
```

Log out and back in once so GNOME Shell loads the extension, then open the Ubikit icon in the top bar.
Remove it with `make uninstall` (`./packaging/uninstall.sh --purge` also deletes settings and Scratchpad notes).

## Optional packages (you install them)

Ubikit never installs these itself; install the ones you need with `sudo apt install`:

- `python3-nautilus` for Files Shortcuts; run `nautilus -q` afterwards so Files loads the extension.
- `packagekit` for installing `.deb` packages (Ubuntu ships it by default).
- `squashfs-tools` for an AppImage's icon and app menu entry.
- `libfuse2t64` to run AppImages.

## Install (system-wide .deb)

```bash
cargo install cargo-deb
make deb
sudo apt install ./target/debian/ubikit_*.deb
```

After installing the package, enable the extension and log out and back in:

```bash
gnome-extensions enable ubikit@furkan.github.io
```

Do not mix both installs: run `make uninstall` before installing the package.

## Administrator helper (optional)

Two readings need root: system power (Intel RAPL) and extended disk health (SMART). Ubikit never runs as
root itself. Instead an optional, read-only helper (`ubikit-privileged-helper`) is started on the system
bus by D-Bus activation, only after you grant access for one of those readings.

- **What it reads:** average watts from RAPL over at least one second (rounded to 0.1 W), and a summary of
  `smartctl` output (status, temperature, power cycles, power-on hours, totals read and written, health).
- **What it never returns:** raw energy counters, disk serial numbers or models. It accepts no file paths and
  writes nothing except its own grants file (`/var/lib/ubikit-helper/grants.json`). It exits after 60 s idle.
- **Install:** press "Grant Access" in Settings → System Monitor (a `pkexec` dialog asks for your password
  once and installs the helper under `/usr/local`), or run `make install-helper`; the .deb ships it under
  `/usr`. `ubikit-privileged-helper --self-install --dry-run` lists the files it writes.
- **Remove:** "Remove Administrator Helper" in Settings, `make uninstall-helper`, or
  `packaging/uninstall.sh` (which removes it when present). "Revoke Access" keeps the helper but drops the
  grant.
- **Polkit actions:** `io.github.furkan.Ubikit.grant-power-readings` and
  `io.github.furkan.Ubikit.grant-disk-health`, defined in `data/helper/io.github.furkan.Ubikit.policy`.

SMART details also need `smartmontools` (`sudo apt install smartmontools`).

## Privacy

Ubikit makes one network connection, and only when you start it: the network speed test connects to
`speed.cloudflare.com:443`. Cloudflare sees your IP address; Ubikit sends nothing else and keeps no
results. There is no telemetry.

Clipboard history and the Shelf are kept under `~/.local/share/ubikit` without encryption, with permissions
that only your account can read. Copies that a password manager marks as secret are never read. Exporting
settings does not include the history.

## How it fits together

- `crates/ubikit-core` — feature catalog, presets, settings model, runtime, settings backup. No UI, no D-Bus.
- `crates/ubikitd` — session service on `io.github.furkan.Ubikit1`, started by D-Bus activation through systemd.
- `crates/ubikit-settings` — GTK 4 / libadwaita app: Features hub, feature pages, first-run wizard.
- `crates/ubikit-helper` — optional read-only administrator helper on the system bus (power and disk health).
- `extension/ubikit@furkan.github.io` — GNOME Shell extension: the top bar menu.

Logs: `journalctl --user -u ubikitd`.

## Develop

```bash
make check         # fmt, clippy, unit + D-Bus integration tests, eslint, gjs tests, translations
make nested-shell  # try the extension in a nested GNOME Shell
make smoke-audio   # optional: checks the audio backend against this session's PipeWire
```

`make smoke-audio` is opt-in and not part of `make check`. It creates and removes its own null sinks,
briefly changes the default output, and may leave in-memory WirePlumber entries until the session ends.

## License

GPL-3.0-or-later. See `LICENSE`.

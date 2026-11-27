# Ubikit

One GNOME top bar menu for the utilities you choose, for Ubuntu 24.04 (GNOME 46, Wayland).
Install only what you use. No account, no telemetry, nothing leaves your computer.

Ubikit is an independent Linux port inspired by [Vorssaint](https://github.com/vorssaint/vorssaint-utils).
It is not affiliated with or endorsed by the Vorssaint project and uses none of its names, logos or icons.

## Status

Phases 0, 1, 2, 5 and 6 are done. Phases 3, 4 and the Dynamic Island were dropped by decision and are not
planned. Next: Phase 7 (capture), Phase 8 (app management) and Phase 9 (energy and display).

- **Phase 1 (Sound):** Volume Mixer, Output Switcher, Audio Device Priority and Mute Microphone, next to Keep
  Awake. The Features hub lists every feature. The roadmap lives in
  `docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md`; the sound design is in
  `docs/superpowers/specs/2026-10-13-ubikit-asama1-ses-design.md`.
- **Phase 2 (System):** CPU, GPU, Memory, Network, Disks, Power and Connected Devices monitors: System tab
  with graphs, top bar readouts, alerts, optional read-only administrator helper. The system design is in
  `docs/superpowers/specs/2026-10-13-ubikit-asama2-sistem-design.md`.
- **Phase 5 (Clipboard and Files):** Clipboard History (Super+V), Paste as Plain Text, Clean URL, the Shelf,
  Files Shortcuts and the Package Installer. The design is in
  `docs/superpowers/specs/2026-10-14-ubikit-asama5-pano-dosyalar-design.md`.
- **Phase 6 (Daily Tools):** the Quick Panel (Ctrl+Super+V), Quick Toggles (empty Trash, eject all disks, show
  or hide hidden files), Cleaning Mode and the Scratchpad. It also added the language option (Ubikit in Turkish
  or English, independent of the system language) and a right-click menu on the top bar icon to quit or start
  Ubikit. The design is in `docs/superpowers/specs/2026-10-28-ubikit-asama6-gunluk-araclar-design.md`.

Ubikit follows the system language and includes a Turkish translation. Settings → General → Language
(System language / Türkçe / English), then "Apply now", shows Ubikit in one language while the rest of the
system keeps its own.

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

## Download and install

For people who just want to use Ubikit. Requirements: Ubuntu 24.04 LTS, GNOME Shell 46 and a Wayland session
(X11 works on a best-effort basis).

### Option A: the .deb from GitHub Releases

1. Download `ubikit_<version>_amd64.deb` from the
   [Releases page](https://github.com/Furkan-Ozdemir/ubikit/releases).
2. Install it; `apt` pulls in the dependencies:

   ```bash
   sudo apt install ./ubikit_<version>_amd64.deb
   ```

3. Log out and back in once. GNOME Shell on Wayland loads a new extension only in a new session.
4. If the Ubikit icon is not in the top bar after that, enable the extension:

   ```bash
   gnome-extensions enable ubikit@furkan.github.io
   ```

5. Open Ubikit from the Activities overview (or from the top bar menu) to reach the settings and the Features
   hub, and pick what you want to install.

The package installs system-wide under `/usr`: the programs in `/usr/bin`, the GNOME Shell extension in
`/usr/share/gnome-shell/extensions/ubikit@furkan.github.io`, and the `ubikitd` user service
(`/usr/lib/systemd/user`) with its D-Bus activation file. You do not start the service yourself: the extension
starts it on demand in your session. The package does not enable the extension for you (step 4). The optional
administrator helper is installed but stays idle until you grant access in Settings → System Monitor.

### Option B: from source

```bash
git clone https://github.com/Furkan-Ozdemir/ubikit.git
cd ubikit
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libclang-dev gettext libpulse-dev \
    libgtksourceview-5-dev
# Rust 1.85 or newer is needed too: https://rustup.rs
make install
```

`make install` builds Ubikit and installs it for your user only (under `~/.local`, no `sudo`) and adds the
extension to your enabled list. Log out and back in once, then open the Ubikit icon in the top bar. See
[Build](#build) for the details.

### Language

Ubikit follows the system language and includes Turkish. To force one, go to Settings → General → Language and
choose Türkçe or English, then "Apply now".

### Uninstall

- .deb: `sudo apt remove ubikit` (`sudo apt purge ubikit` also removes the helper's grants). Your settings and
  Scratchpad notes stay in your home folder.
- Source install: `make uninstall`, or `./packaging/uninstall.sh`. Add `--purge`
  (`./packaging/uninstall.sh --purge`) to also delete your settings, clipboard history and Scratchpad notes.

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
This is Option B above.

## Optional packages (you install them)

Ubikit never installs these itself; install the ones you need with `sudo apt install`:

- `python3-nautilus` for Files Shortcuts; run `nautilus -q` afterwards so Files loads the extension.
- `packagekit` for installing `.deb` packages (Ubuntu ships it by default).
- `squashfs-tools` for an AppImage's icon and app menu entry.
- `libfuse2t64` to run AppImages.

## Build the .deb yourself

Most people can use the ready-made package from the Releases page (see above). To build it from a checkout:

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

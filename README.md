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

The Dynamic Island features were moved to the last phase (Phase 10) by decision, so the phases in between
ship without them.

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

## Build

```bash
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libclang-dev gettext libpulse-dev
make build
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
Remove it with `make uninstall` (`./packaging/uninstall.sh --purge` also deletes settings).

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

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

The Dynamic Island features were moved to the last phase (Phase 10) by decision, so the phases in between
ship without them.

### Known differences from the macOS app

- Volume boost above 100% has no limiter, so loud passages can clip.
- An app appears in the mixer only while it has an open playback stream. Apps that close their stream when
  idle (some browsers) are not listed until they play; their saved settings and order are kept.
- Switching a jack (port) on the same sound card lowers the volume when headphones are unplugged, but does
  not restore the speaker level when they are plugged back in.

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
make smoke-audio   # optional: checks the audio backend against this session's PipeWire
```

`make smoke-audio` is opt-in and not part of `make check`. It creates and removes its own null sinks,
briefly changes the default output, and may leave in-memory WirePlumber entries until the session ends.

## License

GPL-3.0-or-later. See `LICENSE`.

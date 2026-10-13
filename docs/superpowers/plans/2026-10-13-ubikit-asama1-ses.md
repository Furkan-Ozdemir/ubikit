# Ubikit Aşama 1 (Ses) Uygulama Planı

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Katalogdaki dört ses özelliğini (`mixer`, `sound_output_switcher`, `audio_priority`, `mic_mute`) Vorssaint davranışına en yakın biçimde uçtan uca çalışır hâle getirmek; Aşama 0 devir işlerini kapatmak.

**Architecture:** Ses kuralları `ubikit-core::sound` içinde saf, birim testli fonksiyonlardır. `ubikitd` tek bir paylaşılan `AudioHub` üzerinden `AudioBackend` trait'ini kullanır: gerçek kurulumda `PulseBackend` (libpulse + GLib ana döngüsü, pipewire-pulse'a bağlanır), testlerde `FakeBackend`. Hub olayları 50 ms birleştirip `Msg::Internal{action:"_audio"}` ile özelliklere iletir; özellikler ayarları `ctx.set()` ile sahnelenmiş yazmalarla kalıcılaştırır. GNOME Shell eklentisi Mixer sekmesini, mikrofon satırını/göstergesini, kısayolları (`Main.wm.addKeybinding`) ve OSD'yi sağlar; ayarlar uygulaması dört yeni sayfa ve ön ayar öneri satırı kazanır.

**Tech Stack:** Aşama 0 yığını (Rust 1.93, zbus 5.19, glib/gio 0.22, gtk4 0.11 `v4_14`, libadwaita 0.9 `v1_5`, serde, thiserror 2, async-trait, async-channel 2, futures 0.3, tracing, gettext-rs 0.8; GJS 1.80 ESM, ESLint 9) + **libpulse-binding 2.30 (`pa_v14`)**, **libpulse-glib-binding 2.29**; araçlar: `wpctl`, `pw-cli`, `pw-play`, `pw-dump`, `pw-metadata`, `pw-link`, `jq`, `gdbus`, `pidstat`.

**Spec:** `docs/superpowers/specs/2026-10-13-ubikit-asama1-ses-design.md` (bu planda `§n` o dokümanın bölümüdür). Davranış kaynağı: `docs/research/vorssaint-sound.md`.

## Doğrulama notları (plan yazılırken bu makinede yapıldı)

- **Araçlar:** `wpctl pw-cli pw-play pw-cat pw-dump pw-metadata pw-link jq gdbus pidstat python3 gjs` kurulu; `pactl` yok. GNOME Shell 46.0, libpulse 16.1, rustc 1.93.1.
- **libpulse (derlendi ve gerçek pipewire-pulse'a karşı salt okunur çalıştırıldı, `/tmp/claude-1000/p1probe`):**
  - `libpulse_glib_binding::Mainloop::new(Some(&mut glib::MainContext::default()))` — argüman `Option<&mut MainContext>` (spec'teki `&` değil `&mut`). Workspace'in glib 0.22'siyle birleşir (`glib-sys` `links` sayesinde tek sürüm).
  - `Context::new_with_proplist(&mainloop, "Ubikit", &proplist)`, `connect(None, FlagSet::NOAUTOSPAWN, None)`, `set_state_callback(Some(Box<dyn FnMut()>))`, `get_state()`, `disconnect()`, `set_default_sink/source(name, FnMut(bool))` (Context üzerinde), `subscribe(InterestMaskSet::SINK|SOURCE|SINK_INPUT|SERVER|CARD, FnMut(bool))`, `set_subscribe_callback(Some(Box<dyn FnMut(Option<Facility>, Option<subscribe::Operation>, u32)>))`.
  - `Introspector`: `get_server_info`, `get_sink_info_list`, `get_source_info_list`, `get_sink_input_info_list`, `get_card_info_list`, `get_*_by_index`, `get_sink_input_info(idx, ..)`, `set_sink_input_volume(idx, &ChannelVolumes, Option<Box<dyn FnMut(bool)>>)`, `set_sink_input_mute`, `move_sink_input_by_name/by_index`, `set_sink_volume_by_name`, `set_sink_mute_by_name`, `set_source_volume_by_name`, `set_source_mute_by_name` — hepsi derlendi.
  - `pa_v14` ile `SinkPortInfo/SourcePortInfo.r#type: DevicePortType` (Headphones=3, Headset=6, HDMI=10, USB=14, Bluetooth=15 …) ve `available: PortAvailable {Unknown, No, Yes}` var. Bu makinede: HDMI kartı `device.bus=pci`, form faktörü yok, port türü HDMI; dahili kart `device.form_factor=internal`; analog sink'in portları `analog-output-speaker` (Unknown) + kulaklık; yerleşik mikrofon zaten sessiz.
  - **Tuzak 1:** durum geri çağrısı `connect()`/`disconnect()` içinde **eşzamanlı** çağrılır; içinde `Context`'i ödünç almak paniğe yol açar → geri çağrı yalnızca `glib::idle_add_local_once` ile ertelenmiş bir denetim kurar.
  - **Tuzak 2:** `Operation`'ı düşürmek işlemi iptal etmez; bağlam ölürse bekleyen işlemlerin geri çağrısı hiç çağrılmaz (oneshot asla dolmaz) → her işlem "iptal kanalı + 3 s zaman aşımı" ile beklenir.
  - `gio::Subprocess::newv(&[OsStr], STDOUT_SILENCE)` + `wait_check_future()` çalıştı (`pw-metadata -n default`).
  - **Kimlik tuzağı:** pipewire-pulse'ın PA dizinleri `object.serial`'dır, PipeWire genel kimliği değil (analog sink: PA dizini 53, `object.id` 33). Proplist `object.id`'yi taşır; `pw-metadata`/`wpctl` genel kimlik ister. (Spec §7.2.1'deki "sink-input dizini = PipeWire global id" notu bu yüzden geçersiz.) `pw-metadata -n default -d <id> <anahtar>` olmayan anahtarda da 0 ile çıkar.
- **gtk/adw/zbus (derlendi):** `adw::Banner`, `adw::SpinRow::with_range`, `adw::ExpanderRow`, `adw::ComboRow`, `adw::Dialog`, `gtk::Scale::add_mark`, `gtk::EditableLabel` (`connect_editing_notify`), `gtk::DropDown::from_strings`, `gtk::ShortcutLabel`, `gtk::accelerator_valid/name/get_default_mod_mask`, `gtk::EventControllerKey`, `gtk::DragSource`/`gtk::DropTarget`, `Settings::bind/strv/set_strv`; zbus: ikinci arayüz `conn.object_server().at(path, obj).await`, `receive_feature_state_changed()` + `args()`.
- **GNOME Shell 46 JS (libshell-14.so gresource'tan çıkarılıp okundu):**
  - `Main.wm.addKeybinding(name, settings, flags, modes, handler)` → `global.display.add_keybinding(...)` sonucunu döndürür; `Meta.KeyBindingAction.NONE` = reddedildi. `Main.wm.removeKeybinding(name)`.
  - `Main.osdWindowManager.show(monitorIndex, icon, label, level, maxLevel)`; Shell kendisi `show(-1, gicon, label, null)` biçimini kullanır.
  - `import {Slider} from 'resource:///org/gnome/shell/ui/slider.js'`; `new Slider(value)`, sinyaller `drag-begin`/`drag-end`, `notify::value`; özellikler `maximum_value`, `overdrive_start` — **önce** `maximum_value = 2`, sonra `overdrive_start = 1` (aksi hâlde "Tried to set overdrive value…" istisnası). Renk: `-barlevel-overdrive-color`.
  - `PopupMenu.Ornament.CHECK`, `item.setOrnament()`; `Shell.AppSystem.get_default().lookup_app()/lookup_heuristic_basename()`, `app.create_icon_texture(size)`; `global.display.get_sound_player().play_from_theme(id, description, cancellable)`.

## Plan kararları (spec'ten küçük sapmalar; gerekçeli)

1. `Device`, `Port`, `Stream`, `Snapshot`, `PortType`, `Availability` **`ubikit_core::sound`**'da tanımlanır (serde ile), `ubikitd::audio` bunları yeniden dışa aktarır. Spec §7.2.1 bunları `audio/mod.rs`'e koyuyor ama saf kurallar (§7.1 `DeviceView/StreamView`) aynı alanlara ihtiyaç duyuyor; tek tanım ikilemeyi önler. Alanlar spec §7.2.1 ile aynıdır.
2. `ubikit-core` `tracing` bağımlılığı kazanır (sahnelenen yazma hatalarını `warn` ile günlüklemek için, §6.3).
3. Ön ayar önerisi `adw::Banner` yerine Özellik Merkezi'nin en üstünde tek satırlık bir `adw::PreferencesGroup` + `adw::ActionRow` (iki düğme: "Kur", "Şimdi değil") olur: `adw::Banner` yalnızca **bir** düğme destekler.
4. Kısayol istenen kümesi ve `formatAccelerator` saf olarak `panel/model.js`'e konur (gjs testli); `shortcuts.js` yalnızca Shell'e bağlanır.
5. `mic_mute`'un `pending_release` kavramı ayrı alan değil: `muted = false` iken `claimed` listesi "geri gelince açılacak" kimliklerdir (durum dosyası biçimi değişmez).
6. Görev 6–10'da eklenen ama henüz bağlanmamış servis modülleri `#[allow(dead_code)]` ile işaretlenir; Görev 11 hepsini kaldırır.
7. Akış kimliği PA dizinidir (`object.serial`); PipeWire genel kimliği gereken tek yer (`pw-metadata`) akışın `object.id` özelliğini kullanır (doğrulama notlarındaki kimlik tuzağı).
8. Duman testi `tests/audio_smoke.rs` yerine `crates/ubikitd/src/audio/smoke.rs` birim testidir (ikili crate'in iç türlerine entegrasyon testinden erişilemez).

## Global Constraints

Aşama 0'dan (aynen geçerli):

- Hedef: Ubuntu 24.04 LTS, GNOME Shell 46, Wayland. `metadata.json` `shell-version`: `["46","47","48"]`.
- Lisans GPL-3.0-or-later; **her kaynak dosyanın ilk satırı** dile uygun yorumla `SPDX-License-Identifier: GPL-3.0-or-later`.
- Vorssaint adı, logosu, ikonları kullanılmaz. Uygulama kimliği `io.github.furkan.Ubikit`; D-Bus adı/arayüzü `io.github.furkan.Ubikit1`, nesne yolu `/io/github/furkan/Ubikit`; eklenti UUID `ubikit@furkan.github.io`; gettext alanı `ubikit`.
- Kök GSettings şeması `io.github.furkan.Ubikit` (yol `/io/github/furkan/Ubikit/`); özellik şemaları `io.github.furkan.Ubikit.<id-kebab>` (yol `/io/github/furkan/Ubikit/features/<id-kebab>/`).
- `installed-features` yalnızca `ubikitd` tarafından yazılır.
- Katalog ID'leri kalıcıdır: eklenir, asla yeniden adlandırılmaz.
- Servis tokio KULLANMAZ: GLib ana döngüsü + zbus varsayılan (`async-io`) özellikleri. Her şey servisin ana iş parçacığında çalışır.
- Kaynak dil İngilizce; kullanıcıya görünen her dizgi çevrilebilir (`gettext`, statiklerde `n_()`, JS'te `_()`; `{}` yer tutucuları `crate::i18n::fill` ile, JS'te `%s`/`%d` + `replace`).
- Ağ erişimi yok, telemetri yok.
- `make check` (fmt + clippy `-D warnings` + tüm testler + eslint + gjs testleri + `check-po`) her görevin sonunda temiz geçmelidir.
- Derleme bağımlılıkları: `pkg-config libgtk-4-dev libadwaita-1-dev libclang-dev gettext libpulse-dev` (kurulu; görevler sudo çalıştırmaz).

Aşama 1'e özgü:

- Yeni crate'ler (workspace `[workspace.dependencies]`'e): `libpulse-binding = { version = "2.30", default-features = false, features = ["pa_v14"] }`, `libpulse-glib-binding = "2.29"`. `libpipewire-0.3-dev` gerekmez. Çalışma zamanı: `libpulse0` (`$auto`), `pipewire-bin` (`pw-metadata`).
- **Ölçekler (D1):** uygulama satırı = doğrusal genlik kazancı 0…2 (`Volume::from(VolumeLinear(g))`); sistem çıkışı/mikrofon/kulaklık yüzdesi = kübik seviye 0…1 (`seviye = en büyük kanal / Volume::NORMAL`). Birlik: `|v − 1| < 0.005`. Sonlu olmayan değer arka uca asla ulaşmaz.
- **Ses kimlikleri:** cihaz kimliği = PA sink/source **adı**; akış kimliği = sink-input dizini (`u32`). Monitör source'ları hiçbir listeye girmez.
- **Uygulama anahtarı önceliği:** `application.id` → `application.process.binary` → `application.name`; yoksa `stream:<index>` (kalıcı değil).
- **GSettings anahtarları** (tam liste §6.2; sabitler `ubikit_core::settings`'te, Görev 2): JSON tutan `s` anahtarları `app-volumes`, `app-outputs`, `hidden-apps`, `arrangement` (mixer) ve `device-names` (audio-priority); sıralı kimlik listeleri `as`. Kısayol anahtarları `ubikit-output-switcher-shortcut` ve `ubikit-mic-mute-shortcut` (`as`, Mutter ad uzayında küresel benzersiz).
- **İç eylemler:** `_` ile başlayan eylemler (`_audio`, `_persist`, `_enforce`, `_place`) yalnızca `Msg::Internal` ile gelir; `api.rs` dışarıdan gelenleri `InvalidArgs("Unknown action: {}")` ile reddeder.
- D-Bus API sürümü **1** kalır (yalnızca eklemeler).
- D-Bus'tan çıkan her hata metni çevrilmiştir: özellikler `InvalidArgs`/`Failed` metnini **oluşturdukları yerde** `gettext` ile üretir.
- Testler gerçek ses sunucusuna dokunmaz; tek istisna isteğe bağlı `make smoke-audio` (Görev 7). D-Bus testleri `UBIKIT_AUDIO_BACKEND=fake` ile çalışır.
- **Çeviri her görevde:** yeni kullanıcı metni ekleyen görev, yeni kaynak dosyayı `po/POTFILES`'a ekler, `make check-po` çalıştırır (bu `po/tr.po`'yu `msgmerge` ile günceller), yeni/`fuzzy` girdileri §11 terim sözlüğüne uyarak Türkçeye çevirir, `#, fuzzy` işaretlerini kaldırır ve `make check-po` temiz geçene kadar tekrarlar. Eski msgid'ler `#~` olarak kalabilir.
- Commit mesajları İngilizce, Conventional Commits; her commit şu satırla biter: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Dosya haritası

```
crates/ubikit-core/
  Cargo.toml                 + tracing
  src/lib.rs                 + pub mod sound
  src/catalog.rs             ses girdileri: ad/açıklama/yan/sekme, .done()
  src/presets.rs             essential += sound_output_switcher, mic_mute
  src/settings.rs            yeni anahtar sabitleri, şema varsayılanları, u32_range, json_shape, get_str/get_str_list
  src/feature.rs             SettingWrite, FeatureCtx{settings, writes}, ctx.set(), Feature::shutdown()
  src/runtime.rs             sahnelenen yazmalar, stop_all→shutdown, UnknownAction/UnknownPreset, preset-offered
  src/transfer.rs            ImportError::InvalidValue, JSON şekil denetimi
  src/paths.rs               state_dir()
  src/sound/mod.rs           DeviceId/AppKey/StreamId, Direction, Tier, PortType, Availability, Port, Device, Stream, Snapshot, sorted_outputs
  src/sound/percent.rs       parse_percent, is_unity, clamp_gain, clamp_level, round_gain
  src/sound/prefs.rs         JSON/as anahtarlarının ayrıştırma + temizleme + serileştirmesi
  src/sound/arrangement.rs   Arrangement (order/pinned, ordered, set_pinned, move_by, place)
  src/sound/apps.rs          is_listable, app_key, display_name, AppRow, group_rows, visible_when_hiding_inactive
  src/sound/switcher.rs      next_output, reorder_selection
  src/sound/priority.rs      tier, seed, place_new, target, move_to, device_names
  src/sound/headphones.rs    looks_like_headphones, HeadphoneGuard
  src/sound/mic.rs           MuteFile, MuteState, Outcome, Reaction
  src/sound/input.rs         InputDecision, resolve_input, InputRestore, restorable_input
crates/ubikitd/
  Cargo.toml                 + serde, futures-util, libpulse-binding, libpulse-glib-binding
  src/i18n.rs                + pub fn fill (api.rs'ten taşınır)
  src/launcher.rs            XDG kapsam adı, çıkış kodu uyarısı
  src/api.rs                 çeviri, `_` reddi, Testing arayüzü
  src/app.rs                 Msg::Testing, ses arka ucu seçimi, Testing nesnesi kaydı
  src/audio/mod.rs           AudioBackend, Change, Connection, AudioError, Call
  src/audio/fake.rs          FakeBackend
  src/audio/hub.rs           AudioHub
  src/audio/pulse.rs         PulseBackend + saf dönüşüm yardımcıları
  src/audio/testing.rs       io.github.furkan.Ubikit1.Testing (zbus arayüzü, yalnızca fake)
  src/features/mod.rs        all() → Built { features, fake }
  src/features/timer.rs      Scheduler (eylem + belirteç), GlibScheduler, Timer, GlibTimer, ManualTimer
  src/features/gnome.rs      (GlibScheduler buradan timer.rs'e taşınır)
  src/features/keep_awake.rs schedule(after, "expire", token)
  src/features/mixer.rs  output_switcher.rs  audio_priority.rs  mic_mute.rs
  src/features/state_file.rs JsonStateFile (atomik)
  src/features/test_support.rs  (#[cfg(test)]) Harness
  tests/dbus_api.rs          + ses senaryoları
  tests/audio_smoke.rs       UBIKIT_AUDIO_SMOKE=1 iken gerçek PipeWire
crates/ubikit-settings/src/
  client.rs                  + invoke, get_state, FeatureStateChanged, has_page
  live.rs  shortcut_row.rs  device_list.rs  preset_offer.rs
  mixer.rs  output_switcher.rs  audio_priority.rs  mic_mute.rs
  hub.rs  window.rs          öneri satırı, yeni sayfalar
extension/ubikit@furkan.github.io/
  extension.js  dbus/client.js  stylesheet.css  shortcuts.js
  panel/indicator.js  panel/model.js  panel/mixer.js  panel/mixer-model.js
  panel/sound-widgets.js  panel/priority.js  panel/switcher.js
  icons/ubikit-boost-symbolic.svg
tests/extension/run.js
tests/audio/pw-fixtures.sh
data/io.github.furkan.Ubikit.gschema.xml
po/POTFILES  po/tr.po
packaging/uninstall.sh  Makefile  README.md
```

---

### Task 1: Aşama 0 devir işleri (başlatıcı, kaldırma, hata çevirisi, panel "Yükleniyor")

Spec §2.1–2.4. Küçük, bağımsız düzeltmeler.

**Files:**
- Modify: `crates/ubikitd/src/launcher.rs`, `crates/ubikitd/src/i18n.rs`, `crates/ubikitd/src/api.rs`, `crates/ubikitd/src/features/keep_awake.rs`, `crates/ubikit-core/src/runtime.rs`
- Modify: `packaging/uninstall.sh`
- Modify: `extension/ubikit@furkan.github.io/panel/model.js`, `panel/indicator.js`, `dbus/client.js`, `tests/extension/run.js`
- Modify: `po/tr.po` (+ `po/POTFILES` değişmez)

**Interfaces:**
- Produces:
  - `ubikitd::i18n::fill(template: &str, args: &[&str]) -> String` (api.rs'teki özel `fill` buraya `pub` olarak taşınır; davranış aynı).
  - `ubikitd::launcher::scope_unit(random: u32) -> String` → `"app-io.github.furkan.Ubikit-{random:08x}.scope"`.
  - `ubikit_core::runtime::RuntimeError::{UnknownAction(String), UnknownPreset(String)}` (yeni varyantlar).
  - `buildPanelModel(catalog, states, activeTab, health)` — `health = {loading, serviceDown, versionMismatch}`; `loading` iken `{kind: 'loading'}`.

- [ ] **Step 1: Başlatıcı testlerini yaz (önce başarısız)**

`crates/ubikitd/src/launcher.rs` testlerinde `settings_run_in_their_own_scope`'u değiştir ve yeni test ekle:

```rust
    #[test]
    fn scope_names_follow_the_xdg_app_format() {
        assert_eq!(
            scope_unit(0xdead_beef),
            "app-io.github.furkan.Ubikit-deadbeef.scope"
        );
        assert_eq!(scope_unit(1), "app-io.github.furkan.Ubikit-00000001.scope");
    }

    #[test]
    fn settings_run_in_their_own_scope() {
        let (program, args) = scoped_command(
            Path::new("/usr/bin/ubikit-settings"),
            &["--page=general".to_string()],
            "app-io.github.furkan.Ubikit-0000002a.scope",
        );
        assert_eq!(program, "systemd-run");
        assert_eq!(
            args,
            [
                "--user",
                "--scope",
                "--collect",
                "--quiet",
                "--unit=app-io.github.furkan.Ubikit-0000002a.scope",
                "--",
                "/usr/bin/ubikit-settings",
                "--page=general"
            ]
        );
        let (_, args) = scoped_command(Path::new("ubikit-settings"), &[], "u.scope");
        assert_eq!(args.last().map(String::as_str), Some("ubikit-settings"));
    }
```

Run: `cargo test -p ubikitd launcher` → Expected: FAIL (derleme hatası: `scope_unit` yok, `scoped_command` 2 argüman alıyor).

- [ ] **Step 2: Başlatıcıyı uygula**

```rust
/// XDG app scope name for one launch. A fresh random part per launch keeps
/// two windows started by the same service from colliding; no `-` inside it,
/// so XDG parsing stays unambiguous. No slice: `systemd-run --user --scope`
/// uses `app.slice`, like GNOME's own app scopes.
pub fn scope_unit(random: u32) -> String {
    format!("app-io.github.furkan.Ubikit-{random:08x}.scope")
}

fn scoped_command(binary: &Path, args: &[String], unit: &str) -> (String, Vec<String>) {
    let mut scoped: Vec<String> = ["--user", "--scope", "--collect", "--quiet"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    scoped.push(format!("--unit={unit}"));
    scoped.push("--".to_string());
    scoped.push(binary.to_string_lossy().into_owned());
    scoped.extend(args.iter().cloned());
    ("systemd-run".to_string(), scoped)
}

fn spawn(args: &[String]) -> io::Result<()> {
    let binary = settings_binary();
    let unit = scope_unit(glib::random_int());
    let (program, scoped_args) = scoped_command(&binary, args, &unit);
    let mut child = match Command::new(&program).args(&scoped_args).spawn() {
        Ok(child) => child,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            tracing::warn!("{program} not found; starting ubikit-settings in the service's cgroup");
            Command::new(&binary).args(args).spawn()?
        }
        Err(e) => return Err(e),
    };
    // Reap the child so it never lingers as a zombie, and say why it failed.
    std::thread::spawn(move || match child.wait() {
        Ok(status) if !status.success() => {
            tracing::warn!("ubikit-settings exited with {status}")
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("cannot wait for ubikit-settings: {e}"),
    });
    Ok(())
}
```

`tracing::warn!` başka iş parçacığından çağrılabilir (journald katmanı `Send + Sync`). `ExitStatus`'un `Display`'i sinyalle ölümü de yazar ("signal: 9 (SIGKILL)").

- [ ] **Step 3: `fill`'i `i18n.rs`'e taşı**

`crates/ubikitd/src/i18n.rs` sonuna ekle (api.rs'teki gövdenin aynısı) ve api.rs'ten sil; api.rs `use crate::i18n::fill;` kullanır. `fill_substitutes_in_order_and_once` testini de `i18n.rs`'in yeni `#[cfg(test)] mod tests`'ine taşı.

```rust
/// Replaces each `{}` in a translated template with the next argument. One
/// pass over the template, so an argument that contains `{}` is left alone.
pub fn fill(template: &str, args: &[&str]) -> String {
    let mut args = args.iter();
    let mut out = String::new();
    for (i, part) in template.split("{}").enumerate() {
        if i > 0 {
            out.push_str(args.next().copied().unwrap_or("{}"));
        }
        out.push_str(part);
    }
    out
}
```

- [ ] **Step 4: Çalışma zamanı hata varyantları — testleri güncelle (önce başarısız)**

`crates/ubikit-core/src/runtime.rs` testlerinde iki beklentiyi değiştir:

```rust
        assert_eq!(
            block_on(rt.invoke("keep_awake", "dance", json!({}))),
            Err(RuntimeError::UnknownAction("dance".into()))
        );
```
```rust
        assert_eq!(
            block_on(rt.apply_preset("nope")),
            Err(RuntimeError::UnknownPreset("nope".into()))
        );
```

Run: `cargo test -p ubikit-core runtime` → Expected: FAIL (varyantlar yok).

- [ ] **Step 5: Varyantları ekle**

```rust
    #[error("unknown action: {0}")]
    UnknownAction(String),
    #[error("unknown preset: {0}")]
    UnknownPreset(String),
```

`invoke` eşlemesi: `InvokeError::UnknownAction(a) => RuntimeError::UnknownAction(a)`. `apply_preset`: `.ok_or_else(|| RuntimeError::UnknownPreset(id.into()))?`.

- [ ] **Step 6: API kenarında çeviri — testler (önce başarısız)**

`crates/ubikitd/src/api.rs` testindeki `runtime_errors_read_naturally`'yi tüm varyantları kapsayacak biçimde değiştir:

```rust
    #[test]
    fn every_runtime_error_has_a_translated_message() {
        use ubikit_core::settings::SettingsError;
        let msg = |e| runtime_message(&e);
        assert_eq!(msg(RuntimeError::UnknownFeature("nope".into())), "Unknown feature: nope");
        assert_eq!(
            msg(RuntimeError::NotImplemented("music_block".into())),
            "This feature is not available yet: music_block"
        );
        assert_eq!(
            msg(RuntimeError::NotRunning("keep_awake".into())),
            "This feature is not turned on: keep_awake"
        );
        assert_eq!(msg(RuntimeError::UnknownAction("dance".into())), "Unknown action: dance");
        assert_eq!(msg(RuntimeError::UnknownPreset("nope".into())), "Unknown preset: nope");
        assert_eq!(msg(RuntimeError::InvalidArgs("already translated".into())), "already translated");
        assert_eq!(msg(RuntimeError::Failed("boom".into())), "boom");
        assert_eq!(
            msg(RuntimeError::InvalidImport(ImportError::NotUbikitFile)),
            "Not a Ubikit settings file"
        );
        assert_eq!(
            msg(RuntimeError::Settings(SettingsError::Backend("disk full".into()))),
            "Could not save the setting: settings backend: disk full"
        );
    }

    #[test]
    fn internal_actions_are_not_callable() {
        assert!(is_internal_action("_audio"));
        assert!(!is_internal_action("toggle"));
    }
```

Run: `cargo test -p ubikitd api` → Expected: FAIL.

- [ ] **Step 7: Çeviriyi uygula**

```rust
/// Actions starting with `_` are sent by the service to itself (timers,
/// audio events) and are never accepted from D-Bus.
fn is_internal_action(action: &str) -> bool {
    action.starts_with('_')
}

fn runtime_message(e: &RuntimeError) -> String {
    match e {
        RuntimeError::UnknownFeature(id) => fill(&gettext("Unknown feature: {}"), &[id]),
        RuntimeError::NotImplemented(id) => {
            fill(&gettext("This feature is not available yet: {}"), &[id])
        }
        RuntimeError::NotRunning(id) => fill(&gettext("This feature is not turned on: {}"), &[id]),
        RuntimeError::UnknownAction(action) => fill(&gettext("Unknown action: {}"), &[action]),
        RuntimeError::UnknownPreset(id) => fill(&gettext("Unknown preset: {}"), &[id]),
        RuntimeError::InvalidImport(e) => import_message(e),
        RuntimeError::Settings(e) => {
            fill(&gettext("Could not save the setting: {}"), &[&e.to_string()])
        }
        // Features translate these where they create them.
        RuntimeError::InvalidArgs(m) | RuntimeError::Failed(m) => m.clone(),
    }
}
```

`From<RuntimeError> for ApiError`: `UnknownAction(_) | UnknownPreset(_) | InvalidArgs(_) => ApiError::InvalidArgs(message)`. `invoke` yönteminin başına:

```rust
        if is_internal_action(&action) {
            return Err(ApiError::InvalidArgs(fill(&gettext("Unknown action: {}"), &[&action])));
        }
```

ve JSON hatası: `ApiError::InvalidArgs(fill(&gettext("Arguments are not valid JSON: {}"), &[&e.to_string()]))`.

- [ ] **Step 8: Keep Awake hata metinlerini kaynağında çevir**

`crates/ubikitd/src/features/keep_awake.rs` `duration()` içinde:

```rust
                    let n = v.as_u64().ok_or_else(|| {
                        InvokeError::InvalidArgs(fill(
                            &gettext("{} must be a non-negative integer"),
                            &[name],
                        ))
                    })?;
                    if n > limit {
                        return Err(InvokeError::InvalidArgs(fill(
                            &gettext("{} must be at most {}"),
                            &[name, &limit.to_string()],
                        )));
                    }
```

(`use crate::i18n::fill;`). Testlerdeki metin beklentileri değişmez (katalog yokken `gettext` msgid'i döndürür).

- [ ] **Step 9: uninstall.sh**

`systemctl --user stop ubikitd.service 2>/dev/null || true` satırından hemen sonra:

```bash
# A settings window runs in its own scope and outlives the service.
pkill -x ubikit-settings 2>/dev/null || true
```

`--purge` bloğunda `rm -rf "$DATADIR/ubikit"` satırından sonra:

```bash
    rm -rf "${XDG_STATE_HOME:-$HOME/.local/state}/ubikit"
```

- [ ] **Step 10: Panel "Yükleniyor" — gjs testi (önce başarısız)**

`tests/extension/run.js`'e (`version mismatch wins` testinden sonra) ekle:

```js
test('loading until the first catalog or error', () => {
    eq(buildPanelModel(null, new Map(), 'controls', {loading: true, serviceDown: false, versionMismatch: false}),
        {kind: 'loading'});
    eq(buildPanelModel(null, new Map(), 'controls', {loading: true, serviceDown: false, versionMismatch: true}),
        {kind: 'version-mismatch'});
    eq(buildPanelModel(null, new Map(), 'controls', {loading: false, serviceDown: true, versionMismatch: false}).kind,
        'service-down');
});
```

Run: `make test-extension` → Expected: `FAIL - loading until the first catalog or error`.

- [ ] **Step 11: Model, istemci, gösterge**

`panel/model.js`: JSDoc `health` tipine `loading: boolean` ekle; `versionMismatch` denetiminden hemen sonra:

```js
    if (health.loading)
        return {kind: 'loading'};
```

`dbus/client.js` `_setHealth`:

```js
    _setHealth(serviceDown, versionMismatch) {
        if (!this._destroyed)
            this._callbacks.onHealth({loading: false, serviceDown, versionMismatch});
    }
```

`panel/indicator.js`: başlangıç `this._health = {loading: true, serviceDown: false, versionMismatch: false};`; `_render()` içinde `service-down` dalından önce:

```js
        if (model.kind === 'loading') {
            this._addInfo(_('Loading…'));
            return;
        }
```

- [ ] **Step 12: Çeviriler ve tam denetim**

`make check-po` çalıştır; `po/tr.po`'daki yeni girdileri çevir: "Unknown action: {}" → "Bilinmeyen eylem: {}", "Unknown preset: {}" → "Bilinmeyen ön ayar: {}", "Could not save the setting: {}" → "Ayar kaydedilemedi: {}", "Arguments are not valid JSON: {}" → "Argümanlar geçerli JSON değil: {}", "{} must be a non-negative integer" → "{} negatif olmayan bir tam sayı olmalıdır", "{} must be at most {}" → "{} en çok {} olabilir", "Loading…" → "Yükleniyor…".

Run: `make check` → Expected: tümü geçer.

- [ ] **Step 13: Commit**

```bash
git add crates/ubikitd crates/ubikit-core/src/runtime.rs packaging/uninstall.sh extension tests/extension po
git commit -m "fix: close Phase 0 follow-ups (XDG scope, translated errors, panel loading)

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 2: Çekirdek: katalog, ayar şemaları, ön ayar önerisi, Feature sözleşmesi eklemeleri

Spec §2.6, §3, §6.1–6.3, §7.1 (`feature.rs`, `runtime.rs`, `settings.rs`, `transfer.rs`, `paths.rs`, `presets.rs`).

**Files:**
- Modify: `crates/ubikit-core/Cargo.toml` (+ `tracing.workspace = true`)
- Modify: `crates/ubikit-core/src/{catalog,presets,settings,feature,runtime,transfer,paths}.rs`
- Modify: `data/io.github.furkan.Ubikit.gschema.xml`
- Modify: `crates/ubikitd/src/features/keep_awake.rs` (yalnızca test yardımcısı `ctx`), `crates/ubikitd/src/api.rs` (`InvalidValue` metni), `crates/ubikitd/tests/dbus_api.rs` (sayı beklentisi)
- Modify: `po/tr.po`

**Interfaces:**
- Produces (`ubikit_core::settings`):
  ```rust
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
  pub enum JsonShape { Object }
  pub fn json_shape(schema: &str, key: &str) -> Option<JsonShape>;
  pub fn get_str(b: &dyn SettingsBackend, schema: &str, key: &str) -> Option<String>;
  pub fn get_str_list(b: &dyn SettingsBackend, schema: &str, key: &str) -> Option<Vec<String>>;
  ```
- Produces (`ubikit_core::feature`):
  ```rust
  pub struct SettingWrite { pub schema: String, pub key: String, pub value: SettingValue }
  pub struct FeatureCtx<'a> { pub settings: &'a dyn SettingsBackend, pub writes: &'a RefCell<Vec<SettingWrite>> }
  impl FeatureCtx<'_> { pub fn set(&self, schema: &str, key: &str, value: SettingValue); }
  // Feature trait'ine: async fn shutdown(&mut self) { self.stop().await }
  ```
- Produces: `ubikit_core::transfer::ImportError::InvalidValue(String)` (`"{0}: invalid value"`); `ubikit_core::paths::state_dir(xdg_state_home: Option<OsString>, home: Option<&Path>) -> Option<PathBuf>`.
- Runtime davranışı: her `start`/`invoke`/`settings_changed` çağrısının sahnelediği yazmalar çağrı bitince sırayla uygulanır (hata → `tracing::warn!`); `stop_all()` her çalışan özellikte `shutdown()` çağırır; `apply_preset` uygulanan listeyi `preset-offered`'a da yazar.

- [ ] **Step 1: Katalog testlerini güncelle (önce başarısız)**

`crates/ubikit-core/src/catalog.rs` testlerinde `only_keep_awake_is_implemented_in_phase_zero`'yu şu iki testle değiştir:

```rust
    #[test]
    fn implemented_set_matches_phase_one() {
        let implemented: Vec<_> = CATALOG
            .iter()
            .filter(|e| e.implemented)
            .map(|e| e.id)
            .collect();
        assert_eq!(
            implemented,
            vec![
                "mixer",
                "sound_output_switcher",
                "audio_priority",
                "mic_mute",
                "keep_awake"
            ]
        );
        let ka = find("keep_awake").unwrap();
        assert_eq!(ka.phase, 0);
        assert_eq!(ka.panel_tab, Some(PanelTab::Controls));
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
        assert_eq!(find("audio_priority").unwrap().name, "Audio Device Priority");
        assert_eq!(find("mixer").unwrap().side, Side::Daemon);
        assert!(!find("music_block").unwrap().implemented);
        for id in ["mixer", "sound_output_switcher", "audio_priority", "mic_mute"] {
            let e = find(id).unwrap();
            assert_eq!(e.energy, Energy::Idle, "{id}");
            assert!(e.permissions.is_empty(), "{id}");
        }
    }
```

Run: `cargo test -p ubikit-core catalog` → Expected: FAIL.

- [ ] **Step 2: Katalog girdilerini güncelle**

Ses bölümündeki dört girdiyi şöyle yap (`music_block` değişmez):

```rust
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
```

Run: `cargo test -p ubikit-core catalog` → Expected: PASS.

- [ ] **Step 3: Runtime testlerindeki "uygulanmamış" örneği değiştir**

`.done()` sonrası `mixer` artık uygulanmış sayılır. `runtime.rs` testlerinde **her** `"mixer"` geçişini `"window_layout"` yap (Fake özelliğin kimliği, `install_rejects_unknown_and_unimplemented`, `catalog_json_describes_everything` içindeki `let mixer = …find(|f| f["id"] == "window_layout")`, `externally_installed_unimplemented_features_never_start`). `window_layout` Aşama 2'dedir, uygulanmamıştır.

- [ ] **Step 4: Ayar modeli testlerini yaz (önce başarısız)**

`crates/ubikit-core/src/settings.rs` testlerinde `defaults_are_loaded`'ı değiştir ve yenilerini ekle:

```rust
    #[test]
    fn defaults_are_loaded() {
        let b = MemoryBackend::with_defaults();
        assert_eq!(installed(&b), Vec::<String>::new());
        assert_eq!(get_bool(&b, ROOT_SCHEMA, KEY_HAS_ONBOARDED), Some(false));
        assert_eq!(get_u32(&b, &ka(), KEEP_AWAKE_DURATION), Some(0));
        assert_eq!(
            b.schemas(),
            vec![
                ROOT_SCHEMA.to_string(),
                ka(),
                catalog::schema_id("mixer"),
                catalog::schema_id("sound_output_switcher"),
                catalog::schema_id("audio_priority"),
                catalog::schema_id("mic_mute"),
            ]
        );
        assert_eq!(
            b.keys(ROOT_SCHEMA),
            vec!["has-onboarded", "installed-features", "last-preset", "preset-offered"]
        );
        let total: usize = b.schemas().iter().map(|s| b.keys(s).len()).sum();
        assert_eq!(total, 31);
    }

    #[test]
    fn sound_defaults_match_the_spec() {
        let b = MemoryBackend::with_defaults();
        let mixer = catalog::schema_id("mixer");
        assert_eq!(get_str(&b, &mixer, MIXER_APP_VOLUMES).as_deref(), Some("{}"));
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
        assert_eq!(get_str_list(&b, ROOT_SCHEMA, KEY_PRESET_OFFERED), Some(vec![]));
    }

    #[test]
    fn headphone_percent_has_a_range_and_json_keys_have_a_shape() {
        let b = MemoryBackend::with_defaults();
        let mixer = catalog::schema_id("mixer");
        assert_eq!(u32_range(&mixer, MIXER_DISCONNECT_PERCENT), Some((10, 100)));
        assert!(!b.range_check(&mixer, MIXER_DISCONNECT_PERCENT, &SettingValue::U32(5)));
        assert!(b.range_check(&mixer, MIXER_DISCONNECT_PERCENT, &SettingValue::U32(100)));
        for key in [MIXER_APP_VOLUMES, MIXER_APP_OUTPUTS, MIXER_HIDDEN_APPS, MIXER_ARRANGEMENT] {
            assert_eq!(json_shape(&mixer, key), Some(JsonShape::Object), "{key}");
        }
        assert_eq!(
            json_shape(&catalog::schema_id("audio_priority"), PRIORITY_DEVICE_NAMES),
            Some(JsonShape::Object)
        );
        assert_eq!(json_shape(&mixer, MIXER_PREFERRED_INPUT), None);
        assert_eq!(json_shape(ROOT_SCHEMA, KEY_LAST_PRESET), None);
    }
```

Run: `cargo test -p ubikit-core settings` → Expected: FAIL (sabitler/işlevler yok).

- [ ] **Step 5: Ayar modelini uygula**

Interfaces'teki sabitleri ekle. `schema_defaults()`'u şu sırayla genişlet (anahtar sırası önemsizdir; `MemoryBackend` sıralar):

```rust
pub fn schema_defaults() -> Vec<(String, Vec<(&'static str, SettingValue)>)> {
    let s = |v: &str| SettingValue::Str(v.to_string());
    let list = |v: &[&str]| SettingValue::StrList(v.iter().map(|x| x.to_string()).collect());
    vec![
        (
            ROOT_SCHEMA.to_string(),
            vec![
                (KEY_HAS_ONBOARDED, SettingValue::Bool(false)),
                (KEY_INSTALLED, list(&[])),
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
    ]
}

/// The `<range>` of an unsigned key, if the schema declares one.
pub fn u32_range(schema: &str, key: &str) -> Option<(u32, u32)> {
    if schema == catalog::schema_id("keep_awake") && key == KEEP_AWAKE_DURATION {
        return Some((0, 1440));
    }
    if schema == catalog::schema_id("mixer") && key == MIXER_DISCONNECT_PERCENT {
        return Some((10, 100));
    }
    None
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
    (mixer_object || priority_object).then_some(JsonShape::Object)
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
```

- [ ] **Step 6: gschema.xml**

Kök şemaya `last-preset`'ten sonra ekle:

```xml
    <key name="preset-offered" type="as">
      <default>[]</default>
      <summary>Features already offered from the last preset</summary>
      <description>Features of the last applied preset that were installed or offered once. Written by ubikitd (ApplyPreset) and ubikit-settings (offer row).</description>
    </key>
```

Keep Awake şemasından sonra ekle:

```xml
  <schema id="io.github.furkan.Ubikit.mixer" path="/io/github/furkan/Ubikit/features/mixer/">
    <key name="enabled" type="b">
      <default>true</default>
      <summary>Volume Mixer is on</summary>
    </key>
    <key name="app-volumes" type="s">
      <default>'{}'</default>
      <summary>Per-app volume</summary>
      <description>JSON object: app key → linear gain 0–2. 1 (100%) is never stored.</description>
    </key>
    <key name="app-outputs" type="s">
      <default>'{}'</default>
      <summary>Per-app output</summary>
      <description>JSON object: app key → sink name.</description>
    </key>
    <key name="hide-inactive-apps" type="b">
      <default>false</default>
      <summary>Hide inactive apps</summary>
    </key>
    <key name="hidden-apps" type="s">
      <default>'{}'</default>
      <summary>Apps hidden from the list</summary>
      <description>JSON object: app key → display name.</description>
    </key>
    <key name="arrangement" type="s">
      <default>'{}'</default>
      <summary>App order and pins</summary>
      <description>JSON object {"order": [keys], "pinned": [keys]}.</description>
    </key>
    <key name="lower-volume-on-headphones-disconnect" type="b">
      <default>false</default>
      <summary>Lower volume when headphones disconnect</summary>
    </key>
    <key name="headphones-disconnect-volume-percent" type="u">
      <range min="10" max="100"/>
      <default>25</default>
      <summary>Volume after headphones disconnect</summary>
    </key>
    <key name="preferred-input" type="s">
      <default>''</default>
      <summary>Preferred microphone</summary>
      <description>Source name; empty follows the system default.</description>
    </key>
  </schema>
  <schema id="io.github.furkan.Ubikit.sound-output-switcher" path="/io/github/furkan/Ubikit/features/sound-output-switcher/">
    <key name="enabled" type="b">
      <default>true</default>
      <summary>Output Switcher is on</summary>
    </key>
    <key name="shortcut-enabled" type="b">
      <default>false</default>
      <summary>Switch outputs with shortcut</summary>
    </key>
    <key name="ubikit-output-switcher-shortcut" type="as">
      <default>['&lt;Control&gt;&lt;Alt&gt;&lt;Super&gt;s']</default>
      <summary>Output switcher shortcut</summary>
    </key>
    <key name="devices" type="as">
      <default>[]</default>
      <summary>Outputs in cycle</summary>
      <description>Sink names, in cycle order.</description>
    </key>
  </schema>
  <schema id="io.github.furkan.Ubikit.audio-priority" path="/io/github/furkan/Ubikit/features/audio-priority/">
    <key name="enabled" type="b">
      <default>true</default>
      <summary>Audio Device Priority is on</summary>
    </key>
    <key name="output-enabled" type="b">
      <default>true</default>
      <summary>Switch to the highest-priority output automatically</summary>
    </key>
    <key name="input-enabled" type="b">
      <default>true</default>
      <summary>Switch to the highest-priority microphone automatically</summary>
    </key>
    <key name="output-devices" type="as">
      <default>[]</default>
      <summary>Output priority list</summary>
    </key>
    <key name="input-devices" type="as">
      <default>[]</default>
      <summary>Microphone priority list</summary>
    </key>
    <key name="device-names" type="s">
      <default>'{}'</default>
      <summary>Last known device names</summary>
      <description>JSON object: device name → description.</description>
    </key>
  </schema>
  <schema id="io.github.furkan.Ubikit.mic-mute" path="/io/github/furkan/Ubikit/features/mic-mute/">
    <key name="enabled" type="b">
      <default>true</default>
      <summary>Mute Microphone is on</summary>
    </key>
    <key name="shortcut-enabled" type="b">
      <default>false</default>
      <summary>Global shortcut</summary>
    </key>
    <key name="ubikit-mic-mute-shortcut" type="as">
      <default>['&lt;Control&gt;&lt;Alt&gt;&lt;Super&gt;m']</default>
      <summary>Microphone mute shortcut</summary>
    </key>
    <key name="show-indicator" type="b">
      <default>true</default>
      <summary>Show in the top bar while muted</summary>
    </key>
  </schema>
```

roxmltree `&lt;…&gt;` varlıklarını çözer; `tests/schema_xml.rs` metni `['<Control><Alt><Super>s']` olarak karşılaştırır (kod değişmez).

Run: `make schemas && cargo test -p ubikit-core` → Expected: `settings` ve `schema_xml` testleri PASS; `transfer` sayı testleri FAIL (sonraki adım).

- [ ] **Step 7: İçe aktarma JSON denetimi — testler (önce başarısız)**

`transfer.rs` testlerinde `export_lists_every_key` içindeki `7` → `31`, `round_trip_restores_values` içindeki `6` → `30`. Yeni test:

```rust
    #[test]
    fn json_keys_must_hold_a_json_object() {
        let b = MemoryBackend::with_defaults();
        let name = "io.github.furkan.Ubikit.mixer/app-volumes";
        for bad in ["not json", "[]", "1", "\"x\""] {
            let text = json!({"format": FORMAT, "version": 1, "keys": { name: bad }}).to_string();
            let err = plan_import(&b, &text, &yes).unwrap_err();
            assert_eq!(err, ImportError::InvalidValue(name.into()), "{bad}");
            assert_eq!(err.to_string(), format!("{name}: invalid value"));
        }
        let ok = json!({"format": FORMAT, "version": 1, "keys": { name: "{\"firefox\":0.5}" }}).to_string();
        let plan = plan_import(&b, &ok, &yes).unwrap();
        assert_eq!(
            plan.values,
            vec![(
                schema_id("mixer"),
                "app-volumes".to_string(),
                SettingValue::Str("{\"firefox\":0.5}".into())
            )]
        );
    }
```

`runtime.rs` `import_applies_settings_and_installs` içindeki `report.applied` beklentisi `7` → `31`. `crates/ubikitd/tests/dbus_api.rs` `export_import_round_trip` içindeki `report["applied"]` `7` → `31`.

Run: `cargo test -p ubikit-core transfer` → Expected: FAIL (`InvalidValue` yok).

- [ ] **Step 8: Denetimi uygula**

```rust
    #[error("{0}: invalid value")]
    InvalidValue(String),
```

`plan_import` içinde `range_check`'ten hemen sonra:

```rust
        if let (Some(JsonShape::Object), SettingValue::Str(text)) =
            (json_shape(schema, key), &value)
        {
            if !matches!(serde_json::from_str::<Value>(text), Ok(Value::Object(_))) {
                return Err(ImportError::InvalidValue(name.clone()));
            }
        }
```

(`use crate::settings::{json_shape, JsonShape, …}`.) `crates/ubikitd/src/api.rs` `import_message`'a: `ImportError::InvalidValue(name) => fill(&gettext("{}: invalid value"), &[name])`.

- [ ] **Step 9: `state_dir` — test ve uygulama**

`paths.rs` testleri:

```rust
    #[test]
    fn state_dir_prefers_xdg_state_home() {
        assert_eq!(
            state_dir(Some("/x/state".into()), Some(Path::new("/home/u"))),
            Some(PathBuf::from("/x/state/ubikit"))
        );
        assert_eq!(
            state_dir(Some("".into()), Some(Path::new("/home/u"))),
            Some(PathBuf::from("/home/u/.local/state/ubikit"))
        );
        assert_eq!(
            state_dir(Some("relative".into()), Some(Path::new("/home/u"))),
            Some(PathBuf::from("/home/u/.local/state/ubikit"))
        );
        assert_eq!(state_dir(None, None), None);
    }
```

```rust
/// `$XDG_STATE_HOME/ubikit`, or `~/.local/state/ubikit`. Relative or empty
/// XDG values are ignored, as the XDG spec requires.
pub fn state_dir(xdg_state_home: Option<OsString>, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = xdg_state_home.map(PathBuf::from) {
        if dir.is_absolute() {
            return Some(dir.join("ubikit"));
        }
    }
    home.map(|h| h.join(".local/state/ubikit"))
}
```

- [ ] **Step 10: Ön ayar — test ve uygulama**

`presets.rs` `find_by_id`: `assert_eq!(find("essential").unwrap().features.len(), 10);`. `essential`:

```rust
    Preset {
        id: "essential",
        name: n_("Essential"),
        description: n_(
            "Volume mixer, output switcher, microphone mute, Keep Awake and the system monitor.",
        ),
        features: &[
            "mixer",
            "sound_output_switcher",
            "mic_mute",
            "keep_awake",
            "monitor_cpu",
            "monitor_gpu",
            "monitor_memory",
            "monitor_network",
            "monitor_disk",
            "monitor_power",
        ],
    },
```

- [ ] **Step 11: Feature sözleşmesi + runtime — testler (önce başarısız)**

`runtime.rs` test modülünde `Fake`'e şunları ekle: `invoke` içine iki eylem ve `shutdown`:

```rust
                "write" => {
                    let schema = crate::catalog::schema_id("keep_awake");
                    let before = settings::get_u32(_ctx.settings, &schema, settings::KEEP_AWAKE_DURATION);
                    _ctx.set(&schema, settings::KEEP_AWAKE_DURATION, SettingValue::U32(30));
                    _ctx.set("nope", "nope", SettingValue::Bool(true));
                    // Reads during the call still see the old value.
                    Ok(json!({ "before": before }))
                }
```
```rust
        async fn shutdown(&mut self) {
            self.probe.log.borrow_mut().push("shutdown".into());
        }
```

(`invoke` imzasındaki `_ctx` parametresini kullanılır hâle getir.) Yeni testler:

```rust
    #[test]
    fn staged_writes_apply_after_the_call() {
        let (mut rt, _) = runtime();
        block_on(rt.set_installed("keep_awake", true)).unwrap();
        let (result, _) = block_on(rt.invoke("keep_awake", "write", json!({}))).unwrap();
        assert_eq!(result, json!({"before": 0}));
        assert_eq!(
            settings::get_u32(
                rt.backend(),
                &crate::catalog::schema_id("keep_awake"),
                settings::KEEP_AWAKE_DURATION
            ),
            Some(30)
        );
    }

    #[test]
    fn apply_preset_records_what_it_offered() {
        let (mut rt, _) = runtime();
        block_on(rt.apply_preset("essential")).unwrap();
        assert_eq!(
            settings::get_str_list(rt.backend(), crate::catalog::ROOT_SCHEMA, settings::KEY_PRESET_OFFERED),
            Some(vec!["keep_awake".to_string()])
        );
    }
```

`stop_all_stops_running_features` beklentisi `vec!["start", "shutdown"]` olur.

Run: `cargo test -p ubikit-core runtime` → Expected: FAIL (derleme: `ctx.set`, `shutdown` yok).

- [ ] **Step 12: Feature sözleşmesini uygula**

`feature.rs`:

```rust
use std::cell::RefCell;

use crate::settings::{SettingValue, SettingsBackend};

/// A setting write a feature asked for; applied after its call returns.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingWrite {
    pub schema: String,
    pub key: String,
    pub value: SettingValue,
}

/// What a feature may read, and the writes it stages, during one call.
pub struct FeatureCtx<'a> {
    pub settings: &'a dyn SettingsBackend,
    pub writes: &'a RefCell<Vec<SettingWrite>>,
}

impl FeatureCtx<'_> {
    /// Stages a write. Reads in the same call still see the old value; the
    /// runtime applies staged writes in order once the call returns.
    pub fn set(&self, schema: &str, key: &str, value: SettingValue) {
        self.writes.borrow_mut().push(SettingWrite {
            schema: schema.to_string(),
            key: key.to_string(),
            value,
        });
    }
}
```

`Feature` trait'ine `stop`'tan sonra:

```rust
    /// Called when the daemon itself stops. Defaults to `stop()`; features
    /// that should leave some effects in place across restarts override it.
    async fn shutdown(&mut self) {
        self.stop().await;
    }
```

`runtime.rs`'e:

```rust
    fn apply_writes(&mut self, writes: Vec<SettingWrite>) {
        for w in writes {
            if let Err(e) = self.backend.set(&w.schema, &w.key, w.value) {
                tracing::warn!("cannot save {}/{}: {e}", w.schema, w.key);
            }
        }
    }
```

`reconcile_inner` döngüsünde her özellik için `let writes = RefCell::new(Vec::new());` oluştur, `FeatureCtx { settings: &self.backend, writes: &writes }` ver, `match` bloğu bittikten (ctx ve slot ödünçleri düştükten) sonra `self.apply_writes(writes.into_inner());`. `invoke` da aynı: sonucu hesapla, `apply_writes`, sonra `?` ile hatayı döndür (hata durumunda da sahnelenmiş yazmalar uygulanır). `stop_all` `slot.feature.shutdown().await` çağırır. `apply_preset`, `write_installed(&list)` sonrası `self.backend.set(ROOT_SCHEMA, KEY_PRESET_OFFERED, SettingValue::StrList(list.clone()))?;`.

`crates/ubikitd/src/features/keep_awake.rs` testlerindeki `ctx` yardımcısı:

```rust
    fn ctx(b: &MemoryBackend) -> FeatureCtx<'_> {
        FeatureCtx {
            settings: b,
            writes: Box::leak(Box::default()),
        }
    }
```

Run: `cargo test --workspace` → Expected: PASS.

- [ ] **Step 13: Çeviriler, tam denetim, commit**

`make check-po`; yeni msgid'leri çevir: "Volume Mixer" → "Ses Mikseri", "Per-app volume, pinning and custom order." → "Uygulama başına ses, sabitleme ve özel sıralama.", "Output Switcher" → "Çıkış Değiştirici", "Cycle sound outputs with a shortcut." → "Ses çıkışları arasında kısayolla geçin.", "Audio Device Priority" → "Ses Cihazı Önceliği", "Automatically use your preferred audio devices." → "Tercih ettiğiniz ses cihazlarını otomatik kullanın.", "Mute Microphone" → "Mikrofonu Sessize Al", "Mute the microphone from anywhere." → "Mikrofonu her yerden sessize alın.", ön ayar açıklaması → "Ses mikseri, çıkış değiştirici, mikrofon sessize alma, Keep Awake ve sistem izleyici.", "{}: invalid value" → "{}: geçersiz değer". `fuzzy` işaretlerini kaldır.

Run: `make check` → Expected: PASS.

```bash
git add crates data po
git commit -m "feat(core): add sound settings schemas, preset offers and staged feature writes

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 3: `sound` çekirdeği I — ortak tipler, yüzde, tercihler, düzen

Spec §5.1.4–5.1.5, §6.3, §7.1, §7.2.1 (veri tipleri), §13.1 (`percent`, `prefs`, `arrangement`). Saf kod; libpulse'a bağlı değil.

**Files:**
- Create: `crates/ubikit-core/src/sound/mod.rs`, `sound/percent.rs`, `sound/prefs.rs`, `sound/arrangement.rs`
- Modify: `crates/ubikit-core/src/lib.rs` (`pub mod sound;`)

**Interfaces:**
- Produces (`ubikit_core::sound`):
  ```rust
  pub type DeviceId = String;  pub type AppKey = String;  pub type StreamId = u32;
  pub enum Direction { Output, Input }                        // serde: "output" | "input"
  pub enum Tier { Builtin, Hardware, Virtual }
  pub enum PortType { Unknown, Speaker, Headphones, Headset, Hdmi, Spdif, Usb, Bluetooth, Mic, Line, Other }
  pub enum Availability { Yes, No, Unknown }
  pub struct Port { pub name: String, pub description: String, pub port_type: PortType, pub available: Availability }
  pub struct Device { pub id: DeviceId, pub description: String, pub props: BTreeMap<String,String>,
                      pub card_props: Option<BTreeMap<String,String>>, pub active_port: Option<Port>,
                      pub ports: Vec<Port>, pub level: f64, pub muted: bool, pub running: bool }
  impl Device { pub fn is_available(&self) -> bool; pub fn name(&self) -> &str; pub fn prop(&self, key: &str) -> Option<&str>; }
  pub struct Stream { pub id: StreamId, pub props: BTreeMap<String,String>, pub sink: Option<DeviceId>,
                      pub gain: f64, pub muted: bool, pub corked: bool }
  pub struct Snapshot { pub sinks: Vec<Device>, pub sources: Vec<Device>, pub streams: Vec<Stream>,
                        pub default_sink: Option<DeviceId>, pub default_source: Option<DeviceId> }
  impl Snapshot { pub fn sink(&self, id: &str) -> Option<&Device>; pub fn source(&self, id: &str) -> Option<&Device>;
                  pub fn devices(&self, dir: Direction) -> &[Device]; pub fn default(&self, dir: Direction) -> Option<&str>; }
  pub fn sorted_outputs(sinks: &[Device], current: Option<&str>) -> Vec<Device>;
  ```
  Tüm veri tipleri `Clone, Debug, PartialEq, Serialize, Deserialize`; enum'lar `snake_case`; `Device`/`Stream` alanlarının çoğu `#[serde(default)]` (D-Bus test fikstürleri kısa yazılabilsin).
- Produces (`sound::percent`): `UNITY_EPSILON = 0.005`, `is_unity(f64) -> bool`, `parse_percent(&str, max_percent: u32) -> Option<f64>`, `clamp_gain(f64) -> Option<f64>`, `clamp_level(f64) -> Option<f64>`, `round_gain(f64) -> f64`, `percent_text(f64) -> u32`.
- Produces (`sound::prefs`): `MAX_ID_LEN = 512`, `MAX_ENTRIES = 1024`, `clean_id(&str) -> Option<String>`, `clean_id_list(&[String], max: usize) -> Vec<String>`, `parse_app_volumes(&str) -> Option<BTreeMap<AppKey, f64>>`, `parse_id_map(&str) -> Option<BTreeMap<String, String>>` (app-outputs, device-names), `parse_hidden_apps(&str) -> Option<BTreeMap<AppKey, String>>`, `app_volumes_to_json(&BTreeMap<AppKey,f64>) -> String`, `map_to_json(&BTreeMap<String,String>) -> String`. `None` = JSON geçersiz veya nesne değil (çağıran `warn` yazar, boş kabul eder).
- Produces (`sound::arrangement::Arrangement`): `parse(&str) -> Option<Self>`, `to_json(&self) -> String`, `is_pinned(&self, &str) -> bool`, `ordered(&self, rows: &[(AppKey, String)]) -> Vec<AppKey>`, `set_pinned(&mut self, &str, bool) -> bool`, `move_by(&mut self, key: &str, delta: i32, visible: &[(AppKey, String)]) -> bool`, `place(&mut self, key: &str, target: &str, after: bool, visible: &[(AppKey, String)]) -> bool`. `rows`/`visible` = görünen satırlar `(anahtar, görünen ad)`; dönüş `true` = düzen değişti (kaydedilmeli).

- [ ] **Step 1: `sound/mod.rs` — tipler ve testleri**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound rules shared by ubikitd and ubikit-settings. Pure functions over
//! plain data; nothing here talks to a sound server.

pub mod arrangement;
pub mod percent;
pub mod prefs;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Sink or source name: the stable id PulseAudio/PipeWire keep across replugs.
pub type DeviceId = String;
/// Per-app row key (see `apps::app_key`).
pub type AppKey = String;
/// Sink-input index (= PipeWire global id).
pub type StreamId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Output,
    Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Builtin,
    Hardware,
    Virtual,
}

/// Mirror of libpulse's `DevicePortType` (only what Ubikit looks at).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortType {
    #[default]
    Unknown,
    Speaker,
    Headphones,
    Headset,
    Hdmi,
    Spdif,
    Usb,
    Bluetooth,
    Mic,
    Line,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Yes,
    No,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Port {
    pub name: String,
    pub description: String,
    pub port_type: PortType,
    pub available: Availability,
}

fn one() -> f64 {
    1.0
}

/// A sink or (non-monitor) source. The backend fills raw fields only; tier
/// and headphone decisions are computed from them by this module.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    /// `None`: no card (null sink, filter, loopback, combine).
    #[serde(default)]
    pub card_props: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub active_port: Option<Port>,
    #[serde(default)]
    pub ports: Vec<Port>,
    /// Highest channel / PA_VOLUME_NORM (cubic scale, 1.0 = 100%).
    #[serde(default = "one")]
    pub level: f64,
    #[serde(default)]
    pub muted: bool,
    /// In the RUNNING state (for a source: something is recording).
    #[serde(default)]
    pub running: bool,
}

impl Device {
    /// Present and usable: no ports, or at least one port not known to be unplugged.
    pub fn is_available(&self) -> bool {
        self.ports.is_empty() || self.ports.iter().any(|p| p.available != Availability::No)
    }

    /// What users see: the description, or the id when it is empty.
    pub fn name(&self) -> &str {
        if self.description.trim().is_empty() {
            &self.id
        } else {
            &self.description
        }
    }

    /// A property of the device, falling back to its card's.
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props
            .get(key)
            .or_else(|| self.card_props.as_ref().and_then(|c| c.get(key)))
            .map(String::as_str)
    }
}

/// One playback stream (sink-input).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stream {
    pub id: StreamId,
    #[serde(default)]
    pub props: BTreeMap<String, String>,
    #[serde(default)]
    pub sink: Option<DeviceId>,
    /// Highest channel as linear amplitude (1.0 = 100%).
    #[serde(default = "one")]
    pub gain: f64,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub corked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    pub sinks: Vec<Device>,
    /// Monitor sources are never included.
    pub sources: Vec<Device>,
    pub streams: Vec<Stream>,
    pub default_sink: Option<DeviceId>,
    pub default_source: Option<DeviceId>,
}

impl Snapshot {
    pub fn sink(&self, id: &str) -> Option<&Device> {
        self.sinks.iter().find(|d| d.id == id)
    }

    pub fn source(&self, id: &str) -> Option<&Device> {
        self.sources.iter().find(|d| d.id == id)
    }

    pub fn devices(&self, dir: Direction) -> &[Device] {
        match dir {
            Direction::Output => &self.sinks,
            Direction::Input => &self.sources,
        }
    }

    pub fn default(&self, dir: Direction) -> Option<&str> {
        match dir {
            Direction::Output => self.default_sink.as_deref(),
            Direction::Input => self.default_source.as_deref(),
        }
    }
}

/// Output picker order (§5.1.9): current first, then by name (case-insensitive), then id.
pub fn sorted_outputs(sinks: &[Device], current: Option<&str>) -> Vec<Device> {
    let mut out = sinks.to_vec();
    out.sort_by(|a, b| {
        let a_cur = Some(a.id.as_str()) == current;
        let b_cur = Some(b.id.as_str()) == current;
        b_cur
            .cmp(&a_cur)
            .then_with(|| a.name().to_lowercase().cmp(&b.name().to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn dev(id: &str, description: &str) -> Device {
        Device {
            id: id.into(),
            description: description.into(),
            props: BTreeMap::new(),
            card_props: None,
            active_port: None,
            ports: Vec::new(),
            level: 1.0,
            muted: false,
            running: false,
        }
    }

    fn port(available: Availability) -> Port {
        Port {
            available,
            ..Port::default()
        }
    }

    #[test]
    fn availability_needs_one_usable_port() {
        let mut d = dev("a", "A");
        assert!(d.is_available());
        d.ports = vec![port(Availability::No)];
        assert!(!d.is_available());
        d.ports.push(port(Availability::Unknown));
        assert!(d.is_available());
    }

    #[test]
    fn names_fall_back_to_ids_and_props_to_the_card() {
        let mut d = dev("alsa_output.x", " ");
        assert_eq!(d.name(), "alsa_output.x");
        d.card_props = Some(BTreeMap::from([("device.bus".into(), "usb".into())]));
        assert_eq!(d.prop("device.bus"), Some("usb"));
        d.props.insert("device.bus".into(), "pci".into());
        assert_eq!(d.prop("device.bus"), Some("pci"));
    }

    #[test]
    fn outputs_sort_current_first_then_by_name() {
        let sinks = vec![dev("c", "beta"), dev("b", "Alpha"), dev("a", "alpha"), dev("z", "Zed")];
        let ids: Vec<_> = sorted_outputs(&sinks, Some("z")).into_iter().map(|d| d.id).collect();
        assert_eq!(ids, ["z", "a", "b", "c"]);
    }

    #[test]
    fn fixtures_deserialize_with_defaults() {
        let d: Device = serde_json::from_str(r#"{"id":"s","description":"S"}"#).unwrap();
        assert_eq!(d.level, 1.0);
        assert!(d.card_props.is_none());
        let s: Stream = serde_json::from_str(r#"{"id":7,"props":{"application.id":"a"}}"#).unwrap();
        assert_eq!((s.gain, s.corked, s.sink.clone()), (1.0, false, None));
        let snap: Snapshot = serde_json::from_str(r#"{"default_sink":"s"}"#).unwrap();
        assert_eq!(snap.default(Direction::Output), Some("s"));
        assert_eq!(serde_json::to_value(Direction::Input).unwrap(), "input");
    }
}
```

`crates/ubikit-core/src/lib.rs`'e `pub mod sound;` ekle. Run: `cargo test -p ubikit-core sound::tests` → Expected: PASS (yeni modüller henüz boş dosya olarak eklenmeli: `percent.rs`, `prefs.rs`, `arrangement.rs`'i SPDX satırıyla oluştur).

- [ ] **Step 2: `percent.rs` testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_the_mixer_label() {
        assert_eq!(parse_percent("75", 200), Some(0.75));
        assert_eq!(parse_percent("75%", 200), Some(0.75));
        assert_eq!(parse_percent(" 75 % ", 200), Some(0.75));
        assert_eq!(parse_percent("7,5", 200), Some(0.075));
        assert_eq!(parse_percent("7.5", 100), Some(0.075));
        assert_eq!(parse_percent("250", 200), Some(2.0));
        assert_eq!(parse_percent("250", 100), Some(1.0));
        assert_eq!(parse_percent("-5", 200), Some(0.0));
        for bad in ["", "%", "abc", "NaN", "inf", "-inf", "1e999", "5 5"] {
            assert_eq!(parse_percent(bad, 200), None, "{bad}");
        }
    }

    #[test]
    fn unity_is_what_rounds_to_100_percent() {
        assert!(is_unity(1.0));
        assert!(is_unity(1.004));
        assert!(is_unity(0.996));
        assert!(!is_unity(1.006));
        assert_eq!(percent_text(0.996), 100);
        assert_eq!(percent_text(1.505), 151);
    }

    #[test]
    fn clamping_drops_non_finite_values() {
        assert_eq!(clamp_gain(2.5), Some(2.0));
        assert_eq!(clamp_gain(-1.0), Some(0.0));
        assert_eq!(clamp_gain(f64::NAN), None);
        assert_eq!(clamp_level(1.2), Some(1.0));
        assert_eq!(clamp_level(f64::INFINITY), None);
        assert_eq!(round_gain(0.123456), 0.123);
    }
}
```

Run: `cargo test -p ubikit-core percent` → Expected: FAIL.

- [ ] **Step 3: `percent.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Percent text and value clamping (Vorssaint's mixer label rules, R§1.1).

/// Values closer than this to 1.0 count as 100% ("unity").
pub const UNITY_EPSILON: f64 = 0.005;

pub fn is_unity(v: f64) -> bool {
    (v - 1.0).abs() < UNITY_EPSILON
}

/// Whole percent shown to users.
pub fn percent_text(v: f64) -> u32 {
    (v * 100.0).round().max(0.0) as u32
}

/// Parses what a user typed into a percent label: surrounding spaces and a
/// trailing `%` are optional, `.` and `,` are decimal separators. Returns a
/// fraction (75 → 0.75) clamped to `[0, max_percent / 100]`, or `None` when
/// the text is not a finite number.
pub fn parse_percent(text: &str, max_percent: u32) -> Option<f64> {
    let t = text.trim();
    let t = t.strip_suffix('%').unwrap_or(t).trim();
    if t.is_empty() {
        return None;
    }
    let n: f64 = t.replace(',', ".").parse().ok()?;
    if !n.is_finite() {
        return None;
    }
    Some((n / 100.0).clamp(0.0, f64::from(max_percent) / 100.0))
}

/// App gain: finite values clamped to [0, 2].
pub fn clamp_gain(v: f64) -> Option<f64> {
    v.is_finite().then(|| v.clamp(0.0, 2.0))
}

/// Device level: finite values clamped to [0, 1].
pub fn clamp_level(v: f64) -> Option<f64> {
    v.is_finite().then(|| v.clamp(0.0, 1.0))
}

/// Stored gains keep three decimals (0.1%).
pub fn round_gain(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}
```

Run: `cargo test -p ubikit-core percent` → Expected: PASS.

- [ ] **Step 4: `prefs.rs` testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_trimmed_and_validated() {
        assert_eq!(clean_id("  firefox "), Some("firefox".into()));
        assert_eq!(clean_id("   "), None);
        assert_eq!(clean_id(&"a".repeat(512)), Some("a".repeat(512)));
        assert_eq!(clean_id(&"a".repeat(513)), None);
        assert_eq!(clean_id("a\u{7}b"), None);
        assert_eq!(clean_id("a\nb"), None);
    }

    #[test]
    fn app_volumes_keep_only_valid_non_unity_gains() {
        let v = parse_app_volumes(
            r#"{"firefox":0.5,"mpv":1.0,"vlc":2.7,"neg":-1,"str":"x"," spot ":1.5,"":0.3,"near":0.997}"#,
        )
        .unwrap();
        assert_eq!(
            v,
            BTreeMap::from([
                ("firefox".to_string(), 0.5),
                ("neg".to_string(), 0.0),
                ("spot".to_string(), 1.5),
                ("vlc".to_string(), 2.0),
            ])
        );
        assert_eq!(parse_app_volumes("nope"), None);
        assert_eq!(parse_app_volumes("[1]"), None);
        assert_eq!(parse_app_volumes("{}"), Some(BTreeMap::new()));
    }

    #[test]
    fn app_volumes_round_trip_rounded() {
        let v = BTreeMap::from([("a".to_string(), 0.5), ("b".to_string(), 1.23456)]);
        let text = app_volumes_to_json(&v);
        assert_eq!(text, r#"{"a":0.5,"b":1.235}"#);
        assert_eq!(parse_app_volumes(&text).unwrap()["b"], 1.235);
    }

    #[test]
    fn id_maps_keep_only_valid_pairs() {
        let m = parse_id_map(r#"{"firefox":"alsa_output.x","bad":"", "n":3,"x\u0001":"s"}"#).unwrap();
        assert_eq!(m, BTreeMap::from([("firefox".to_string(), "alsa_output.x".to_string())]));
        assert_eq!(map_to_json(&m), r#"{"firefox":"alsa_output.x"}"#);
    }

    #[test]
    fn hidden_apps_fall_back_to_the_key_as_name() {
        let m = parse_hidden_apps(r#"{"spotify":"Spotify","mpv":"  ","x":5}"#).unwrap();
        assert_eq!(
            m,
            BTreeMap::from([
                ("mpv".to_string(), "mpv".to_string()),
                ("spotify".to_string(), "Spotify".to_string()),
                ("x".to_string(), "x".to_string()),
            ])
        );
    }

    #[test]
    fn objects_are_capped_at_1024_entries_in_key_order() {
        let big: serde_json::Map<String, Value> =
            (0..1100).map(|i| (format!("k{i:04}"), Value::from(0.5))).collect();
        let v = parse_app_volumes(&Value::Object(big).to_string()).unwrap();
        assert_eq!(v.len(), MAX_ENTRIES);
        assert!(v.contains_key("k0000") && !v.contains_key("k1024"));
    }

    #[test]
    fn id_lists_are_cleaned_deduplicated_and_capped() {
        let raw: Vec<String> = [" a", "b", "a", "", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(clean_id_list(&raw, 64), ["a", "b", "c"]);
        assert_eq!(clean_id_list(&raw, 2), ["a", "b"]);
    }
}
```

Run: `cargo test -p ubikit-core prefs` → Expected: FAIL.

- [ ] **Step 5: `prefs.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Parsing and cleaning of the JSON and list settings (§6.3). Invalid JSON
//! yields `None`; callers log a warning and treat it as empty without
//! rewriting the key.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::percent::{clamp_gain, is_unity, round_gain};
use super::AppKey;

pub const MAX_ID_LEN: usize = 512;
pub const MAX_ENTRIES: usize = 1024;

/// Trimmed id, or `None` when empty, longer than 512 characters or holding
/// a control character.
pub fn clean_id(raw: &str) -> Option<String> {
    let id = raw.trim();
    (!id.is_empty() && id.chars().count() <= MAX_ID_LEN && !id.chars().any(char::is_control))
        .then(|| id.to_string())
}

/// Cleaned ids without repeats, in order, at most `max`.
pub fn clean_id_list(raw: &[String], max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in raw.iter().filter_map(|r| clean_id(r)) {
        if out.len() == max {
            break;
        }
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn parse_object(text: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

/// `{key: gain}`: gains clamped to [0, 2] and rounded, unity and non-numbers dropped.
pub fn parse_app_volumes(text: &str) -> Option<BTreeMap<AppKey, f64>> {
    let mut out = BTreeMap::new();
    for (k, v) in parse_object(text)? {
        let (Some(key), Some(gain)) = (clean_id(&k), v.as_f64().and_then(clamp_gain)) else {
            continue;
        };
        let gain = round_gain(gain);
        if !is_unity(gain) {
            out.insert(key, gain);
        }
    }
    Some(out.into_iter().take(MAX_ENTRIES).collect())
}

/// `{id: id}` maps (app-outputs, device-names values are names but follow
/// the same id rules): both sides cleaned, other entries dropped.
pub fn parse_id_map(text: &str) -> Option<BTreeMap<String, String>> {
    let out: BTreeMap<String, String> = parse_object(text)?
        .into_iter()
        .filter_map(|(k, v)| Some((clean_id(&k)?, clean_id(v.as_str()?)?)))
        .collect();
    Some(out.into_iter().take(MAX_ENTRIES).collect())
}

/// `{key: name}`; a missing or blank name becomes the key.
pub fn parse_hidden_apps(text: &str) -> Option<BTreeMap<AppKey, String>> {
    let out: BTreeMap<AppKey, String> = parse_object(text)?
        .into_iter()
        .filter_map(|(k, v)| {
            let key = clean_id(&k)?;
            let name = v
                .as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| key.clone());
            Some((key, name))
        })
        .collect();
    Some(out.into_iter().take(MAX_ENTRIES).collect())
}

pub fn app_volumes_to_json(map: &BTreeMap<AppKey, f64>) -> String {
    let obj: Map<String, Value> = map
        .iter()
        .map(|(k, v)| (k.clone(), Value::from(round_gain(*v))))
        .collect();
    Value::Object(obj).to_string()
}

pub fn map_to_json(map: &BTreeMap<String, String>) -> String {
    serde_json::to_string(map).expect("string maps serialize")
}
```

Not: `device-names` değerleri ad olduğundan 512 karakter / kontrol karakteri kuralı adlara da uygulanır; uzun adlı cihaz adsız kalır, kimliği gösterilir (kabul edilebilir).

Run: `cargo test -p ubikit-core prefs` → Expected: PASS.

- [ ] **Step 6: `arrangement.rs` testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn rows(list: &[(&str, &str)]) -> Vec<(AppKey, String)> {
        list.iter().map(|(k, n)| (k.to_string(), n.to_string())).collect()
    }

    fn abc() -> Vec<(AppKey, String)> {
        rows(&[("b", "Beta"), ("c", "Gamma"), ("a", "alpha")])
    }

    #[test]
    fn alphabetical_until_arranged_with_key_as_tie_breaker() {
        let a = Arrangement::default();
        assert_eq!(a.ordered(&abc()), ["a", "b", "c"]);
        let same = rows(&[("y", "Same"), ("x", "same")]);
        assert_eq!(a.ordered(&same), ["x", "y"]);
    }

    #[test]
    fn place_moves_to_a_position_and_survives_close_and_reopen() {
        let mut a = Arrangement::default();
        assert!(a.place("c", "a", false, &abc()));
        assert_eq!(a.ordered(&abc()), ["c", "a", "b"]);
        let without_a = rows(&[("b", "Beta"), ("c", "Gamma")]);
        assert_eq!(a.ordered(&without_a), ["c", "b"]);
        assert_eq!(a.ordered(&abc()), ["c", "a", "b"]);
    }

    #[test]
    fn a_missing_row_keeps_its_slot() {
        let mut a = Arrangement::default();
        a.place("c", "a", false, &abc()); // order c, a, b
        let without_a = rows(&[("b", "Beta"), ("c", "Gamma")]);
        assert!(a.place("b", "c", false, &without_a));
        assert_eq!(a.order, ["b", "a", "c"]);
        assert_eq!(a.ordered(&abc()), ["b", "a", "c"]);
    }

    #[test]
    fn new_apps_follow_the_remembered_order() {
        let mut a = Arrangement::default();
        a.place("c", "a", false, &abc());
        let with_d = rows(&[("b", "Beta"), ("c", "Gamma"), ("a", "alpha"), ("d", "Delta")]);
        assert_eq!(a.ordered(&with_d), ["c", "a", "b", "d"]);
    }

    #[test]
    fn pinned_rows_come_first_and_sort_among_themselves() {
        let mut a = Arrangement::default();
        assert!(a.set_pinned("c", true));
        assert!(a.set_pinned("b", true));
        assert!(!a.set_pinned("b", true));
        assert_eq!(a.ordered(&abc()), ["b", "c", "a"]);
        assert!(a.place("c", "b", false, &abc()));
        assert_eq!(a.ordered(&abc()), ["c", "b", "a"]);
        assert!(a.is_pinned("c"));
    }

    #[test]
    fn moves_never_cross_the_pin_boundary() {
        let mut a = Arrangement::default();
        a.set_pinned("b", true);
        assert_eq!(a.ordered(&abc()), ["b", "a", "c"]);
        assert!(!a.move_by("a", -1, &abc()));
        assert!(!a.place("a", "b", false, &abc()));
        assert!(a.move_by("c", -1, &abc()));
        assert_eq!(a.ordered(&abc()), ["b", "c", "a"]);
        assert!(!a.move_by("a", 1, &abc()));
    }

    #[test]
    fn dragging_keeps_the_pin_state() {
        let mut a = Arrangement::default();
        a.set_pinned("b", true);
        a.move_by("c", -1, &abc());
        assert_eq!(a.pinned, ["b"]);
    }

    #[test]
    fn storage_round_trip_and_bad_input() {
        let a = Arrangement::parse(r#"{"order":["x","","x","y"],"pinned":["y"]}"#).unwrap();
        assert_eq!(a.order, ["x", "y"]);
        assert_eq!(a.pinned, ["y"]);
        assert_eq!(Arrangement::parse(&a.to_json()), Some(a));
        assert_eq!(Arrangement::parse("{}"), Some(Arrangement::default()));
        assert_eq!(Arrangement::parse(r#"{"order":"x"}"#), Some(Arrangement::default()));
        assert_eq!(Arrangement::parse("[]"), None);
        assert_eq!(Arrangement::parse("nope"), None);
    }
}
```

Run: `cargo test -p ubikit-core arrangement` → Expected: FAIL.

- [ ] **Step 7: `arrangement.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Pinned rows and custom order (Vorssaint `MixerAppArrangement`, §5.1.5).

use std::collections::HashSet;

use serde_json::{json, Value};

use super::prefs::clean_id;
use super::AppKey;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arrangement {
    pub order: Vec<AppKey>,
    pub pinned: Vec<AppKey>,
}

fn clean_list(v: Option<&Value>) -> Vec<AppKey> {
    let mut out: Vec<AppKey> = Vec::new();
    for id in v
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| clean_id(x.as_str()?))
    {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

impl Arrangement {
    /// `None` for invalid JSON or a non-object; missing or wrong fields are empty.
    pub fn parse(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        let obj = v.as_object()?;
        Some(Arrangement {
            order: clean_list(obj.get("order")),
            pinned: clean_list(obj.get("pinned")),
        })
    }

    pub fn to_json(&self) -> String {
        json!({ "order": self.order, "pinned": self.pinned }).to_string()
    }

    pub fn is_pinned(&self, key: &str) -> bool {
        self.pinned.iter().any(|k| k == key)
    }

    /// Keys of `rows` in display order: by name (lowercased), ties by key;
    /// then a stable sort puts pinned rows first and, inside each group,
    /// rows in `order` before the rest.
    pub fn ordered(&self, rows: &[(AppKey, String)]) -> Vec<AppKey> {
        let mut keyed: Vec<(&AppKey, String)> =
            rows.iter().map(|(k, n)| (k, n.to_lowercase())).collect();
        keyed.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(b.0)));
        let rank = |k: &AppKey| self.order.iter().position(|o| o == k).unwrap_or(usize::MAX);
        keyed.sort_by_key(|(k, _)| (!self.is_pinned(k), rank(k)));
        keyed.into_iter().map(|(k, _)| k.clone()).collect()
    }

    /// Pins or unpins; `order` is untouched. `true` when something changed.
    pub fn set_pinned(&mut self, key: &str, pinned: bool) -> bool {
        if self.is_pinned(key) == pinned {
            return false;
        }
        if pinned {
            self.pinned.push(key.to_string());
        } else {
            self.pinned.retain(|k| k != key);
        }
        true
    }

    /// Moves `key` one step up (`delta < 0`) or down among visible rows of
    /// its pin group. No neighbour → nothing happens.
    pub fn move_by(&mut self, key: &str, delta: i32, visible: &[(AppKey, String)]) -> bool {
        let pinned = self.is_pinned(key);
        let group: Vec<AppKey> = self
            .ordered(visible)
            .into_iter()
            .filter(|k| self.is_pinned(k) == pinned)
            .collect();
        let Some(i) = group.iter().position(|k| k == key) else {
            return false;
        };
        let j = i as i64 + i64::from(delta.signum());
        if delta == 0 || j < 0 || j as usize >= group.len() {
            return false;
        }
        let target = group[j as usize].clone();
        self.place(key, &target, delta > 0, visible)
    }

    /// Puts `key` before/after `target`. Both must be visible and in the same
    /// pin group. Only the slots of that group's visible keys are refilled,
    /// so hidden/closed apps and the other group keep their places.
    pub fn place(&mut self, key: &str, target: &str, after: bool, visible: &[(AppKey, String)]) -> bool {
        if key == target || self.is_pinned(key) != self.is_pinned(target) {
            return false;
        }
        let pinned = self.is_pinned(key);
        let mut group: Vec<AppKey> = self
            .ordered(visible)
            .into_iter()
            .filter(|k| self.is_pinned(k) == pinned)
            .collect();
        if !group.iter().any(|k| k == key) || !group.iter().any(|k| k == target) {
            return false;
        }
        let members: HashSet<AppKey> = group.iter().cloned().collect();
        group.retain(|k| k != key);
        let at = group.iter().position(|k| k == target).expect("target is in group");
        group.insert(if after { at + 1 } else { at }, key.to_string());

        let mut merged: Vec<AppKey> = self.order.clone();
        for k in self.ordered(visible) {
            if !merged.contains(&k) {
                merged.push(k);
            }
        }
        let mut next = group.into_iter();
        for slot in merged.iter_mut() {
            if members.contains(slot) {
                *slot = next.next().expect("one slot per member");
            }
        }
        let changed = merged != self.order;
        self.order = merged;
        changed
    }
}
```

`mod.rs`'teki `pub mod arrangement;` zaten var. Run: `cargo test -p ubikit-core arrangement` → Expected: PASS.

- [ ] **Step 8: Tam denetim ve commit**

Run: `make check` → Expected: PASS (bu görev kullanıcı metni eklemez).

```bash
git add crates/ubikit-core
git commit -m "feat(core): add sound data types, percent parsing, settings parsing and app arrangement

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 4: `sound` çekirdeği II — uygulama satırları, çıkış döngüsü, cihaz önceliği

Spec §5.1.1, §5.1.4, §5.2, §5.3.1–5.3.2, §13.1 (`apps`, `switcher`, `priority`).

**Files:**
- Create: `crates/ubikit-core/src/sound/apps.rs`, `sound/switcher.rs`, `sound/priority.rs`
- Modify: `crates/ubikit-core/src/sound/mod.rs` (`pub mod apps; pub mod priority; pub mod switcher;`)

**Interfaces:**
- Consumes: Görev 3'ün `Device`, `Stream`, `Tier`, `PortType`, `prefs::clean_id`, `percent::is_unity`.
- Produces (`sound::apps`):
  ```rust
  pub fn is_listable(props: &BTreeMap<String, String>, own_pid: u32) -> bool;
  pub fn app_key(props: &BTreeMap<String, String>) -> Option<AppKey>;
  pub fn display_name(props: &BTreeMap<String, String>) -> Option<String>;   // None → çağıran "Unknown app" çevirisini kullanır
  pub struct AppRow { pub key: AppKey, pub persistent: bool, pub name: Option<String>, pub icon: Option<String>,
                      pub streams: Vec<StreamId>, pub playing: bool, pub max_gain: f64, pub any_muted: bool }
  impl AppRow { pub fn label(&self) -> &str; }                                   // name, yoksa key
  pub fn group_rows(streams: &[Stream], own_pid: u32) -> Vec<AppRow>;           // ada göre sıralı
  pub fn visible_when_hiding_inactive(playing: bool, volume: f64, routed: bool) -> bool;
  ```
- Produces (`sound::switcher`): `pub struct NoneAvailable;` `next_output(selected: &[DeviceId], available: &[DeviceId], current: Option<&str>) -> Result<Option<DeviceId>, NoneAvailable>`; `reorder_selection(stored: &[DeviceId], visible: &[DeviceId], id: &str, selected: bool) -> Vec<DeviceId>`.
- Produces (`sound::priority`): `MAX_ENTRIES = 64`; `tier(&Device) -> Tier`; `seed(devices: &[Device], current: Option<&str>) -> Vec<DeviceId>`; `place_new(list: &[DeviceId], id: &str, is_current: bool, tier_of: &dyn Fn(&str) -> Tier) -> Vec<DeviceId>`; `target(list: &[DeviceId], devices: &[Device]) -> Option<DeviceId>`; `move_to(list: &[DeviceId], id: &str, index: usize) -> Vec<DeviceId>`; `device_names(old: &BTreeMap<DeviceId, String>, lists: &[&[DeviceId]], devices: &[Device]) -> BTreeMap<DeviceId, String>`.

- [ ] **Step 1: `apps.rs` testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn stream(id: StreamId, pairs: &[(&str, &str)], gain: f64, corked: bool) -> Stream {
        Stream { id, props: props(pairs), sink: Some("s".into()), gain, muted: false, corked }
    }

    #[test]
    fn key_prefers_app_id_then_binary_then_name() {
        let all = props(&[
            ("application.id", "org.mozilla.firefox"),
            ("application.process.binary", "firefox"),
            ("application.name", "Firefox"),
        ]);
        assert_eq!(app_key(&all).as_deref(), Some("org.mozilla.firefox"));
        let p = props(&[("application.id", "  "), ("application.process.binary", "mpv"), ("application.name", "mpv Media Player")]);
        assert_eq!(app_key(&p).as_deref(), Some("mpv"));
        assert_eq!(app_key(&props(&[("application.name", "Game")])).as_deref(), Some("Game"));
        assert_eq!(app_key(&props(&[("media.name", "x")])), None);
    }

    #[test]
    fn display_name_falls_back_to_binary_then_media_name() {
        assert_eq!(display_name(&props(&[("application.name", "Firefox")])).as_deref(), Some("Firefox"));
        assert_eq!(display_name(&props(&[("application.process.binary", "mpv")])).as_deref(), Some("mpv"));
        assert_eq!(display_name(&props(&[("media.name", "Song")])).as_deref(), Some("Song"));
        assert_eq!(display_name(&props(&[])), None);
    }

    #[test]
    fn system_streams_are_not_listed() {
        assert!(is_listable(&props(&[("application.name", "A")]), 100));
        for excluded in [
            props(&[("media.role", "Event")]),
            props(&[("event.id", "bell")]),
            props(&[("application.process.id", "100")]),
            props(&[("application.process.binary", "wireplumber")]),
            props(&[("application.process.binary", "pipewire")]),
            props(&[("node.virtual", "true")]),
            props(&[("stream.is-loopback", "true")]),
        ] {
            assert!(!is_listable(&excluded, 100), "{excluded:?}");
        }
        assert!(is_listable(&props(&[("application.process.id", "101")]), 100));
    }

    #[test]
    fn streams_group_into_rows_by_key() {
        let streams = vec![
            stream(1, &[("application.id", "firefox"), ("application.name", "Firefox")], 0.5, true),
            stream(2, &[("application.id", "firefox"), ("application.name", "Firefox")], 0.8, false),
            stream(3, &[("media.name", "beep")], 1.0, true),
            stream(4, &[("event.id", "bell")], 1.0, false),
        ];
        let rows = group_rows(&streams, 1);
        assert_eq!(rows.len(), 2);
        // Sorted by label: "beep" < "Firefox".
        assert_eq!(rows[0].key, "stream:3");
        assert!(!rows[0].persistent);
        assert!(!rows[0].playing);
        assert_eq!(rows[0].label(), "beep");
        assert_eq!(rows[1].key, "firefox");
        assert_eq!(rows[1].streams, [1, 2]);
        assert!(rows[1].playing);
        assert_eq!(rows[1].max_gain, 0.8);
        assert!(rows[1].persistent);
    }

    #[test]
    fn same_named_apps_sort_by_key() {
        let streams = vec![
            stream(1, &[("application.id", "zz"), ("application.name", "Player")], 1.0, true),
            stream(2, &[("application.id", "aa"), ("application.name", "player")], 1.0, true),
        ];
        let keys: Vec<_> = group_rows(&streams, 1).into_iter().map(|r| r.key).collect();
        assert_eq!(keys, ["aa", "zz"]);
    }

    #[test]
    fn hide_inactive_keeps_playing_customized_or_routed_rows() {
        assert!(!visible_when_hiding_inactive(false, 1.0, false));
        assert!(visible_when_hiding_inactive(true, 1.0, false));
        assert!(visible_when_hiding_inactive(false, 0.5, false));
        assert!(visible_when_hiding_inactive(false, 1.002, true));
    }
}
```

Run: `cargo test -p ubikit-core apps` → Expected: FAIL.

- [ ] **Step 2: `apps.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Which streams the mixer lists, and how they become per-app rows (§5.1.1).

use std::collections::BTreeMap;

use super::percent::is_unity;
use super::prefs::clean_id;
use super::{AppKey, Stream, StreamId};

const SERVER_BINARIES: [&str; 2] = ["pipewire", "wireplumber"];

/// Event sounds, Ubikit's own streams, the server's internal streams and
/// virtual/loopback nodes are never listed.
pub fn is_listable(props: &BTreeMap<String, String>, own_pid: u32) -> bool {
    let get = |k: &str| props.get(k).map(String::as_str);
    let event = get("media.role").is_some_and(|r| r.eq_ignore_ascii_case("event"))
        || props.contains_key("event.id");
    let own = get("application.process.id").and_then(|p| p.trim().parse::<u32>().ok()) == Some(own_pid);
    let server = get("application.process.binary").is_some_and(|b| SERVER_BINARIES.contains(&b));
    let virtual_node = get("node.virtual") == Some("true") || get("stream.is-loopback") == Some("true");
    !(event || own || server || virtual_node)
}

/// Persistent row key: application.id, then process binary, then app name.
pub fn app_key(props: &BTreeMap<String, String>) -> Option<AppKey> {
    ["application.id", "application.process.binary", "application.name"]
        .iter()
        .find_map(|k| props.get(*k).and_then(|v| clean_id(v)))
}

pub fn display_name(props: &BTreeMap<String, String>) -> Option<String> {
    ["application.name", "application.process.binary", "media.name"]
        .iter()
        .find_map(|k| {
            props
                .get(*k)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        })
}

/// All streams of one app.
#[derive(Clone, Debug, PartialEq)]
pub struct AppRow {
    pub key: AppKey,
    /// `false` for `stream:<id>` rows: adjustable for the session, never saved.
    pub persistent: bool,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub streams: Vec<StreamId>,
    /// At least one stream is not corked.
    pub playing: bool,
    pub max_gain: f64,
    /// At least one stream has its server-side mute switch on.
    pub any_muted: bool,
}

impl AppRow {
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.key)
    }
}

/// Listable streams grouped by key, sorted by lowercased label then key.
pub fn group_rows(streams: &[Stream], own_pid: u32) -> Vec<AppRow> {
    let mut rows: Vec<AppRow> = Vec::new();
    for s in streams.iter().filter(|s| is_listable(&s.props, own_pid)) {
        let (key, persistent) = match app_key(&s.props) {
            Some(k) => (k, true),
            None => (format!("stream:{}", s.id), false),
        };
        let i = match rows.iter().position(|r| r.key == key) {
            Some(i) => i,
            None => {
                rows.push(AppRow {
                    key,
                    persistent,
                    name: None,
                    icon: None,
                    streams: Vec::new(),
                    playing: false,
                    max_gain: 0.0,
                    any_muted: false,
                });
                rows.len() - 1
            }
        };
        let row = &mut rows[i];
        row.streams.push(s.id);
        row.playing |= !s.corked;
        row.max_gain = row.max_gain.max(s.gain);
        row.any_muted |= s.muted;
        if row.name.is_none() {
            row.name = display_name(&s.props);
        }
        if row.icon.is_none() {
            row.icon = s.props.get("application.icon_name").and_then(|i| clean_id(i));
        }
    }
    rows.sort_by(|a, b| {
        a.label()
            .to_lowercase()
            .cmp(&b.label().to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    rows
}

/// "Hide inactive apps": a row stays visible while it plays, has a custom
/// volume or a saved route.
pub fn visible_when_hiding_inactive(playing: bool, volume: f64, routed: bool) -> bool {
    playing || !is_unity(volume) || routed
}
```

Run: `cargo test -p ubikit-core apps` → Expected: PASS.

- [ ] **Step 3: `switcher.rs` testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<DeviceId> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn cycles_in_selection_order_and_wraps() {
        let sel = ids(&["b", "a", "c"]);
        let avail = ids(&["a", "b", "c"]);
        assert_eq!(next_output(&sel, &avail, Some("b")), Ok(Some("a".into())));
        assert_eq!(next_output(&sel, &avail, Some("a")), Ok(Some("c".into())));
        assert_eq!(next_output(&sel, &avail, Some("c")), Ok(Some("b".into())));
    }

    #[test]
    fn skips_unavailable_and_starts_at_the_first_candidate() {
        let sel = ids(&["b", "x", "a"]);
        let avail = ids(&["a", "b"]);
        assert_eq!(next_output(&sel, &avail, Some("b")), Ok(Some("a".into())));
        assert_eq!(next_output(&sel, &avail, Some("other")), Ok(Some("b".into())));
        assert_eq!(next_output(&sel, &avail, None), Ok(Some("b".into())));
    }

    #[test]
    fn a_single_current_selection_is_a_successful_no_op() {
        assert_eq!(next_output(&ids(&["a"]), &ids(&["a", "b"]), Some("a")), Ok(None));
        assert_eq!(next_output(&ids(&["a"]), &ids(&["a", "b"]), Some("b")), Ok(Some("a".into())));
    }

    #[test]
    fn nothing_available_is_an_error() {
        assert_eq!(next_output(&ids(&["x"]), &ids(&["a"]), Some("a")), Err(NoneAvailable));
        assert_eq!(next_output(&[], &ids(&["a"]), None), Err(NoneAvailable));
        assert_eq!(next_output(&ids(&[" ", "a\n"]), &ids(&["a"]), None), Err(NoneAvailable));
    }

    #[test]
    fn rapid_presses_continue_from_the_optimistic_current() {
        let sel = ids(&["a", "b", "c"]);
        let avail = ids(&["a", "b", "c"]);
        let first = next_output(&sel, &avail, Some("a")).unwrap().unwrap();
        let second = next_output(&sel, &avail, Some(&first)).unwrap().unwrap();
        assert_eq!((first.as_str(), second.as_str()), ("b", "c"));
    }

    #[test]
    fn selection_follows_the_visible_order_and_keeps_missing_ids() {
        let visible = ids(&["a", "b", "c"]);
        assert_eq!(reorder_selection(&ids(&["x", "c"]), &visible, "a", true), ids(&["a", "c", "x"]));
        assert_eq!(reorder_selection(&ids(&["a", "c", "x"]), &visible, "c", false), ids(&["a", "x"]));
        assert_eq!(reorder_selection(&ids(&["a"]), &visible, "a", false), Vec::<DeviceId>::new());
    }
}
```

Run: `cargo test -p ubikit-core switcher` → Expected: FAIL.

- [ ] **Step 4: `switcher.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Output switcher cycle rules (R§2.3, §5.2).

use super::prefs::clean_id;
use super::DeviceId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoneAvailable;

/// The next output to switch to. Candidates are the selected, currently
/// available outputs in selection order. `Ok(None)`: the only candidate is
/// already current (success, nothing to do).
pub fn next_output(
    selected: &[DeviceId],
    available: &[DeviceId],
    current: Option<&str>,
) -> Result<Option<DeviceId>, NoneAvailable> {
    let mut candidates: Vec<DeviceId> = Vec::new();
    for id in selected.iter().filter_map(|s| clean_id(s)) {
        if available.contains(&id) && !candidates.contains(&id) {
            candidates.push(id);
        }
    }
    if candidates.is_empty() {
        return Err(NoneAvailable);
    }
    let Some(i) = current.and_then(|c| candidates.iter().position(|x| x == c)) else {
        return Ok(Some(candidates[0].clone()));
    };
    let next = &candidates[(i + 1) % candidates.len()];
    Ok((Some(next.as_str()) != current).then(|| next.clone()))
}

/// The stored selection after (un)selecting `id`: visible outputs in their
/// visible order first, then selected ids that are not connected now.
pub fn reorder_selection(stored: &[DeviceId], visible: &[DeviceId], id: &str, selected: bool) -> Vec<DeviceId> {
    let mut set: Vec<DeviceId> = stored.iter().filter(|s| s.as_str() != id).cloned().collect();
    if selected {
        set.push(id.to_string());
    }
    let mut out: Vec<DeviceId> = visible.iter().filter(|v| set.contains(v)).cloned().collect();
    for s in set {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}
```

Run: `cargo test -p ubikit-core switcher` → Expected: PASS.

- [ ] **Step 5: `priority.rs` testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::tests::dev;
    use crate::sound::{Availability, Port, PortType};

    fn card(pairs: &[(&str, &str)]) -> Option<BTreeMap<String, String>> {
        Some(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }

    fn builtin(id: &str) -> Device {
        Device { card_props: card(&[("device.form_factor", "internal"), ("device.bus", "pci")]), ..dev(id, id) }
    }
    fn hdmi(id: &str) -> Device {
        Device {
            card_props: card(&[("device.bus", "pci")]),
            active_port: Some(Port { port_type: PortType::Hdmi, available: Availability::Yes, ..Port::default() }),
            ..dev(id, id)
        }
    }
    fn usb(id: &str) -> Device {
        Device { card_props: card(&[("device.bus", "usb")]), ..dev(id, id) }
    }
    fn virt(id: &str) -> Device {
        dev(id, id)
    }

    #[test]
    fn tiers_follow_card_bus_and_port() {
        assert_eq!(tier(&builtin("alsa_output.pci-0000_00_1f.3.analog-stereo")), Tier::Builtin);
        assert_eq!(tier(&hdmi("alsa_output.pci-0000_01_00.1.hdmi-stereo")), Tier::Hardware);
        let mut pci_analog = usb("alsa_output.pci-x.analog-stereo");
        pci_analog.card_props = card(&[("device.bus", "pci")]);
        assert_eq!(tier(&pci_analog), Tier::Builtin);
        let mut spdif = pci_analog.clone();
        spdif.id = "alsa_output.pci-x.iec958-stereo".into();
        assert_eq!(tier(&spdif), Tier::Hardware);
        assert_eq!(tier(&usb("alsa_output.usb-x")), Tier::Hardware);
        assert_eq!(tier(&virt("ubikit-test-x")), Tier::Virtual);
    }

    #[test]
    fn seed_puts_current_then_builtin_hardware_virtual() {
        let devices = vec![virt("v"), usb("u"), builtin("b"), hdmi("h")];
        assert_eq!(seed(&devices, Some("h")), ["h", "b", "u", "v"]);
        assert_eq!(seed(&devices, None), ["b", "u", "h", "v"]);
    }

    #[test]
    fn a_virtual_device_in_use_leads_the_new_list() {
        let devices = vec![builtin("b"), virt("v")];
        let list = seed(&devices, Some("v"));
        assert_eq!(list, ["v", "b"]);
        // Installing changes nothing: the target is the current device.
        assert_eq!(target(&list, &devices).as_deref(), Some("v"));
    }

    #[test]
    fn unavailable_devices_are_not_seeded_but_are_skipped_by_target() {
        let mut gone = usb("u");
        gone.ports = vec![Port { available: Availability::No, ..Port::default() }];
        let devices = vec![gone, builtin("b")];
        assert_eq!(seed(&devices, None), ["b"]);
        let list: Vec<DeviceId> = ["x", "u", "b"].iter().map(|s| s.to_string()).collect();
        assert_eq!(target(&list, &devices).as_deref(), Some("b"));
        assert_eq!(target(&[], &devices), None);
    }

    #[test]
    fn new_devices_are_placed_by_rule() {
        let list: Vec<DeviceId> = ["b", "u", "v1", "v2"].iter().map(|s| s.to_string()).collect();
        let tiers = |id: &str| if id.starts_with('v') { Tier::Virtual } else { Tier::Hardware };
        assert_eq!(place_new(&list, "n", false, &tiers), ["b", "u", "n", "v1", "v2"]);
        assert_eq!(place_new(&list, "n", true, &tiers), ["n", "b", "u", "v1", "v2"]);
        assert_eq!(place_new(&list, "v3", false, &tiers), ["b", "u", "v1", "v2", "v3"]);
        assert_eq!(place_new(&list, "v3", true, &tiers), ["v3", "b", "u", "v1", "v2"]);
        assert_eq!(place_new(&list, "u", true, &tiers), list);
        let hw_only: Vec<DeviceId> = vec!["b".into()];
        assert_eq!(place_new(&hw_only, "n", false, &tiers), ["b", "n"]);
    }

    #[test]
    fn lists_are_capped_at_64() {
        let list: Vec<DeviceId> = (0..64).map(|i| format!("d{i:02}")).collect();
        let out = place_new(&list, "new", true, &|_| Tier::Hardware);
        assert_eq!(out.len(), 64);
        assert_eq!(out[0], "new");
        assert!(!out.contains(&"d63".to_string()));
    }

    #[test]
    fn move_to_clamps_the_index() {
        let list: Vec<DeviceId> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(move_to(&list, "c", 0), ["c", "a", "b"]);
        assert_eq!(move_to(&list, "a", 99), ["b", "c", "a"]);
        assert_eq!(move_to(&list, "zz", 0), list);
    }

    #[test]
    fn names_are_refreshed_and_pruned() {
        let old = BTreeMap::from([
            ("gone".to_string(), "Old Headset".to_string()),
            ("unlisted".to_string(), "X".to_string()),
        ]);
        let outputs: Vec<DeviceId> = vec!["b".into(), "gone".into()];
        let inputs: Vec<DeviceId> = vec!["m".into()];
        let devices = vec![dev("b", "Built-in"), dev("m", "")];
        let names = device_names(&old, &[&outputs, &inputs], &devices);
        assert_eq!(
            names,
            BTreeMap::from([
                ("b".to_string(), "Built-in".to_string()),
                ("gone".to_string(), "Old Headset".to_string()),
                ("m".to_string(), "m".to_string()),
            ])
        );
    }
}
```

Run: `cargo test -p ubikit-core priority` → Expected: FAIL.

- [ ] **Step 6: `priority.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio device priority lists (R§5.3, §5.3.1–5.3.2). Enforcement timing
//! (baseline, 250 ms settle, 2 s placement) lives in the daemon feature.

use std::collections::BTreeMap;

use super::{Device, DeviceId, PortType, Tier};

pub const MAX_ENTRIES: usize = 64;

/// virtual: no card; builtin: internal form factor, or an analog PCI card;
/// hardware: everything else (USB, Bluetooth, HDMI/S/PDIF).
pub fn tier(d: &Device) -> Tier {
    let Some(card) = &d.card_props else {
        return Tier::Virtual;
    };
    let get = |k: &str| card.get(k).or_else(|| d.props.get(k)).map(String::as_str);
    let form = get("device.form_factor").or_else(|| get("device.form-factor"));
    if form == Some("internal") {
        return Tier::Builtin;
    }
    let digital_port = d
        .active_port
        .as_ref()
        .is_some_and(|p| matches!(p.port_type, PortType::Hdmi | PortType::Spdif));
    let id = d.id.to_lowercase();
    let digital_name = id.contains("hdmi") || id.contains("iec958");
    if get("device.bus") == Some("pci") && !digital_port && !digital_name {
        return Tier::Builtin;
    }
    Tier::Hardware
}

fn rank(t: Tier) -> u8 {
    match t {
        Tier::Builtin => 0,
        Tier::Hardware => 1,
        Tier::Virtual => 2,
    }
}

/// First list for an empty setting: the current device, then builtin,
/// hardware and virtual devices, each in server order. Only available ones.
pub fn seed(devices: &[Device], current: Option<&str>) -> Vec<DeviceId> {
    let mut avail: Vec<&Device> = devices.iter().filter(|d| d.is_available()).collect();
    avail.sort_by_key(|d| (Some(d.id.as_str()) != current, rank(tier(d))));
    avail.into_iter().take(MAX_ENTRIES).map(|d| d.id.clone()).collect()
}

/// Where a device that settled unplaced goes: the top if it is current;
/// the end if it is virtual; otherwise just above the first virtual entry.
/// `tier_of` must report entries that are not connected as `Hardware`.
pub fn place_new(list: &[DeviceId], id: &str, is_current: bool, tier_of: &dyn Fn(&str) -> Tier) -> Vec<DeviceId> {
    let mut out = list.to_vec();
    if out.iter().any(|x| x == id) {
        return out;
    }
    if is_current {
        out.insert(0, id.to_string());
    } else if tier_of(id) == Tier::Virtual {
        out.push(id.to_string());
    } else {
        let at = out.iter().position(|x| tier_of(x) == Tier::Virtual).unwrap_or(out.len());
        out.insert(at, id.to_string());
    }
    out.truncate(MAX_ENTRIES);
    out
}

/// The first listed device that is connected and available.
pub fn target(list: &[DeviceId], devices: &[Device]) -> Option<DeviceId> {
    list.iter()
        .find(|id| devices.iter().any(|d| &d.id == *id && d.is_available()))
        .cloned()
}

/// Moves `id` to `index` (clamped). Unknown ids leave the list unchanged.
pub fn move_to(list: &[DeviceId], id: &str, index: usize) -> Vec<DeviceId> {
    let mut out = list.to_vec();
    let Some(from) = out.iter().position(|x| x == id) else {
        return out;
    };
    let item = out.remove(from);
    out.insert(index.min(out.len()), item);
    out
}

/// Last known names for every listed id: live names win, old names are
/// kept for disconnected entries, ids in no list are dropped.
pub fn device_names(
    old: &BTreeMap<DeviceId, String>,
    lists: &[&[DeviceId]],
    devices: &[Device],
) -> BTreeMap<DeviceId, String> {
    let mut out = BTreeMap::new();
    for id in lists.iter().flat_map(|l| l.iter()) {
        let name = devices
            .iter()
            .find(|d| &d.id == id)
            .map(|d| d.name().to_string())
            .or_else(|| old.get(id).cloned());
        if let Some(name) = name {
            out.insert(id.clone(), name);
        }
    }
    out
}
```

Run: `cargo test -p ubikit-core priority` → Expected: PASS.

- [ ] **Step 7: Tam denetim ve commit**

Run: `make check` → Expected: PASS.

```bash
git add crates/ubikit-core
git commit -m "feat(core): add app rows, output cycling and device priority rules

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 5: `sound` çekirdeği III — kulaklık koruması, mikrofon sessizliği, tercih edilen giriş

Spec §5.1.7, §5.1.8, §5.4, §6.4 (dosya biçimi), §13.1 (`headphones`, `mic`, `input`).

**Files:**
- Create: `crates/ubikit-core/src/sound/headphones.rs`, `sound/mic.rs`, `sound/input.rs`
- Modify: `crates/ubikit-core/src/sound/mod.rs` (`pub mod headphones; pub mod input; pub mod mic;`)

**Interfaces:**
- Produces (`sound::headphones`):
  ```rust
  pub fn normalize(text: &str) -> String;               // küçük harf, aksan/Türkçe harf sadeleştirme, alfasayısal olmayan → tek boşluk
  pub fn looks_like_headphones(d: &Device) -> bool;
  pub struct RestorePoint { pub device: DeviceId, pub port: Option<String>, pub saved: f64, pub applied: f64 }
  pub struct HeadphoneGuard { pub last_lowered_for: Option<DeviceId>, pub restore: Option<RestorePoint> }  // Default
  pub struct OutputView<'a> { pub default: Option<&'a str>, pub sinks: &'a [Device] }
  impl HeadphoneGuard {
      pub fn step(&mut self, enabled: bool, percent: u32, prev: &OutputView, now: &OutputView) -> Option<(DeviceId, f64)>;
      pub fn take_restore(&mut self, sinks: &[Device]) -> Option<(DeviceId, f64)>;
  }
  ```
  `step` dönüşü = yazılacak (sink, kübik seviye). `prev` = varsayılanı **var olan** son görünüm (çağıran, varsayılanı çözülemeyen ara anlık görüntülerde `prev`'i güncellemez).
- Produces (`sound::mic`):
  ```rust
  pub struct MuteFile { pub version: u32, pub muted: bool, pub claimed: Option<Vec<DeviceId>> }  // serde; Default = {1, false, Some([])}
  impl MuteFile { pub fn parse(text: &str) -> Option<MuteFile>; pub fn to_json(&self) -> String; }
  pub enum Outcome { Muted, Unmuted, PartialMute, PartialUnmute }   // serde: "muted" | "unmuted" | "partial_mute" | "partial_unmute"
  pub enum Reaction { Nothing, Remute, FullUnmute, Release(Vec<DeviceId>) }
  pub struct MuteState { pub muted: bool, pub claimed: Option<Vec<DeviceId>>, pub expected_mute: BTreeSet<DeviceId> }
  impl MuteState {
      pub fn from_file(f: &MuteFile) -> Self;  pub fn to_file(&self) -> MuteFile;
      pub fn plan_mute(&self, sources: &[Device]) -> Vec<DeviceId>;
      pub fn finish_mute(&mut self, results: &[(DeviceId, bool)], sources: &[Device]) -> Outcome;
      pub fn plan_unmute(&self, sources: &[Device]) -> Vec<DeviceId>;
      pub fn finish_unmute(&mut self, results: &[(DeviceId, bool)], sources: &[Device]) -> Outcome;
      pub fn on_sources_changed(&mut self, sources: &[Device], default_source: Option<&str>,
                                prev_ids: &BTreeSet<DeviceId>, prev_default: Option<&str>) -> Reaction;
      pub fn finish_release(&mut self, results: &[(DeviceId, bool)]);
  }
  ```
  `muted = false` iken `claimed` = geri geldiğinde açılacak kimlikler (plan kararı 5). `results` = `(kimlik, yazma başarılı mı)`.
- Produces (`sound::input`):
  ```rust
  pub enum InputDecision { Follow, SetDefault(DeviceId), Unavailable }
  pub fn resolve_input(preferred: &str, priority_active: bool, sources: &[Device], current: Option<&str>) -> InputDecision;
  pub struct InputRestore { pub original: Option<DeviceId>, pub applied: DeviceId }
  pub fn restorable_input(restore: &InputRestore, current: Option<&str>, sources: &[Device]) -> Option<DeviceId>;
  ```

- [ ] **Step 1: `headphones.rs` testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::tests::dev;
    use crate::sound::{Availability, Port, PortType};

    fn port(name: &str, t: PortType) -> Port {
        Port { name: name.into(), description: name.into(), port_type: t, available: Availability::Yes }
    }
    fn with_port(mut d: Device, name: &str, t: PortType) -> Device {
        d.active_port = Some(port(name, t));
        d
    }
    fn with_ff(mut d: Device, ff: &str) -> Device {
        d.props.insert("device.form_factor".into(), ff.into());
        d
    }

    #[test]
    fn normalize_folds_case_accents_and_punctuation() {
        assert_eq!(normalize("Sony  WH-1000XM4"), "sony wh 1000xm4");
        assert_eq!(normalize("Kulaklık (Bluetooth)"), "kulaklik bluetooth");
        assert_eq!(normalize("Écouteurs"), "ecouteurs");
    }

    #[test]
    fn detects_common_headphones() {
        assert!(looks_like_headphones(&dev("bluez_output.AA", "AirPods Pro")));
        assert!(looks_like_headphones(&dev("bluez_output.BB", "Galaxy Buds2")));
        assert!(looks_like_headphones(&dev("bluez_output.CC", "Bose QC35 II")));
        assert!(looks_like_headphones(&dev("bluez_output.DD", "Sony WH-1000XM4")));
        assert!(looks_like_headphones(&with_port(dev("alsa_output.pci", "Built-in Audio"), "analog-output-headphones", PortType::Headphones)));
        assert!(looks_like_headphones(&with_ff(dev("usb", "USB Audio"), "headset")));
    }

    #[test]
    fn rejects_speakers() {
        let speaker = with_ff(
            with_port(dev("alsa_output.pci", "Built-in Audio Analog Stereo"), "analog-output-speaker", PortType::Speaker),
            "internal",
        );
        assert!(!looks_like_headphones(&speaker));
        assert!(!looks_like_headphones(&with_ff(dev("bluez_output.EE", "JBL Flip 5"), "speaker")));
        assert!(!looks_like_headphones(&dev("ubikit-test-spk", "Ubikit Test Speakers")));
    }

    #[test]
    fn port_type_wins_over_form_factor_which_wins_over_names() {
        let jack = with_ff(
            with_port(dev("alsa_output.pci", "Built-in Audio"), "analog-output-headphones", PortType::Headphones),
            "internal",
        );
        assert!(looks_like_headphones(&jack));
        assert!(!looks_like_headphones(&with_ff(dev("x", "Headphones Adapter"), "speaker")));
        assert!(!looks_like_headphones(&with_port(dev("x", "Headphones over HDMI"), "hdmi-output-0", PortType::Hdmi)));
    }

    fn hp() -> Device {
        with_ff(dev("hp", "Ubikit Test Headphones"), "headphone")
    }
    fn spk(level: f64) -> Device {
        Device { level, ..dev("spk", "Ubikit Test Speakers") }
    }

    #[test]
    fn lowers_once_and_remembers_a_higher_level() {
        let mut g = HeadphoneGuard::default();
        let before = [hp(), spk(0.8)];
        let after = [spk(0.8)];
        let prev = OutputView { default: Some("hp"), sinks: &before };
        let now = OutputView { default: Some("spk"), sinks: &after };
        assert_eq!(g.step(true, 25, &prev, &now), Some(("spk".into(), 0.25)));
        assert_eq!(
            g.restore,
            Some(RestorePoint { device: "spk".into(), port: None, saved: 0.8, applied: 0.25 })
        );
        // Same new default again (no headphones in between): no second lowering.
        assert_eq!(g.step(true, 25, &prev, &now), None);
        // Disabled or not coming from headphones: nothing.
        let mut off = HeadphoneGuard::default();
        assert_eq!(off.step(false, 25, &prev, &now), None);
        let from_spk = OutputView { default: Some("spk"), sinks: &after };
        assert_eq!(HeadphoneGuard::default().step(true, 25, &from_spk, &now), None);
    }

    #[test]
    fn quieter_speakers_are_set_but_not_restored() {
        let mut g = HeadphoneGuard::default();
        let before = [hp(), spk(0.1)];
        let after = [spk(0.1)];
        let r = g.step(
            true,
            25,
            &OutputView { default: Some("hp"), sinks: &before },
            &OutputView { default: Some("spk"), sinks: &after },
        );
        assert_eq!(r, Some(("spk".into(), 0.25)));
        assert_eq!(g.restore, None);
    }

    #[test]
    fn restores_when_headphones_return_unless_the_user_changed_it() {
        let mut g = HeadphoneGuard::default();
        let before = [hp(), spk(0.8)];
        let after = [spk(0.8)];
        g.step(true, 25, &OutputView { default: Some("hp"), sinks: &before }, &OutputView { default: Some("spk"), sinks: &after });
        let lowered = [spk(0.25), hp()];
        let back = g.step(
            true,
            25,
            &OutputView { default: Some("spk"), sinks: &lowered },
            &OutputView { default: Some("hp"), sinks: &lowered },
        );
        assert_eq!(back, Some(("spk".into(), 0.8)));
        assert_eq!(g.last_lowered_for, None);
        assert_eq!(g.restore, None);

        let mut g = HeadphoneGuard::default();
        g.step(true, 25, &OutputView { default: Some("hp"), sinks: &before }, &OutputView { default: Some("spk"), sinks: &after });
        let changed = [spk(0.5), hp()];
        assert_eq!(
            g.step(true, 25, &OutputView { default: Some("spk"), sinks: &changed }, &OutputView { default: Some("hp"), sinks: &changed }),
            None
        );
        assert_eq!(g.restore, None);
    }

    #[test]
    fn same_sink_port_change_lowers_but_skips_the_restore() {
        let jack_hp = Device { level: 0.7, ..with_port(dev("pci", "Built-in"), "analog-output-headphones", PortType::Headphones) };
        let jack_spk = Device { level: 0.7, ..with_port(dev("pci", "Built-in"), "analog-output-speaker", PortType::Speaker) };
        let mut g = HeadphoneGuard::default();
        let r = g.step(
            true,
            25,
            &OutputView { default: Some("pci"), sinks: std::slice::from_ref(&jack_hp) },
            &OutputView { default: Some("pci"), sinks: std::slice::from_ref(&jack_spk) },
        );
        assert_eq!(r, Some(("pci".into(), 0.25)));
        let replugged = Device { level: 0.25, ..jack_hp.clone() };
        let r = g.step(
            true,
            25,
            &OutputView { default: Some("pci"), sinks: std::slice::from_ref(&jack_spk) },
            &OutputView { default: Some("pci"), sinks: std::slice::from_ref(&replugged) },
        );
        assert_eq!(r, None);
    }

    #[test]
    fn stopping_restores_like_a_returning_headphone() {
        let mut g = HeadphoneGuard::default();
        let before = [hp(), spk(0.8)];
        let after = [spk(0.8)];
        g.step(true, 25, &OutputView { default: Some("hp"), sinks: &before }, &OutputView { default: Some("spk"), sinks: &after });
        assert_eq!(g.take_restore(&[spk(0.25)]), Some(("spk".into(), 0.8)));
        assert_eq!(g.take_restore(&[spk(0.25)]), None);
    }
}
```

Run: `cargo test -p ubikit-core headphones` → Expected: FAIL.

- [ ] **Step 2: `headphones.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Headphone detection and "lower volume when headphones disconnect" (R§3, §5.1.7).

use super::percent::UNITY_EPSILON;
use super::{Device, DeviceId, PortType};

const HINTS: [&str; 15] = [
    "headphone", "headset", "earphone", "earbud", "airpod", "earpod", "galaxy buds",
    "pixel buds", "beats", "bose qc", "sony wh", "sony wf", "jabra", "soundcore", "kulaklik",
];

fn fold(c: char) -> Option<char> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ı' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'ş' => 's',
        'ğ' => 'g',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        '\u{300}'..='\u{36f}' => return None, // combining marks (e.g. from 'İ'.to_lowercase())
        c => c,
    })
}

/// Lowercase, accent-folded, non-alphanumerics as single spaces.
pub fn normalize(text: &str) -> String {
    let folded: String = text.to_lowercase().chars().filter_map(fold).collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Port type first, then the form factor, then a name heuristic.
pub fn looks_like_headphones(d: &Device) -> bool {
    let port_type = d.active_port.as_ref().map(|p| p.port_type);
    if matches!(port_type, Some(PortType::Headphones | PortType::Headset)) {
        return true;
    }
    if let Some(ff) = d.prop("device.form_factor").or_else(|| d.prop("device.form-factor")) {
        return matches!(ff, "headphone" | "headset");
    }
    if matches!(port_type, Some(PortType::Speaker | PortType::Hdmi | PortType::Spdif)) {
        return false;
    }
    let port_text = d.active_port.as_ref().map(|p| p.description.as_str()).unwrap_or("");
    let haystack = normalize(&format!("{} {} {}", d.description, d.id, port_text));
    HINTS.iter().any(|h| haystack.contains(h))
}

#[derive(Clone, Debug, PartialEq)]
pub struct RestorePoint {
    pub device: DeviceId,
    pub port: Option<String>,
    pub saved: f64,
    pub applied: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeadphoneGuard {
    pub last_lowered_for: Option<DeviceId>,
    pub restore: Option<RestorePoint>,
}

/// The default output and the sinks of one snapshot.
pub struct OutputView<'a> {
    pub default: Option<&'a str>,
    pub sinks: &'a [Device],
}

impl OutputView<'_> {
    fn default_device(&self) -> Option<&Device> {
        let id = self.default?;
        self.sinks.iter().find(|d| d.id == id)
    }
}

impl HeadphoneGuard {
    /// Compares two consecutive views; returns a level to write.
    pub fn step(&mut self, enabled: bool, percent: u32, prev: &OutputView, now: &OutputView) -> Option<(DeviceId, f64)> {
        let now_dev = now.default_device();
        if let Some(d) = now_dev {
            if looks_like_headphones(d) {
                self.last_lowered_for = None;
                return self.take_restore(now.sinks);
            }
        }
        if !enabled {
            return None;
        }
        let prev_dev = prev.default_device()?;
        if !looks_like_headphones(prev_dev) {
            return None;
        }
        if now.sinks.iter().any(|d| d.id == prev_dev.id && looks_like_headphones(d)) {
            return None;
        }
        let now_dev = now_dev?;
        if self.last_lowered_for.as_deref() == Some(now_dev.id.as_str()) {
            return None;
        }
        let level = f64::from(percent.clamp(10, 100)) / 100.0;
        self.last_lowered_for = Some(now_dev.id.clone());
        self.restore = (now_dev.level > level).then(|| RestorePoint {
            device: now_dev.id.clone(),
            port: now_dev.active_port.as_ref().map(|p| p.name.clone()),
            saved: now_dev.level,
            applied: level,
        });
        Some((now_dev.id.clone(), level))
    }

    /// Restores the saved level if the device is back on the same port and
    /// still at the level Ubikit applied. The point is dropped either way.
    pub fn take_restore(&mut self, sinks: &[Device]) -> Option<(DeviceId, f64)> {
        let point = self.restore.take()?;
        let d = sinks.iter().find(|d| d.id == point.device)?;
        let port = d.active_port.as_ref().map(|p| p.name.clone());
        (port == point.port && (d.level - point.applied).abs() < UNITY_EPSILON)
            .then_some((point.device, point.saved))
    }
}
```

Run: `cargo test -p ubikit-core headphones` → Expected: PASS.

- [ ] **Step 3: `mic.rs` testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::tests::dev;

    fn src(id: &str, muted: bool, running: bool) -> Device {
        Device { muted, running, ..dev(id, id) }
    }
    fn ids(v: &[&str]) -> Vec<DeviceId> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn set(v: &[&str]) -> BTreeSet<DeviceId> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn mutes_every_open_source_and_claims_only_those() {
        let sources = [src("builtin", true, false), src("usb", false, false), src("virt", false, false)];
        let mut s = MuteState::default();
        assert_eq!(s.plan_mute(&sources), ids(&["usb", "virt"]));
        let out = s.finish_mute(&[("usb".into(), true), ("virt".into(), true)], &sources);
        assert_eq!(out, Outcome::Muted);
        assert!(s.muted);
        assert_eq!(s.claimed, Some(ids(&["usb", "virt"])));
    }

    #[test]
    fn a_failed_write_is_partial_only_while_recording() {
        let idle = [src("a", false, false)];
        let mut s = MuteState::default();
        assert_eq!(s.finish_mute(&[("a".into(), false)], &idle), Outcome::Muted);
        let rec = [src("a", false, true)];
        let mut s = MuteState::default();
        assert_eq!(s.finish_mute(&[("a".into(), false)], &rec), Outcome::PartialMute);
        assert!(s.muted);
    }

    #[test]
    fn unmute_opens_only_claimed_sources() {
        let sources = [src("builtin", true, false), src("usb", true, false)];
        let mut s = MuteState { muted: true, claimed: Some(ids(&["usb"])), ..Default::default() };
        assert_eq!(s.plan_unmute(&sources), ids(&["usb"]));
        assert_eq!(s.finish_unmute(&[("usb".into(), true)], &sources), Outcome::Unmuted);
        assert_eq!(s.claimed, Some(vec![]));
        assert!(!s.muted);
    }

    #[test]
    fn missing_record_opens_all_and_empty_record_opens_none() {
        let sources = [src("a", true, false), src("b", true, false), src("c", false, false)];
        let s = MuteState { muted: true, claimed: None, ..Default::default() };
        assert_eq!(s.plan_unmute(&sources), ids(&["a", "b"]));
        let s = MuteState { muted: true, claimed: Some(vec![]), ..Default::default() };
        assert!(s.plan_unmute(&sources).is_empty());
    }

    #[test]
    fn a_failed_unmute_is_partial_and_stays_pending() {
        let sources = [src("a", true, false)];
        let mut s = MuteState { muted: true, claimed: Some(ids(&["a"])), ..Default::default() };
        assert_eq!(s.finish_unmute(&[("a".into(), false)], &sources), Outcome::PartialUnmute);
        assert_eq!(s.claimed, Some(ids(&["a"])));
    }

    #[test]
    fn unplugged_claims_are_released_when_they_return() {
        let mut s = MuteState { muted: true, claimed: Some(ids(&["a", "b"])), ..Default::default() };
        let only_a = [src("a", true, false)];
        assert_eq!(s.plan_unmute(&only_a), ids(&["a"]));
        s.finish_unmute(&[("a".into(), true)], &only_a);
        assert_eq!(s.claimed, Some(ids(&["b"])));
        let both = [src("a", false, false), src("b", true, false)];
        assert_eq!(s.on_sources_changed(&both, Some("a"), &set(&["a"]), Some("a")), Reaction::Release(ids(&["b"])));
        s.finish_release(&[("b".into(), true)]);
        assert_eq!(s.claimed, Some(vec![]));
    }

    #[test]
    fn new_sources_and_default_changes_are_muted_while_muted() {
        let mut s = MuteState { muted: true, claimed: Some(ids(&["a"])), ..Default::default() };
        let now = [src("a", true, false), src("c", false, false)];
        assert_eq!(s.on_sources_changed(&now, Some("a"), &set(&["a"]), Some("a")), Reaction::Remute);
        assert_eq!(s.plan_mute(&now), ids(&["c"]));
        let same = [src("a", true, false)];
        assert_eq!(s.on_sources_changed(&same, Some("a"), &set(&["a"]), Some("a")), Reaction::Nothing);
        assert_eq!(s.on_sources_changed(&same, Some("a"), &set(&["a"]), Some("x")), Reaction::Remute);
    }

    #[test]
    fn an_outside_unmute_drops_the_claim_and_of_the_default_unmutes_all() {
        let mut s = MuteState { muted: true, claimed: Some(ids(&["a", "b"])), ..Default::default() };
        // Not yet seen muted after our write: not an outside change.
        s.expected_mute = set(&["a", "b"]);
        let pending = [src("a", false, false), src("b", false, false)];
        assert_eq!(s.on_sources_changed(&pending, Some("a"), &set(&["a", "b"]), Some("a")), Reaction::Nothing);
        let seen = [src("a", true, false), src("b", true, false)];
        s.on_sources_changed(&seen, Some("a"), &set(&["a", "b"]), Some("a"));
        assert!(s.expected_mute.is_empty());
        let b_opened = [src("a", true, false), src("b", false, false)];
        assert_eq!(s.on_sources_changed(&b_opened, Some("a"), &set(&["a", "b"]), Some("a")), Reaction::Nothing);
        assert_eq!(s.claimed, Some(ids(&["a"])));
        let a_opened = [src("a", false, false), src("b", false, false)];
        assert_eq!(s.on_sources_changed(&a_opened, Some("a"), &set(&["a", "b"]), Some("a")), Reaction::FullUnmute);
    }

    #[test]
    fn file_round_trip_keeps_missing_and_empty_records_apart() {
        let f = MuteFile { version: 1, muted: true, claimed: None };
        assert_eq!(f.to_json(), r#"{"version":1,"muted":true,"claimed":null}"#);
        assert_eq!(MuteFile::parse(&f.to_json()), Some(f.clone()));
        assert_eq!(MuteFile::parse(r#"{"version":1,"muted":false,"claimed":[]}"#), Some(MuteFile::default()));
        assert_eq!(MuteFile::parse(r#"{"version":2,"muted":true,"claimed":[]}"#), None);
        assert_eq!(MuteFile::parse("nope"), None);
        let s = MuteState::from_file(&MuteFile { version: 1, muted: true, claimed: Some(ids(&["a"])) });
        assert_eq!(s.expected_mute, set(&["a"]));
        assert_eq!(s.to_file(), MuteFile { version: 1, muted: true, claimed: Some(ids(&["a"])) });
    }
}
```

Run: `cargo test -p ubikit-core mic` → Expected: FAIL.

- [ ] **Step 4: `mic.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Mute every microphone (R§4.2, §5.4). Only the mute switch is used (D8):
//! levels are never touched.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{Device, DeviceId};

pub const FILE_VERSION: u32 = 1;

/// `~/.local/state/ubikit/mic-mute.json`. `claimed: null` = no record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MuteFile {
    pub version: u32,
    pub muted: bool,
    pub claimed: Option<Vec<DeviceId>>,
}

impl Default for MuteFile {
    fn default() -> Self {
        MuteFile { version: FILE_VERSION, muted: false, claimed: Some(Vec::new()) }
    }
}

impl MuteFile {
    pub fn parse(text: &str) -> Option<MuteFile> {
        serde_json::from_str::<MuteFile>(text)
            .ok()
            .filter(|f| f.version == FILE_VERSION)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("mute file serializes")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Muted,
    Unmuted,
    PartialMute,
    PartialUnmute,
}

/// What the feature must do after a device or default change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reaction {
    Nothing,
    /// Run the mute flow again (new source or new default while muted).
    Remute,
    /// The default source was unmuted outside Ubikit: run the full unmute flow.
    FullUnmute,
    /// Pending claims came back while unmuted: unmute these.
    Release(Vec<DeviceId>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MuteState {
    pub muted: bool,
    /// While muted: sources Ubikit muted. While unmuted: sources still to
    /// unmute when they come back. `None`: no record.
    pub claimed: Option<Vec<DeviceId>>,
    /// Claimed sources not yet seen muted since Ubikit muted them; an
    /// unmuted state for these is not an outside change.
    pub expected_mute: BTreeSet<DeviceId>,
}

fn contains(list: &[DeviceId], id: &str) -> bool {
    list.iter().any(|x| x == id)
}

impl MuteState {
    pub fn from_file(f: &MuteFile) -> Self {
        let expected_mute = if f.muted {
            f.claimed.iter().flatten().cloned().collect()
        } else {
            BTreeSet::new()
        };
        MuteState { muted: f.muted, claimed: f.claimed.clone(), expected_mute }
    }

    pub fn to_file(&self) -> MuteFile {
        MuteFile { version: FILE_VERSION, muted: self.muted, claimed: self.claimed.clone() }
    }

    /// Every present source that is not muted yet.
    pub fn plan_mute(&self, sources: &[Device]) -> Vec<DeviceId> {
        sources.iter().filter(|s| !s.muted).map(|s| s.id.clone()).collect()
    }

    pub fn finish_mute(&mut self, results: &[(DeviceId, bool)], sources: &[Device]) -> Outcome {
        self.muted = true;
        let mut claimed = self.claimed.take().unwrap_or_default();
        let mut partial = false;
        for (id, ok) in results {
            if *ok {
                if !contains(&claimed, id) {
                    claimed.push(id.clone());
                }
                self.expected_mute.insert(id.clone());
            } else if sources.iter().any(|s| &s.id == id && s.running) {
                partial = true;
            }
        }
        self.claimed = Some(claimed);
        if partial { Outcome::PartialMute } else { Outcome::Muted }
    }

    /// Present claimed sources that are muted; with no record, every muted source.
    pub fn plan_unmute(&self, sources: &[Device]) -> Vec<DeviceId> {
        sources
            .iter()
            .filter(|s| s.muted)
            .filter(|s| self.claimed.as_ref().is_none_or(|c| contains(c, &s.id)))
            .map(|s| s.id.clone())
            .collect()
    }

    pub fn finish_unmute(&mut self, results: &[(DeviceId, bool)], sources: &[Device]) -> Outcome {
        self.muted = false;
        self.expected_mute.clear();
        let mut claimed = self.claimed.take().unwrap_or_default();
        let mut partial = false;
        for (id, ok) in results {
            if *ok {
                claimed.retain(|c| c != id);
            } else {
                partial = true;
                if !contains(&claimed, id) {
                    claimed.push(id.clone());
                }
            }
        }
        // Present claims that are open already need nothing more.
        claimed.retain(|c| !sources.iter().any(|s| &s.id == c && !s.muted));
        self.claimed = Some(claimed);
        if partial { Outcome::PartialUnmute } else { Outcome::Unmuted }
    }

    pub fn on_sources_changed(
        &mut self,
        sources: &[Device],
        default_source: Option<&str>,
        prev_ids: &BTreeSet<DeviceId>,
        prev_default: Option<&str>,
    ) -> Reaction {
        if self.muted {
            let mut full = false;
            if let Some(claimed) = self.claimed.as_mut() {
                let mut dropped: Vec<DeviceId> = Vec::new();
                for s in sources.iter().filter(|s| contains(claimed, &s.id)) {
                    if s.muted {
                        self.expected_mute.remove(&s.id);
                    } else if !self.expected_mute.contains(&s.id) {
                        dropped.push(s.id.clone());
                        full |= Some(s.id.as_str()) == default_source;
                    }
                }
                claimed.retain(|c| !dropped.contains(c));
            }
            if full {
                return Reaction::FullUnmute;
            }
            let appeared = sources.iter().any(|s| !prev_ids.contains(&s.id));
            if appeared || default_source != prev_default {
                return Reaction::Remute;
            }
            return Reaction::Nothing;
        }
        let Some(claimed) = self.claimed.as_mut() else {
            return Reaction::Nothing;
        };
        claimed.retain(|c| !sources.iter().any(|s| &s.id == c && !s.muted));
        let back: Vec<DeviceId> = sources
            .iter()
            .filter(|s| s.muted && contains(claimed, &s.id) && !prev_ids.contains(&s.id))
            .map(|s| s.id.clone())
            .collect();
        if back.is_empty() { Reaction::Nothing } else { Reaction::Release(back) }
    }

    pub fn finish_release(&mut self, results: &[(DeviceId, bool)]) {
        if let Some(claimed) = self.claimed.as_mut() {
            claimed.retain(|c| !results.iter().any(|(id, ok)| *ok && id == c));
        }
    }
}
```

(`Option::is_none_or` Rust 1.82+; MSRV 1.85.) Run: `cargo test -p ubikit-core mic` → Expected: PASS.

- [ ] **Step 5: `input.rs` testleri ve uygulaması**

Testler (önce yaz, FAIL gör):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::tests::dev;
    use crate::sound::{Availability, Port};

    #[test]
    fn preference_resolution() {
        let sources = [dev("builtin", "Built-in"), dev("usb", "USB Mic")];
        assert_eq!(resolve_input("", false, &sources, Some("builtin")), InputDecision::Follow);
        assert_eq!(resolve_input("usb", false, &sources, Some("builtin")), InputDecision::SetDefault("usb".into()));
        assert_eq!(resolve_input("usb", false, &sources, Some("usb")), InputDecision::Follow);
        assert_eq!(resolve_input("gone", false, &sources, Some("builtin")), InputDecision::Unavailable);
        let mut unplugged = dev("usb", "USB Mic");
        unplugged.ports = vec![Port { available: Availability::No, ..Port::default() }];
        assert_eq!(resolve_input("usb", false, &[unplugged], Some("builtin")), InputDecision::Unavailable);
    }

    #[test]
    fn priority_makes_the_preference_dormant() {
        let sources = [dev("usb", "USB Mic")];
        assert_eq!(resolve_input("usb", true, &sources, Some("builtin")), InputDecision::Follow);
    }

    #[test]
    fn restore_only_while_still_applied_and_original_exists() {
        let sources = [dev("builtin", "Built-in"), dev("usb", "USB Mic")];
        let r = InputRestore { original: Some("builtin".into()), applied: "usb".into() };
        assert_eq!(restorable_input(&r, Some("usb"), &sources), Some("builtin".into()));
        assert_eq!(restorable_input(&r, Some("builtin"), &sources), None);
        assert_eq!(restorable_input(&r, Some("usb"), &sources[1..]), None);
        let none = InputRestore { original: None, applied: "usb".into() };
        assert_eq!(restorable_input(&none, Some("usb"), &sources), None);
    }
}
```

Uygulama:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Preferred microphone (R§4.3, §5.1.8).

use super::{Device, DeviceId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputDecision {
    /// Use whatever the system input is.
    Follow,
    /// Make this source the system default.
    SetDefault(DeviceId),
    /// The preferred source is not connected; keep the preference.
    Unavailable,
}

pub fn resolve_input(preferred: &str, priority_active: bool, sources: &[Device], current: Option<&str>) -> InputDecision {
    if priority_active || preferred.is_empty() {
        return InputDecision::Follow;
    }
    match sources.iter().find(|s| s.id == preferred && s.is_available()) {
        Some(_) if current == Some(preferred) => InputDecision::Follow,
        Some(_) => InputDecision::SetDefault(preferred.to_string()),
        None => InputDecision::Unavailable,
    }
}

/// The system input before Ubikit's first override, and what Ubikit set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputRestore {
    pub original: Option<DeviceId>,
    pub applied: DeviceId,
}

/// The source to put back when the feature stops: only if nobody changed
/// the input since Ubikit set it and the original still exists.
pub fn restorable_input(restore: &InputRestore, current: Option<&str>, sources: &[Device]) -> Option<DeviceId> {
    let original = restore.original.as_deref()?;
    (current == Some(restore.applied.as_str())
        && original != restore.applied
        && sources.iter().any(|s| s.id == original))
    .then(|| original.to_string())
}
```

Run: `cargo test -p ubikit-core input` → Expected: PASS.

- [ ] **Step 6: Tam denetim ve commit**

Run: `make check` → Expected: PASS.

```bash
git add crates/ubikit-core
git commit -m "feat(core): add headphone guard, microphone mute state and preferred input rules

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 6: Servis ses altyapısı — `AudioBackend`, `FakeBackend`, `AudioHub`, zamanlayıcılar

Spec §7.2 (mod, fake, hub), §7.2.1, §7.2.3, §7.2.4, §7.3. Gerçek PulseAudio bağlantısı Görev 7'dedir.

**Files:**
- Create: `crates/ubikitd/src/audio/mod.rs`, `audio/fake.rs`, `audio/hub.rs`
- Create: `crates/ubikitd/src/features/timer.rs`, `crates/ubikitd/src/features/test_support.rs`
- Modify: `crates/ubikitd/Cargo.toml` (+ `serde.workspace = true`, `thiserror.workspace = true`, `futures-util.workspace = true`)
- Modify: `crates/ubikitd/src/main.rs` (`#[allow(dead_code)] // Task 11 wires the sound features up` + `mod audio;`)
- Modify: `crates/ubikitd/src/features/{mod,gnome,keep_awake}.rs`
- Modify: `po/POTFILES` (+ `crates/ubikitd/src/audio/mod.rs`), `po/tr.po`

**Interfaces:**
- Consumes: `ubikit_core::sound::{Device, Stream, Snapshot, Direction, …}` (Görev 3), `crate::app::Msg::Internal { feature: &'static str, action: &'static str, args: Value }`, `crate::i18n::fill` (Görev 1).
- Produces (`crate::audio`):
  ```rust
  pub use ubikit_core::sound::{Availability, Device, DeviceId, Direction, Port, PortType, Snapshot, Stream, StreamId};
  pub struct Change { pub streams: bool, pub sinks: bool, pub sources: bool, pub defaults: bool, pub connection: bool, pub policy: bool }
  impl Change { pub const ALL: Change; pub fn merge(&mut self, o: Change); pub fn from_args(args: &Value) -> Change; }
  pub enum Connection { Connected, Reconnecting }
  pub enum AudioError { NotConnected, Timeout, NoSuchEntity(String), Rejected(String), Io(String) }
  impl AudioError { pub fn user_text(&self) -> String; }   // çevrilmiş
  #[async_trait(?Send)] pub trait AudioBackend {
      async fn connect(&self) -> Result<(), AudioError>;  fn disconnect(&self);
      fn connection(&self) -> Connection;  fn snapshot(&self) -> Snapshot;
      fn set_listener(&self, on_change: Box<dyn Fn(Change)>);
      async fn set_stream_gain(&self, id: StreamId, gain: f64) -> Result<(), AudioError>;
      async fn set_stream_mute(&self, id: StreamId, muted: bool) -> Result<(), AudioError>;
      async fn move_stream(&self, id: StreamId, sink: &str) -> Result<(), AudioError>;
      async fn clear_stream_target(&self, id: StreamId) -> Result<(), AudioError>;
      async fn set_default(&self, dir: Direction, id: &str) -> Result<(), AudioError>;
      async fn set_level(&self, dir: Direction, id: &str, level: f64) -> Result<(), AudioError>;
      async fn set_mute(&self, dir: Direction, id: &str, muted: bool) -> Result<(), AudioError>;
  }
  ```
- Produces (`crate::audio::fake`): `Call { op: String, id: String, value: Value }`; `FakeBackend::new(Snapshot) -> Rc<FakeBackend>`; test API `add_sink(Device)`, `remove_sink(&str)`, `add_source(Device)`, `remove_source(&str)`, `add_stream(Stream)`, `remove_stream(StreamId)`, `set_default_external(Direction, &str)`, `set_gain_external(StreamId, f64)`, `set_level_external(Direction, &str, f64)`, `set_mute_external(&str /*"stream"|"output"|"input"*/, &str, bool)`, `set_corked(StreamId, bool)`, `drop_connection()`, `restore_connection()`, `fail_next(&str /*op*/, u32)`, `take_calls() -> Vec<Call>`, `apply_ops(&Value) -> Result<(), String>`, `snapshot_json() -> Value`. Çağrı `op` adları: `connect`, `disconnect`, `set_stream_gain`, `set_stream_mute`, `move_stream`, `clear_stream_target`, `set_default`, `set_level`, `set_mute`.
- Produces (`crate::audio::hub`): `AudioHub::new(Rc<dyn AudioBackend>, async_channel::Sender<Msg>, Rc<dyn Timer>) -> Rc<AudioHub>`; `backend(&self) -> &dyn AudioBackend`; `snapshot()`; `server(&self) -> &'static str` (`"connected"|"reconnecting"`); `async acquire(&self, &'static str) -> Result<(), AudioError>`; `release(&self, &'static str)`; `mic_muted() -> bool`; `set_mic_muted(bool)`; `flush()`. Olaylar 50 ms birleştirilip her aboneye `Msg::Internal { feature, action: "_audio", args: Change JSON }` olarak gider.
- Produces (`crate::features::timer`): `trait Scheduler { fn schedule(&self, after: Duration, action: &'static str, token: u64); }`, `GlibScheduler::new(tx, feature)`, `trait Timer { fn after(&self, delay: Duration, f: Box<dyn FnOnce()>); }`, `GlibTimer`, `#[cfg(test)] ManualTimer` (`fire_all()`, `armed() -> usize`).
- Produces (`crate::features::test_support`, yalnızca test): `Harness` (alanlar: `fake`, `hub`, `settings: MemoryBackend`, `writes`, `timers`, `hub_timer: Rc<ManualTimer>`, `rx`), `Harness::new(Snapshot)`, `ctx()`, `commit()`, `scheduler() -> RecordingScheduler`, `take_timers() -> Vec<(u64 /*ms*/, &'static str, u64 /*token*/)>`, `set(feature_id, key, SettingValue)`, `get(feature_id, key) -> Option<SettingValue>`; yardımcılar `sink(id, desc) -> Device`, `source(id, desc) -> Device`, `stream(id, app_id, sink) -> Stream`, `audio(Change) -> Value`.

- [ ] **Step 1: `timer.rs` ve Keep Awake uyarlaması**

`crates/ubikitd/src/features/timer.rs`:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Timers that report back to a feature through the daemon's message loop.

use std::time::Duration;

use serde_json::json;

use crate::app::Msg;

/// Delivers `action {"token": token}` back to one feature after `after`.
/// Features ignore stale tokens (Keep Awake pattern).
pub trait Scheduler {
    fn schedule(&self, after: Duration, action: &'static str, token: u64);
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
    fn schedule(&self, after: Duration, action: &'static str, token: u64) {
        let tx = self.tx.clone();
        let feature = self.feature;
        glib::spawn_future_local(async move {
            glib::timeout_future(after).await;
            let _ = tx
                .send(Msg::Internal { feature, action, args: json!({ "token": token }) })
                .await;
        });
    }
}

/// A one-shot callback timer (the audio hub's coalescing delay).
pub trait Timer {
    fn after(&self, delay: Duration, f: Box<dyn FnOnce()>);
}

#[allow(dead_code)] // constructed in Task 11
pub struct GlibTimer;

impl Timer for GlibTimer {
    fn after(&self, delay: Duration, f: Box<dyn FnOnce()>) {
        glib::timeout_add_local_once(delay, f);
    }
}

/// Collects callbacks; tests fire them by hand (no GLib main loop needed).
#[cfg(test)]
#[derive(Default)]
pub struct ManualTimer {
    pending: std::cell::RefCell<Vec<Box<dyn FnOnce()>>>,
}

#[cfg(test)]
impl ManualTimer {
    pub fn fire_all(&self) {
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        for f in pending {
            f();
        }
    }

    pub fn armed(&self) -> usize {
        self.pending.borrow().len()
    }
}

#[cfg(test)]
impl Timer for ManualTimer {
    fn after(&self, _delay: Duration, f: Box<dyn FnOnce()>) {
        self.pending.borrow_mut().push(f);
    }
}
```

`gnome.rs`'ten `GlibScheduler` ve `Scheduler` importunu sil. `keep_awake.rs`: yerel `pub trait Scheduler` tanımını sil, `use super::timer::Scheduler;` ekle, `activate` içinde `self.scheduler.schedule(Duration::from_secs(d), "expire", self.token);`. Testteki `FakeScheduler`:

```rust
    impl Scheduler for FakeScheduler {
        fn schedule(&self, after: Duration, action: &'static str, token: u64) {
            assert_eq!(action, "expire");
            self.0.borrow_mut().push((after.as_secs(), token));
        }
    }
```

`features/mod.rs`: `pub mod timer;` ekle; `gnome::GlibScheduler::new(...)` → `timer::GlibScheduler::new(tx.clone(), keep_awake::ID)`; ayrıca `#[cfg(test)] pub mod test_support;`.

Run: `cargo test -p ubikitd keep_awake` → Expected: PASS.

- [ ] **Step 2: `audio/mod.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound server access shared by the sound features (§7.2).

pub mod fake;
pub mod hub;

use async_trait::async_trait;
use gettextrs::gettext;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use ubikit_core::sound::{
    Availability, Device, DeviceId, Direction, Port, PortType, Snapshot, Stream, StreamId,
};

use crate::i18n::fill;

/// What changed. The hub ORs these together for 50 ms before delivering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    pub streams: bool,
    pub sinks: bool,
    pub sources: bool,
    pub defaults: bool,
    /// The connection dropped or came back (full resync after a return).
    pub connection: bool,
    /// Not from the server: the microphone mute policy changed.
    pub policy: bool,
}

impl Change {
    pub const ALL: Change = Change {
        streams: true,
        sinks: true,
        sources: true,
        defaults: true,
        connection: true,
        policy: false,
    };

    pub fn merge(&mut self, o: Change) {
        self.streams |= o.streams;
        self.sinks |= o.sinks;
        self.sources |= o.sources;
        self.defaults |= o.defaults;
        self.connection |= o.connection;
        self.policy |= o.policy;
    }

    /// Parses `_audio` arguments; anything unexpected reads as "nothing".
    pub fn from_args(args: &Value) -> Change {
        serde_json::from_value(args.clone()).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Connected,
    Reconnecting,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum AudioError {
    #[error("not connected to the sound server")]
    NotConnected,
    #[error("the sound server did not answer in time")]
    Timeout,
    #[error("no such device or stream: {0}")]
    NoSuchEntity(String),
    #[error("the sound server refused: {0}")]
    Rejected(String),
    #[error("{0}")]
    Io(String),
}

impl AudioError {
    /// The translated text users see.
    pub fn user_text(&self) -> String {
        match self {
            AudioError::NotConnected => gettext("Not connected to the sound server"),
            AudioError::Timeout => gettext("The sound server did not answer in time"),
            AudioError::NoSuchEntity(id) => fill(&gettext("No such device or stream: {}"), &[id]),
            AudioError::Rejected(what) => fill(&gettext("The sound server refused: {}"), &[what]),
            AudioError::Io(detail) => detail.clone(),
        }
    }
}

/// One sound server connection. Everything runs on the main thread.
/// Gains are linear (0–2), levels cubic (0–1); callers clamp before calling.
#[async_trait(?Send)]
pub trait AudioBackend {
    /// Connects and waits for the first full sync.
    async fn connect(&self) -> Result<(), AudioError>;
    fn disconnect(&self);
    fn connection(&self) -> Connection;
    /// A copy of the cached state; empty when not connected.
    fn snapshot(&self) -> Snapshot;
    fn set_listener(&self, on_change: Box<dyn Fn(Change)>);
    async fn set_stream_gain(&self, id: StreamId, gain: f64) -> Result<(), AudioError>;
    async fn set_stream_mute(&self, id: StreamId, muted: bool) -> Result<(), AudioError>;
    async fn move_stream(&self, id: StreamId, sink: &str) -> Result<(), AudioError>;
    /// Forgets the stream's explicit target so it follows the default again.
    async fn clear_stream_target(&self, id: StreamId) -> Result<(), AudioError>;
    async fn set_default(&self, dir: Direction, id: &str) -> Result<(), AudioError>;
    async fn set_level(&self, dir: Direction, id: &str, level: f64) -> Result<(), AudioError>;
    async fn set_mute(&self, dir: Direction, id: &str, muted: bool) -> Result<(), AudioError>;
}
```

`main.rs`'e `mod audio;` (üstünde `#[allow(dead_code)] // Task 11 wires the sound features up`).

- [ ] **Step 3: `fake.rs` testleri (önce başarısız)**

Önce Step 6'daki `features/test_support.rs` dosyasını oluştur (fake ve hub testleri onun yardımcılarını kullanır). Sonra `audio/fake.rs` sonuna:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{sink, stream};
    use futures_executor::block_on;
    use std::cell::RefCell;

    fn two_sinks() -> Rc<FakeBackend> {
        let fake = FakeBackend::new(Snapshot {
            sinks: vec![sink("a", "A"), sink("b", "B")],
            default_sink: Some("a".into()),
            ..Snapshot::default()
        });
        block_on(fake.connect()).unwrap();
        fake.add_stream(stream(1, "app1", "a"));
        fake.add_stream(stream(2, "app2", "a"));
        fake.take_calls();
        fake
    }

    fn sink_of(f: &FakeBackend, id: StreamId) -> Option<String> {
        f.snapshot().streams.into_iter().find(|s| s.id == id).and_then(|s| s.sink)
    }

    #[test]
    fn default_changes_move_only_unpinned_streams() {
        let f = two_sinks();
        block_on(f.move_stream(1, "a")).unwrap(); // pinned to a
        f.set_default_external(Direction::Output, "b");
        assert_eq!(sink_of(&f, 1).as_deref(), Some("a"));
        assert_eq!(sink_of(&f, 2).as_deref(), Some("b"));
        block_on(f.clear_stream_target(1)).unwrap();
        assert_eq!(sink_of(&f, 1).as_deref(), Some("b"));
        f.set_default_external(Direction::Output, "a");
        assert_eq!(sink_of(&f, 1).as_deref(), Some("a"));
    }

    #[test]
    fn removing_a_sink_moves_its_streams_to_the_default() {
        let f = two_sinks();
        block_on(f.move_stream(1, "b")).unwrap();
        f.remove_sink("b");
        assert_eq!(sink_of(&f, 1).as_deref(), Some("a"));
        f.remove_sink("a");
        assert_eq!(f.snapshot().default_sink, None);
    }

    #[test]
    fn writes_are_logged_echoed_and_can_fail() {
        let f = two_sinks();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        f.set_listener(Box::new(move |c| s.borrow_mut().push(c)));
        block_on(f.set_stream_gain(1, 0.5)).unwrap();
        assert_eq!(
            f.take_calls(),
            vec![Call { op: "set_stream_gain".into(), id: "1".into(), value: json!(0.5) }]
        );
        assert!(seen.borrow()[0].streams);
        f.fail_next("set_default", 1);
        assert!(matches!(block_on(f.set_default(Direction::Output, "b")), Err(AudioError::Rejected(_))));
        block_on(f.set_default(Direction::Output, "b")).unwrap();
        assert_eq!(
            block_on(f.set_stream_gain(99, 1.0)),
            Err(AudioError::NoSuchEntity("99".into()))
        );
    }

    #[test]
    fn a_dropped_connection_rejects_writes_until_restored() {
        let f = two_sinks();
        f.drop_connection();
        assert_eq!(f.connection(), Connection::Reconnecting);
        assert_eq!(block_on(f.set_stream_mute(1, true)), Err(AudioError::NotConnected));
        f.restore_connection();
        assert_eq!(f.connection(), Connection::Connected);
        block_on(f.set_stream_mute(1, true)).unwrap();
    }

    #[test]
    fn ops_from_json() {
        let f = two_sinks();
        f.apply_ops(&json!([
            {"op": "add_sink", "device": {"id": "c", "description": "C"}},
            {"op": "set_default", "dir": "output", "id": "c"},
            {"op": "add_stream", "stream": {"id": 9, "props": {"application.id": "x"}}},
            {"op": "set_gain", "id": 9, "gain": 0.25},
            {"op": "set_corked", "id": 9, "corked": true},
            {"op": "add_source", "device": {"id": "m", "description": "Mic"}},
            {"op": "set_mute", "dir": "input", "id": "m", "muted": true},
            {"op": "fail", "method": "set_default", "times": 1}
        ]))
        .unwrap();
        let snap = f.snapshot();
        assert_eq!(snap.default_sink.as_deref(), Some("c"));
        let s9 = snap.streams.iter().find(|s| s.id == 9).unwrap();
        assert_eq!((s9.gain, s9.corked, s9.sink.as_deref()), (0.25, true, Some("c")));
        assert!(snap.source("m").unwrap().muted);
        assert!(block_on(f.set_default(Direction::Output, "a")).is_err());
        assert!(f.apply_ops(&json!([{"op": "dance"}])).is_err());
        assert!(f.take_calls().iter().all(|c| c.op != "add_sink"));
    }
}
```

Run: `cargo test -p ubikitd fake` → Expected: FAIL (derleme).

- [ ] **Step 4: `fake.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! In-memory sound server for tests and for D-Bus tests
//! (`UBIKIT_AUDIO_BACKEND=fake`). Models WirePlumber's "follow the default
//! unless moved explicitly" rule with a per-stream `pinned` flag.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use async_trait::async_trait;
use serde::Serialize;
use serde_json::{json, Value};

use super::{AudioBackend, AudioError, Change, Connection, Device, Direction, Snapshot, Stream, StreamId};

/// One write the features made.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Call {
    pub op: String,
    pub id: String,
    pub value: Value,
}

struct FakeState {
    snap: Snapshot,
    pinned: BTreeSet<StreamId>,
    calls: Vec<Call>,
    fail: BTreeMap<String, u32>,
    connected: bool,
    connection: Connection,
}

pub struct FakeBackend {
    state: RefCell<FakeState>,
    listener: RefCell<Option<Rc<dyn Fn(Change)>>>,
}

fn dir_name(dir: Direction) -> &'static str {
    match dir {
        Direction::Output => "output",
        Direction::Input => "input",
    }
}

impl FakeBackend {
    pub fn new(snap: Snapshot) -> Rc<FakeBackend> {
        Rc::new(FakeBackend {
            state: RefCell::new(FakeState {
                snap,
                pinned: BTreeSet::new(),
                calls: Vec::new(),
                fail: BTreeMap::new(),
                connected: false,
                connection: Connection::Connected,
            }),
            listener: RefCell::new(None),
        })
    }

    fn notify(&self, c: Change) {
        let listener = self.listener.borrow().clone();
        if let Some(l) = listener {
            l(c);
        }
    }

    fn record(&self, op: &str, id: &str, value: Value) {
        self.state.borrow_mut().calls.push(Call { op: op.into(), id: id.into(), value });
    }

    /// Connection and injected-failure checks shared by every write.
    fn check(&self, op: &str) -> Result<(), AudioError> {
        let mut s = self.state.borrow_mut();
        if !s.connected || s.connection == Connection::Reconnecting {
            return Err(AudioError::NotConnected);
        }
        if let Some(n) = s.fail.get_mut(op) {
            if *n > 0 {
                *n -= 1;
                return Err(AudioError::Rejected(op.to_string()));
            }
        }
        Ok(())
    }

    fn apply_default(&self, dir: Direction, id: &str) {
        let mut guard = self.state.borrow_mut();
        let s = &mut *guard;
        match dir {
            Direction::Output => {
                s.snap.default_sink = Some(id.to_string());
                for st in s.snap.streams.iter_mut().filter(|st| !s.pinned.contains(&st.id)) {
                    st.sink = Some(id.to_string());
                }
            }
            Direction::Input => s.snap.default_source = Some(id.to_string()),
        }
    }

    // ---- test API -------------------------------------------------------

    pub fn add_sink(&self, d: Device) {
        {
            let mut s = self.state.borrow_mut();
            s.snap.sinks.retain(|x| x.id != d.id);
            s.snap.sinks.push(d);
        }
        self.notify(Change { sinks: true, ..Change::default() });
    }

    pub fn remove_sink(&self, id: &str) {
        {
            let mut guard = self.state.borrow_mut();
            let s = &mut *guard;
            s.snap.sinks.retain(|x| x.id != id);
            if s.snap.default_sink.as_deref() == Some(id) {
                s.snap.default_sink = s.snap.sinks.first().map(|d| d.id.clone());
            }
            let fallback = s.snap.default_sink.clone();
            for st in s.snap.streams.iter_mut().filter(|st| st.sink.as_deref() == Some(id)) {
                st.sink = fallback.clone();
            }
        }
        self.notify(Change { sinks: true, streams: true, defaults: true, ..Change::default() });
    }

    pub fn add_source(&self, d: Device) {
        {
            let mut s = self.state.borrow_mut();
            s.snap.sources.retain(|x| x.id != d.id);
            s.snap.sources.push(d);
        }
        self.notify(Change { sources: true, ..Change::default() });
    }

    pub fn remove_source(&self, id: &str) {
        {
            let mut s = self.state.borrow_mut();
            s.snap.sources.retain(|x| x.id != id);
            if s.snap.default_source.as_deref() == Some(id) {
                s.snap.default_source = s.snap.sources.first().map(|d| d.id.clone());
            }
        }
        self.notify(Change { sources: true, defaults: true, ..Change::default() });
    }

    pub fn add_stream(&self, mut st: Stream) {
        {
            let mut s = self.state.borrow_mut();
            if st.sink.is_none() {
                st.sink = s.snap.default_sink.clone();
            }
            s.snap.streams.retain(|x| x.id != st.id);
            s.snap.streams.push(st);
        }
        self.notify(Change { streams: true, ..Change::default() });
    }

    pub fn remove_stream(&self, id: StreamId) {
        {
            let mut s = self.state.borrow_mut();
            s.snap.streams.retain(|x| x.id != id);
            s.pinned.remove(&id);
        }
        self.notify(Change { streams: true, ..Change::default() });
    }

    pub fn set_default_external(&self, dir: Direction, id: &str) {
        self.apply_default(dir, id);
        self.notify(Change { defaults: true, streams: true, ..Change::default() });
    }

    pub fn set_gain_external(&self, id: StreamId, gain: f64) {
        if let Some(st) = self.state.borrow_mut().snap.streams.iter_mut().find(|s| s.id == id) {
            st.gain = gain;
        }
        self.notify(Change { streams: true, ..Change::default() });
    }

    pub fn set_level_external(&self, dir: Direction, id: &str, level: f64) {
        if let Some(d) = self.device_mut(dir, id, |d| d.level = level) {
            self.notify(d);
        }
    }

    /// `kind`: "stream" (id is the stream index), "output" or "input".
    pub fn set_mute_external(&self, kind: &str, id: &str, muted: bool) {
        match kind {
            "stream" => {
                let index: StreamId = id.parse().unwrap_or(u32::MAX);
                if let Some(st) = self.state.borrow_mut().snap.streams.iter_mut().find(|s| s.id == index) {
                    st.muted = muted;
                }
                self.notify(Change { streams: true, ..Change::default() });
            }
            "input" | "output" => {
                let dir = if kind == "input" { Direction::Input } else { Direction::Output };
                if let Some(c) = self.device_mut(dir, id, |d| d.muted = muted) {
                    self.notify(c);
                }
            }
            _ => {}
        }
    }

    pub fn set_corked(&self, id: StreamId, corked: bool) {
        if let Some(st) = self.state.borrow_mut().snap.streams.iter_mut().find(|s| s.id == id) {
            st.corked = corked;
        }
        self.notify(Change { streams: true, ..Change::default() });
    }

    pub fn drop_connection(&self) {
        self.state.borrow_mut().connection = Connection::Reconnecting;
        self.notify(Change { connection: true, ..Change::default() });
    }

    pub fn restore_connection(&self) {
        self.state.borrow_mut().connection = Connection::Connected;
        self.notify(Change::ALL);
    }

    pub fn fail_next(&self, op: &str, times: u32) {
        self.state.borrow_mut().fail.insert(op.to_string(), times);
    }

    pub fn take_calls(&self) -> Vec<Call> {
        std::mem::take(&mut self.state.borrow_mut().calls)
    }

    pub fn snapshot_json(&self) -> Value {
        serde_json::to_value(&self.state.borrow().snap).expect("snapshot serializes")
    }

    fn device_mut(&self, dir: Direction, id: &str, f: impl FnOnce(&mut Device)) -> Option<Change> {
        let mut s = self.state.borrow_mut();
        let list = match dir {
            Direction::Output => &mut s.snap.sinks,
            Direction::Input => &mut s.snap.sources,
        };
        let d = list.iter_mut().find(|d| d.id == id)?;
        f(d);
        Some(match dir {
            Direction::Output => Change { sinks: true, ..Change::default() },
            Direction::Input => Change { sources: true, ..Change::default() },
        })
    }

    /// Applies `Testing.Apply` operations (§8.5).
    pub fn apply_ops(&self, ops: &Value) -> Result<(), String> {
        let ops = ops.as_array().ok_or("ops must be a JSON array")?;
        for op in ops {
            let name = op["op"].as_str().ok_or("every op needs an \"op\" name")?;
            let str_id = || op["id"].as_str().map(str::to_string).ok_or(format!("{name}: missing \"id\""));
            let stream_id = || {
                op["id"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(format!("{name}: \"id\" must be a stream index"))
            };
            let dir = || match op["dir"].as_str() {
                Some("output") => Ok(Direction::Output),
                Some("input") => Ok(Direction::Input),
                _ => Err(format!("{name}: \"dir\" must be output or input")),
            };
            let flag = |k: &str| op[k].as_bool().ok_or(format!("{name}: \"{k}\" must be a boolean"));
            let number = |k: &str| op[k].as_f64().ok_or(format!("{name}: \"{k}\" must be a number"));
            match name {
                "add_sink" => self.add_sink(serde_json::from_value(op["device"].clone()).map_err(|e| e.to_string())?),
                "remove_sink" => self.remove_sink(&str_id()?),
                "add_source" => self.add_source(serde_json::from_value(op["device"].clone()).map_err(|e| e.to_string())?),
                "remove_source" => self.remove_source(&str_id()?),
                "add_stream" => self.add_stream(serde_json::from_value(op["stream"].clone()).map_err(|e| e.to_string())?),
                "remove_stream" => self.remove_stream(stream_id()?),
                "set_default" => self.set_default_external(dir()?, &str_id()?),
                "set_gain" => self.set_gain_external(stream_id()?, number("gain")?),
                "set_level" => self.set_level_external(dir()?, &str_id()?, number("level")?),
                "set_mute" => {
                    let kind = op["dir"].as_str().unwrap_or("stream");
                    let id = match kind {
                        "stream" => stream_id()?.to_string(),
                        _ => str_id()?,
                    };
                    self.set_mute_external(kind, &id, flag("muted")?);
                }
                "set_corked" => self.set_corked(stream_id()?, flag("corked")?),
                "disconnect" => self.drop_connection(),
                "reconnect" => self.restore_connection(),
                "fail" => {
                    let method = op["method"].as_str().ok_or("fail: missing \"method\"")?;
                    let times = op["times"].as_u64().unwrap_or(1).min(u64::from(u32::MAX)) as u32;
                    self.fail_next(method, times);
                }
                other => return Err(format!("unknown op {other:?}")),
            }
        }
        Ok(())
    }
}

#[async_trait(?Send)]
impl AudioBackend for FakeBackend {
    async fn connect(&self) -> Result<(), AudioError> {
        {
            let mut s = self.state.borrow_mut();
            if let Some(n) = s.fail.get_mut("connect") {
                if *n > 0 {
                    *n -= 1;
                    return Err(AudioError::Io("connection refused".into()));
                }
            }
            s.connected = true;
            s.connection = Connection::Connected;
        }
        self.record("connect", "", Value::Null);
        Ok(())
    }

    fn disconnect(&self) {
        self.state.borrow_mut().connected = false;
        self.record("disconnect", "", Value::Null);
    }

    fn connection(&self) -> Connection {
        self.state.borrow().connection
    }

    fn snapshot(&self) -> Snapshot {
        let s = self.state.borrow();
        if s.connected { s.snap.clone() } else { Snapshot::default() }
    }

    fn set_listener(&self, on_change: Box<dyn Fn(Change)>) {
        *self.listener.borrow_mut() = Some(Rc::from(on_change));
    }

    async fn set_stream_gain(&self, id: StreamId, gain: f64) -> Result<(), AudioError> {
        self.check("set_stream_gain")?;
        {
            let mut s = self.state.borrow_mut();
            let st = s.snap.streams.iter_mut().find(|s| s.id == id).ok_or(AudioError::NoSuchEntity(id.to_string()))?;
            st.gain = gain;
        }
        self.record("set_stream_gain", &id.to_string(), json!(gain));
        self.notify(Change { streams: true, ..Change::default() });
        Ok(())
    }

    async fn set_stream_mute(&self, id: StreamId, muted: bool) -> Result<(), AudioError> {
        self.check("set_stream_mute")?;
        {
            let mut s = self.state.borrow_mut();
            let st = s.snap.streams.iter_mut().find(|s| s.id == id).ok_or(AudioError::NoSuchEntity(id.to_string()))?;
            st.muted = muted;
        }
        self.record("set_stream_mute", &id.to_string(), json!(muted));
        self.notify(Change { streams: true, ..Change::default() });
        Ok(())
    }

    async fn move_stream(&self, id: StreamId, sink: &str) -> Result<(), AudioError> {
        self.check("move_stream")?;
        {
            let mut guard = self.state.borrow_mut();
            let s = &mut *guard;
            if s.snap.sink(sink).is_none() {
                return Err(AudioError::NoSuchEntity(sink.to_string()));
            }
            let st = s.snap.streams.iter_mut().find(|s| s.id == id).ok_or(AudioError::NoSuchEntity(id.to_string()))?;
            st.sink = Some(sink.to_string());
            s.pinned.insert(id);
        }
        self.record("move_stream", &id.to_string(), json!(sink));
        self.notify(Change { streams: true, ..Change::default() });
        Ok(())
    }

    async fn clear_stream_target(&self, id: StreamId) -> Result<(), AudioError> {
        self.check("clear_stream_target")?;
        {
            let mut guard = self.state.borrow_mut();
            let s = &mut *guard;
            s.pinned.remove(&id);
            let default = s.snap.default_sink.clone();
            let st = s.snap.streams.iter_mut().find(|s| s.id == id).ok_or(AudioError::NoSuchEntity(id.to_string()))?;
            // Like WirePlumber re-evaluating the stream once its target is gone.
            st.sink = default;
        }
        self.record("clear_stream_target", &id.to_string(), Value::Null);
        self.notify(Change { streams: true, ..Change::default() });
        Ok(())
    }

    async fn set_default(&self, dir: Direction, id: &str) -> Result<(), AudioError> {
        self.check("set_default")?;
        let exists = self.state.borrow().snap.devices(dir).iter().any(|d| d.id == id);
        if !exists {
            return Err(AudioError::NoSuchEntity(id.to_string()));
        }
        self.apply_default(dir, id);
        self.record("set_default", id, json!(dir_name(dir)));
        self.notify(Change { defaults: true, streams: true, ..Change::default() });
        Ok(())
    }

    async fn set_level(&self, dir: Direction, id: &str, level: f64) -> Result<(), AudioError> {
        self.check("set_level")?;
        let change = self.device_mut(dir, id, |d| d.level = level).ok_or(AudioError::NoSuchEntity(id.to_string()))?;
        self.record("set_level", id, json!({ "dir": dir_name(dir), "level": level }));
        self.notify(change);
        Ok(())
    }

    async fn set_mute(&self, dir: Direction, id: &str, muted: bool) -> Result<(), AudioError> {
        self.check("set_mute")?;
        let change = self.device_mut(dir, id, |d| d.muted = muted).ok_or(AudioError::NoSuchEntity(id.to_string()))?;
        self.record("set_mute", id, json!({ "dir": dir_name(dir), "muted": muted }));
        self.notify(change);
        Ok(())
    }
}
```

Not: `self.notify` hiçbir zaman `state` ödünçlenmişken çağrılmaz (dinleyici yeniden `snapshot()` okuyabilir). Run: `cargo test -p ubikitd fake` → Expected: PASS.

- [ ] **Step 5: `hub.rs` testleri ve uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The one sound connection shared by every sound feature (§7.2.4, D19):
//! connects on first acquire, disconnects on last release, and coalesces
//! server events for 50 ms before telling each subscriber via `_audio`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use super::{AudioBackend, AudioError, Change, Connection, Snapshot};
use crate::app::Msg;
use crate::features::timer::Timer;

pub const COALESCE: Duration = Duration::from_millis(50);

pub struct AudioHub {
    backend: Rc<dyn AudioBackend>,
    tx: async_channel::Sender<Msg>,
    timer: Rc<dyn Timer>,
    subscribers: RefCell<BTreeSet<&'static str>>,
    pending: RefCell<Option<Change>>,
    mic_muted: Cell<bool>,
}

impl AudioHub {
    pub fn new(backend: Rc<dyn AudioBackend>, tx: async_channel::Sender<Msg>, timer: Rc<dyn Timer>) -> Rc<AudioHub> {
        let hub = Rc::new(AudioHub {
            backend,
            tx,
            timer,
            subscribers: RefCell::new(BTreeSet::new()),
            pending: RefCell::new(None),
            mic_muted: Cell::new(false),
        });
        let weak = Rc::downgrade(&hub);
        hub.backend.set_listener(Box::new(move |change| {
            if let Some(hub) = weak.upgrade() {
                AudioHub::on_change(&hub, change);
            }
        }));
        hub
    }

    pub fn backend(&self) -> &dyn AudioBackend {
        &*self.backend
    }

    pub fn snapshot(&self) -> Snapshot {
        self.backend.snapshot()
    }

    /// `server` field of every sound feature's state.
    pub fn server(&self) -> &'static str {
        match self.backend.connection() {
            Connection::Connected => "connected",
            Connection::Reconnecting => "reconnecting",
        }
    }

    pub async fn acquire(&self, feature: &'static str) -> Result<(), AudioError> {
        let first = self.subscribers.borrow().is_empty();
        if first {
            self.backend.connect().await?;
        }
        self.subscribers.borrow_mut().insert(feature);
        Ok(())
    }

    pub fn release(&self, feature: &'static str) {
        let now_empty = {
            let mut subs = self.subscribers.borrow_mut();
            subs.remove(feature) && subs.is_empty()
        };
        if now_empty {
            self.pending.borrow_mut().take();
            self.backend.disconnect();
        }
    }

    pub fn mic_muted(&self) -> bool {
        self.mic_muted.get()
    }

    /// mic_mute reports its state; the mixer locks the input level on it.
    pub fn set_mic_muted(&self, muted: bool) {
        if self.mic_muted.replace(muted) != muted {
            self.deliver(Change { policy: true, ..Change::default() });
        }
    }

    fn on_change(hub: &Rc<AudioHub>, change: Change) {
        let arm = {
            let mut pending = hub.pending.borrow_mut();
            let arm = pending.is_none();
            pending.get_or_insert_with(Change::default).merge(change);
            arm
        };
        if arm {
            let weak = Rc::downgrade(hub);
            hub.timer.after(
                COALESCE,
                Box::new(move || {
                    if let Some(hub) = weak.upgrade() {
                        hub.flush();
                    }
                }),
            );
        }
    }

    /// Delivers the pending change now (the coalescing timer calls this).
    pub fn flush(&self) {
        let pending = self.pending.borrow_mut().take();
        if let Some(change) = pending {
            self.deliver(change);
        }
    }

    fn deliver(&self, change: Change) {
        let args = serde_json::to_value(change).expect("change serializes");
        for feature in self.subscribers.borrow().iter() {
            let _ = self.tx.try_send(Msg::Internal { feature, action: "_audio", args: args.clone() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::fake::FakeBackend;
    use crate::features::test_support::sink;
    use crate::features::timer::ManualTimer;
    use futures_executor::block_on;
    use serde_json::json;

    fn hub() -> (Rc<FakeBackend>, Rc<AudioHub>, Rc<ManualTimer>, async_channel::Receiver<Msg>) {
        let fake = FakeBackend::new(Snapshot::default());
        let timer = Rc::new(ManualTimer::default());
        let (tx, rx) = async_channel::unbounded();
        let hub = AudioHub::new(fake.clone(), tx, timer.clone());
        (fake, hub, timer, rx)
    }

    fn drain(rx: &async_channel::Receiver<Msg>) -> Vec<(&'static str, serde_json::Value)> {
        let mut out = Vec::new();
        while let Ok(Msg::Internal { feature, action, args }) = rx.try_recv() {
            assert_eq!(action, "_audio");
            out.push((feature, args));
        }
        out
    }

    #[test]
    fn connects_once_and_disconnects_after_the_last_release() {
        let (fake, hub, _, _) = hub();
        block_on(hub.acquire("mixer")).unwrap();
        block_on(hub.acquire("mic_mute")).unwrap();
        hub.release("mixer");
        hub.release("mixer");
        let ops: Vec<String> = fake.take_calls().into_iter().map(|c| c.op).collect();
        assert_eq!(ops, ["connect"]);
        hub.release("mic_mute");
        let ops: Vec<String> = fake.take_calls().into_iter().map(|c| c.op).collect();
        assert_eq!(ops, ["disconnect"]);
    }

    #[test]
    fn a_failed_connect_subscribes_nobody() {
        let (fake, hub, _, _) = hub();
        fake.fail_next("connect", 1);
        assert!(block_on(hub.acquire("mixer")).is_err());
        block_on(hub.acquire("mixer")).unwrap();
    }

    #[test]
    fn events_are_coalesced_into_one_delivery_per_subscriber() {
        let (fake, hub, timer, rx) = hub();
        block_on(hub.acquire("mixer")).unwrap();
        block_on(hub.acquire("audio_priority")).unwrap();
        fake.add_sink(sink("a", "A"));
        fake.set_default_external(crate::audio::Direction::Output, "a");
        assert_eq!(timer.armed(), 1);
        assert!(drain(&rx).is_empty());
        timer.fire_all();
        let got = drain(&rx);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, "audio_priority");
        assert_eq!(got[0].1["sinks"], json!(true));
        assert_eq!(got[0].1["defaults"], json!(true));
        assert_eq!(got[0].1["sources"], json!(false));
    }

    #[test]
    fn mic_policy_changes_are_delivered_at_once() {
        let (_, hub, _, rx) = hub();
        block_on(hub.acquire("mixer")).unwrap();
        hub.set_mic_muted(false);
        assert!(drain(&rx).is_empty());
        hub.set_mic_muted(true);
        assert!(hub.mic_muted());
        let got = drain(&rx);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1["policy"], json!(true));
    }
}
```

Run: `cargo test -p ubikitd hub` → Expected: PASS.

- [ ] **Step 6: `test_support.rs` (Step 3'te oluşturuldu; içerik)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared fixtures for the sound feature tests.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use serde_json::Value;
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{FeatureCtx, SettingWrite};
use ubikit_core::settings::{MemoryBackend, SettingValue, SettingsBackend};

use super::timer::{ManualTimer, Scheduler};
use crate::app::Msg;
use crate::audio::fake::FakeBackend;
use crate::audio::hub::AudioHub;
use crate::audio::{Change, Device, Snapshot, Stream, StreamId};

pub type Timers = Rc<RefCell<Vec<(u64, &'static str, u64)>>>;

pub struct RecordingScheduler(pub Timers);

impl Scheduler for RecordingScheduler {
    fn schedule(&self, after: Duration, action: &'static str, token: u64) {
        self.0.borrow_mut().push((after.as_millis() as u64, action, token));
    }
}

pub struct Harness {
    pub fake: Rc<FakeBackend>,
    pub hub: Rc<AudioHub>,
    pub settings: MemoryBackend,
    pub writes: RefCell<Vec<SettingWrite>>,
    pub timers: Timers,
    pub hub_timer: Rc<ManualTimer>,
    pub rx: async_channel::Receiver<Msg>,
}

impl Harness {
    pub fn new(snap: Snapshot) -> Harness {
        let fake = FakeBackend::new(snap);
        let hub_timer = Rc::new(ManualTimer::default());
        let (tx, rx) = async_channel::unbounded();
        let hub = AudioHub::new(fake.clone(), tx, hub_timer.clone());
        Harness {
            fake,
            hub,
            settings: MemoryBackend::with_defaults(),
            writes: RefCell::new(Vec::new()),
            timers: Rc::new(RefCell::new(Vec::new())),
            hub_timer,
            rx,
        }
    }

    pub fn ctx(&self) -> FeatureCtx<'_> {
        FeatureCtx { settings: &self.settings, writes: &self.writes }
    }

    /// Applies staged writes like the runtime does after each call.
    pub fn commit(&mut self) {
        for w in self.writes.take() {
            self.settings.set(&w.schema, &w.key, w.value).expect("valid write");
        }
    }

    pub fn scheduler(&self) -> RecordingScheduler {
        RecordingScheduler(self.timers.clone())
    }

    pub fn take_timers(&self) -> Vec<(u64, &'static str, u64)> {
        self.timers.take()
    }

    pub fn set(&mut self, feature: &str, key: &str, value: SettingValue) {
        self.settings.set(&schema_id(feature), key, value).expect("valid setting");
    }

    pub fn get(&self, feature: &str, key: &str) -> Option<SettingValue> {
        self.settings.get(&schema_id(feature), key)
    }
}

pub fn sink(id: &str, description: &str) -> Device {
    Device {
        id: id.into(),
        description: description.into(),
        props: BTreeMap::new(),
        card_props: None,
        active_port: None,
        ports: Vec::new(),
        level: 1.0,
        muted: false,
        running: false,
    }
}

pub fn source(id: &str, description: &str) -> Device {
    sink(id, description)
}

/// A playing stream of `app_id` on `sink`.
pub fn stream(id: StreamId, app_id: &str, sink: &str) -> Stream {
    Stream {
        id,
        props: BTreeMap::from([
            ("application.id".to_string(), app_id.to_string()),
            ("application.name".to_string(), app_id.to_string()),
        ]),
        sink: Some(sink.to_string()),
        gain: 1.0,
        muted: false,
        corked: false,
    }
}

/// Arguments of an `_audio` call.
pub fn audio(change: Change) -> Value {
    serde_json::to_value(change).expect("change serializes")
}
```

- [ ] **Step 7: Çeviriler, denetim, commit**

`po/POTFILES`'a `crates/ubikitd/src/audio/mod.rs` ekle; `make check-po`; çevir: "Not connected to the sound server" → "Ses sunucusuna bağlı değil", "The sound server did not answer in time" → "Ses sunucusu zamanında yanıt vermedi", "No such device or stream: {}" → "Böyle bir cihaz veya akış yok: {}", "The sound server refused: {}" → "Ses sunucusu reddetti: {}".

Run: `make check` → Expected: PASS (dead_code uyarıları `#[allow]` ile susturuldu).

```bash
git add crates/ubikitd po
git commit -m "feat(daemon): add the audio backend contract, fake backend, shared audio hub and timers

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 7: `PulseBackend` (libpulse + GLib) ve gerçek PipeWire duman testi

Spec §7.2.2, §12 (bağlantı satırları), §13.2 (dönüşüm yardımcıları), §13.4. Aşağıdaki `pulse.rs` kodu plan yazılırken bu makinede derlendi, clippy temiz geçti, birim testleri geçti ve gerçek pipewire-pulse'a bağlanıp anlık görüntü aldı (bağlanma ~5 ms).

**Files:**
- Modify: `Cargo.toml` (workspace): `libpulse-binding = { version = "2.30", default-features = false, features = ["pa_v14"] }`, `libpulse-glib-binding = "2.29"`
- Modify: `crates/ubikitd/Cargo.toml`: `libpulse-binding.workspace = true`, `libpulse-glib-binding.workspace = true`
- Create: `crates/ubikitd/src/audio/pulse.rs` (+ `pub mod pulse;` in `audio/mod.rs`)
- Create: `crates/ubikitd/src/audio/smoke.rs` (`#[cfg(test)] mod smoke;` in `audio/mod.rs`)
- Modify: `Makefile` (`smoke-audio` hedefi, `.PHONY`)

**Interfaces:**
- Consumes: Görev 6'nın `AudioBackend`, `Change`, `Connection`, `AudioError`, yeniden dışa aktarılan çekirdek tipleri.
- Produces: `crate::audio::pulse::PulseBackend` (`new()`, `Default`) — `AudioBackend` uygular. Saf yardımcılar (testli): `gain_to_volume(f64) -> Volume`, `volume_to_gain(Volume) -> f64`, `level_to_volume(f64) -> Volume`, `volume_to_level(Volume) -> f64`, `scaled(&ChannelVolumes, Volume) -> ChannelVolumes`, `port_type(DevicePortType) -> PortType`, `availability(PortAvailable) -> Availability`.
- **Kimlikler:** pipewire-pulse'ta PA dizini = `object.serial`, PipeWire genel kimliği (`wpctl`/`pw-metadata` öznesi) = proplist'teki `object.id`; bu makinede farklılar (analog sink: dizin 53, kimlik 33). `StreamId` PA dizinidir; `clear_stream_target` meta veri öznesi olarak akışın `object.id`'sini kullanır.
- Davranış: ilk `connect()` 5 s içinde tam eşitleme bekler, başarısızsa yeniden deneme yapmaz; bağlıyken kopma → `Connection::Reconnecting` + `Change{connection}` + 1,2,4,8,16,30,30… s geri çekilme; dönüşte tam eşitleme + `Change::ALL`. Her işlem 3 s zaman aşımı. `clear_stream_target` = `pw-metadata -n default -d <id> target.object` ve `… target.node` (eksik anahtarda da çıkış 0 — doğrulandı); başarısızsa varsayılan sink'e taşıma + tek seferlik `warn`.
- **Plan sapması:** spec §13.4'teki `tests/audio_smoke.rs` yerine duman testi `audio/smoke.rs` içinde bir birim testidir, çünkü `ubikitd` bir ikili crate'tir (entegrasyon testleri `PulseBackend`'e erişemez). `UBIKIT_AUDIO_SMOKE=1` yoksa atlanır.

- [ ] **Step 1: Bağımlılıklar ve dönüşüm testleri (önce başarısız)**

Bağımlılıkları ekle. `pulse.rs`'i yalnızca aşağıdaki `#[cfg(test)] mod tests` bloğuyla (ve `use` satırlarıyla) oluştur; `audio/mod.rs`'e `pub mod pulse;`.

Run: `cargo test -p ubikitd pulse` → Expected: FAIL (işlevler yok).

- [ ] **Step 2: `pulse.rs`'in tamamı**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! PulseAudio-protocol backend (talks to pipewire-pulse) running inside the
//! daemon's GLib main loop (§7.2.2).
//!
//! Rules that keep this sound:
//! - libpulse calls the context state callback synchronously inside
//!   `connect()`/`disconnect()`, so that callback only schedules an idle
//!   check and never borrows the context.
//! - Callbacks of operations pending when a context dies are never called,
//!   so every operation waits on "result | abort | 3 s timeout".
//! - Every callback captures `Weak<RefCell<Inner>>` plus the context
//!   generation it belongs to, and ignores itself once that changed.
//! - No `RefCell` borrow is held across an `.await` or while calling the
//!   listener.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use futures_channel::oneshot;
use futures_util::future::{select, Either};
use libpulse_binding as pulse;
use libpulse_glib_binding::Mainloop;
use pulse::callbacks::ListResult;
use pulse::context::introspect::{CardInfo, ServerInfo, SinkInfo, SinkInputInfo, SourceInfo};
use pulse::context::subscribe::{Facility, InterestMaskSet, Operation as SubOp};
use pulse::context::{Context, FlagSet, State};
use pulse::def::{DevicePortType, PortAvailable, SinkState, SourceState};
use pulse::proplist::{properties, Proplist};
use pulse::volume::{ChannelVolumes, Volume, VolumeLinear};

use super::{
    AudioBackend, AudioError, Availability, Change, Connection, Device, Direction, Port, PortType,
    Snapshot, Stream, StreamId,
};

const OP_TIMEOUT: Duration = Duration::from_secs(3);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Reconnect delays in seconds; the last one repeats.
const BACKOFF: [u64; 6] = [1, 2, 4, 8, 16, 30];

// ---- pure conversions -----------------------------------------------------

/// Linear amplitude (1.0 = 100%) → PA volume (`pa_sw_volume_from_linear`).
pub fn gain_to_volume(gain: f64) -> Volume {
    Volume::from(VolumeLinear(gain.clamp(0.0, 2.0)))
}

pub fn volume_to_gain(v: Volume) -> f64 {
    VolumeLinear::from(v).0
}

/// Cubic level (GNOME's slider scale, 1.0 = 100%) → PA volume.
pub fn level_to_volume(level: f64) -> Volume {
    Volume((level.clamp(0.0, 1.0) * f64::from(Volume::NORMAL.0)).round() as u32)
}

pub fn volume_to_level(v: Volume) -> f64 {
    f64::from(v.0) / f64::from(Volume::NORMAL.0)
}

/// Scales all channels so the loudest becomes `target` (keeps the balance);
/// when every channel is silent they all become `target`.
pub fn scaled(cv: &ChannelVolumes, target: Volume) -> ChannelVolumes {
    let mut out = *cv;
    if out.max().0 == 0 {
        let channels = out.len().max(1);
        out.set(channels, target);
    } else {
        out.scale(target);
    }
    out
}

pub fn port_type(t: DevicePortType) -> PortType {
    match t {
        DevicePortType::Unknown => PortType::Unknown,
        DevicePortType::Speaker => PortType::Speaker,
        DevicePortType::Headphones => PortType::Headphones,
        DevicePortType::Headset => PortType::Headset,
        DevicePortType::HDMI => PortType::Hdmi,
        DevicePortType::SPDIF => PortType::Spdif,
        DevicePortType::USB => PortType::Usb,
        DevicePortType::Bluetooth => PortType::Bluetooth,
        DevicePortType::Mic => PortType::Mic,
        DevicePortType::Line => PortType::Line,
        _ => PortType::Other,
    }
}

pub fn availability(a: PortAvailable) -> Availability {
    match a {
        PortAvailable::Yes => Availability::Yes,
        PortAvailable::No => Availability::No,
        _ => Availability::Unknown,
    }
}

fn props_of(p: &Proplist) -> BTreeMap<String, String> {
    p.iter().filter_map(|k| p.get_str(&k).map(|v| (k, v))).collect()
}

fn text(s: &Option<std::borrow::Cow<'_, str>>) -> String {
    s.as_deref().unwrap_or_default().to_string()
}

// ---- cache ------------------------------------------------------------------

struct RawDevice {
    card: Option<u32>,
    volume: ChannelVolumes,
    device: Device,
}

struct RawStream {
    sink_index: u32,
    volume: ChannelVolumes,
    stream: Stream,
}

#[derive(Default)]
struct Cache {
    default_sink: Option<String>,
    default_source: Option<String>,
    cards: BTreeMap<u32, BTreeMap<String, String>>,
    sinks: BTreeMap<u32, RawDevice>,
    sources: BTreeMap<u32, RawDevice>,
    streams: BTreeMap<u32, RawStream>,
}

macro_rules! port_of {
    ($p:expr) => {
        Port {
            name: text(&$p.name),
            description: text(&$p.description),
            port_type: port_type($p.r#type),
            available: availability($p.available),
        }
    };
}

fn sink_from(i: &SinkInfo) -> RawDevice {
    RawDevice {
        card: i.card,
        volume: i.volume,
        device: Device {
            id: text(&i.name),
            description: text(&i.description),
            props: props_of(&i.proplist),
            card_props: None,
            active_port: i.active_port.as_ref().map(|p| port_of!(p)),
            ports: i.ports.iter().map(|p| port_of!(p)).collect(),
            level: volume_to_level(i.volume.max()),
            muted: i.mute,
            running: i.state == SinkState::Running,
        },
    }
}

/// `None` for monitor sources: they are never listed.
fn source_from(i: &SourceInfo) -> Option<RawDevice> {
    if i.monitor_of_sink.is_some() {
        return None;
    }
    Some(RawDevice {
        card: i.card,
        volume: i.volume,
        device: Device {
            id: text(&i.name),
            description: text(&i.description),
            props: props_of(&i.proplist),
            card_props: None,
            active_port: i.active_port.as_ref().map(|p| port_of!(p)),
            ports: i.ports.iter().map(|p| port_of!(p)).collect(),
            level: volume_to_level(i.volume.max()),
            muted: i.mute,
            running: i.state == SourceState::Running,
        },
    })
}

fn stream_from(i: &SinkInputInfo) -> RawStream {
    RawStream {
        sink_index: i.sink,
        volume: i.volume,
        stream: Stream {
            id: i.index,
            props: props_of(&i.proplist),
            sink: None,
            gain: volume_to_gain(i.volume.max()),
            muted: i.mute,
            corked: i.corked,
        },
    }
}

impl Cache {
    fn snapshot(&self) -> Snapshot {
        let with_card = |raw: &RawDevice| {
            let mut d = raw.device.clone();
            d.card_props = raw.card.and_then(|c| self.cards.get(&c).cloned());
            d
        };
        Snapshot {
            sinks: self.sinks.values().map(with_card).collect(),
            sources: self.sources.values().map(with_card).collect(),
            streams: self
                .streams
                .values()
                .map(|raw| {
                    let mut s = raw.stream.clone();
                    s.sink = self.sinks.get(&raw.sink_index).map(|d| d.device.id.clone());
                    s
                })
                .collect(),
            default_sink: self.default_sink.clone(),
            default_source: self.default_source.clone(),
        }
    }

    fn device_volume(&self, dir: Direction, id: &str) -> Option<ChannelVolumes> {
        let map = match dir {
            Direction::Output => &self.sinks,
            Direction::Input => &self.sources,
        };
        map.values().find(|d| d.device.id == id).map(|d| d.volume)
    }
}

// ---- backend ----------------------------------------------------------------

struct Inner {
    mainloop: Option<Mainloop>,
    context: Option<Rc<RefCell<Context>>>,
    /// Bumped for every new context and on every loss; stale callbacks
    /// compare against it and do nothing.
    generation: u64,
    /// The generation whose Ready state was already handled.
    ready_generation: u64,
    cache: Cache,
    connection: Connection,
    /// The hub wants a connection (between connect() and disconnect()).
    wanted: bool,
    attempt: usize,
    listener: Option<Rc<dyn Fn(Change)>>,
    aborts: Vec<oneshot::Sender<()>>,
    /// Completes the first `connect()` call.
    ready: Option<oneshot::Sender<Result<(), AudioError>>>,
    warned_metadata: bool,
}

pub struct PulseBackend {
    inner: Rc<RefCell<Inner>>,
}

type Shared = Rc<RefCell<Inner>>;

fn notify(inner: &Shared, change: Change) {
    let listener = inner.borrow().listener.clone();
    if let Some(l) = listener {
        l(change);
    }
}

fn success_cb(tx: oneshot::Sender<Result<(), AudioError>>, what: String) -> impl FnMut(bool) + 'static {
    let mut tx = Some(tx);
    move |ok| {
        if let Some(tx) = tx.take() {
            let _ = tx.send(if ok { Ok(()) } else { Err(AudioError::Rejected(what.clone())) });
        }
    }
}

impl Default for PulseBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PulseBackend {
    pub fn new() -> PulseBackend {
        PulseBackend {
            inner: Rc::new(RefCell::new(Inner {
                mainloop: None,
                context: None,
                generation: 0,
                ready_generation: 0,
                cache: Cache::default(),
                connection: Connection::Connected,
                wanted: false,
                attempt: 0,
                listener: None,
                aborts: Vec::new(),
                ready: None,
                warned_metadata: false,
            })),
        }
    }

    fn context(&self) -> Result<Rc<RefCell<Context>>, AudioError> {
        let i = self.inner.borrow();
        match (&i.context, i.connection) {
            (Some(ctx), Connection::Connected) => Ok(ctx.clone()),
            _ => Err(AudioError::NotConnected),
        }
    }

    /// Creates a context for a new generation and starts connecting.
    fn start_context(inner: &Shared) -> Result<(), AudioError> {
        let failed = |what: &str| AudioError::Io(format!("cannot create the PulseAudio {what}"));
        let mut main_context = glib::MainContext::default();
        let mainloop = Mainloop::new(Some(&mut main_context)).ok_or_else(|| failed("main loop"))?;
        let mut props = Proplist::new().ok_or_else(|| failed("property list"))?;
        let _ = props.set_str(properties::APPLICATION_ID, "io.github.furkan.Ubikit");
        let _ = props.set_str(properties::APPLICATION_NAME, "Ubikit");
        let context = Context::new_with_proplist(&mainloop, "Ubikit", &props).ok_or_else(|| failed("context"))?;
        let context = Rc::new(RefCell::new(context));
        let generation = {
            let mut i = inner.borrow_mut();
            i.generation += 1;
            i.generation
        };
        let weak = Rc::downgrade(inner);
        context.borrow_mut().set_state_callback(Some(Box::new(move || {
            // Runs synchronously inside connect()/disconnect(): defer.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(inner) = weak.upgrade() {
                    PulseBackend::check_state(&inner, generation);
                }
            });
        })));
        {
            let mut i = inner.borrow_mut();
            i.mainloop = Some(mainloop);
            i.context = Some(context.clone());
        }
        let connected = context.borrow_mut().connect(None, FlagSet::NOAUTOSPAWN, None);
        connected.map_err(|e| AudioError::Io(format!("{e}")))
    }

    fn check_state(inner: &Shared, generation: u64) {
        let context = {
            let i = inner.borrow();
            if i.generation != generation {
                return;
            }
            i.context.clone()
        };
        let Some(context) = context else { return };
        let state = context.borrow().get_state();
        match state {
            State::Ready => {
                {
                    let mut i = inner.borrow_mut();
                    if i.ready_generation == generation {
                        return;
                    }
                    i.ready_generation = generation;
                }
                let inner = inner.clone();
                glib::spawn_future_local(async move {
                    PulseBackend::on_ready(&inner, generation).await;
                });
            }
            State::Failed | State::Terminated => PulseBackend::on_lost(inner, generation),
            _ => {}
        }
    }

    async fn on_ready(inner: &Shared, generation: u64) {
        let this = PulseBackend { inner: inner.clone() };
        // Reads go through `context()`, which needs Connected.
        inner.borrow_mut().connection = Connection::Connected;
        let synced = this.sync_all().await;
        if inner.borrow().generation != generation {
            return;
        }
        if let Err(e) = synced {
            tracing::warn!("cannot read the sound server state: {e}");
            PulseBackend::on_lost(inner, generation);
            return;
        }
        this.subscribe(generation);
        let ready = {
            let mut i = inner.borrow_mut();
            i.attempt = 0;
            i.ready.take()
        };
        match ready {
            Some(tx) => {
                let _ = tx.send(Ok(()));
            }
            None => {
                tracing::info!("reconnected to the sound server");
                notify(inner, Change::ALL);
            }
        }
    }

    fn on_lost(inner: &Shared, generation: u64) {
        let (context, mainloop, ready, aborts, wanted, attempt) = {
            let mut i = inner.borrow_mut();
            if i.generation != generation {
                return;
            }
            i.generation += 1;
            i.cache = Cache::default();
            i.connection = Connection::Reconnecting;
            (
                i.context.take(),
                i.mainloop.take(),
                i.ready.take(),
                std::mem::take(&mut i.aborts),
                i.wanted,
                i.attempt,
            )
        };
        // The context must go before its main loop.
        drop(context);
        drop(mainloop);
        for abort in aborts {
            let _ = abort.send(());
        }
        if let Some(tx) = ready {
            // The first connect failed: report it, no retry loop (§12).
            inner.borrow_mut().wanted = false;
            let _ = tx.send(Err(AudioError::NotConnected));
            return;
        }
        if !wanted {
            return;
        }
        tracing::warn!("lost the sound server connection; reconnecting");
        notify(inner, Change { connection: true, ..Change::default() });
        let delay = BACKOFF[attempt.min(BACKOFF.len() - 1)];
        inner.borrow_mut().attempt = attempt + 1;
        let weak = Rc::downgrade(inner);
        glib::timeout_add_local_once(Duration::from_secs(delay), move || {
            let Some(inner) = weak.upgrade() else { return };
            let retry = {
                let i = inner.borrow();
                i.wanted && i.context.is_none()
            };
            if !retry {
                return;
            }
            if let Err(e) = PulseBackend::start_context(&inner) {
                tracing::warn!("cannot reconnect: {e}");
                let generation = inner.borrow().generation;
                PulseBackend::on_lost(&inner, generation);
            }
        });
    }

    /// Waits for an operation's result, the context dying, or 3 s.
    async fn wait<T>(&self, rx: oneshot::Receiver<Result<T, AudioError>>) -> Result<T, AudioError> {
        let (abort_tx, abort_rx) = oneshot::channel::<()>();
        {
            let mut i = self.inner.borrow_mut();
            i.aborts.retain(|a| !a.is_canceled());
            i.aborts.push(abort_tx);
        }
        match select(rx, select(abort_rx, glib::timeout_future(OP_TIMEOUT))).await {
            Either::Left((Ok(result), _)) => result,
            Either::Left((Err(_), _)) | Either::Right((Either::Left(_), _)) => Err(AudioError::NotConnected),
            Either::Right((Either::Right(_), _)) => Err(AudioError::Timeout),
        }
    }

    async fn sync_all(&self) -> Result<(), AudioError> {
        let ctx = self.context()?;
        let introspect = ctx.borrow().introspect();

        let (tx, rx) = oneshot::channel();
        let mut tx = Some(tx);
        let _op = introspect.get_server_info(move |i: &ServerInfo| {
            if let Some(tx) = tx.take() {
                let _ = tx.send(Ok((
                    i.default_sink_name.as_deref().map(str::to_string),
                    i.default_source_name.as_deref().map(str::to_string),
                )));
            }
        });
        let (default_sink, default_source) = self.wait(rx).await?;

        let (tx, rx) = oneshot::channel();
        let (mut tx, mut acc) = (Some(tx), Vec::new());
        let _op = introspect.get_card_info_list(move |r: ListResult<&CardInfo>| match r {
            ListResult::Item(c) => acc.push((c.index, props_of(&c.proplist))),
            ListResult::End | ListResult::Error => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Ok(std::mem::take(&mut acc)));
                }
            }
        });
        let cards = self.wait(rx).await?;

        let (tx, rx) = oneshot::channel();
        let (mut tx, mut acc) = (Some(tx), Vec::new());
        let _op = introspect.get_sink_info_list(move |r: ListResult<&SinkInfo>| match r {
            ListResult::Item(i) => acc.push((i.index, sink_from(i))),
            ListResult::End => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Ok(std::mem::take(&mut acc)));
                }
            }
            ListResult::Error => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Err(AudioError::Io("cannot list outputs".into())));
                }
            }
        });
        let sinks = self.wait(rx).await?;

        let (tx, rx) = oneshot::channel();
        let (mut tx, mut acc) = (Some(tx), Vec::new());
        let _op = introspect.get_source_info_list(move |r: ListResult<&SourceInfo>| match r {
            ListResult::Item(i) => {
                if let Some(raw) = source_from(i) {
                    acc.push((i.index, raw));
                }
            }
            ListResult::End => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Ok(std::mem::take(&mut acc)));
                }
            }
            ListResult::Error => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Err(AudioError::Io("cannot list microphones".into())));
                }
            }
        });
        let sources = self.wait(rx).await?;

        let (tx, rx) = oneshot::channel();
        let (mut tx, mut acc) = (Some(tx), Vec::new());
        let _op = introspect.get_sink_input_info_list(move |r: ListResult<&SinkInputInfo>| match r {
            ListResult::Item(i) => acc.push((i.index, stream_from(i))),
            ListResult::End => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Ok(std::mem::take(&mut acc)));
                }
            }
            ListResult::Error => {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(Err(AudioError::Io("cannot list streams".into())));
                }
            }
        });
        let streams = self.wait(rx).await?;

        let mut i = self.inner.borrow_mut();
        i.cache = Cache {
            default_sink,
            default_source,
            cards: cards.into_iter().collect(),
            sinks: sinks.into_iter().collect(),
            sources: sources.into_iter().collect(),
            streams: streams.into_iter().collect(),
        };
        Ok(())
    }

    fn subscribe(&self, generation: u64) {
        let Ok(ctx) = self.context() else { return };
        let weak = Rc::downgrade(&self.inner);
        ctx.borrow_mut().set_subscribe_callback(Some(Box::new(
            move |facility: Option<Facility>, op: Option<SubOp>, index: u32| {
                let Some(inner) = weak.upgrade() else { return };
                if inner.borrow().generation != generation {
                    return;
                }
                if let (Some(facility), Some(op)) = (facility, op) {
                    PulseBackend::on_event(&inner, generation, facility, op, index);
                }
            },
        )));
        let mask = InterestMaskSet::SINK
            | InterestMaskSet::SOURCE
            | InterestMaskSet::SINK_INPUT
            | InterestMaskSet::SERVER
            | InterestMaskSet::CARD;
        let _op = ctx.borrow_mut().subscribe(mask, |ok| {
            if !ok {
                tracing::warn!("cannot subscribe to sound server events");
            }
        });
    }

    fn on_event(inner: &Shared, generation: u64, facility: Facility, op: SubOp, index: u32) {
        let removed = op == SubOp::Removed;
        let Some(ctx) = inner.borrow().context.clone() else { return };
        let introspect = ctx.borrow().introspect();
        let weak = Rc::downgrade(inner);
        // Applies `update` to the cache if this generation is still current,
        // then tells the listener.
        let apply = move |change: Change, update: Box<dyn FnOnce(&mut Cache)>| {
            let Some(inner) = weak.upgrade() else { return };
            {
                let mut i = inner.borrow_mut();
                if i.generation != generation {
                    return;
                }
                update(&mut i.cache);
            }
            notify(&inner, change);
        };
        let streams = Change { streams: true, ..Change::default() };
        let sinks = Change { sinks: true, streams: true, ..Change::default() };
        let sources = Change { sources: true, ..Change::default() };
        let cards = Change { sinks: true, sources: true, ..Change::default() };
        let defaults = Change { defaults: true, ..Change::default() };
        match facility {
            Facility::SinkInput if removed => apply(streams, Box::new(move |c| {
                c.streams.remove(&index);
            })),
            Facility::SinkInput => {
                let _op = introspect.get_sink_input_info(index, move |r: ListResult<&SinkInputInfo>| {
                    if let ListResult::Item(i) = r {
                        let raw = stream_from(i);
                        apply(streams, Box::new(move |c| {
                            c.streams.insert(index, raw);
                        }));
                    }
                });
            }
            Facility::Sink if removed => apply(sinks, Box::new(move |c| {
                c.sinks.remove(&index);
            })),
            Facility::Sink => {
                let _op = introspect.get_sink_info_by_index(index, move |r: ListResult<&SinkInfo>| {
                    if let ListResult::Item(i) = r {
                        let raw = sink_from(i);
                        apply(sinks, Box::new(move |c| {
                            c.sinks.insert(index, raw);
                        }));
                    }
                });
            }
            Facility::Source if removed => apply(sources, Box::new(move |c| {
                c.sources.remove(&index);
            })),
            Facility::Source => {
                let _op = introspect.get_source_info_by_index(index, move |r: ListResult<&SourceInfo>| {
                    if let ListResult::Item(i) = r {
                        if let Some(raw) = source_from(i) {
                            apply(sources, Box::new(move |c| {
                                c.sources.insert(index, raw);
                            }));
                        }
                    }
                });
            }
            Facility::Card if removed => apply(cards, Box::new(move |c| {
                c.cards.remove(&index);
            })),
            Facility::Card => {
                let _op = introspect.get_card_info_by_index(index, move |r: ListResult<&CardInfo>| {
                    if let ListResult::Item(i) = r {
                        let props = props_of(&i.proplist);
                        apply(cards, Box::new(move |c| {
                            c.cards.insert(index, props);
                        }));
                    }
                });
            }
            Facility::Server => {
                let _op = introspect.get_server_info(move |i: &ServerInfo| {
                    let sink = i.default_sink_name.as_deref().map(str::to_string);
                    let source = i.default_source_name.as_deref().map(str::to_string);
                    apply(defaults, Box::new(move |c| {
                        c.default_sink = sink;
                        c.default_source = source;
                    }));
                });
            }
            _ => {}
        }
    }

    fn stream_volume(&self, id: StreamId) -> Result<ChannelVolumes, AudioError> {
        self.inner
            .borrow()
            .cache
            .streams
            .get(&id)
            .map(|s| s.volume)
            .ok_or_else(|| AudioError::NoSuchEntity(id.to_string()))
    }

    fn default_sink(&self) -> Option<String> {
        self.inner.borrow().cache.default_sink.clone()
    }
}

#[async_trait(?Send)]
impl AudioBackend for PulseBackend {
    async fn connect(&self) -> Result<(), AudioError> {
        if self.inner.borrow().context.is_some() {
            return Ok(());
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut i = self.inner.borrow_mut();
            i.wanted = true;
            i.attempt = 0;
            i.ready = Some(tx);
        }
        if let Err(e) = PulseBackend::start_context(&self.inner) {
            self.disconnect();
            return Err(e);
        }
        let result = match select(rx, glib::timeout_future(CONNECT_TIMEOUT)).await {
            Either::Left((Ok(result), _)) => result,
            Either::Left((Err(_), _)) => Err(AudioError::NotConnected),
            Either::Right(_) => Err(AudioError::Timeout),
        };
        if result.is_err() {
            self.disconnect();
        }
        result
    }

    fn disconnect(&self) {
        let (context, mainloop, aborts) = {
            let mut i = self.inner.borrow_mut();
            i.wanted = false;
            i.ready = None;
            i.generation += 1;
            i.cache = Cache::default();
            i.connection = Connection::Connected;
            (i.context.take(), i.mainloop.take(), std::mem::take(&mut i.aborts))
        };
        if let Some(context) = context {
            context.borrow_mut().disconnect();
            drop(context);
        }
        drop(mainloop);
        for abort in aborts {
            let _ = abort.send(());
        }
    }

    fn connection(&self) -> Connection {
        self.inner.borrow().connection
    }

    fn snapshot(&self) -> Snapshot {
        self.inner.borrow().cache.snapshot()
    }

    fn set_listener(&self, on_change: Box<dyn Fn(Change)>) {
        self.inner.borrow_mut().listener = Some(Rc::from(on_change));
    }

    async fn set_stream_gain(&self, id: StreamId, gain: f64) -> Result<(), AudioError> {
        let ctx = self.context()?;
        let volume = scaled(&self.stream_volume(id)?, gain_to_volume(gain));
        tracing::debug!("stream {id}: gain {gain:.3}");
        let (tx, rx) = oneshot::channel();
        let _op = ctx
            .borrow()
            .introspect()
            .set_sink_input_volume(id, &volume, Some(Box::new(success_cb(tx, format!("stream {id}")))));
        self.wait(rx).await
    }

    async fn set_stream_mute(&self, id: StreamId, muted: bool) -> Result<(), AudioError> {
        let ctx = self.context()?;
        tracing::debug!("stream {id}: mute {muted}");
        let (tx, rx) = oneshot::channel();
        let _op = ctx
            .borrow()
            .introspect()
            .set_sink_input_mute(id, muted, Some(Box::new(success_cb(tx, format!("stream {id}")))));
        self.wait(rx).await
    }

    async fn move_stream(&self, id: StreamId, sink: &str) -> Result<(), AudioError> {
        let ctx = self.context()?;
        tracing::debug!("stream {id}: move to {sink}");
        let (tx, rx) = oneshot::channel();
        let _op = ctx
            .borrow()
            .introspect()
            .move_sink_input_by_name(id, sink, Some(Box::new(success_cb(tx, sink.to_string()))));
        self.wait(rx).await
    }

    async fn clear_stream_target(&self, id: StreamId) -> Result<(), AudioError> {
        self.context()?;
        // Metadata is keyed by the node's global id. pipewire-pulse indexes
        // are object serials (they differ), so use the stream's `object.id`.
        let node = self
            .inner
            .borrow()
            .cache
            .streams
            .get(&id)
            .and_then(|s| s.stream.props.get("object.id").cloned())
            .ok_or_else(|| AudioError::NoSuchEntity(id.to_string()))?;
        let mut ok = true;
        for key in ["target.object", "target.node"] {
            let argv = ["pw-metadata", "-n", "default", "-d", node.as_str(), key].map(OsStr::new);
            let flags = gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE;
            ok &= match gio::Subprocess::newv(&argv, flags) {
                Ok(process) => process.wait_check_future().await.is_ok(),
                Err(_) => false,
            };
        }
        if ok {
            tracing::debug!("stream {id}: target cleared");
            return Ok(());
        }
        let first = !std::mem::replace(&mut self.inner.borrow_mut().warned_metadata, true);
        if first {
            tracing::warn!("pw-metadata is missing or failed; moving streams to the default output instead");
        }
        let default = self.default_sink().ok_or(AudioError::NotConnected)?;
        self.move_stream(id, &default).await
    }

    async fn set_default(&self, dir: Direction, id: &str) -> Result<(), AudioError> {
        let ctx = self.context()?;
        tracing::debug!("default {dir:?}: {id}");
        let (tx, rx) = oneshot::channel();
        let callback = success_cb(tx, id.to_string());
        let _op = match dir {
            Direction::Output => ctx.borrow_mut().set_default_sink(id, callback),
            Direction::Input => ctx.borrow_mut().set_default_source(id, callback),
        };
        self.wait(rx).await
    }

    async fn set_level(&self, dir: Direction, id: &str, level: f64) -> Result<(), AudioError> {
        let ctx = self.context()?;
        let current = self
            .inner
            .borrow()
            .cache
            .device_volume(dir, id)
            .ok_or_else(|| AudioError::NoSuchEntity(id.to_string()))?;
        let volume = scaled(&current, level_to_volume(level));
        tracing::debug!("{dir:?} {id}: level {level:.3}");
        let (tx, rx) = oneshot::channel();
        let callback = Some(Box::new(success_cb(tx, id.to_string())) as Box<dyn FnMut(bool)>);
        let mut introspect = ctx.borrow().introspect();
        let _op = match dir {
            Direction::Output => introspect.set_sink_volume_by_name(id, &volume, callback),
            Direction::Input => introspect.set_source_volume_by_name(id, &volume, callback),
        };
        self.wait(rx).await
    }

    async fn set_mute(&self, dir: Direction, id: &str, muted: bool) -> Result<(), AudioError> {
        let ctx = self.context()?;
        tracing::debug!("{dir:?} {id}: mute {muted}");
        let (tx, rx) = oneshot::channel();
        let callback = Some(Box::new(success_cb(tx, id.to_string())) as Box<dyn FnMut(bool)>);
        let mut introspect = ctx.borrow().introspect();
        let _op = match dir {
            Direction::Output => introspect.set_sink_mute_by_name(id, muted, callback),
            Direction::Input => introspect.set_source_mute_by_name(id, muted, callback),
        };
        self.wait(rx).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn linear_gain_maps_to_the_cubic_pa_volume() {
        // wpctl shows the cubic value: 50% → 0.79, 150% → 1.14, 200% → 1.26.
        assert!(near(volume_to_level(gain_to_volume(0.5)), 0.79));
        assert!(near(volume_to_level(gain_to_volume(1.5)), 1.14));
        assert!(near(volume_to_level(gain_to_volume(2.0)), 1.26));
        assert_eq!(gain_to_volume(1.0), Volume::NORMAL);
        assert_eq!(gain_to_volume(0.0), Volume::MUTED);
        assert!(near(volume_to_gain(gain_to_volume(0.5)), 0.5));
        assert_eq!(gain_to_volume(5.0), gain_to_volume(2.0));
    }

    #[test]
    fn levels_are_plain_fractions_of_norm() {
        assert_eq!(level_to_volume(1.0), Volume::NORMAL);
        assert_eq!(level_to_volume(0.25), Volume(Volume::NORMAL.0 / 4));
        assert_eq!(volume_to_level(Volume::NORMAL), 1.0);
        assert_eq!(level_to_volume(1.7), Volume::NORMAL);
    }

    #[test]
    fn scaling_keeps_the_balance() {
        let mut cv = ChannelVolumes::default();
        cv.set(2, Volume::NORMAL);
        cv.get_mut()[1] = Volume(Volume::NORMAL.0 / 2);
        let out = scaled(&cv, Volume(Volume::NORMAL.0 / 2));
        assert_eq!(out.get()[0], Volume(Volume::NORMAL.0 / 2));
        assert_eq!(out.get()[1], Volume(Volume::NORMAL.0 / 4));
        let mut silent = ChannelVolumes::default();
        silent.set(2, Volume::MUTED);
        let out = scaled(&silent, Volume::NORMAL);
        assert_eq!(out.get(), &[Volume::NORMAL, Volume::NORMAL]);
    }

    #[test]
    fn port_types_and_availability_are_mirrored() {
        assert_eq!(port_type(DevicePortType::Headphones), PortType::Headphones);
        assert_eq!(port_type(DevicePortType::HDMI), PortType::Hdmi);
        assert_eq!(port_type(DevicePortType::Car), PortType::Other);
        assert_eq!(availability(PortAvailable::No), Availability::No);
        assert_eq!(availability(PortAvailable::Unknown), Availability::Unknown);
    }
}
```

Run: `cargo test -p ubikitd pulse && cargo clippy -p ubikitd --all-targets -- -D warnings` → Expected: 4 test PASS, uyarı yok.

- [ ] **Step 3: Duman testi (`audio/smoke.rs`)**

Gerçek oturumdaki pipewire-pulse'a bağlanır; yalnızca kendi oluşturduğu null sink'lere/source'a ve test akışına dokunur; başta varsayılanları kaydeder, sonda geri yükler. `UBIKIT_AUDIO_SMOKE=1` değilse hiçbir şey yapmadan döner.

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional end-to-end check against the real pipewire-pulse of this
//! session: `make smoke-audio`. Touches only the nodes it creates and puts
//! the default output and input back at the end.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::pulse::PulseBackend;
use super::{AudioBackend, Direction, Snapshot};

fn run(args: &[&str]) -> String {
    let out = Command::new(args[0]).args(&args[1..]).output().expect("run helper");
    assert!(out.status.success(), "{args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// PipeWire object id of the node whose `prop` equals `value`.
fn node_id(prop: &str, value: &str) -> Option<u64> {
    let dump: Value = serde_json::from_str(&run(&["pw-dump"])).ok()?;
    dump.as_array()?.iter().find_map(|o| {
        (o["info"]["props"][prop].as_str() == Some(value)).then(|| o["id"].as_u64()).flatten()
    })
}

fn create_node(name: &str, description: &str, class: &str) {
    let spec = format!(
        "{{ factory.name=support.null-audio-sink node.name={name} node.description=\"{description}\" \
         media.class={class} object.linger=true audio.position=[FL FR] }}"
    );
    run(&["pw-cli", "create-node", "adapter", &spec]);
}

fn destroy(name: &str) {
    if let Some(id) = node_id("node.name", name) {
        let _ = Command::new("pw-cli").args(["destroy", &id.to_string()]).status();
    }
}

fn silence(path: &std::path::Path, seconds: u32) {
    let rate = 48_000u32;
    let data_len = rate * 2 * 2 * seconds;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&2u16.to_le_bytes()); // stereo
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(44 + data_len as usize, 0);
    std::fs::write(path, wav).expect("write silence");
}

async fn wait_for(backend: &PulseBackend, what: &str, ok: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let snap = backend.snapshot();
        if ok(&snap) {
            return snap;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        glib::timeout_future(Duration::from_millis(50)).await;
    }
}

struct Cleanup {
    player: Option<Child>,
    default_sink: Option<u64>,
    default_source: Option<u64>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(mut p) = self.player.take() {
            let _ = p.kill();
            let _ = p.wait();
        }
        for id in [self.default_sink, self.default_source].into_iter().flatten() {
            let _ = Command::new("wpctl").args(["set-default", &id.to_string()]).status();
        }
        for name in ["ubikit-smoke-a", "ubikit-smoke-b", "ubikit-smoke-mic"] {
            destroy(name);
        }
    }
}

#[test]
fn real_pipewire_smoke() {
    if std::env::var("UBIKIT_AUDIO_SMOKE").as_deref() != Ok("1") {
        eprintln!("skipped: set UBIKIT_AUDIO_SMOKE=1 (make smoke-audio)");
        return;
    }
    let main_context = glib::MainContext::default();
    main_context.block_on(async {
        let backend = PulseBackend::new();
        backend.connect().await.expect("connect to pipewire-pulse");
        let start = backend.snapshot();
        let mut cleanup = Cleanup {
            player: None,
            default_sink: start.default_sink.as_deref().and_then(|n| node_id("node.name", n)),
            default_source: start.default_source.as_deref().and_then(|n| node_id("node.name", n)),
        };

        create_node("ubikit-smoke-a", "Ubikit Smoke A", "Audio/Sink");
        create_node("ubikit-smoke-b", "Ubikit Smoke B", "Audio/Sink");
        create_node("ubikit-smoke-mic", "Ubikit Smoke Mic", "Audio/Source/Virtual");
        let snap = wait_for(&backend, "test devices", |s| {
            s.sink("ubikit-smoke-a").is_some() && s.sink("ubikit-smoke-b").is_some() && s.source("ubikit-smoke-mic").is_some()
        })
        .await;
        assert!(snap.sink("ubikit-smoke-a").unwrap().card_props.is_none(), "null sinks have no card");

        let wav = std::env::temp_dir().join("ubikit-smoke-silence.wav");
        silence(&wav, 30);
        cleanup.player = Some(
            Command::new("pw-play")
                .args(["-P", "{ application.id = \"ubikit.smoke\" application.name = \"Ubikit Smoke\" }"])
                .args(["--target", "ubikit-smoke-a"])
                .arg(&wav)
                .stdout(Stdio::null())
                .spawn()
                .expect("pw-play"),
        );
        let snap = wait_for(&backend, "the test stream", |s| {
            s.streams.iter().any(|st| st.props.get("application.id").map(String::as_str) == Some("ubikit.smoke"))
        })
        .await;
        let id = snap
            .streams
            .iter()
            .find(|st| st.props.get("application.id").map(String::as_str) == Some("ubikit.smoke"))
            .unwrap()
            .id;

        backend.set_stream_gain(id, 0.5).await.expect("gain");
        wait_for(&backend, "gain 0.5", |s| s.streams.iter().any(|st| st.id == id && (st.gain - 0.5).abs() < 0.01)).await;
        // wpctl wants the PipeWire global id; PA indexes are object serials.
        let node = node_id("application.id", "ubikit.smoke").expect("stream node");
        let cubic = run(&["wpctl", "get-volume", &node.to_string()]);
        assert!(cubic.contains("0.79"), "wpctl shows the cubic value: {cubic}");

        backend.move_stream(id, "ubikit-smoke-b").await.expect("move");
        wait_for(&backend, "moved to b", |s| s.streams.iter().any(|st| st.id == id && st.sink.as_deref() == Some("ubikit-smoke-b"))).await;

        backend.clear_stream_target(id).await.expect("clear target");
        let a = node_id("node.name", "ubikit-smoke-a").expect("a id");
        run(&["wpctl", "set-default", &a.to_string()]);
        wait_for(&backend, "the stream to follow the new default", |s| {
            s.streams.iter().any(|st| st.id == id && st.sink.as_deref() == Some("ubikit-smoke-a"))
        })
        .await;

        backend.set_default(Direction::Output, "ubikit-smoke-b").await.expect("set default");
        wait_for(&backend, "default b", |s| s.default_sink.as_deref() == Some("ubikit-smoke-b")).await;

        backend.set_mute(Direction::Input, "ubikit-smoke-mic", true).await.expect("mute mic");
        wait_for(&backend, "mic muted", |s| s.source("ubikit-smoke-mic").is_some_and(|d| d.muted)).await;
        backend.set_mute(Direction::Input, "ubikit-smoke-mic", false).await.expect("unmute mic");
        wait_for(&backend, "mic unmuted", |s| s.source("ubikit-smoke-mic").is_some_and(|d| !d.muted)).await;

        backend.set_level(Direction::Output, "ubikit-smoke-a", 0.4).await.expect("level");
        wait_for(&backend, "level 0.4", |s| s.sink("ubikit-smoke-a").is_some_and(|d| (d.level - 0.4).abs() < 0.01)).await;

        drop(cleanup);
        backend.disconnect();
    });
}
```

`Makefile`'a ekle (ve `.PHONY` satırına `smoke-audio`):

```make
# Optional: exercises PulseBackend against this session's pipewire-pulse.
smoke-audio:
	UBIKIT_AUDIO_SMOKE=1 cargo test -p ubikitd real_pipewire_smoke -- --nocapture --test-threads=1
```

- [ ] **Step 4: Duman testini çalıştır**

Run: `make smoke-audio` → Expected: `test audio::smoke::real_pipewire_smoke ... ok`; ardından `wpctl status` test düğümü göstermez ve varsayılan çıkış/giriş testten önceki gibidir.

Başarısızsa: "the stream to follow the new default" adımında zaman aşımı, WirePlumber'ın hedef meta verisinin başka bir anahtarda tutulduğu anlamına gelir. `pw-metadata -n default | grep <id>` ile anahtarı bul, `clear_stream_target`'taki anahtar listesine ekle ve tekrar çalıştır. (Yedek yol — varsayılana taşıma — akışı yeniden sabitlediği için bu adımı geçemez; bu bilinçli bir denetimdir.)

- [ ] **Step 5: Tam denetim ve commit**

Run: `make check` → Expected: PASS (duman testi `UBIKIT_AUDIO_SMOKE` olmadan atlanır).

```bash
git add Cargo.toml Cargo.lock crates/ubikitd Makefile
git commit -m "feat(daemon): add the PulseAudio backend and an optional PipeWire smoke test

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 8: `mixer` özelliği (servis)

Spec §4.1, §5.1, §6.3 (yankı kuralı, 500 ms kalıcılık), §7.4, §8.1, §12, §13.2 (mixer senaryoları).

**Files:**
- Create: `crates/ubikitd/src/features/args.rs` (ortak argüman okuma)
- Create: `crates/ubikitd/src/features/mixer.rs`
- Modify: `crates/ubikitd/src/features/mod.rs` (`#[allow(dead_code)] pub mod args;` + `#[allow(dead_code)] pub mod mixer;` — Görev 11 kaldırır)
- Modify: `po/POTFILES` (+ `crates/ubikitd/src/features/args.rs`, `crates/ubikitd/src/features/mixer.rs`), `po/tr.po`

**Interfaces:**
- Consumes: `AudioHub` (Görev 6), `Scheduler` + `RecordingScheduler`/`Harness` (Görev 6), `ubikit_core::sound::{apps, arrangement::Arrangement, headphones, input, percent, prefs, sorted_outputs}` (Görev 3–5), ayar sabitleri (Görev 2), `ctx.set` (Görev 2).
- Produces (`crate::features::args`):
  ```rust
  pub fn invalid(name: &str) -> InvokeError;   // InvalidArgs("Missing or invalid argument: {}")
  pub fn str_arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, InvokeError>;
  pub fn bool_arg(args: &Value, name: &str) -> Result<bool, InvokeError>;
  pub fn f64_arg(args: &Value, name: &str) -> Result<f64, InvokeError>;   // yalnızca sonlu sayılar
  pub fn i64_arg(args: &Value, name: &str) -> Result<i64, InvokeError>;
  pub fn token_arg(args: &Value) -> Option<u64>;
  pub fn not_connected() -> InvokeError;        // Failed("Not connected to the sound server")
  ```
- Produces (`crate::features::mixer`): `pub const ID: &str = "mixer"`; `Mixer<S: Scheduler>::new(hub: Rc<AudioHub>, scheduler: S, own_pid: u32)`; `Feature` uygular; eylemler ve durum JSON'u §8.1'deki gibi (aşağıda tam liste). İç eylemler: `_audio` (Change JSON), `_persist` (`{"token": u64}`).
- Durum JSON alanları (tam): `server`, `output{devices[{id,name,current,headphones}],current,volume,muted,error}`, `input{devices[{id,name,current}],selected,preferred_unavailable,priority_active,volume,muted,locked,error}`, `apps[{key,persistent,name,icon,volume,muted,playing,pinned,output,output_available,streams}]`, `app_list[{key,name,hidden}]`, `options{hide_inactive_apps,lower_volume_on_headphones_disconnect,headphones_disconnect_volume_percent}`.

Davranış özeti (her biri aşağıdaki kodda):
- **Yeni akış** (ilk kez görülen listelenebilir sink-input): kayıtlı kazanç varsa yazılır; kayıtlı rota varsa ve sink mevcutsa akış **her zaman** taşınır (varsayılanla aynı olsa da — sabitlemek için); bir şey uygulandıysa `touched`. Gizli satıra dokunulmaz.
- **Kendi yazmamızın yankısı** benimsenmez: yazdığımız akış `unconfirmed` kümesine girer; anlık görüntü yazdığımız değeri (±0.005) gösterene kadar o akış için benimseme yapılmaz. Bu, PulseAudio'da yazma onayı ile önbellek yenilemesi arasındaki yarışı önler.
- **Dış kazanç benimseme (D6):** onaylanmış akışın kazancı `applied`'dan > 0.005 farklıysa ve satır kalıcı + gizli değilse değer kayda geçer (birlik → silinir), kardeş akışlara yazılır, 500 ms sonra kaydedilir.
- **Sink geri gelince** rotası o sink olan satırların akışları geri taşınır. **Sink gidince** hiçbir şey yazılmaz (`output_available = false`).
- **Kulaklık koruması:** `prev_view` yalnızca varsayılan sink'i çözülebilen anlık görüntülerde güncellenir.
- **Kalıcılık:** `app-volumes` 500 ms gecikmeli (`_persist` + belirteç); diğer anahtarlar anında `ctx.set`. Her yazılan ham değer `last_seen`'e konur; `settings_changed`'de farklı ham değer = dış değişiklik → benimse + etkileri uygula (+ `app-volumes` için bekleyen kalıcılığı iptal et).
- `stop()`: kulaklık geri yükleme, giriş geri yükleme, `touched` akışlara 1.0 + `clear_stream_target`, `hub.release`. `shutdown()`: aynı ama akışlara dokunmaz (D24). (Durdurma 500 ms penceresi içinde gelirse bekleyen kazanç kaydı kaybolur — `stop()`'un `ctx`'i yoktur; kabul edilen sınır.)

- [ ] **Step 1: `args.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading D-Bus action arguments; every error text is translated here.

use gettextrs::gettext;
use serde_json::Value;
use ubikit_core::feature::InvokeError;

use crate::i18n::fill;

pub fn invalid(name: &str) -> InvokeError {
    InvokeError::InvalidArgs(fill(&gettext("Missing or invalid argument: {}"), &[name]))
}

pub fn str_arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, InvokeError> {
    args.get(name).and_then(Value::as_str).ok_or_else(|| invalid(name))
}

pub fn bool_arg(args: &Value, name: &str) -> Result<bool, InvokeError> {
    args.get(name).and_then(Value::as_bool).ok_or_else(|| invalid(name))
}

pub fn f64_arg(args: &Value, name: &str) -> Result<f64, InvokeError> {
    args.get(name)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| invalid(name))
}

pub fn i64_arg(args: &Value, name: &str) -> Result<i64, InvokeError> {
    args.get(name).and_then(Value::as_i64).ok_or_else(|| invalid(name))
}

pub fn token_arg(args: &Value) -> Option<u64> {
    args.get("token").and_then(Value::as_u64)
}

pub fn not_connected() -> InvokeError {
    InvokeError::Failed(gettext("Not connected to the sound server"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arguments_are_typed_and_named_in_errors() {
        let a = json!({"key": "x", "on": true, "v": 0.5, "d": -1, "bad": "NaN"});
        assert_eq!(str_arg(&a, "key"), Ok("x"));
        assert_eq!(bool_arg(&a, "on"), Ok(true));
        assert_eq!(f64_arg(&a, "v"), Ok(0.5));
        assert_eq!(i64_arg(&a, "d"), Ok(-1));
        assert_eq!(
            f64_arg(&a, "bad"),
            Err(InvokeError::InvalidArgs("Missing or invalid argument: bad".into()))
        );
        assert!(str_arg(&a, "on").is_err());
    }
}
```

- [ ] **Step 2: Mixer testlerini yaz (önce başarısız)**

`mixer.rs` sonuna (uygulama iskeleti olmadan derlenmez → FAIL beklenir):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Change, Direction, Snapshot, Stream};
    use crate::features::test_support::{audio, sink, source, stream, Harness, RecordingScheduler};
    use futures_executor::block_on;
    use serde_json::json;
    use ubikit_core::settings::SettingValue;

    type M = Mixer<RecordingScheduler>;

    fn setup(snap: Snapshot, prefs: &[(&str, &str)]) -> (Harness, M) {
        let mut h = Harness::new(snap);
        for (key, value) in prefs {
            h.set(ID, key, SettingValue::Str(value.to_string()));
        }
        let mut m = Mixer::new(h.hub.clone(), h.scheduler(), 4242);
        block_on(m.start(&h.ctx())).unwrap();
        h.commit();
        (h, m)
    }

    fn two_outputs() -> Snapshot {
        Snapshot {
            sinks: vec![sink("builtin", "Built-in Audio"), sink("spk", "Ubikit Test Speakers")],
            default_sink: Some("builtin".into()),
            ..Snapshot::default()
        }
    }

    fn call(h: &mut Harness, m: &mut M, action: &str, args: serde_json::Value) -> serde_json::Value {
        let out = block_on(m.invoke(&h.ctx(), action, args)).unwrap();
        h.commit();
        out
    }

    fn sync(h: &mut Harness, m: &mut M) {
        call(h, m, "_audio", audio(Change::ALL));
    }

    fn ops(h: &Harness) -> Vec<(String, String, serde_json::Value)> {
        h.fake.take_calls().into_iter().map(|c| (c.op, c.id, c.value)).collect()
    }

    fn app_volumes(h: &Harness) -> String {
        match h.get(ID, MIXER_APP_VOLUMES) {
            Some(SettingValue::Str(s)) => s,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn saved_gain_is_applied_to_new_streams_and_unity_streams_are_untouched() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":0.5}"#)]);
        h.fake.take_calls();
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        h.fake.add_stream(stream(2, "mpv", "builtin"));
        sync(&mut h, &mut m);
        assert_eq!(ops(&h), vec![("set_stream_gain".into(), "1".into(), json!(0.5))]);
        sync(&mut h, &mut m);
        assert!(ops(&h).is_empty(), "own echo is not adopted");
    }

    #[test]
    fn routes_follow_their_device_away_and_back() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_OUTPUTS, r#"{"firefox":"spk"}"#)]);
        h.fake.take_calls();
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        assert_eq!(ops(&h), vec![("move_stream".into(), "1".into(), json!("spk"))]);
        h.fake.remove_sink("spk");
        let state = call(&mut h, &mut m, "_audio", audio(Change::ALL));
        assert_eq!(state["apps"][0]["output"], "spk");
        assert_eq!(state["apps"][0]["output_available"], false);
        assert!(ops(&h).is_empty());
        h.fake.add_sink(sink("spk", "Ubikit Test Speakers"));
        sync(&mut h, &mut m);
        assert_eq!(ops(&h), vec![("move_stream".into(), "1".into(), json!("spk"))]);
    }

    #[test]
    fn switching_the_system_output_clears_routes_but_keeps_gains() {
        let (mut h, mut m) = setup(
            two_outputs(),
            &[(MIXER_APP_OUTPUTS, r#"{"firefox":"spk"}"#), (MIXER_APP_VOLUMES, r#"{"firefox":1.5}"#)],
        );
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        let state = call(&mut h, &mut m, "set_output", json!({"id": "spk"}));
        assert_eq!(
            ops(&h),
            vec![
                ("set_default".into(), "spk".into(), json!("output")),
                ("clear_stream_target".into(), "1".into(), json!(null)),
            ]
        );
        assert_eq!(h.get(ID, MIXER_APP_OUTPUTS), Some(SettingValue::Str("{}".into())));
        assert_eq!(app_volumes(&h), r#"{"firefox":1.5}"#);
        assert_eq!(state["output"]["error"], json!(null));
    }

    #[test]
    fn a_failed_switch_changes_nothing_and_reports_why() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_OUTPUTS, r#"{"firefox":"spk"}"#)]);
        h.fake.fail_next("set_default", 1);
        let state = call(&mut h, &mut m, "set_output", json!({"id": "spk"}));
        assert!(state["output"]["error"].as_str().unwrap().starts_with("Could not switch: "));
        assert_eq!(h.get(ID, MIXER_APP_OUTPUTS), Some(SettingValue::Str(r#"{"firefox":"spk"}"#.into())));
        assert!(block_on(m.invoke(&h.ctx(), "set_output", json!({"id": "nope"}))).is_err());
    }

    #[test]
    fn routes_cleared_by_another_writer_release_the_streams() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_OUTPUTS, r#"{"firefox":"spk"}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        // The output switcher writes {} (§5.2); the runtime then calls settings_changed.
        h.set(ID, MIXER_APP_OUTPUTS, SettingValue::Str("{}".into()));
        block_on(m.settings_changed(&h.ctx()));
        assert_eq!(ops(&h), vec![("clear_stream_target".into(), "1".into(), json!(null))]);
        // Our own write is not mistaken for an outside change.
        call(&mut h, &mut m, "set_app_output", json!({"key": "firefox", "id": "spk"}));
        h.fake.take_calls();
        block_on(m.settings_changed(&h.ctx()));
        assert!(ops(&h).is_empty());
    }

    #[test]
    fn outside_gain_changes_are_adopted_and_spread_to_siblings() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        h.fake.add_stream(stream(2, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        h.fake.set_gain_external(1, 0.3);
        sync(&mut h, &mut m);
        assert_eq!(ops(&h), vec![("set_stream_gain".into(), "2".into(), json!(0.3))]);
        let timers = h.take_timers();
        let token = timers.last().unwrap().2;
        call(&mut h, &mut m, "_persist", json!({"token": token}));
        assert_eq!(app_volumes(&h), r#"{"firefox":0.3}"#);
    }

    #[test]
    fn app_volume_is_saved_500_ms_later_and_unity_deletes_it() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        let state = call(&mut h, &mut m, "set_app_volume", json!({"key": "firefox", "volume": 0.5}));
        assert_eq!(state["apps"][0]["volume"], json!(0.5));
        assert_eq!(ops(&h), vec![("set_stream_gain".into(), "1".into(), json!(0.5))]);
        assert_eq!(app_volumes(&h), "{}");
        assert_eq!(h.take_timers(), vec![(500, "_persist", 1)]);
        call(&mut h, &mut m, "_persist", json!({"token": 0}));
        assert_eq!(app_volumes(&h), "{}");
        call(&mut h, &mut m, "_persist", json!({"token": 1}));
        assert_eq!(app_volumes(&h), r#"{"firefox":0.5}"#);
        call(&mut h, &mut m, "reset_app_volume", json!({"key": "firefox"}));
        let token = h.take_timers().last().unwrap().2;
        call(&mut h, &mut m, "_persist", json!({"token": token}));
        assert_eq!(app_volumes(&h), "{}");
    }

    #[test]
    fn mute_toggles_through_zero_and_back_to_the_last_audible_gain() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":1.5}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        let state = call(&mut h, &mut m, "toggle_app_mute", json!({"key": "firefox"}));
        assert_eq!((state["apps"][0]["volume"].as_f64(), state["apps"][0]["muted"].as_bool()), (Some(0.0), Some(true)));
        let state = call(&mut h, &mut m, "toggle_app_mute", json!({"key": "firefox"}));
        assert_eq!(state["apps"][0]["volume"], json!(1.5));
        // A server-side stream mute also counts as muted, and toggling clears it.
        h.fake.set_mute_external("stream", "1", true);
        sync(&mut h, &mut m);
        h.fake.take_calls();
        call(&mut h, &mut m, "toggle_app_mute", json!({"key": "firefox"}));
        assert_eq!(ops(&h), vec![("set_stream_mute".into(), "1".into(), json!(false))]);
    }

    #[test]
    fn hiding_resets_and_then_leaves_the_app_alone() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":0.5}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        let state = call(&mut h, &mut m, "set_app_hidden", json!({"key": "firefox", "hidden": true}));
        assert_eq!(
            ops(&h),
            vec![
                ("set_stream_gain".into(), "1".into(), json!(1.0)),
                ("clear_stream_target".into(), "1".into(), json!(null)),
            ]
        );
        assert_eq!(state["apps"], json!([]));
        assert_eq!(state["app_list"], json!([{"key": "firefox", "name": "firefox", "hidden": true}]));
        assert_eq!(app_volumes(&h), r#"{"firefox":0.5}"#);
        h.fake.add_stream(stream(2, "firefox", "builtin"));
        sync(&mut h, &mut m);
        assert!(ops(&h).is_empty());
        call(&mut h, &mut m, "set_app_hidden", json!({"key": "firefox", "hidden": false}));
        let mut got = ops(&h);
        got.sort_by(|a, b| a.1.cmp(&b.1));
        assert_eq!(
            got,
            vec![
                ("set_stream_gain".into(), "1".into(), json!(0.5)),
                ("set_stream_gain".into(), "2".into(), json!(0.5)),
            ]
        );
    }

    #[test]
    fn hide_inactive_keeps_playing_or_customized_rows() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"b":0.5}"#)]);
        let mut a = stream(1, "a", "builtin");
        a.corked = true;
        let mut b = stream(2, "b", "builtin");
        b.corked = true;
        h.fake.add_stream(a);
        h.fake.add_stream(b);
        h.fake.add_stream(stream(3, "c", "builtin"));
        sync(&mut h, &mut m);
        let state = call(&mut h, &mut m, "set_option", json!({"name": "hide_inactive_apps", "value": true}));
        let keys: Vec<&str> = state["apps"].as_array().unwrap().iter().map(|r| r["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["b", "c"]);
        assert_eq!(h.get(ID, MIXER_HIDE_INACTIVE), Some(SettingValue::Bool(true)));
    }

    #[test]
    fn pins_and_moves_are_saved() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        for (i, app) in ["a", "b", "c"].iter().enumerate() {
            h.fake.add_stream(stream(i as u32 + 1, app, "builtin"));
        }
        sync(&mut h, &mut m);
        call(&mut h, &mut m, "set_app_pinned", json!({"key": "c", "pinned": true}));
        let state = call(&mut h, &mut m, "move_app", json!({"key": "b", "delta": -1}));
        let keys: Vec<&str> = state["apps"].as_array().unwrap().iter().map(|r| r["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["c", "b", "a"]);
        assert_eq!(
            h.get(ID, MIXER_ARRANGEMENT),
            Some(SettingValue::Str(r#"{"order":["c","b","a"],"pinned":["c"]}"#.into()))
        );
        let anonymous = Stream { props: Default::default(), ..stream(9, "x", "builtin") };
        h.fake.add_stream(anonymous);
        sync(&mut h, &mut m);
        assert!(block_on(m.invoke(&h.ctx(), "set_app_pinned", json!({"key": "stream:9", "pinned": true}))).is_err());
        assert!(block_on(m.invoke(&h.ctx(), "set_app_volume", json!({"key": "gone", "volume": 1.0}))).is_err());
    }

    #[test]
    fn headphone_guard_lowers_and_restores_the_speakers() {
        let mut hp = sink("hp", "Ubikit Test Headphones");
        hp.props.insert("device.form_factor".into(), "headphone".into());
        let mut spk = sink("spk", "Ubikit Test Speakers");
        spk.level = 0.8;
        let snap = Snapshot { sinks: vec![hp.clone(), spk], default_sink: Some("hp".into()), ..Snapshot::default() };
        let (mut h, mut m) = setup(snap, &[]);
        call(&mut h, &mut m, "set_option", json!({"name": "lower_volume_on_headphones_disconnect", "value": true}));
        h.fake.take_calls();
        h.fake.remove_sink("hp"); // the fake falls back to the first sink: spk
        sync(&mut h, &mut m);
        assert_eq!(ops(&h), vec![("set_level".into(), "spk".into(), json!({"dir": "output", "level": 0.25}))]);
        h.fake.add_sink(hp);
        h.fake.set_default_external(Direction::Output, "hp");
        sync(&mut h, &mut m);
        assert_eq!(ops(&h), vec![("set_level".into(), "spk".into(), json!({"dir": "output", "level": 0.8}))]);
    }

    #[test]
    fn preferred_microphone_is_applied_and_restored_on_stop() {
        let snap = Snapshot {
            sources: vec![source("builtin-mic", "Built-in"), source("usb-mic", "USB Mic")],
            default_source: Some("builtin-mic".into()),
            ..two_outputs()
        };
        let mut h = Harness::new(snap);
        h.set(ID, MIXER_PREFERRED_INPUT, SettingValue::Str("usb-mic".into()));
        let mut m = Mixer::new(h.hub.clone(), h.scheduler(), 1);
        block_on(m.start(&h.ctx())).unwrap();
        assert_eq!(ops(&h).last().unwrap(), &("set_default".into(), "usb-mic".into(), json!("input")));
        h.fake.remove_source("usb-mic");
        let state = call(&mut h, &mut m, "_audio", audio(Change::ALL));
        assert_eq!(state["input"]["preferred_unavailable"], true);
        assert_eq!(state["input"]["selected"], "usb-mic");
        h.fake.add_source(source("usb-mic", "USB Mic"));
        sync(&mut h, &mut m);
        assert_eq!(ops(&h).last().unwrap(), &("set_default".into(), "usb-mic".into(), json!("input")));
        block_on(m.stop());
        assert_eq!(
            ops(&h)[..1],
            [("set_default".into(), "builtin-mic".into(), json!("input"))]
        );
    }

    #[test]
    fn input_level_is_locked_while_the_microphone_is_muted() {
        let snap = Snapshot {
            sources: vec![source("mic", "Mic")],
            default_source: Some("mic".into()),
            ..two_outputs()
        };
        let (mut h, mut m) = setup(snap, &[]);
        h.hub.set_mic_muted(true);
        let err = block_on(m.invoke(&h.ctx(), "set_input_volume", json!({"volume": 0.5}))).unwrap_err();
        assert_eq!(err, InvokeError::Failed("The level cannot change while the microphone is muted".into()));
        assert_eq!(m.state()["input"]["locked"], json!(true));
        h.hub.set_mic_muted(false);
        call(&mut h, &mut m, "set_input_volume", json!({"volume": 0.5}));
    }

    #[test]
    fn a_lost_connection_shows_reconnecting_and_reapplies_on_return() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":0.5}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        h.fake.drop_connection();
        let state = call(&mut h, &mut m, "_audio", audio(Change { connection: true, ..Change::default() }));
        assert_eq!(state["server"], "reconnecting");
        assert_eq!(
            block_on(m.invoke(&h.ctx(), "set_output", json!({"id": "spk"}))),
            Err(InvokeError::Failed("Not connected to the sound server".into()))
        );
        h.fake.set_gain_external(1, 1.0); // the server forgot the gain
        h.fake.restore_connection();
        sync(&mut h, &mut m);
        assert_eq!(ops(&h), vec![("set_stream_gain".into(), "1".into(), json!(0.5))]);
        assert_eq!(m.state()["server"], "connected");
    }

    #[test]
    fn stop_resets_touched_streams_but_shutdown_leaves_them() {
        let (mut h, mut m) = setup(two_outputs(), &[(MIXER_APP_VOLUMES, r#"{"firefox":0.5}"#)]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        sync(&mut h, &mut m);
        h.fake.take_calls();
        block_on(m.shutdown());
        assert_eq!(ops(&h), vec![("disconnect".into(), "".into(), json!(null))]);
        block_on(m.start(&h.ctx())).unwrap();
        sync(&mut h, &mut m);
        h.fake.take_calls();
        block_on(m.stop());
        assert_eq!(
            ops(&h),
            vec![
                ("set_stream_gain".into(), "1".into(), json!(1.0)),
                ("clear_stream_target".into(), "1".into(), json!(null)),
                ("disconnect".into(), "".into(), json!(null)),
            ]
        );
    }

    #[test]
    fn state_has_every_documented_field() {
        let (mut h, mut m) = setup(two_outputs(), &[]);
        h.fake.add_stream(stream(1, "firefox", "builtin"));
        let s = call(&mut h, &mut m, "_audio", audio(Change::ALL));
        for key in ["server", "output", "input", "apps", "app_list", "options"] {
            assert!(s.get(key).is_some(), "{key}");
        }
        assert_eq!(s["output"]["devices"][0], json!({"id": "builtin", "name": "Built-in Audio", "current": true, "headphones": false}));
        assert_eq!(s["output"]["current"], "builtin");
        assert_eq!(s["input"]["volume"], json!(null));
        assert_eq!(
            s["apps"][0],
            json!({"key": "firefox", "persistent": true, "name": "firefox", "icon": null, "volume": 1.0,
                   "muted": false, "playing": true, "pinned": false, "output": "", "output_available": true, "streams": 1})
        );
        assert_eq!(
            s["options"],
            json!({"hide_inactive_apps": false, "lower_volume_on_headphones_disconnect": false,
                   "headphones_disconnect_volume_percent": 25})
        );
        let s = call(&mut h, &mut m, "set_option", json!({"name": "headphones_disconnect_volume_percent", "value": 33}));
        assert_eq!(s["options"]["headphones_disconnect_volume_percent"], 35);
    }

    #[test]
    fn a_failed_connect_is_a_translated_start_error() {
        let mut h = Harness::new(two_outputs());
        h.fake.fail_next("connect", 1);
        let mut m = Mixer::new(h.hub.clone(), h.scheduler(), 1);
        let err = block_on(m.start(&h.ctx())).unwrap_err();
        assert!(err.starts_with("Cannot connect to the sound server: "), "{err}");
        h.commit();
    }
}
```

Run: `cargo test -p ubikitd mixer` → Expected: FAIL (derleme).

- [ ] **Step 3: Mixer'ı uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Volume Mixer (§5.1): per-app gain and output, pins and order, system
//! output and microphone, headphone guard and preferred microphone.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    feature_enabled, get_bool, get_str, get_u32, installed, SettingValue, MIXER_APP_OUTPUTS,
    MIXER_APP_VOLUMES, MIXER_ARRANGEMENT, MIXER_DISCONNECT_PERCENT, MIXER_HIDDEN_APPS,
    MIXER_HIDE_INACTIVE, MIXER_LOWER_ON_DISCONNECT, MIXER_PREFERRED_INPUT, PRIORITY_INPUT_ENABLED,
};
use ubikit_core::sound::apps::{group_rows, visible_when_hiding_inactive, AppRow};
use ubikit_core::sound::arrangement::Arrangement;
use ubikit_core::sound::headphones::{looks_like_headphones, HeadphoneGuard, OutputView};
use ubikit_core::sound::input::{resolve_input, restorable_input, InputDecision, InputRestore};
use ubikit_core::sound::percent::{clamp_gain, clamp_level, is_unity, round_gain, UNITY_EPSILON};
use ubikit_core::sound::prefs::{
    app_volumes_to_json, map_to_json, parse_app_volumes, parse_hidden_apps, parse_id_map,
};
use ubikit_core::sound::{sorted_outputs, AppKey};

use super::args::{bool_arg, f64_arg, i64_arg, invalid, not_connected, str_arg, token_arg};
use super::timer::Scheduler;
use crate::audio::hub::AudioHub;
use crate::audio::{AudioError, Change, Device, DeviceId, Direction, Snapshot, StreamId};
use crate::i18n::fill;

pub const ID: &str = "mixer";
const PERSIST_DELAY: Duration = Duration::from_millis(500);
const SILENT: f64 = 0.001;

fn schema() -> String {
    schema_id(ID)
}

fn switch_error(e: &AudioError) -> String {
    fill(&gettext("Could not switch: {}"), &[&e.user_text()])
}

fn unknown_app() -> InvokeError {
    InvokeError::InvalidArgs(gettext("This app is no longer in the list"))
}

fn fixed_app() -> InvokeError {
    InvokeError::InvalidArgs(gettext("This app cannot be customized"))
}

pub struct Mixer<S: Scheduler> {
    hub: Rc<AudioHub>,
    scheduler: S,
    own_pid: u32,
    volumes: BTreeMap<AppKey, f64>,
    routes: BTreeMap<AppKey, DeviceId>,
    hidden: BTreeMap<AppKey, String>,
    arrangement: Arrangement,
    preferred_input: String,
    hide_inactive: bool,
    lower_on_disconnect: bool,
    disconnect_percent: u32,
    priority_active: bool,
    /// Gains of `stream:<id>` rows: this session only.
    session_volumes: BTreeMap<AppKey, f64>,
    /// Last gain Ubikit wrote to, or first saw on, each stream.
    applied: BTreeMap<StreamId, f64>,
    /// Written by Ubikit and not yet seen back from the server.
    unconfirmed: BTreeSet<StreamId>,
    touched: BTreeSet<StreamId>,
    seen: BTreeSet<StreamId>,
    last_audible: BTreeMap<AppKey, f64>,
    guard: HeadphoneGuard,
    prev_view: Option<(Option<DeviceId>, Vec<Device>)>,
    known_sinks: BTreeSet<DeviceId>,
    input_restore: Option<InputRestore>,
    output_error: Option<String>,
    input_error: Option<String>,
    last_seen: BTreeMap<&'static str, String>,
    persist_token: u64,
    persist_pending: bool,
}

impl<S: Scheduler> Mixer<S> {
    pub fn new(hub: Rc<AudioHub>, scheduler: S, own_pid: u32) -> Self {
        Mixer {
            hub,
            scheduler,
            own_pid,
            volumes: BTreeMap::new(),
            routes: BTreeMap::new(),
            hidden: BTreeMap::new(),
            arrangement: Arrangement::default(),
            preferred_input: String::new(),
            hide_inactive: false,
            lower_on_disconnect: false,
            disconnect_percent: 25,
            priority_active: false,
            session_volumes: BTreeMap::new(),
            applied: BTreeMap::new(),
            unconfirmed: BTreeSet::new(),
            touched: BTreeSet::new(),
            seen: BTreeSet::new(),
            last_audible: BTreeMap::new(),
            guard: HeadphoneGuard::default(),
            prev_view: None,
            known_sinks: BTreeSet::new(),
            input_restore: None,
            output_error: None,
            input_error: None,
            last_seen: BTreeMap::new(),
            persist_token: 0,
            persist_pending: false,
        }
    }

    // ---- settings ---------------------------------------------------------

    fn raw(ctx: &FeatureCtx<'_>, key: &str) -> String {
        get_str(ctx.settings, &schema(), key).unwrap_or_default()
    }

    fn read_options(&mut self, ctx: &FeatureCtx<'_>) {
        let s = ctx.settings;
        self.hide_inactive = get_bool(s, &schema(), MIXER_HIDE_INACTIVE).unwrap_or(false);
        self.lower_on_disconnect = get_bool(s, &schema(), MIXER_LOWER_ON_DISCONNECT).unwrap_or(false);
        self.disconnect_percent = get_u32(s, &schema(), MIXER_DISCONNECT_PERCENT).unwrap_or(25).clamp(10, 100);
        self.priority_active = installed(s).iter().any(|i| i == "audio_priority")
            && feature_enabled(s, "audio_priority")
            && get_bool(s, &schema_id("audio_priority"), PRIORITY_INPUT_ENABLED).unwrap_or(true);
    }

    /// Adopts one stored key; returns whether it differed from what we last saw.
    fn adopt(&mut self, ctx: &FeatureCtx<'_>, key: &'static str) -> bool {
        let raw = Self::raw(ctx, key);
        if self.last_seen.get(key) == Some(&raw) {
            return false;
        }
        let warn = |what: &str| tracing::warn!("mixer/{what} is not valid JSON; treating it as empty");
        match key {
            MIXER_APP_VOLUMES => {
                self.volumes = parse_app_volumes(&raw).unwrap_or_else(|| {
                    warn(key);
                    BTreeMap::new()
                })
            }
            MIXER_APP_OUTPUTS => {
                self.routes = parse_id_map(&raw).unwrap_or_else(|| {
                    warn(key);
                    BTreeMap::new()
                })
            }
            MIXER_HIDDEN_APPS => {
                self.hidden = parse_hidden_apps(&raw).unwrap_or_else(|| {
                    warn(key);
                    BTreeMap::new()
                })
            }
            MIXER_ARRANGEMENT => {
                self.arrangement = Arrangement::parse(&raw).unwrap_or_else(|| {
                    warn(key);
                    Arrangement::default()
                })
            }
            MIXER_PREFERRED_INPUT => self.preferred_input = raw.trim().to_string(),
            _ => {}
        }
        self.last_seen.insert(key, raw);
        true
    }

    fn save(&mut self, ctx: &FeatureCtx<'_>, key: &'static str, raw: String) {
        ctx.set(&schema(), key, SettingValue::Str(raw.clone()));
        self.last_seen.insert(key, raw);
    }

    fn save_routes(&mut self, ctx: &FeatureCtx<'_>) {
        let raw = map_to_json(&self.routes);
        self.save(ctx, MIXER_APP_OUTPUTS, raw);
    }

    fn save_hidden(&mut self, ctx: &FeatureCtx<'_>) {
        let raw = map_to_json(&self.hidden);
        self.save(ctx, MIXER_HIDDEN_APPS, raw);
    }

    fn save_arrangement(&mut self, ctx: &FeatureCtx<'_>) {
        let raw = self.arrangement.to_json();
        self.save(ctx, MIXER_ARRANGEMENT, raw);
    }

    fn schedule_persist(&mut self) {
        self.persist_token += 1;
        self.persist_pending = true;
        self.scheduler.schedule(PERSIST_DELAY, "_persist", self.persist_token);
    }

    fn persist_volumes(&mut self, ctx: &FeatureCtx<'_>) {
        self.persist_pending = false;
        let raw = app_volumes_to_json(&self.volumes);
        self.save(ctx, MIXER_APP_VOLUMES, raw);
    }

    // ---- rows -------------------------------------------------------------

    fn rows(&self, snap: &Snapshot) -> Vec<AppRow> {
        group_rows(&snap.streams, self.own_pid)
    }

    fn saved_gain(&self, row: &AppRow) -> Option<f64> {
        if row.persistent {
            self.volumes.get(&row.key).copied()
        } else {
            self.session_volumes.get(&row.key).copied()
        }
    }

    fn row_volume(&self, row: &AppRow) -> f64 {
        self.saved_gain(row).unwrap_or(row.max_gain)
    }

    fn row_muted(&self, row: &AppRow) -> bool {
        row.any_muted || self.row_volume(row) <= SILENT
    }

    /// Rows shown in the panel, in display order.
    fn visible_rows(&self, snap: &Snapshot) -> Vec<AppRow> {
        let rows: Vec<AppRow> = self
            .rows(snap)
            .into_iter()
            .filter(|r| !self.hidden.contains_key(&r.key))
            .filter(|r| {
                !self.hide_inactive
                    || visible_when_hiding_inactive(r.playing, self.row_volume(r), self.routes.contains_key(&r.key))
            })
            .collect();
        let named: Vec<(AppKey, String)> = rows.iter().map(|r| (r.key.clone(), r.label().to_string())).collect();
        let order = self.arrangement.ordered(&named);
        let mut by_key: BTreeMap<AppKey, AppRow> = rows.into_iter().map(|r| (r.key.clone(), r)).collect();
        order.into_iter().filter_map(|k| by_key.remove(&k)).collect()
    }

    fn visible_names(&self, snap: &Snapshot) -> Vec<(AppKey, String)> {
        self.visible_rows(snap).into_iter().map(|r| (r.key.clone(), r.label().to_string())).collect()
    }

    fn row(&self, snap: &Snapshot, key: &str) -> Option<AppRow> {
        self.rows(snap).into_iter().find(|r| r.key == key)
    }

    // ---- stream writes ----------------------------------------------------

    async fn write_gain(&mut self, snap: &Snapshot, id: StreamId, gain: f64) {
        match self.hub.backend().set_stream_gain(id, gain).await {
            Ok(()) => {
                self.applied.insert(id, gain);
                self.unconfirmed.insert(id);
            }
            Err(e) => Self::warn_unless_gone(snap, id, "set the volume of", &e),
        }
    }

    async fn release_stream(&mut self, snap: &Snapshot, id: StreamId) {
        self.write_gain(snap, id, 1.0).await;
        if let Err(e) = self.hub.backend().clear_stream_target(id).await {
            Self::warn_unless_gone(snap, id, "release", &e);
        }
    }

    async fn move_to(&self, snap: &Snapshot, id: StreamId, sink: &str) {
        if let Err(e) = self.hub.backend().move_stream(id, sink).await {
            Self::warn_unless_gone(snap, id, "move", &e);
        }
    }

    /// A stream that closed meanwhile is not an error (§12).
    fn warn_unless_gone(snap: &Snapshot, id: StreamId, what: &str, e: &AudioError) {
        let gone = matches!(e, AudioError::NoSuchEntity(_)) || !snap.streams.iter().any(|s| s.id == id);
        if !gone {
            tracing::warn!("cannot {what} stream {id}: {e}");
        }
    }

    /// Sets a row's gain everywhere: memory, the saved map, every stream.
    async fn set_row_gain(&mut self, snap: &Snapshot, row: &AppRow, gain: f64) {
        let gain = round_gain(gain);
        let unity = is_unity(gain);
        let map = if row.persistent { &mut self.volumes } else { &mut self.session_volumes };
        if unity {
            map.remove(&row.key);
        } else {
            map.insert(row.key.clone(), gain);
        }
        if row.persistent {
            self.schedule_persist();
        }
        if self.hidden.contains_key(&row.key) {
            return;
        }
        let value = if unity { 1.0 } else { gain };
        for id in &row.streams {
            self.write_gain(snap, *id, value).await;
            self.touched.insert(*id);
            let muted = snap.streams.iter().any(|s| s.id == *id && s.muted);
            if muted && value > SILENT {
                let _ = self.hub.backend().set_stream_mute(*id, false).await;
            }
        }
    }

    // ---- reacting to the server -------------------------------------------

    async fn on_audio(&mut self, change: Change) {
        if change.connection {
            if self.hub.server() == "reconnecting" {
                return;
            }
            // Back after a reconnect: every stream is new again (§12).
            self.seen.clear();
            self.applied.clear();
            self.unconfirmed.clear();
            self.touched.clear();
        }
        let snap = self.hub.snapshot();
        self.apply_new_streams(&snap).await;
        self.adopt_outside_gains(&snap).await;
        self.return_routed_streams(&snap).await;
        self.guard_headphones(&snap).await;
        self.apply_preferred_input(&snap).await;
        let live: BTreeSet<StreamId> = snap.streams.iter().map(|s| s.id).collect();
        self.seen.retain(|id| live.contains(id));
        self.applied.retain(|id, _| live.contains(id));
        self.unconfirmed.retain(|id| live.contains(id));
        self.touched.retain(|id| live.contains(id));
    }

    async fn apply_new_streams(&mut self, snap: &Snapshot) {
        for row in self.rows(snap) {
            let hidden = self.hidden.contains_key(&row.key);
            let gain = if hidden { None } else { self.saved_gain(&row) };
            let target = if hidden || !row.persistent {
                None
            } else {
                self.routes.get(&row.key).filter(|s| snap.sink(s).is_some()).cloned()
            };
            let new: Vec<StreamId> = row.streams.iter().copied().filter(|id| !self.seen.contains(id)).collect();
            for id in new {
                self.seen.insert(id);
                let observed = snap.streams.iter().find(|s| s.id == id).map_or(1.0, |s| s.gain);
                self.applied.insert(id, observed);
                if let Some(g) = gain {
                    self.write_gain(snap, id, g).await;
                    self.touched.insert(id);
                }
                if let Some(sink) = &target {
                    self.move_to(snap, id, sink).await;
                    self.touched.insert(id);
                }
            }
        }
        // Unlisted streams (event sounds, our own…) are remembered and never touched.
        for s in &snap.streams {
            self.seen.insert(s.id);
        }
    }

    async fn adopt_outside_gains(&mut self, snap: &Snapshot) {
        let rows = self.rows(snap);
        for s in &snap.streams {
            let Some(applied) = self.applied.get(&s.id).copied() else { continue };
            let close = (s.gain - applied).abs() <= UNITY_EPSILON;
            if self.unconfirmed.contains(&s.id) {
                if close {
                    self.unconfirmed.remove(&s.id);
                }
                continue;
            }
            if close {
                continue;
            }
            self.applied.insert(s.id, s.gain);
            let Some(row) = rows.iter().find(|r| r.streams.contains(&s.id)) else { continue };
            if !row.persistent || self.hidden.contains_key(&row.key) {
                continue;
            }
            let gain = round_gain(s.gain);
            if is_unity(gain) {
                self.volumes.remove(&row.key);
            } else {
                self.volumes.insert(row.key.clone(), gain);
            }
            self.schedule_persist();
            for sibling in row.streams.iter().copied().filter(|id| *id != s.id) {
                self.write_gain(snap, sibling, gain).await;
            }
        }
    }

    async fn return_routed_streams(&mut self, snap: &Snapshot) {
        let now: BTreeSet<DeviceId> = snap.sinks.iter().map(|d| d.id.clone()).collect();
        let returned: Vec<DeviceId> = now.difference(&self.known_sinks).cloned().collect();
        self.known_sinks = now;
        for sink in returned {
            for row in self.rows(snap) {
                if self.hidden.contains_key(&row.key) || self.routes.get(&row.key) != Some(&sink) {
                    continue;
                }
                for id in &row.streams {
                    let on = snap.streams.iter().find(|s| s.id == *id).and_then(|s| s.sink.clone());
                    if on.as_deref() != Some(sink.as_str()) {
                        self.move_to(snap, *id, &sink).await;
                    }
                }
            }
        }
    }

    async fn guard_headphones(&mut self, snap: &Snapshot) {
        let now_default = snap.default_sink.clone();
        if !now_default.as_deref().is_some_and(|d| snap.sink(d).is_some()) {
            return; // keep the last view whose default existed
        }
        if let Some((prev_default, prev_sinks)) = &self.prev_view {
            let prev = OutputView { default: prev_default.as_deref(), sinks: prev_sinks };
            let now = OutputView { default: now_default.as_deref(), sinks: &snap.sinks };
            if let Some((id, level)) = self.guard.step(self.lower_on_disconnect, self.disconnect_percent, &prev, &now) {
                if let Err(e) = self.hub.backend().set_level(Direction::Output, &id, level).await {
                    tracing::warn!("cannot set the level of {id}: {e}");
                }
            }
        }
        self.prev_view = Some((now_default, snap.sinks.clone()));
    }

    async fn apply_preferred_input(&mut self, snap: &Snapshot) {
        let decision = resolve_input(&self.preferred_input, self.priority_active, &snap.sources, snap.default_source.as_deref());
        let InputDecision::SetDefault(id) = decision else { return };
        match self.hub.backend().set_default(Direction::Input, &id).await {
            Ok(()) => {
                self.input_error = None;
                match &mut self.input_restore {
                    Some(r) => r.applied = id,
                    None => self.input_restore = Some(InputRestore { original: snap.default_source.clone(), applied: id }),
                }
            }
            Err(e) => self.input_error = Some(switch_error(&e)),
        }
    }

    async fn restore_device_state(&mut self) {
        let snap = self.hub.snapshot();
        if let Some((id, level)) = self.guard.take_restore(&snap.sinks) {
            let _ = self.hub.backend().set_level(Direction::Output, &id, level).await;
        }
        if let Some(r) = self.input_restore.take() {
            if let Some(original) = restorable_input(&r, snap.default_source.as_deref(), &snap.sources) {
                let _ = self.hub.backend().set_default(Direction::Input, &original).await;
            }
        }
    }

    fn reset_runtime(&mut self) {
        self.session_volumes.clear();
        self.applied.clear();
        self.unconfirmed.clear();
        self.touched.clear();
        self.seen.clear();
        self.last_audible.clear();
        self.guard = HeadphoneGuard::default();
        self.prev_view = None;
        self.known_sinks.clear();
        self.input_restore = None;
        self.output_error = None;
        self.input_error = None;
        self.last_seen.clear();
        self.persist_pending = false;
    }

    // ---- actions ------------------------------------------------------------

    async fn action(&mut self, ctx: &FeatureCtx<'_>, action: &str, args: &Value) -> Result<(), InvokeError> {
        let snap = self.hub.snapshot();
        match action {
            "set_output" => {
                let id = str_arg(args, "id")?;
                if snap.sink(id).is_none() {
                    return Err(InvokeError::InvalidArgs(gettext("This output is no longer available")));
                }
                match self.hub.backend().set_default(Direction::Output, id).await {
                    Ok(()) => {
                        self.output_error = None;
                        let routed: Vec<AppKey> = std::mem::take(&mut self.routes).into_keys().collect();
                        self.save_routes(ctx);
                        for row in self.rows(&snap).into_iter().filter(|r| routed.contains(&r.key)) {
                            for id in &row.streams {
                                if let Err(e) = self.hub.backend().clear_stream_target(*id).await {
                                    Self::warn_unless_gone(&snap, *id, "release", &e);
                                }
                            }
                        }
                    }
                    Err(e) => self.output_error = Some(switch_error(&e)),
                }
            }
            "set_output_volume" => {
                let level = clamp_level(f64_arg(args, "volume")?).ok_or_else(|| invalid("volume"))?;
                let Some(dev) = snap.default_sink.as_deref().and_then(|d| snap.sink(d)) else {
                    return Err(InvokeError::Failed(gettext("Output unavailable")));
                };
                let backend = self.hub.backend();
                backend.set_level(Direction::Output, &dev.id, level).await.map_err(|e| InvokeError::Failed(e.user_text()))?;
                if level > 0.0 && dev.muted {
                    let _ = backend.set_mute(Direction::Output, &dev.id, false).await;
                }
            }
            "set_input" => {
                let id = str_arg(args, "id")?.trim().to_string();
                if !id.is_empty() && snap.source(&id).is_none() && id != self.preferred_input {
                    return Err(InvokeError::InvalidArgs(gettext("This microphone is no longer available")));
                }
                if self.priority_active {
                    if !id.is_empty() {
                        self.input_restore = None;
                        match self.hub.backend().set_default(Direction::Input, &id).await {
                            Ok(()) => self.input_error = None,
                            Err(e) => self.input_error = Some(switch_error(&e)),
                        }
                    }
                } else {
                    if id.is_empty() {
                        self.input_restore = None;
                    }
                    self.preferred_input = id.clone();
                    self.save(ctx, MIXER_PREFERRED_INPUT, id);
                    self.apply_preferred_input(&snap).await;
                }
            }
            "set_input_volume" => {
                if self.hub.mic_muted() {
                    return Err(InvokeError::Failed(gettext("The level cannot change while the microphone is muted")));
                }
                let level = clamp_level(f64_arg(args, "volume")?).ok_or_else(|| invalid("volume"))?;
                let Some(id) = snap.default_source.clone().filter(|d| snap.source(d).is_some()) else {
                    return Err(InvokeError::Failed(gettext("Microphone unavailable")));
                };
                self.hub
                    .backend()
                    .set_level(Direction::Input, &id, level)
                    .await
                    .map_err(|e| InvokeError::Failed(e.user_text()))?;
            }
            "set_app_volume" | "reset_app_volume" | "toggle_app_mute" => {
                let key = str_arg(args, "key")?;
                let row = self.row(&snap, key).ok_or_else(unknown_app)?;
                match action {
                    "set_app_volume" => {
                        let gain = clamp_gain(f64_arg(args, "volume")?).ok_or_else(|| invalid("volume"))?;
                        self.set_row_gain(&snap, &row, gain).await;
                    }
                    "reset_app_volume" => self.set_row_gain(&snap, &row, 1.0).await,
                    _ => {
                        let volume = self.row_volume(&row);
                        if self.row_muted(&row) {
                            for s in snap.streams.iter().filter(|s| row.streams.contains(&s.id) && s.muted) {
                                let _ = self.hub.backend().set_stream_mute(s.id, false).await;
                            }
                            if volume <= SILENT {
                                let back = self.last_audible.get(&row.key).copied().unwrap_or(1.0);
                                self.set_row_gain(&snap, &row, back).await;
                            }
                        } else {
                            self.last_audible.insert(row.key.clone(), volume);
                            self.set_row_gain(&snap, &row, 0.0).await;
                        }
                    }
                }
            }
            "set_app_output" => {
                let key = str_arg(args, "key")?.to_string();
                let id = str_arg(args, "id")?.trim().to_string();
                let row = self.row(&snap, &key).ok_or_else(unknown_app)?;
                if !row.persistent {
                    return Err(fixed_app());
                }
                if id.is_empty() {
                    self.routes.remove(&key);
                    self.save_routes(ctx);
                    for sid in &row.streams {
                        if let Err(e) = self.hub.backend().clear_stream_target(*sid).await {
                            Self::warn_unless_gone(&snap, *sid, "release", &e);
                        }
                    }
                } else {
                    let present = snap.sink(&id).is_some();
                    if !present && self.routes.get(&key) != Some(&id) {
                        return Err(InvokeError::InvalidArgs(gettext("This output is no longer available")));
                    }
                    self.routes.insert(key.clone(), id.clone());
                    self.save_routes(ctx);
                    if present && !self.hidden.contains_key(&key) {
                        for sid in &row.streams {
                            self.move_to(&snap, *sid, &id).await;
                            self.touched.insert(*sid);
                        }
                    }
                }
            }
            "set_app_pinned" | "move_app" | "place_app" => {
                let key = str_arg(args, "key")?;
                if key.starts_with("stream:") {
                    return Err(fixed_app());
                }
                let visible = self.visible_names(&snap);
                if !visible.iter().any(|(k, _)| k == key) {
                    return Err(unknown_app());
                }
                let changed = match action {
                    "set_app_pinned" => self.arrangement.set_pinned(key, bool_arg(args, "pinned")?),
                    "move_app" => {
                        let delta = i64_arg(args, "delta")?.signum() as i32;
                        self.arrangement.move_by(key, delta, &visible)
                    }
                    _ => {
                        let target = str_arg(args, "target")?;
                        let after = bool_arg(args, "after")?;
                        self.arrangement.place(key, target, after, &visible)
                    }
                };
                if changed {
                    self.save_arrangement(ctx);
                }
            }
            "set_app_hidden" => {
                let key = str_arg(args, "key")?.to_string();
                let hide = bool_arg(args, "hidden")?;
                if key.starts_with("stream:") {
                    return Err(fixed_app());
                }
                let row = self.row(&snap, &key);
                if row.is_none() && !self.hidden.contains_key(&key) {
                    return Err(unknown_app());
                }
                if hide {
                    let name = row.as_ref().map_or_else(|| key.clone(), |r| r.label().to_string());
                    self.hidden.insert(key.clone(), name);
                    self.save_hidden(ctx);
                    if let Some(row) = &row {
                        for id in &row.streams {
                            self.release_stream(&snap, *id).await;
                            self.touched.remove(id);
                        }
                    }
                } else if self.hidden.remove(&key).is_some() {
                    self.save_hidden(ctx);
                    if let Some(row) = &row {
                        for id in &row.streams {
                            self.seen.remove(id);
                        }
                    }
                    self.apply_new_streams(&snap).await;
                }
            }
            "set_option" => {
                let name = str_arg(args, "name")?;
                match name {
                    "hide_inactive_apps" => {
                        self.hide_inactive = bool_arg(args, "value")?;
                        ctx.set(&schema(), MIXER_HIDE_INACTIVE, SettingValue::Bool(self.hide_inactive));
                    }
                    "lower_volume_on_headphones_disconnect" => {
                        self.lower_on_disconnect = bool_arg(args, "value")?;
                        ctx.set(&schema(), MIXER_LOWER_ON_DISCONNECT, SettingValue::Bool(self.lower_on_disconnect));
                    }
                    "headphones_disconnect_volume_percent" => {
                        let raw = args.get("value").and_then(Value::as_u64).ok_or_else(|| invalid("value"))?;
                        let percent = raw.clamp(10, 100) as u32;
                        self.disconnect_percent = ((percent + 2) / 5 * 5).clamp(10, 100);
                        ctx.set(&schema(), MIXER_DISCONNECT_PERCENT, SettingValue::U32(self.disconnect_percent));
                    }
                    _ => return Err(invalid("name")),
                }
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(())
    }

    async fn on_settings(&mut self, ctx: &FeatureCtx<'_>) {
        let was_priority = self.priority_active;
        self.read_options(ctx);
        let old_volumes = self.volumes.clone();
        let old_routes = self.routes.clone();
        let old_hidden = self.hidden.clone();
        let volumes_changed = self.adopt(ctx, MIXER_APP_VOLUMES);
        let routes_changed = self.adopt(ctx, MIXER_APP_OUTPUTS);
        let hidden_changed = self.adopt(ctx, MIXER_HIDDEN_APPS);
        self.adopt(ctx, MIXER_ARRANGEMENT);
        let input_changed = self.adopt(ctx, MIXER_PREFERRED_INPUT);
        let snap = self.hub.snapshot();
        if volumes_changed {
            self.persist_token += 1; // an outside write wins over our pending one
            self.persist_pending = false;
            let rows: Vec<AppRow> =
                self.rows(&snap).into_iter().filter(|r| r.persistent && !self.hidden.contains_key(&r.key)).collect();
            for row in rows {
                let new = self.volumes.get(&row.key).copied();
                if new != old_volumes.get(&row.key).copied() {
                    for id in &row.streams {
                        self.write_gain(&snap, *id, new.unwrap_or(1.0)).await;
                        self.touched.insert(*id);
                    }
                }
            }
        }
        if routes_changed {
            let rows: Vec<AppRow> =
                self.rows(&snap).into_iter().filter(|r| r.persistent && !self.hidden.contains_key(&r.key)).collect();
            for row in rows {
                let new = self.routes.get(&row.key).cloned();
                if new == old_routes.get(&row.key).cloned() {
                    continue;
                }
                for id in &row.streams {
                    match &new {
                        Some(sink) if snap.sink(sink).is_some() => self.move_to(&snap, *id, sink).await,
                        Some(_) => {}
                        None => {
                            if let Err(e) = self.hub.backend().clear_stream_target(*id).await {
                                Self::warn_unless_gone(&snap, *id, "release", &e);
                            }
                        }
                    }
                }
            }
        }
        if hidden_changed {
            for row in self.rows(&snap) {
                let now = self.hidden.contains_key(&row.key);
                if now && !old_hidden.contains_key(&row.key) {
                    for id in &row.streams {
                        self.release_stream(&snap, *id).await;
                    }
                } else if !now && old_hidden.contains_key(&row.key) {
                    for id in &row.streams {
                        self.seen.remove(id);
                    }
                }
            }
            self.apply_new_streams(&snap).await;
        }
        if input_changed || was_priority != self.priority_active {
            self.apply_preferred_input(&snap).await;
        }
    }

    fn device_json(d: &Device, current: Option<&str>, with_headphones: bool) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(d.id));
        m.insert("name".into(), json!(d.name()));
        m.insert("current".into(), json!(Some(d.id.as_str()) == current));
        if with_headphones {
            m.insert("headphones".into(), json!(looks_like_headphones(d)));
        }
        Value::Object(m)
    }
}

#[async_trait(?Send)]
impl<S: Scheduler> Feature for Mixer<S> {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.reset_runtime();
        self.hub
            .acquire(ID)
            .await
            .map_err(|e| fill(&gettext("Cannot connect to the sound server: {}"), &[&e.user_text()]))?;
        self.read_options(ctx);
        for key in [MIXER_APP_VOLUMES, MIXER_APP_OUTPUTS, MIXER_HIDDEN_APPS, MIXER_ARRANGEMENT, MIXER_PREFERRED_INPUT] {
            self.adopt(ctx, key);
        }
        self.known_sinks = self.hub.snapshot().sinks.iter().map(|d| d.id.clone()).collect();
        self.on_audio(Change::ALL).await;
        Ok(())
    }

    async fn stop(&mut self) {
        self.restore_device_state().await;
        let snap = self.hub.snapshot();
        for id in std::mem::take(&mut self.touched) {
            if snap.streams.iter().any(|s| s.id == id) {
                self.release_stream(&snap, id).await;
            }
        }
        self.hub.release(ID);
    }

    async fn shutdown(&mut self) {
        self.restore_device_state().await;
        self.hub.release(ID);
    }

    async fn invoke(&mut self, ctx: &FeatureCtx<'_>, action: &str, args: Value) -> Result<Value, InvokeError> {
        match action {
            "_audio" => self.on_audio(Change::from_args(&args)).await,
            "_persist" => {
                if self.persist_pending && token_arg(&args) == Some(self.persist_token) {
                    self.persist_volumes(ctx);
                }
            }
            _ if self.hub.server() == "reconnecting" => return Err(not_connected()),
            _ => self.action(ctx, action, &args).await?,
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.on_settings(ctx).await;
    }

    fn state(&self) -> Map<String, Value> {
        let snap = self.hub.snapshot();
        let out_current = snap.default_sink.as_deref().and_then(|d| snap.sink(d));
        let in_current = snap.default_source.as_deref().and_then(|d| snap.source(d));
        let outputs: Vec<Value> = sorted_outputs(&snap.sinks, snap.default_sink.as_deref())
            .iter()
            .map(|d| Self::device_json(d, snap.default_sink.as_deref(), true))
            .collect();
        let inputs: Vec<Value> = sorted_outputs(&snap.sources, snap.default_source.as_deref())
            .iter()
            .map(|d| Self::device_json(d, snap.default_source.as_deref(), false))
            .collect();
        let unavailable = !self.priority_active
            && resolve_input(&self.preferred_input, false, &snap.sources, snap.default_source.as_deref())
                == InputDecision::Unavailable;
        let selected = if self.priority_active {
            snap.default_source.clone().unwrap_or_default()
        } else {
            self.preferred_input.clone()
        };
        let apps: Vec<Value> = self
            .visible_rows(&snap)
            .iter()
            .map(|r| {
                let route = self.routes.get(&r.key).filter(|_| r.persistent);
                json!({
                    "key": r.key,
                    "persistent": r.persistent,
                    "name": r.name.clone().unwrap_or_else(|| gettext("Unknown app")),
                    "icon": r.icon,
                    "volume": self.row_volume(r),
                    "muted": self.row_muted(r),
                    "playing": r.playing,
                    "pinned": self.arrangement.is_pinned(&r.key),
                    "output": route.cloned().unwrap_or_default(),
                    "output_available": route.is_none_or(|s| snap.sink(s).is_some()),
                    "streams": r.streams.len(),
                })
            })
            .collect();
        let mut list: Vec<(String, AppKey, bool)> = self
            .rows(&snap)
            .into_iter()
            .filter(|r| r.persistent && !self.hidden.contains_key(&r.key))
            .map(|r| (r.label().to_string(), r.key.clone(), false))
            .collect();
        list.extend(self.hidden.iter().map(|(k, n)| (n.clone(), k.clone(), true)));
        list.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then_with(|| a.1.cmp(&b.1)));
        let app_list: Vec<Value> = list
            .into_iter()
            .map(|(name, key, hidden)| json!({"key": key, "name": name, "hidden": hidden}))
            .collect();

        let mut m = Map::new();
        m.insert("server".into(), json!(self.hub.server()));
        m.insert(
            "output".into(),
            json!({
                "devices": outputs,
                "current": out_current.map(|d| d.id.clone()),
                "volume": out_current.map(|d| d.level.min(1.0)),
                "muted": out_current.is_some_and(|d| d.muted),
                "error": self.output_error,
            }),
        );
        m.insert(
            "input".into(),
            json!({
                "devices": inputs,
                "selected": selected,
                "preferred_unavailable": unavailable,
                "priority_active": self.priority_active,
                "volume": in_current.map(|d| d.level.min(1.0)),
                "muted": in_current.is_some_and(|d| d.muted),
                "locked": self.hub.mic_muted(),
                "error": self.input_error,
            }),
        );
        m.insert("apps".into(), Value::Array(apps));
        m.insert("app_list".into(), Value::Array(app_list));
        m.insert(
            "options".into(),
            json!({
                "hide_inactive_apps": self.hide_inactive,
                "lower_volume_on_headphones_disconnect": self.lower_on_disconnect,
                "headphones_disconnect_volume_percent": self.disconnect_percent,
            }),
        );
        m
    }
}
```

Notlar:
- Kullanılmayan bir import kalırsa kaldır (clippy `-D warnings`); döngü içinde `self`'i değiştiren yerlerde yineleyiciyi önce `Vec`'e topla (ödünç denetleyicisi).
- Testlerdeki `set_app_volume` beklentileri `round_gain` (3 ondalık) ile uyumludur.
- `headphones_disconnect_volume_percent` `33` → `(33+2)/5*5 = 35` (en yakın 5'in katı, eşitlikte yukarı).

Run: `cargo test -p ubikitd mixer` → Expected: PASS. Bir test başarısızsa davranış tanımını (yukarıdaki özet + spec §5.1) esas al, testi değil kodu düzelt; test spec'le çelişiyorsa testi düzelt ve commit mesajında belirt.

- [ ] **Step 4: Çeviriler, denetim, commit**

POTFILES'a iki dosyayı ekle; `make check-po`; çevir: "Missing or invalid argument: {}" → "Eksik veya geçersiz argüman: {}", "Could not switch: {}" → "Geçilemedi: {}", "This app is no longer in the list" → "Bu uygulama artık listede değil", "This app cannot be customized" → "Bu uygulama özelleştirilemez", "This output is no longer available" → "Bu çıkış artık kullanılamıyor", "This microphone is no longer available" → "Bu mikrofon artık kullanılamıyor", "Output unavailable" → "Çıkış kullanılamıyor", "Microphone unavailable" → "Mikrofon kullanılamıyor", "The level cannot change while the microphone is muted" → "Mikrofon sessizdeyken seviye değiştirilemez", "Unknown app" → "Bilinmeyen uygulama", "Cannot connect to the sound server: {}" → "Ses sunucusuna bağlanılamadı: {}".

Run: `make check` → Expected: PASS.

```bash
git add crates/ubikitd po
git commit -m "feat(daemon): add the Volume Mixer feature

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 9: `sound_output_switcher` ve `audio_priority` özellikleri (servis)

Spec §4.2, §4.3, §5.2, §5.3, §8.2, §8.3, §13.2 (öncelik 250 ms + 2 s).

**Files:**
- Create: `crates/ubikitd/src/features/output_switcher.rs`, `crates/ubikitd/src/features/audio_priority.rs`
- Modify: `crates/ubikitd/src/features/mod.rs` (`#[allow(dead_code)] pub mod output_switcher;`, `#[allow(dead_code)] pub mod audio_priority;`)
- Modify: `po/POTFILES` (+ iki dosya), `po/tr.po`

**Interfaces:**
- Consumes: `AudioHub`, `Scheduler`, `features::args::*`, `Harness` (Görev 6, 8); `sound::{switcher, priority, sorted_outputs, prefs::clean_id_list, headphones::looks_like_headphones}`; ayar sabitleri (Görev 2).
- Produces:
  - `output_switcher::{ID = "sound_output_switcher", OutputSwitcher::new(hub: Rc<AudioHub>)}`. Eylemler: `cycle` (dönüşe `outcome: {"switched": b, "device": {"id","name","headphones"} | null, "failed": b}` eklenir), `set_shortcut_enabled {enabled}`, `set_selected {id, selected}`, `shortcut_status {ok}`; iç: `_audio`. Durum: `server, shortcut_enabled, shortcut, shortcut_error, devices[{id,name,current,selected,headphones}], error`.
  - `audio_priority::{ID = "audio_priority", AudioPriority<S: Scheduler>::new(hub, scheduler)}`. Eylemler: `set_enabled {kind: "output"|"input", enabled}`, `move {kind, id, index}`; iç: `_audio`, `_enforce {token}` (250 ms), `_place {token}` (2 s). Durum: `server, output{enabled, devices[{id,name,rank,available,current}]}, input{…}`.
- Ortak çeviri metinleri: "Select at least one available output." (değiştirici hatası), "The system rejected this shortcut. Choose another one." (`shortcut_error`; Görev 10 aynı msgid'i kullanır), "Could not switch: {}" (Görev 8'de var).

- [ ] **Step 1: Çıkış değiştirici testleri (önce başarısız)**

`output_switcher.rs` sonuna:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Change, Snapshot};
    use crate::features::test_support::{audio, sink, Harness};
    use futures_executor::block_on;
    use serde_json::json;
    use ubikit_core::settings::{SettingValue, MIXER_APP_OUTPUTS, SWITCHER_DEVICES};

    fn setup() -> (Harness, OutputSwitcher) {
        let mut h = Harness::new(Snapshot {
            sinks: vec![sink("a", "Alpha"), sink("b", "Beta"), sink("c", "Gamma")],
            default_sink: Some("a".into()),
            ..Snapshot::default()
        });
        h.set(ID, SWITCHER_DEVICES, SettingValue::StrList(vec!["c".into(), "a".into()]));
        h.set("mixer", MIXER_APP_OUTPUTS, SettingValue::Str(r#"{"firefox":"b"}"#.into()));
        let mut s = OutputSwitcher::new(h.hub.clone());
        block_on(s.start(&h.ctx())).unwrap();
        h.fake.take_calls();
        (h, s)
    }

    fn call(h: &mut Harness, s: &mut OutputSwitcher, action: &str, args: serde_json::Value) -> serde_json::Value {
        let out = block_on(s.invoke(&h.ctx(), action, args)).unwrap();
        h.commit();
        out
    }

    #[test]
    fn cycles_in_selection_order_from_the_optimistic_current() {
        let (mut h, mut s) = setup();
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(out["outcome"], json!({"switched": true, "device": {"id": "c", "name": "Gamma", "headphones": false}, "failed": false}));
        assert_eq!(h.get("mixer", MIXER_APP_OUTPUTS), Some(SettingValue::Str("{}".into())));
        // Second press before the server's "defaults changed" event arrives.
        h.fake.set_default_external(crate::audio::Direction::Output, "a"); // server still says a
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(out["outcome"]["device"]["id"], "a");
        call(&mut h, &mut s, "_audio", audio(Change { defaults: true, ..Change::default() }));
        let calls: Vec<String> = h.fake.take_calls().into_iter().map(|c| c.id).collect();
        assert_eq!(calls, ["c", "a"]);
    }

    #[test]
    fn nothing_available_fails_and_a_single_current_choice_is_a_no_op() {
        let (mut h, mut s) = setup();
        h.fake.remove_sink("c");
        h.fake.remove_sink("a");
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(out["outcome"], json!({"switched": false, "device": null, "failed": true}));
        assert_eq!(out["error"], "Select at least one available output.");
        h.fake.add_sink(sink("a", "Alpha"));
        h.fake.set_default_external(crate::audio::Direction::Output, "a");
        call(&mut h, &mut s, "_audio", audio(Change::ALL));
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(out["outcome"], json!({"switched": false, "device": null, "failed": false}));
        assert_eq!(out["error"], json!(null));
    }

    #[test]
    fn a_rejected_switch_is_reported() {
        let (mut h, mut s) = setup();
        h.fake.fail_next("set_default", 1);
        let out = call(&mut h, &mut s, "cycle", json!({}));
        assert_eq!(out["outcome"]["failed"], true);
        assert!(out["error"].as_str().unwrap().starts_with("Could not switch: "));
        assert_eq!(h.get("mixer", MIXER_APP_OUTPUTS), Some(SettingValue::Str(r#"{"firefox":"b"}"#.into())));
    }

    #[test]
    fn selection_is_kept_in_visible_order_and_seeded_by_the_shortcut_switch() {
        let (mut h, mut s) = setup();
        let out = call(&mut h, &mut s, "set_selected", json!({"id": "b", "selected": true}));
        assert_eq!(h.get(ID, SWITCHER_DEVICES), Some(SettingValue::StrList(vec!["a".into(), "b".into(), "c".into()])));
        let selected: Vec<bool> = out["devices"].as_array().unwrap().iter().map(|d| d["selected"].as_bool().unwrap()).collect();
        assert_eq!(selected, [true, true, true]);
        for id in ["a", "b", "c"] {
            call(&mut h, &mut s, "set_selected", json!({"id": id, "selected": false}));
        }
        let out = call(&mut h, &mut s, "set_shortcut_enabled", json!({"enabled": true}));
        assert_eq!(out["shortcut_enabled"], true);
        assert_eq!(h.get(ID, SWITCHER_DEVICES), Some(SettingValue::StrList(vec!["a".into()])));
    }

    #[test]
    fn shortcut_status_sets_a_translated_error() {
        let (mut h, mut s) = setup();
        let out = call(&mut h, &mut s, "shortcut_status", json!({"ok": false}));
        assert_eq!(out["shortcut_error"], "The system rejected this shortcut. Choose another one.");
        let out = call(&mut h, &mut s, "shortcut_status", json!({"ok": true}));
        assert_eq!(out["shortcut_error"], json!(null));
        assert_eq!(out["shortcut"], json!(["<Control><Alt><Super>s"]));
    }
}
```

Run: `cargo test -p ubikitd output_switcher` → Expected: FAIL.

- [ ] **Step 2: Çıkış değiştiriciyi uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Output Switcher (§5.2): a shortcut cycles the selected outputs.

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    get_bool, get_str_list, SettingValue, MIXER_APP_OUTPUTS, SWITCHER_DEVICES, SWITCHER_SHORTCUT,
    SWITCHER_SHORTCUT_ENABLED,
};
use ubikit_core::sound::headphones::looks_like_headphones;
use ubikit_core::sound::prefs::clean_id_list;
use ubikit_core::sound::sorted_outputs;
use ubikit_core::sound::switcher::{next_output, reorder_selection};

use super::args::{bool_arg, not_connected, str_arg};
use crate::audio::hub::AudioHub;
use crate::audio::{Change, Device, DeviceId, Direction};
use crate::i18n::fill;

pub const ID: &str = "sound_output_switcher";

pub fn rejected_shortcut() -> String {
    gettext("The system rejected this shortcut. Choose another one.")
}

pub struct OutputSwitcher {
    hub: Rc<AudioHub>,
    shortcut_enabled: bool,
    shortcut: Vec<String>,
    selected: Vec<DeviceId>,
    optimistic: Option<DeviceId>,
    error: Option<String>,
    shortcut_error: Option<String>,
}

impl OutputSwitcher {
    pub fn new(hub: Rc<AudioHub>) -> Self {
        OutputSwitcher {
            hub,
            shortcut_enabled: false,
            shortcut: Vec::new(),
            selected: Vec::new(),
            optimistic: None,
            error: None,
            shortcut_error: None,
        }
    }

    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        let schema = schema_id(ID);
        self.shortcut_enabled = get_bool(ctx.settings, &schema, SWITCHER_SHORTCUT_ENABLED).unwrap_or(false);
        self.shortcut = get_str_list(ctx.settings, &schema, SWITCHER_SHORTCUT).unwrap_or_default();
        self.selected = clean_id_list(&get_str_list(ctx.settings, &schema, SWITCHER_DEVICES).unwrap_or_default(), 64);
    }

    /// Available outputs in the mixer's order.
    fn available(&self) -> (Vec<Device>, Option<DeviceId>) {
        let snap = self.hub.snapshot();
        let list = sorted_outputs(&snap.sinks, snap.default_sink.as_deref())
            .into_iter()
            .filter(Device::is_available)
            .collect();
        (list, snap.default_sink)
    }

    fn save_selected(&mut self, ctx: &FeatureCtx<'_>, selected: Vec<DeviceId>) {
        ctx.set(&schema_id(ID), SWITCHER_DEVICES, SettingValue::StrList(selected.clone()));
        self.selected = selected;
    }

    async fn cycle(&mut self, ctx: &FeatureCtx<'_>) -> Value {
        let (devices, default) = self.available();
        let ids: Vec<DeviceId> = devices.iter().map(|d| d.id.clone()).collect();
        let current = self.optimistic.clone().or(default);
        match next_output(&self.selected, &ids, current.as_deref()) {
            Err(_) => {
                self.error = Some(gettext("Select at least one available output."));
                json!({"switched": false, "device": null, "failed": true})
            }
            Ok(None) => {
                self.error = None;
                json!({"switched": false, "device": null, "failed": false})
            }
            Ok(Some(id)) => match self.hub.backend().set_default(Direction::Output, &id).await {
                Ok(()) => {
                    self.error = None;
                    self.optimistic = Some(id.clone());
                    // A switch is universal: per-app routes are cleared (§5.2).
                    ctx.set(&schema_id("mixer"), MIXER_APP_OUTPUTS, SettingValue::Str("{}".into()));
                    let d = devices.iter().find(|d| d.id == id).expect("candidate is available");
                    json!({"switched": true, "failed": false,
                           "device": {"id": d.id, "name": d.name(), "headphones": looks_like_headphones(d)}})
                }
                Err(e) => {
                    self.error = Some(fill(&gettext("Could not switch: {}"), &[&e.user_text()]));
                    json!({"switched": false, "device": null, "failed": true})
                }
            },
        }
    }
}

#[async_trait(?Send)]
impl Feature for OutputSwitcher {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.optimistic = None;
        self.error = None;
        self.hub
            .acquire(ID)
            .await
            .map_err(|e| fill(&gettext("Cannot connect to the sound server: {}"), &[&e.user_text()]))?;
        self.read(ctx);
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.release(ID);
    }

    async fn invoke(&mut self, ctx: &FeatureCtx<'_>, action: &str, args: Value) -> Result<Value, InvokeError> {
        let mut outcome = None;
        match action {
            "_audio" => {
                let change = Change::from_args(&args);
                if change.defaults || change.connection {
                    self.optimistic = None;
                }
            }
            _ if self.hub.server() == "reconnecting" => return Err(not_connected()),
            "cycle" => outcome = Some(self.cycle(ctx).await),
            "set_shortcut_enabled" => {
                let on = bool_arg(&args, "enabled")?;
                ctx.set(&schema_id(ID), SWITCHER_SHORTCUT_ENABLED, SettingValue::Bool(on));
                self.shortcut_enabled = on;
                if on && self.selected.is_empty() {
                    let (devices, default) = self.available();
                    if let Some(current) = default.filter(|d| devices.iter().any(|x| &x.id == d)) {
                        self.save_selected(ctx, vec![current]);
                    }
                }
            }
            "set_selected" => {
                let id = str_arg(&args, "id")?.trim().to_string();
                let on = bool_arg(&args, "selected")?;
                let visible: Vec<DeviceId> = self.available().0.into_iter().map(|d| d.id).collect();
                let next = reorder_selection(&self.selected, &visible, &id, on);
                self.save_selected(ctx, next);
            }
            "shortcut_status" => {
                let ok = bool_arg(&args, "ok")?;
                self.shortcut_error = (!ok).then(rejected_shortcut);
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        let mut state = self.state();
        if let Some(outcome) = outcome {
            state.insert("outcome".into(), outcome);
        }
        Ok(Value::Object(state))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read(ctx);
    }

    fn state(&self) -> Map<String, Value> {
        let (devices, default) = self.available();
        let devices: Vec<Value> = devices
            .iter()
            .map(|d| {
                json!({
                    "id": d.id,
                    "name": d.name(),
                    "current": Some(&d.id) == default.as_ref(),
                    "selected": self.selected.contains(&d.id),
                    "headphones": looks_like_headphones(d),
                })
            })
            .collect();
        let mut m = Map::new();
        m.insert("server".into(), json!(self.hub.server()));
        m.insert("shortcut_enabled".into(), json!(self.shortcut_enabled));
        m.insert("shortcut".into(), json!(self.shortcut));
        m.insert("shortcut_error".into(), json!(self.shortcut_error));
        m.insert("devices".into(), Value::Array(devices));
        m.insert("error".into(), json!(self.error));
        m
    }
}
```

`cycles_in_selection_order…` testinde ilk basış: seçim `[c, a]`, geçerli `a` → `c`; iyimser geçerli `c` → ikinci basış `a`. Run: `cargo test -p ubikitd output_switcher` → Expected: PASS.

- [ ] **Step 3: Öncelik testleri (önce başarısız)**

`audio_priority.rs` sonuna:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Change, Snapshot};
    use crate::features::test_support::{audio, sink, source, Harness, RecordingScheduler};
    use futures_executor::block_on;
    use serde_json::json;
    use std::collections::BTreeMap;

    type P = AudioPriority<RecordingScheduler>;

    fn builtin() -> Device {
        let mut d = sink("builtin", "Built-in Audio");
        d.card_props = Some(BTreeMap::from([("device.form_factor".to_string(), "internal".to_string())]));
        d
    }

    fn usb(id: &str) -> Device {
        let mut d = sink(id, "USB Headset");
        d.card_props = Some(BTreeMap::from([("device.bus".to_string(), "usb".to_string())]));
        d
    }

    fn setup(snap: Snapshot, outputs: &[&str]) -> (Harness, P) {
        let mut h = Harness::new(snap);
        if !outputs.is_empty() {
            h.set(ID, PRIORITY_OUTPUT_DEVICES, SettingValue::StrList(outputs.iter().map(|s| s.to_string()).collect()));
        }
        let mut p = AudioPriority::new(h.hub.clone(), h.scheduler());
        block_on(p.start(&h.ctx())).unwrap();
        h.commit();
        h.fake.take_calls();
        (h, p)
    }

    fn call(h: &mut Harness, p: &mut P, action: &str, args: serde_json::Value) -> serde_json::Value {
        let out = block_on(p.invoke(&h.ctx(), action, args)).unwrap();
        h.commit();
        out
    }

    fn list(h: &Harness, key: &str) -> Vec<String> {
        match h.get(ID, key) {
            Some(SettingValue::StrList(l)) => l,
            other => panic!("{other:?}"),
        }
    }

    fn defaults_set(h: &Harness) -> Vec<String> {
        h.fake.take_calls().into_iter().filter(|c| c.op == "set_default").map(|c| c.id).collect()
    }

    fn outputs(current: &str) -> Snapshot {
        Snapshot {
            sinks: vec![sink("virt", "Virtual"), builtin(), usb("usb")],
            default_sink: Some(current.into()),
            sources: vec![source("mic", "Mic")],
            default_source: Some("mic".into()),
            ..Snapshot::default()
        }
    }

    #[test]
    fn installing_seeds_lists_and_changes_nothing() {
        let (h, _p) = setup(outputs("usb"), &[]);
        assert_eq!(list(&h, PRIORITY_OUTPUT_DEVICES), ["usb", "builtin", "virt"]);
        assert_eq!(list(&h, PRIORITY_INPUT_DEVICES), ["mic"]);
        assert!(defaults_set(&h).is_empty());
        let (h, _p) = setup(outputs("virt"), &[]);
        assert_eq!(list(&h, PRIORITY_OUTPUT_DEVICES), ["virt", "builtin", "usb"]);
        assert!(defaults_set(&h).is_empty());
    }

    #[test]
    fn a_default_change_alone_is_not_a_trigger() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin", "usb"]);
        h.fake.set_default_external(Direction::Output, "usb");
        call(&mut h, &mut p, "_audio", audio(Change { defaults: true, ..Change::default() }));
        assert!(h.take_timers().is_empty());
    }

    #[test]
    fn short_disconnects_settle_to_nothing() {
        let (mut h, mut p) = setup(outputs("builtin"), &["usb", "builtin"]);
        h.fake.remove_sink("usb");
        call(&mut h, &mut p, "_audio", audio(Change::ALL));
        h.fake.add_sink(usb("usb"));
        call(&mut h, &mut p, "_audio", audio(Change::ALL));
        // The second event matches the settled set again: no second timer.
        assert_eq!(h.take_timers(), vec![(250, "_enforce", 1)]);
        call(&mut h, &mut p, "_enforce", json!({"token": 0})); // stale
        call(&mut h, &mut p, "_enforce", json!({"token": 1}));
        // usb left and came back within 250 ms: nothing to enforce.
        assert!(defaults_set(&h).is_empty());
    }

    #[test]
    fn a_higher_device_that_appears_becomes_the_default() {
        let (mut h, mut p) = setup(outputs("builtin"), &["usb2", "builtin"]);
        h.fake.add_sink(usb("usb2"));
        call(&mut h, &mut p, "_audio", audio(Change::ALL));
        let token = h.take_timers().iter().filter(|t| t.1 == "_enforce").last().unwrap().2;
        call(&mut h, &mut p, "_enforce", json!({"token": token}));
        assert_eq!(defaults_set(&h), ["usb2"]);
    }

    #[test]
    fn new_devices_are_placed_after_2_s() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin", "virt"]);
        h.fake.add_sink(usb("usb2"));
        call(&mut h, &mut p, "_audio", audio(Change::ALL));
        let timers = h.take_timers();
        let place = timers.iter().find(|t| t.1 == "_place").unwrap();
        assert_eq!(place.0, 2000);
        let enforce = timers.iter().find(|t| t.1 == "_enforce").unwrap();
        assert_eq!(enforce.0, 250);
        call(&mut h, &mut p, "_enforce", json!({"token": enforce.2}));
        call(&mut h, &mut p, "_place", json!({"token": place.2}));
        assert_eq!(list(&h, PRIORITY_OUTPUT_DEVICES), ["builtin", "usb2", "virt"]);
        let names = h.get(ID, PRIORITY_DEVICE_NAMES).unwrap();
        assert!(matches!(names, SettingValue::Str(s) if s.contains("\"usb2\":\"USB Headset\"")));
    }

    #[test]
    fn an_unplaced_current_device_is_left_alone() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin"]);
        h.fake.add_sink(usb("usb2"));
        h.fake.set_default_external(Direction::Output, "usb2"); // WirePlumber picked it
        call(&mut h, &mut p, "_audio", audio(Change::ALL));
        let token = h.take_timers().iter().find(|t| t.1 == "_enforce").unwrap().2;
        call(&mut h, &mut p, "_enforce", json!({"token": token}));
        assert!(defaults_set(&h).is_empty());
    }

    #[test]
    fn moving_and_enabling_enforce_at_once() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin", "usb"]);
        let state = call(&mut h, &mut p, "move", json!({"kind": "output", "id": "usb", "index": 0}));
        assert_eq!(defaults_set(&h), ["usb"]);
        assert_eq!(state["output"]["devices"][0], json!({"id": "usb", "name": "USB Headset", "rank": 1, "available": true, "current": true}));
        call(&mut h, &mut p, "set_enabled", json!({"kind": "output", "enabled": false}));
        assert_eq!(h.get(ID, PRIORITY_OUTPUT_ENABLED), Some(SettingValue::Bool(false)));
        call(&mut h, &mut p, "move", json!({"kind": "output", "id": "builtin", "index": 0}));
        assert!(defaults_set(&h).is_empty());
        call(&mut h, &mut p, "set_enabled", json!({"kind": "output", "enabled": true}));
        assert!(block_on(p.invoke(&h.ctx(), "move", json!({"kind": "sideways", "id": "x", "index": 0}))).is_err());
    }

    #[test]
    fn disconnected_entries_keep_their_place_and_last_name() {
        let (mut h, mut p) = setup(outputs("builtin"), &["builtin", "usb"]);
        call(&mut h, &mut p, "move", json!({"kind": "output", "id": "builtin", "index": 0})); // saves names
        h.fake.remove_sink("usb");
        let state = call(&mut h, &mut p, "_audio", audio(Change::ALL));
        assert_eq!(state["output"]["devices"][1], json!({"id": "usb", "name": "USB Headset", "rank": 2, "available": false, "current": false}));
    }
}
```

Run: `cargo test -p ubikitd audio_priority` → Expected: FAIL.

- [ ] **Step 4: Önceliği uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio Device Priority (§5.3): ordered output and microphone lists;
//! connect/disconnect events switch to the first available entry.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    get_bool, get_str, get_str_list, SettingValue, PRIORITY_DEVICE_NAMES, PRIORITY_INPUT_DEVICES,
    PRIORITY_INPUT_ENABLED, PRIORITY_OUTPUT_DEVICES, PRIORITY_OUTPUT_ENABLED,
};
use ubikit_core::sound::prefs::{clean_id_list, map_to_json, parse_id_map};
use ubikit_core::sound::priority::{self, place_new, seed, tier, MAX_ENTRIES};
use ubikit_core::sound::Tier;

use super::args::{bool_arg, invalid, not_connected, str_arg, token_arg};
use super::timer::Scheduler;
use crate::audio::hub::AudioHub;
use crate::audio::{Change, Device, DeviceId, Direction, Snapshot};
use crate::i18n::fill;

pub const ID: &str = "audio_priority";
const SETTLE: Duration = Duration::from_millis(250);
const PLACE: Duration = Duration::from_secs(2);

struct Side {
    dir: Direction,
    list_key: &'static str,
    enabled_key: &'static str,
    enabled: bool,
    list: Vec<DeviceId>,
    /// Available ids at the last settle; `None` until the first snapshot.
    settled: Option<BTreeSet<DeviceId>>,
    unplaced: BTreeSet<DeviceId>,
}

impl Side {
    fn new(dir: Direction) -> Side {
        let (list_key, enabled_key) = match dir {
            Direction::Output => (PRIORITY_OUTPUT_DEVICES, PRIORITY_OUTPUT_ENABLED),
            Direction::Input => (PRIORITY_INPUT_DEVICES, PRIORITY_INPUT_ENABLED),
        };
        Side { dir, list_key, enabled_key, enabled: true, list: Vec::new(), settled: None, unplaced: BTreeSet::new() }
    }
}

fn available(snap: &Snapshot, dir: Direction) -> BTreeSet<DeviceId> {
    snap.devices(dir).iter().filter(|d| d.is_available()).map(|d| d.id.clone()).collect()
}

pub struct AudioPriority<S: Scheduler> {
    hub: Rc<AudioHub>,
    scheduler: S,
    sides: [Side; 2],
    names: BTreeMap<DeviceId, String>,
    last_seen: BTreeMap<&'static str, Vec<String>>,
    enforce_token: u64,
    place_token: u64,
}

impl<S: Scheduler> AudioPriority<S> {
    pub fn new(hub: Rc<AudioHub>, scheduler: S) -> Self {
        AudioPriority {
            hub,
            scheduler,
            sides: [Side::new(Direction::Output), Side::new(Direction::Input)],
            names: BTreeMap::new(),
            last_seen: BTreeMap::new(),
            enforce_token: 0,
            place_token: 0,
        }
    }

    fn side_index(kind: &str) -> Result<usize, InvokeError> {
        match kind {
            "output" => Ok(0),
            "input" => Ok(1),
            _ => Err(invalid("kind")),
        }
    }

    /// Reads settings; returns the indexes of sides that were just turned on
    /// or whose list changed outside the feature.
    fn read(&mut self, ctx: &FeatureCtx<'_>) -> Vec<usize> {
        let schema = schema_id(ID);
        let mut triggered = Vec::new();
        for (i, side) in self.sides.iter_mut().enumerate() {
            let enabled = get_bool(ctx.settings, &schema, side.enabled_key).unwrap_or(true);
            if enabled && !side.enabled {
                triggered.push(i);
            }
            side.enabled = enabled;
            let raw = get_str_list(ctx.settings, &schema, side.list_key).unwrap_or_default();
            if self.last_seen.get(side.list_key) != Some(&raw) {
                if self.last_seen.contains_key(side.list_key) && !triggered.contains(&i) {
                    triggered.push(i);
                }
                side.list = clean_id_list(&raw, MAX_ENTRIES);
                self.last_seen.insert(side.list_key, raw);
            }
        }
        let names = get_str(ctx.settings, &schema, PRIORITY_DEVICE_NAMES).unwrap_or_default();
        self.names = parse_id_map(&names).unwrap_or_default();
        triggered
    }

    fn save(&mut self, ctx: &FeatureCtx<'_>) {
        let schema = schema_id(ID);
        let snap = self.hub.snapshot();
        let devices: Vec<Device> = snap.sinks.iter().chain(snap.sources.iter()).cloned().collect();
        self.names = priority::device_names(&self.names, &[&self.sides[0].list, &self.sides[1].list], &devices);
        for side in &self.sides {
            ctx.set(&schema, side.list_key, SettingValue::StrList(side.list.clone()));
            self.last_seen.insert(side.list_key, side.list.clone());
        }
        ctx.set(&schema, PRIORITY_DEVICE_NAMES, SettingValue::Str(map_to_json(&self.names)));
    }

    async fn enforce(&mut self, i: usize) {
        let snap = self.hub.snapshot();
        let side = &self.sides[i];
        if !side.enabled {
            return;
        }
        let current = snap.default(side.dir).map(str::to_string);
        if current.as_ref().is_some_and(|c| side.unplaced.contains(c)) {
            return; // a device that has not settled yet is in use: leave it
        }
        let Some(target) = priority::target(&side.list, snap.devices(side.dir)) else { return };
        if Some(&target) == current.as_ref() {
            return;
        }
        if let Err(e) = self.hub.backend().set_default(side.dir, &target).await {
            tracing::warn!("cannot switch to {target}: {e}");
        }
    }

    fn on_audio(&mut self, ctx: &FeatureCtx<'_>, change: Change) {
        if change.connection {
            if self.hub.server() == "reconnecting" {
                return;
            }
            for side in &mut self.sides {
                side.settled = None; // a reconnect starts a new baseline
            }
        }
        let snap = self.hub.snapshot();
        let mut seeded = false;
        let mut moved = false;
        let mut new_devices = false;
        for side in &mut self.sides {
            let avail = available(&snap, side.dir);
            match &side.settled {
                None => {
                    if side.list.is_empty() {
                        side.list = seed(snap.devices(side.dir), snap.default(side.dir));
                        seeded = !side.list.is_empty() || seeded;
                    }
                    side.settled = Some(avail);
                }
                Some(prev) if *prev != avail => {
                    moved = true;
                    for id in avail.difference(prev) {
                        if !side.list.contains(id) && side.unplaced.insert(id.clone()) {
                            new_devices = true;
                        }
                    }
                }
                Some(_) => {}
            }
        }
        if seeded {
            self.save(ctx);
        }
        if moved {
            self.enforce_token += 1;
            self.scheduler.schedule(SETTLE, "_enforce", self.enforce_token);
        }
        if new_devices {
            self.place_token += 1;
            self.scheduler.schedule(PLACE, "_place", self.place_token);
        }
    }

    async fn settle(&mut self) {
        let snap = self.hub.snapshot();
        for i in 0..2 {
            let avail = available(&snap, self.sides[i].dir);
            if self.sides[i].settled.as_ref() != Some(&avail) {
                self.sides[i].settled = Some(avail);
                self.enforce(i).await;
            }
        }
    }

    fn place(&mut self, ctx: &FeatureCtx<'_>) {
        let snap = self.hub.snapshot();
        for side in &mut self.sides {
            let devices = snap.devices(side.dir);
            let tier_of = |id: &str| devices.iter().find(|d| d.id == id).map_or(Tier::Hardware, tier);
            let current = snap.default(side.dir);
            for id in std::mem::take(&mut side.unplaced) {
                if devices.iter().any(|d| d.id == id && d.is_available()) {
                    side.list = place_new(&side.list, &id, current == Some(id.as_str()), &tier_of);
                }
            }
        }
        self.save(ctx);
    }

    fn side_json(&self, snap: &Snapshot, side: &Side) -> Value {
        let devices = snap.devices(side.dir);
        let current = snap.default(side.dir);
        let rows: Vec<Value> = side
            .list
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let live = devices.iter().find(|d| &d.id == id);
                let name = live
                    .map(|d| d.name().to_string())
                    .or_else(|| self.names.get(id).cloned())
                    .unwrap_or_else(|| id.clone());
                json!({
                    "id": id,
                    "name": name,
                    "rank": i + 1,
                    "available": live.is_some_and(Device::is_available),
                    "current": current == Some(id.as_str()),
                })
            })
            .collect();
        json!({ "enabled": side.enabled, "devices": rows })
    }
}

#[async_trait(?Send)]
impl<S: Scheduler> Feature for AudioPriority<S> {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.last_seen.clear();
        for side in &mut self.sides {
            side.settled = None;
            side.unplaced.clear();
        }
        self.hub
            .acquire(ID)
            .await
            .map_err(|e| fill(&gettext("Cannot connect to the sound server: {}"), &[&e.user_text()]))?;
        self.read(ctx);
        self.on_audio(ctx, Change::ALL);
        Ok(())
    }

    async fn stop(&mut self) {
        self.enforce_token += 1;
        self.place_token += 1;
        self.hub.release(ID);
    }

    async fn invoke(&mut self, ctx: &FeatureCtx<'_>, action: &str, args: Value) -> Result<Value, InvokeError> {
        match action {
            "_audio" => self.on_audio(ctx, Change::from_args(&args)),
            "_enforce" => {
                if token_arg(&args) == Some(self.enforce_token) {
                    self.settle().await;
                }
            }
            "_place" => {
                if token_arg(&args) == Some(self.place_token) {
                    self.place(ctx);
                }
            }
            _ if self.hub.server() == "reconnecting" => return Err(not_connected()),
            "set_enabled" => {
                let i = Self::side_index(str_arg(&args, "kind")?)?;
                let on = bool_arg(&args, "enabled")?;
                ctx.set(&schema_id(ID), self.sides[i].enabled_key, SettingValue::Bool(on));
                self.sides[i].enabled = on;
                if on {
                    self.enforce(i).await;
                }
            }
            "move" => {
                let i = Self::side_index(str_arg(&args, "kind")?)?;
                let id = str_arg(&args, "id")?;
                let index = args.get("index").and_then(Value::as_u64).ok_or_else(|| invalid("index"))?;
                if !self.sides[i].list.iter().any(|x| x == id) {
                    return Err(InvokeError::InvalidArgs(gettext("This device is not in the list")));
                }
                self.sides[i].list = priority::move_to(&self.sides[i].list, id, index as usize);
                self.save(ctx);
                self.enforce(i).await;
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        for i in self.read(ctx) {
            self.enforce(i).await;
        }
    }

    fn state(&self) -> Map<String, Value> {
        let snap = self.hub.snapshot();
        let mut m = Map::new();
        m.insert("server".into(), json!(self.hub.server()));
        m.insert("output".into(), self.side_json(&snap, &self.sides[0]));
        m.insert("input".into(), self.side_json(&snap, &self.sides[1]));
        m
    }
}
```

Testlerle ilgili notlar: yerleşik küme (`settled`) yalnızca `_enforce` anında güncellenir; bu yüzden `short_disconnects_settle_to_nothing`'de ikinci olay (usb döndü) yerleşik kümeyle aynı görünür ve ikinci zamanlayıcı kurulmaz. `a_higher_device_that_appears_becomes_the_default`: listedeki `usb2` bağlanınca `unplaced`'a girmez (listede), hedef olur.

Run: `cargo test -p ubikitd audio_priority output_switcher` → Expected: PASS.

- [ ] **Step 5: Çeviriler, denetim, commit**

POTFILES'a iki dosyayı ekle; `make check-po`; çevir: "Select at least one available output." → "En az bir kullanılabilir çıkış seçin.", "The system rejected this shortcut. Choose another one." → "Sistem bu kısayolu reddetti. Başka bir tane seçin.", "This device is not in the list" → "Bu cihaz listede değil".

Run: `make check` → Expected: PASS.

```bash
git add crates/ubikitd po
git commit -m "feat(daemon): add the Output Switcher and Audio Device Priority features

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 10: `mic_mute` özelliği ve durum dosyası (servis)

Spec §4.4, §5.4, §6.4, §8.4, §12, §13.2 (mic senaryoları).

**Files:**
- Create: `crates/ubikitd/src/features/state_file.rs`, `crates/ubikitd/src/features/mic_mute.rs`
- Modify: `crates/ubikitd/src/features/mod.rs` (`#[allow(dead_code)] pub mod state_file;`, `#[allow(dead_code)] pub mod mic_mute;`)
- Modify: `po/POTFILES` (+ `mic_mute.rs`), `po/tr.po`

**Interfaces:**
- Consumes: `ubikit_core::sound::mic::{MuteFile, MuteState, Outcome, Reaction}` (Görev 5), `ubikit_core::paths::state_dir` (Görev 2), `AudioHub::set_mic_muted` (Görev 6), `args::*` (Görev 8), `output_switcher::rejected_shortcut()` (Görev 9).
- Produces:
  - `state_file::{MuteStore (trait: load(&self) -> MuteFile; save(&self, &MuteFile)), JsonStateFile::new(path: Option<PathBuf>), JsonStateFile::default_path() -> Option<PathBuf>}` — `default_path()` = `state_dir($XDG_STATE_HOME, $HOME)/mic-mute.json`.
  - `mic_mute::{ID = "mic_mute", MicMute<St: MuteStore>::new(hub: Rc<AudioHub>, store: St)}`. Eylemler: `toggle`, `mute`, `unmute` (dönüşe `outcome: "muted"|"unmuted"|"partial_mute"|"partial_unmute"` eklenir), `set_option {name: "show_indicator"|"shortcut_enabled", value: b}`, `shortcut_status {ok}`; iç: `_audio`. Durum: `server, muted, show_indicator, shortcut_enabled, shortcut, shortcut_error`.
- Yaşam döngüsü: `start` dosya `muted` ise yeniden sessize alır (ya da sessiz değilken bekleyen sahiplenmeleri açar); `stop` açar ve `muted=false` kaydeder; `shutdown` sahiplenilmiş source'ları açar ama dosyayı **değiştirmez**; hub'ın `mic_muted` bayrağı her değişimde güncellenir.

- [ ] **Step 1: `state_file.rs` — test ve uygulama**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! `~/.local/state/ubikit/mic-mute.json` (§6.4): written atomically
//! (temporary file + rename); unreadable content counts as "not muted".

use std::path::PathBuf;

use ubikit_core::paths::state_dir;
use ubikit_core::sound::mic::MuteFile;

pub trait MuteStore {
    fn load(&self) -> MuteFile;
    fn save(&self, file: &MuteFile);
}

pub struct JsonStateFile {
    path: Option<PathBuf>,
}

impl JsonStateFile {
    pub fn new(path: Option<PathBuf>) -> Self {
        JsonStateFile { path }
    }

    pub fn default_path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        state_dir(std::env::var_os("XDG_STATE_HOME"), home.as_deref()).map(|d| d.join("mic-mute.json"))
    }
}

impl MuteStore for JsonStateFile {
    fn load(&self) -> MuteFile {
        let Some(path) = &self.path else { return MuteFile::default() };
        match std::fs::read_to_string(path) {
            Ok(text) => MuteFile::parse(&text).unwrap_or_else(|| {
                tracing::warn!("{} is not valid; assuming the microphones are not muted", path.display());
                MuteFile::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => MuteFile::default(),
            Err(e) => {
                tracing::warn!("cannot read {}: {e}", path.display());
                MuteFile::default()
            }
        }
    }

    fn save(&self, file: &MuteFile) {
        let Some(path) = &self.path else { return };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, file.to_json())?;
            std::fs::rename(&tmp, path)
        };
        if let Err(e) = write() {
            tracing::warn!("cannot save {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_missing_and_broken_files() {
        let dir = std::env::temp_dir().join(format!("ubikit-state-test-{}", std::process::id()));
        let path = dir.join("nested/mic-mute.json");
        let store = JsonStateFile::new(Some(path.clone()));
        assert_eq!(store.load(), MuteFile::default());
        let f = MuteFile { version: 1, muted: true, claimed: None };
        store.save(&f);
        assert_eq!(store.load(), f);
        assert!(!path.with_extension("json.tmp").exists());
        std::fs::write(&path, "{broken").unwrap();
        assert_eq!(store.load(), MuteFile::default());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(JsonStateFile::new(None).load(), MuteFile::default());
    }
}
```

Run: `cargo test -p ubikitd state_file` → Expected: PASS.

- [ ] **Step 2: `mic_mute.rs` testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Change, Snapshot};
    use crate::features::test_support::{audio, source, Harness};
    use futures_executor::block_on;
    use serde_json::json;
    use std::cell::RefCell;
    use ubikit_core::settings::{SettingValue, MIC_SHOW_INDICATOR};

    #[derive(Clone, Default)]
    struct MemoryStore(Rc<RefCell<MuteFile>>);

    impl MuteStore for MemoryStore {
        fn load(&self) -> MuteFile {
            self.0.borrow().clone()
        }
        fn save(&self, f: &MuteFile) {
            *self.0.borrow_mut() = f.clone();
        }
    }

    fn mic(id: &str, muted: bool) -> Device {
        Device { muted, ..source(id, id) }
    }

    fn setup(file: MuteFile) -> (Harness, MicMute<MemoryStore>, MemoryStore) {
        let h = Harness::new(Snapshot {
            sources: vec![mic("builtin", true), mic("usb", false)],
            default_source: Some("usb".into()),
            ..Snapshot::default()
        });
        let store = MemoryStore(Rc::new(RefCell::new(file)));
        let mut m = MicMute::new(h.hub.clone(), store.clone());
        block_on(m.start(&h.ctx())).unwrap();
        (h, m, store)
    }

    fn call(h: &mut Harness, m: &mut MicMute<MemoryStore>, action: &str) -> serde_json::Value {
        let out = block_on(m.invoke(&h.ctx(), action, json!({}))).unwrap();
        h.commit();
        out
    }

    fn mute_ops(h: &Harness) -> Vec<(String, bool)> {
        h.fake
            .take_calls()
            .into_iter()
            .filter(|c| c.op == "set_mute")
            .map(|c| (c.id, c.value["muted"].as_bool().unwrap()))
            .collect()
    }

    #[test]
    fn toggle_mutes_only_open_microphones_and_unmutes_only_those() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        h.fake.take_calls();
        let out = call(&mut h, &mut m, "toggle");
        assert_eq!(out["outcome"], "muted");
        assert_eq!(out["muted"], true);
        assert_eq!(mute_ops(&h), [("usb".to_string(), true)]);
        assert_eq!(*store.0.borrow(), MuteFile { version: 1, muted: true, claimed: Some(vec!["usb".into()]) });
        assert!(h.hub.mic_muted());
        let out = call(&mut h, &mut m, "toggle");
        assert_eq!(out["outcome"], "unmuted");
        assert_eq!(mute_ops(&h), [("usb".to_string(), false)]);
        assert!(h.fake.snapshot().source("builtin").unwrap().muted, "built-in stays muted");
        assert!(!h.hub.mic_muted());
    }

    #[test]
    fn microphones_that_appear_while_muted_are_muted() {
        let (mut h, mut m, _) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.take_calls();
        h.fake.add_source(mic("usb2", false));
        call(&mut h, &mut m, "_audio");
        assert_eq!(mute_ops(&h), [("usb2".to_string(), true)]);
    }

    #[test]
    fn an_outside_unmute_of_the_default_unmutes_everything() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        h.fake.add_source(mic("usb2", false));
        call(&mut h, &mut m, "_audio");
        call(&mut h, &mut m, "mute");
        call(&mut h, &mut m, "_audio"); // sees them muted
        h.fake.take_calls();
        h.fake.set_mute_external("input", "usb", false); // GNOME's mic key
        let out = call(&mut h, &mut m, "_audio");
        assert_eq!(out["muted"], false);
        assert_eq!(mute_ops(&h), [("usb2".to_string(), false)]);
        assert!(!store.0.borrow().muted);
    }

    #[test]
    fn a_failed_mute_of_a_recording_microphone_is_partial() {
        let (mut h, mut m, _) = setup(MuteFile::default());
        let mut rec = mic("usb", false);
        rec.running = true;
        h.fake.add_source(rec);
        h.fake.fail_next("set_mute", 1);
        let out = call(&mut h, &mut m, "toggle");
        assert_eq!(out["outcome"], "partial_mute");
        assert_eq!(out["muted"], true);
    }

    #[test]
    fn shutdown_keeps_the_file_and_the_next_start_mutes_again() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.take_calls();
        block_on(m.shutdown());
        assert_eq!(mute_ops(&h), [("usb".to_string(), false)]);
        assert!(store.0.borrow().muted);
        let mut again = MicMute::new(h.hub.clone(), store.clone());
        block_on(again.start(&h.ctx())).unwrap();
        assert_eq!(mute_ops(&h), [("usb".to_string(), true)]);
        assert_eq!(again.state()["muted"], json!(true));
    }

    #[test]
    fn stop_unmutes_and_forgets() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.take_calls();
        block_on(m.stop());
        assert_eq!(mute_ops(&h), [("usb".to_string(), false)]);
        assert_eq!(*store.0.borrow(), MuteFile { version: 1, muted: false, claimed: Some(vec![]) });
    }

    #[test]
    fn claims_of_unplugged_microphones_are_released_when_they_return() {
        let (mut h, mut m, store) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.remove_source("usb");
        call(&mut h, &mut m, "_audio");
        call(&mut h, &mut m, "unmute");
        assert_eq!(store.0.borrow().claimed, Some(vec!["usb".to_string()]));
        h.fake.take_calls();
        h.fake.add_source(mic("usb", true));
        call(&mut h, &mut m, "_audio");
        assert_eq!(mute_ops(&h), [("usb".to_string(), false)]);
        assert_eq!(store.0.borrow().claimed, Some(vec![]));
    }

    #[test]
    fn options_and_shortcut_status() {
        let (mut h, mut m, _) = setup(MuteFile::default());
        let out = block_on(m.invoke(&h.ctx(), "set_option", json!({"name": "show_indicator", "value": false}))).unwrap();
        h.commit();
        assert_eq!(out["show_indicator"], false);
        assert_eq!(h.get(ID, MIC_SHOW_INDICATOR), Some(SettingValue::Bool(false)));
        let out = block_on(m.invoke(&h.ctx(), "shortcut_status", json!({"ok": false}))).unwrap();
        assert_eq!(out["shortcut_error"], "The system rejected this shortcut. Choose another one.");
        assert_eq!(out["shortcut"], json!(["<Control><Alt><Super>m"]));
        assert!(block_on(m.invoke(&h.ctx(), "set_option", json!({"name": "nope", "value": true}))).is_err());
    }

    #[test]
    fn a_reconnect_reimposes_the_mute() {
        let (mut h, mut m, _) = setup(MuteFile::default());
        call(&mut h, &mut m, "mute");
        h.fake.drop_connection();
        block_on(m.invoke(&h.ctx(), "_audio", audio(Change { connection: true, ..Change::default() }))).unwrap();
        h.fake.set_mute_external("input", "usb", false); // the server restarted unmuted
        h.fake.restore_connection();
        h.fake.take_calls();
        block_on(m.invoke(&h.ctx(), "_audio", audio(Change::ALL))).unwrap();
        assert_eq!(mute_ops(&h), [("usb".to_string(), true)]);
    }
}
```

`call()` boş argümanlı `_audio` gönderir (`Change::from_args({})` = hepsi `false`); özellik her `_audio`'da kaynak listesini yine de karşılaştırır (bayraklar yalnızca `connection` için anlamlıdır). Run: `cargo test -p ubikitd mic_mute` → Expected: FAIL.

- [ ] **Step 3: `mic_mute.rs` uygula**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Mute Microphone (§5.4): mutes every microphone with the mute switch,
//! keeps them muted across restarts and never leaves one muted on stop.

use std::collections::BTreeSet;
use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::settings::{
    get_bool, get_str_list, SettingValue, MIC_SHORTCUT, MIC_SHORTCUT_ENABLED, MIC_SHOW_INDICATOR,
};
use ubikit_core::sound::mic::{MuteFile, MuteState, Outcome, Reaction};

use super::args::{bool_arg, invalid, not_connected, str_arg};
use super::output_switcher::rejected_shortcut;
use super::state_file::MuteStore;
use crate::audio::hub::AudioHub;
use crate::audio::{Change, Device, DeviceId, Direction};
use crate::i18n::fill;

pub const ID: &str = "mic_mute";

pub struct MicMute<St: MuteStore> {
    hub: Rc<AudioHub>,
    store: St,
    state: MuteState,
    saved: Option<MuteFile>,
    show_indicator: bool,
    shortcut_enabled: bool,
    shortcut: Vec<String>,
    shortcut_error: Option<String>,
    prev_ids: BTreeSet<DeviceId>,
    prev_default: Option<DeviceId>,
}

impl<St: MuteStore> MicMute<St> {
    pub fn new(hub: Rc<AudioHub>, store: St) -> Self {
        MicMute {
            hub,
            store,
            state: MuteState::default(),
            saved: None,
            show_indicator: true,
            shortcut_enabled: false,
            shortcut: Vec::new(),
            shortcut_error: None,
            prev_ids: BTreeSet::new(),
            prev_default: None,
        }
    }

    fn read(&mut self, ctx: &FeatureCtx<'_>) {
        let schema = schema_id(ID);
        self.show_indicator = get_bool(ctx.settings, &schema, MIC_SHOW_INDICATOR).unwrap_or(true);
        self.shortcut_enabled = get_bool(ctx.settings, &schema, MIC_SHORTCUT_ENABLED).unwrap_or(false);
        self.shortcut = get_str_list(ctx.settings, &schema, MIC_SHORTCUT).unwrap_or_default();
    }

    fn persist(&mut self) {
        let file = self.state.to_file();
        if self.saved.as_ref() != Some(&file) {
            self.store.save(&file);
            self.saved = Some(file);
        }
        self.hub.set_mic_muted(self.state.muted);
    }

    fn sources(&self) -> (Vec<Device>, Option<DeviceId>) {
        let snap = self.hub.snapshot();
        (snap.sources, snap.default_source)
    }

    fn remember(&mut self) {
        let (sources, default) = self.sources();
        self.prev_ids = sources.into_iter().map(|d| d.id).collect();
        self.prev_default = default;
    }

    async fn write_all(&self, ids: Vec<DeviceId>, muted: bool) -> Vec<(DeviceId, bool)> {
        let mut results = Vec::with_capacity(ids.len());
        for id in ids {
            let ok = match self.hub.backend().set_mute(Direction::Input, &id, muted).await {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("cannot {} {id}: {e}", if muted { "mute" } else { "unmute" });
                    false
                }
            };
            results.push((id, ok));
        }
        results
    }

    async fn mute(&mut self) -> Outcome {
        let (sources, _) = self.sources();
        let results = self.write_all(self.state.plan_mute(&sources), true).await;
        let outcome = self.state.finish_mute(&results, &sources);
        self.persist();
        outcome
    }

    async fn unmute(&mut self) -> Outcome {
        let (sources, _) = self.sources();
        let results = self.write_all(self.state.plan_unmute(&sources), false).await;
        let outcome = self.state.finish_unmute(&results, &sources);
        self.persist();
        outcome
    }

    async fn release(&mut self, ids: Vec<DeviceId>) {
        let results = self.write_all(ids, false).await;
        self.state.finish_release(&results);
        self.persist();
    }

    async fn on_audio(&mut self, change: Change) {
        if change.connection {
            if self.hub.server() == "reconnecting" {
                return;
            }
            if self.state.muted {
                self.mute().await; // the server may have come back unmuted
            }
            self.remember();
            return;
        }
        let (sources, default) = self.sources();
        let reaction = self.state.on_sources_changed(&sources, default.as_deref(), &self.prev_ids, self.prev_default.as_deref());
        match reaction {
            Reaction::Nothing => self.persist(),
            Reaction::Remute => {
                self.mute().await;
            }
            Reaction::FullUnmute => {
                self.unmute().await;
            }
            Reaction::Release(ids) => self.release(ids).await,
        }
        self.remember();
    }

    async fn outcome_action(&mut self, action: &str) -> Outcome {
        match (action, self.state.muted) {
            ("toggle", true) | ("unmute", _) => self.unmute().await,
            _ => self.mute().await,
        }
    }
}

#[async_trait(?Send)]
impl<St: MuteStore> Feature for MicMute<St> {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.hub
            .acquire(ID)
            .await
            .map_err(|e| fill(&gettext("Cannot connect to the sound server: {}"), &[&e.user_text()]))?;
        self.read(ctx);
        self.shortcut_error = None;
        let file = self.store.load();
        self.saved = Some(file.clone());
        self.state = MuteState::from_file(&file);
        if self.state.muted {
            self.mute().await;
        } else {
            let (sources, _) = self.sources();
            let pending = self.state.plan_unmute(&sources);
            if self.state.claimed.as_ref().is_some_and(|c| !c.is_empty()) && !pending.is_empty() {
                self.release(pending).await;
            }
        }
        self.persist();
        self.remember();
        Ok(())
    }

    async fn stop(&mut self) {
        if self.state.muted {
            self.unmute().await;
        }
        self.hub.set_mic_muted(false);
        self.hub.release(ID);
    }

    async fn shutdown(&mut self) {
        // Open the microphones but keep the file: the next start mutes again.
        let (sources, _) = self.sources();
        if self.state.muted {
            self.write_all(self.state.plan_unmute(&sources), false).await;
        }
        self.hub.set_mic_muted(false);
        self.hub.release(ID);
    }

    async fn invoke(&mut self, ctx: &FeatureCtx<'_>, action: &str, args: Value) -> Result<Value, InvokeError> {
        let mut outcome = None;
        match action {
            "_audio" => self.on_audio(Change::from_args(&args)).await,
            _ if self.hub.server() == "reconnecting" => return Err(not_connected()),
            "toggle" | "mute" | "unmute" => outcome = Some(self.outcome_action(action).await),
            "set_option" => {
                let value = bool_arg(&args, "value")?;
                let key = match str_arg(&args, "name")? {
                    "show_indicator" => {
                        self.show_indicator = value;
                        MIC_SHOW_INDICATOR
                    }
                    "shortcut_enabled" => {
                        self.shortcut_enabled = value;
                        MIC_SHORTCUT_ENABLED
                    }
                    _ => return Err(invalid("name")),
                };
                ctx.set(&schema_id(ID), key, SettingValue::Bool(value));
            }
            "shortcut_status" => {
                let ok = bool_arg(&args, "ok")?;
                self.shortcut_error = (!ok).then(rejected_shortcut);
            }
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        let mut state = self.state();
        if let Some(outcome) = outcome {
            state.insert("outcome".into(), json!(outcome));
        }
        Ok(Value::Object(state))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read(ctx);
    }

    fn state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("server".into(), json!(self.hub.server()));
        m.insert("muted".into(), json!(self.state.muted));
        m.insert("show_indicator".into(), json!(self.show_indicator));
        m.insert("shortcut_enabled".into(), json!(self.shortcut_enabled));
        m.insert("shortcut".into(), json!(self.shortcut));
        m.insert("shortcut_error".into(), json!(self.shortcut_error));
        m
    }
}
```

Test notları: `an_outside_unmute_of_the_default_unmutes_everything` — `usb` varsayılandır ve sahiplenilmiştir; dışarıdan açılınca `FullUnmute` → `usb2` açılır (yalnızca hâlâ sessiz olan sahiplenilmiş). `MuteFile` importu testte `super::*` ile gelir.

Run: `cargo test -p ubikitd mic_mute` → Expected: PASS.

- [ ] **Step 4: Denetim ve commit**

`mic_mute.rs`'i POTFILES'a ekle; `make check-po` (yeni msgid yoksa değişiklik olmaz).

Run: `make check` → Expected: PASS.

```bash
git add crates/ubikitd po
git commit -m "feat(daemon): add Mute Microphone with a persistent mute state

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 11: Servis bağlama — ses özelliklerinin kaydı, `Testing` nesnesi, D-Bus entegrasyon testleri

Spec §7.2.4 (arka uç seçimi), §8.5, §13.3, D20.

**Files:**
- Create: `crates/ubikitd/src/audio/testing.rs`
- Modify: `crates/ubikitd/src/audio/mod.rs` (`pub mod testing;`), `crates/ubikitd/src/features/mod.rs`, `crates/ubikitd/src/app.rs`, `crates/ubikitd/src/main.rs`
- Modify: `crates/ubikitd/tests/dbus_api.rs`
- Remove: Görev 6–10'da eklenen bütün `#[allow(dead_code)]` öznitelikleri (`main.rs`, `features/mod.rs`, `features/timer.rs`'teki `GlibTimer`)

**Interfaces:**
- Consumes: Görev 6–10'daki tüm ses türleri ve özellikler.
- Produces:
  - `features::all(conn, tx) -> Built` — `pub struct Built { pub features: Vec<Box<dyn Feature>>, pub fake: Option<Rc<FakeBackend>> }`. `UBIKIT_AUDIO_BACKEND=fake` → `FakeBackend` (başlangıç durumu `UBIKIT_AUDIO_FAKE_FIXTURE` JSON metni, `Snapshot` biçimi; geçersizse boş + `warn`); aksi → `PulseBackend`. Tek `AudioHub` (`GlibTimer`) dört ses özelliğine paylaştırılır.
  - `Msg::Testing(TestingCall)`; `TestingCall::{Apply { ops: String, reply: oneshot::Sender<Result<String, String>> }, Calls(oneshot::Sender<String>)}`.
  - D-Bus: nesne `/io/github/furkan/Ubikit/Testing`, arayüz `io.github.furkan.Ubikit1.Testing`: `Apply(s ops_json) → s` (güncel anlık görüntü JSON'u; hata → `io.github.furkan.Ubikit1.Error.InvalidArgs`), `Calls() → s` (`[{op,id,value}]`, okununca boşalır). Yalnızca sahte arka uçta kaydedilir.

- [ ] **Step 1: `features/mod.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

pub mod args;
pub mod audio_priority;
pub mod gnome;
pub mod keep_awake;
pub mod mic_mute;
pub mod mixer;
pub mod output_switcher;
pub mod state_file;
pub mod timer;
#[cfg(test)]
pub mod test_support;

use std::rc::Rc;

use ubikit_core::feature::Feature;

use crate::app::Msg;
use crate::audio::fake::FakeBackend;
use crate::audio::hub::AudioHub;
use crate::audio::pulse::PulseBackend;
use crate::audio::{AudioBackend, Snapshot};
use state_file::JsonStateFile;
use timer::{GlibScheduler, GlibTimer};

pub struct Built {
    pub features: Vec<Box<dyn Feature>>,
    /// Set when `UBIKIT_AUDIO_BACKEND=fake`: the D-Bus Testing object drives it.
    pub fake: Option<Rc<FakeBackend>>,
}

fn audio_backend() -> (Rc<dyn AudioBackend>, Option<Rc<FakeBackend>>) {
    if std::env::var("UBIKIT_AUDIO_BACKEND").as_deref() != Ok("fake") {
        return (Rc::new(PulseBackend::new()), None);
    }
    let fixture = std::env::var("UBIKIT_AUDIO_FAKE_FIXTURE").unwrap_or_default();
    let snapshot = if fixture.trim().is_empty() {
        Snapshot::default()
    } else {
        serde_json::from_str(&fixture).unwrap_or_else(|e| {
            tracing::warn!("UBIKIT_AUDIO_FAKE_FIXTURE is not a valid snapshot: {e}");
            Snapshot::default()
        })
    };
    tracing::info!("using the fake audio backend");
    let fake = FakeBackend::new(snapshot);
    (fake.clone(), Some(fake))
}

pub fn all(conn: &zbus::Connection, tx: &async_channel::Sender<Msg>) -> Built {
    let (backend, fake) = audio_backend();
    let hub = AudioHub::new(backend, tx.clone(), Rc::new(GlibTimer));
    let features: Vec<Box<dyn Feature>> = vec![
        Box::new(keep_awake::KeepAwake::new(
            gnome::GnomeInhibitor::new(conn.clone()),
            GlibScheduler::new(tx.clone(), keep_awake::ID),
        )),
        Box::new(mixer::Mixer::new(
            hub.clone(),
            GlibScheduler::new(tx.clone(), mixer::ID),
            std::process::id(),
        )),
        Box::new(output_switcher::OutputSwitcher::new(hub.clone())),
        Box::new(audio_priority::AudioPriority::new(
            hub.clone(),
            GlibScheduler::new(tx.clone(), audio_priority::ID),
        )),
        Box::new(mic_mute::MicMute::new(
            hub,
            JsonStateFile::new(JsonStateFile::default_path()),
        )),
    ];
    Built { features, fake }
}
```

- [ ] **Step 2: `audio/testing.rs` ve `app.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! io.github.furkan.Ubikit1.Testing (§8.5): drives the fake audio backend
//! from D-Bus tests. Registered only with UBIKIT_AUDIO_BACKEND=fake.

use futures_channel::oneshot;

use crate::api::ApiError;
use crate::app::{Msg, TestingCall};

pub const PATH: &str = "/io/github/furkan/Ubikit/Testing";

pub struct Testing {
    tx: async_channel::Sender<Msg>,
}

impl Testing {
    pub fn new(tx: async_channel::Sender<Msg>) -> Self {
        Testing { tx }
    }
}

fn gone() -> ApiError {
    ApiError::Failed("the service is shutting down".into())
}

#[zbus::interface(name = "io.github.furkan.Ubikit1.Testing")]
impl Testing {
    async fn apply(&self, ops_json: String) -> Result<String, ApiError> {
        let (reply, response) = oneshot::channel();
        self.tx
            .send(Msg::Testing(TestingCall::Apply { ops: ops_json, reply }))
            .await
            .map_err(|_| gone())?;
        response.await.map_err(|_| gone())?.map_err(ApiError::InvalidArgs)
    }

    async fn calls(&self) -> Result<String, ApiError> {
        let (reply, response) = oneshot::channel();
        self.tx.send(Msg::Testing(TestingCall::Calls(reply))).await.map_err(|_| gone())?;
        response.await.map_err(|_| gone())
    }
}
```

(Bu test arayüzünün metinleri kullanıcıya gösterilmez; çevrilmez.)

`app.rs`: `Msg`'e `Testing(TestingCall)` varyantı ve

```rust
pub enum TestingCall {
    Apply {
        ops: String,
        reply: oneshot::Sender<Result<String, String>>,
    },
    Calls(oneshot::Sender<String>),
}
```

`serve()` içinde `Runtime::new` satırını şöyle değiştir:

```rust
    let built = features::all(&conn, &tx);
    let fake = built.fake.clone();
    if fake.is_some() {
        conn.object_server()
            .at(crate::audio::testing::PATH, crate::audio::testing::Testing::new(tx.clone()))
            .await?;
    }
    let mut runtime = Runtime::new(backend, built.features);
```

döngüye:

```rust
            Msg::Testing(call) => handle_testing(fake.as_deref(), call),
```

ve:

```rust
fn handle_testing(fake: Option<&crate::audio::fake::FakeBackend>, call: TestingCall) {
    let Some(fake) = fake else { return };
    match call {
        TestingCall::Apply { ops, reply } => {
            let result = serde_json::from_str::<Value>(&ops)
                .map_err(|e| e.to_string())
                .and_then(|ops| fake.apply_ops(&ops))
                .map(|()| fake.snapshot_json().to_string());
            let _ = reply.send(result);
        }
        TestingCall::Calls(reply) => {
            let _ = reply.send(serde_json::to_string(&fake.take_calls()).expect("calls serialize"));
        }
    }
}
```

`main.rs`, `features/mod.rs` ve `features/timer.rs`'teki tüm `#[allow(dead_code)]` satırlarını sil (`grep -rn 'allow(dead_code)' crates/ubikitd/src` boş dönmeli). Run: `cargo clippy -p ubikitd --all-targets -- -D warnings` → Expected: uyarı yok. (Kalan bir dead_code uyarısı gerçekten kullanılmayan bir öğeyi gösterir: kullanılmıyorsa sil.)

- [ ] **Step 3: D-Bus testlerini güncelle ve ekle (önce başarısız)**

`crates/ubikitd/tests/dbus_api.rs`:

1. `start()`'ı `start_in(state_dir: &Path)`'e dönüştür ve her zaman sahte ses arka ucunu kullan (testler gerçek sese asla dokunmaz). `start()` = `start_in(&temp_state("default"))`.

```rust
const FIXTURE: &str = r#"{
  "sinks": [
    {"id": "builtin", "description": "Built-in Audio", "card_props": {"device.form_factor": "internal"}},
    {"id": "spk", "description": "Ubikit Test Speakers"}
  ],
  "sources": [
    {"id": "builtin-mic", "description": "Built-in Mic", "muted": true},
    {"id": "usb-mic", "description": "USB Mic"}
  ],
  "streams": [
    {"id": 11, "props": {"application.id": "ubikit.test.a", "application.name": "Ubikit A"}, "sink": "builtin"}
  ],
  "default_sink": "builtin",
  "default_source": "usb-mic"
}"#;

fn temp_state(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ubikit-dbus-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
```

`Command` ortamına ekle: `.env("UBIKIT_AUDIO_BACKEND", "fake").env("UBIKIT_AUDIO_FAKE_FIXTURE", FIXTURE).env("XDG_STATE_HOME", state_dir)`.

2. Test proxy'si ve yardımcılar:

```rust
#[zbus::proxy(
    interface = "io.github.furkan.Ubikit1.Testing",
    default_service = "io.github.furkan.Ubikit1",
    default_path = "/io/github/furkan/Ubikit/Testing"
)]
trait Testing {
    fn apply(&self, ops_json: &str) -> zbus::Result<String>;
    fn calls(&self) -> zbus::Result<String>;
}

fn testing(conn: &zbus::blocking::Connection) -> TestingProxyBlocking<'static> {
    TestingProxyBlocking::new(conn).unwrap()
}

fn apply(t: &TestingProxyBlocking, ops: Value) -> Value {
    parse(t.apply(&ops.to_string()).unwrap())
}

/// Polls Calls() until one matches; returns everything seen so far.
fn wait_call(t: &TestingProxyBlocking, what: &str, ok: impl Fn(&Value) -> bool) -> Vec<Value> {
    let mut seen = Vec::new();
    wait_until(what, || {
        seen.extend(parse(t.calls().unwrap()).as_array().unwrap().iter().cloned());
        seen.iter().any(&ok)
    });
    seen
}

fn invoke(p: &UbikitProxyBlocking, feature: &str, action: &str, args: Value) -> Value {
    parse(p.invoke(feature, action, &args.to_string()).unwrap())
}

fn install(p: &UbikitProxyBlocking, id: &str) {
    p.set_installed(id, true).unwrap();
    wait_until(&format!("{id} running"), || state(p, id)["status"] == "running");
}
```

3. Mevcut testlerde: `catalog_and_api_version`'da `feature(&c, "mixer")["implemented"]` beklentisini `true` yap ve ekle: `assert_eq!(feature(&c, "switcher")["implemented"], false); assert_eq!(state(&p, "switcher"), json!({"status": "stopped"}));`; `errors_have_stable_names`'te `set_installed("mixer", true)` → `set_installed("switcher", true)`.

4. Yeni testler:

```rust
#[test]
fn mixer_state_and_app_volume() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "mixer");
    let s = state(&p, "mixer");
    for key in ["server", "output", "input", "apps", "app_list", "options"] {
        assert!(s.get(key).is_some(), "{key}");
    }
    assert_eq!(s["output"]["current"], "builtin");
    assert_eq!(s["apps"][0]["key"], "ubikit.test.a");
    t.calls().unwrap();

    invoke(&p, "mixer", "set_app_volume", json!({"key": "ubikit.test.a", "volume": 0.5}));
    wait_call(&t, "the gain write", |c| c["op"] == "set_stream_gain" && c["id"] == "11" && c["value"] == 0.5);
    wait_until("app-volumes saved", || {
        let e = parse(p.export_settings().unwrap());
        e["keys"]["io.github.furkan.Ubikit.mixer/app-volumes"] == r#"{"ubikit.test.a":0.5}"#
    });
    invoke(&p, "mixer", "reset_app_volume", json!({"key": "ubikit.test.a"}));
    wait_until("app-volumes cleared", || {
        let e = parse(p.export_settings().unwrap());
        e["keys"]["io.github.furkan.Ubikit.mixer/app-volumes"] == "{}"
    });
}

#[test]
fn switching_the_output_clears_routes_or_reports_failure() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "mixer");
    invoke(&p, "mixer", "set_app_output", json!({"key": "ubikit.test.a", "id": "spk"}));
    apply(&t, json!([{"op": "fail", "method": "set_default", "times": 1}]));
    let s = invoke(&p, "mixer", "set_output", json!({"id": "spk"}));
    assert!(s["output"]["error"].as_str().unwrap().starts_with("Could not switch: "));
    assert_eq!(s["apps"][0]["output"], "spk");
    t.calls().unwrap();
    let s = invoke(&p, "mixer", "set_output", json!({"id": "spk"}));
    assert_eq!(s["output"]["error"], json!(null));
    assert_eq!(s["apps"][0]["output"], "");
    wait_call(&t, "the target to be cleared", |c| c["op"] == "clear_stream_target" && c["id"] == "11");
}

#[test]
fn output_switcher_cycles_and_fails_without_outputs() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "sound_output_switcher");
    invoke(&p, "sound_output_switcher", "set_selected", json!({"id": "spk", "selected": true}));
    invoke(&p, "sound_output_switcher", "set_selected", json!({"id": "builtin", "selected": true}));
    let r = invoke(&p, "sound_output_switcher", "cycle", json!({}));
    assert_eq!(r["outcome"]["device"]["id"], "spk");
    let r = invoke(&p, "sound_output_switcher", "cycle", json!({}));
    assert_eq!(r["outcome"]["device"]["id"], "builtin");
    apply(&t, json!([{"op": "remove_sink", "id": "spk"}, {"op": "remove_sink", "id": "builtin"}]));
    let r = invoke(&p, "sound_output_switcher", "cycle", json!({}));
    assert_eq!(r["outcome"]["failed"], true);
    assert_eq!(r["error"], "Select at least one available output.");
}

#[test]
fn priority_switches_on_connect_but_not_on_manual_choice() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "audio_priority");
    // Seeded: builtin (current) first. Put a new device on top.
    apply(&t, json!([{"op": "add_sink", "device": {"id": "usb", "description": "USB Headset", "card_props": {"device.bus": "usb"}}}]));
    wait_until("usb placed", || {
        state(&p, "audio_priority")["output"]["devices"].as_array().unwrap().iter().any(|d| d["id"] == "usb")
    });
    t.calls().unwrap();
    invoke(&p, "audio_priority", "move", json!({"kind": "output", "id": "usb", "index": 0}));
    wait_call(&t, "switch to usb", |c| c["op"] == "set_default" && c["id"] == "usb");
    apply(&t, json!([{"op": "set_default", "dir": "output", "id": "builtin"}]));
    std::thread::sleep(Duration::from_millis(600));
    let calls = parse(t.calls().unwrap());
    assert!(calls.as_array().unwrap().iter().all(|c| c["op"] != "set_default"), "{calls}");
}

#[test]
fn microphone_mute_survives_a_restart() {
    guard!();
    let dir = temp_state("mic");
    {
        let (mut daemon, conn) = start_in(&dir);
        let p = proxy(&conn);
        let t = testing(&conn);
        install(&p, "mic_mute");
        let r = invoke(&p, "mic_mute", "toggle", json!({}));
        assert_eq!(r["outcome"], "muted");
        let calls = wait_call(&t, "usb-mic muted", |c| c["op"] == "set_mute" && c["id"] == "usb-mic");
        assert!(calls.iter().all(|c| c["id"] != "builtin-mic"), "already muted mics are not claimed");
        assert!(daemon.terminate().success());
    }
    let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("ubikit/mic-mute.json")).unwrap()).unwrap();
    assert_eq!(file, json!({"version": 1, "muted": true, "claimed": ["usb-mic"]}));
    let (_daemon, conn) = start_in(&dir);
    let p = proxy(&conn);
    let t = testing(&conn);
    // The memory GSettings backend forgot the install; the state file did not.
    install(&p, "mic_mute");
    assert_eq!(state(&p, "mic_mute")["muted"], true);
    wait_call(&t, "re-mute after restart", |c| c["op"] == "set_mute" && c["id"] == "usb-mic" && c["value"]["muted"] == true);
}

#[test]
fn internal_actions_are_rejected_from_outside() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    install(&p, "mixer");
    let err = p.invoke("mixer", "_audio", "{}").unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidArgs"));
}

#[test]
fn a_lost_sound_server_shows_reconnecting() {
    guard!();
    let (_daemon, conn) = start();
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "mixer");
    apply(&t, json!([{"op": "disconnect"}]));
    wait_until("reconnecting", || state(&p, "mixer")["server"] == "reconnecting");
    assert_eq!(
        error_name(p.invoke("mixer", "set_output", r#"{"id":"spk"}"#).unwrap_err()),
        format!("{ERR}.Failed")
    );
    apply(&t, json!([{"op": "reconnect"}]));
    wait_until("connected", || state(&p, "mixer")["server"] == "connected");
}
```

`daemon.terminate()` için `Daemon`'ın ilk alanı `child` zaten var; `start_in` ilk değer olarak `(Daemon, Connection)` döndürür. `error_name`'in imzası mevcut testteki gibidir.

Run: `make test` → Expected: önce Step 1–2 olmadan FAIL; tümü uygulandıktan sonra tüm `dbus_api` testleri PASS.

- [ ] **Step 4: Tam denetim ve commit**

Run: `make check` → Expected: PASS.

```bash
git add crates/ubikitd
git commit -m "feat(daemon): register the sound features and add the fake-audio Testing object

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 12: Eklenti — istemci eklemeleri ve saf görünüm modelleri (gjs testli)

Spec §9.1 (`dbus/client.js`), §9.2 (model kuralları), §9.2.4 (`parsePercent`), §9.3, §9.6 (istenen kısayol kümesi), §13.5. UI bu görevde değişmez; Görev 13 bu modelleri kullanır.

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/mixer-model.js`
- Modify: `extension/ubikit@furkan.github.io/panel/model.js`, `extension/ubikit@furkan.github.io/dbus/client.js`
- Modify: `tests/extension/run.js`

**Interfaces:**
- Produces (`panel/model.js`, ek):
  ```js
  export const KEYBINDINGS = [
      {feature: 'mic_mute', key: 'ubikit-mic-mute-shortcut', schema: 'io.github.furkan.Ubikit.mic-mute'},
      {feature: 'sound_output_switcher', key: 'ubikit-output-switcher-shortcut', schema: 'io.github.furkan.Ubikit.sound-output-switcher'},
  ];
  export function wantedKeybindings(states /* Map<id, state> */) → Array<KEYBINDINGS entry>
  export function formatAccelerator(accel /* '<Control><Alt><Super>m' */) → 'Ctrl+Alt+Super+M' | null
  export function micRowModel(state) → {kind: 'error', message} | {kind: 'ok', muted, sensitive, shortcut: string|null, indicator: boolean}
  export function shouldReport(last /* {text, time}|null */, text, now /* ms */) → boolean   // aynı metin 5 s içinde tekrar bildirilmez
  ```
- Produces (`panel/mixer-model.js`):
  ```js
  export const SILENT = 0.001;
  export function parsePercent(text, max /* 100|200 */) → number|null        // kesir: "75" → 0.75
  export function percentOf(value) → integer                                  // Math.round(value*100)
  export function isBoost(value) → boolean                                   // percentOf > 100
  export function showReset(value) → boolean                                 // percentOf !== 100
  export function outputPicker(output) → {button: {kind: 'device'|'unavailable', name}, options: [{id, name, current, checked}], empty}
  export function inputPicker(input) → {button: {kind: 'default'|'device'|'unavailable', name}, options: [{id, kind: 'default'|'device'|'unavailable', name, current, checked}], unavailable, empty}
  export function appRow(app, outputs /* output.devices */) → {key, name, icon, volume, percent, boost, showReset, muted, playing, pinned, persistent,
                                                                output: {button: {kind: 'default'|'device'|'unavailable', name}, options: [...]}, routeMissing}
  export function appListSummary(appList) → {kind: 'all'} | {kind: 'hidden', count}
  export function mixerModel(state) → {kind: 'reconnecting'} | {kind: 'error', message} | {kind: 'ok', output, input: {...picker, volume, muted, locked, error}, outputVolume, outputMuted, outputError, apps: [appRow], empty, appList: {summary, rows}, options}
  export function mixerSections(installed /* Set<id> */) → {mixer: boolean, switcher: 'embedded'|'standalone'|null, priority: 'embedded'|'standalone'|null}
  export function structureKey(model) → string                              // yapı değişmedikçe aynı (değerler hariç)
  ```
- Produces (`dbus/client.js`): IFACE'e `GetState(s) → s`; `invoke(feature, action, args)` artık ayrıştırılmış dönüşü (`object`) ya da hata durumunda `null` döndürür; hata bildirimi `shouldReport` ile kısılır; `getState(feature) → Promise<object|null>`.

- [ ] **Step 1: Testleri yaz (önce başarısız)**

`tests/extension/run.js`'teki mevcut `model.js` import satırını şu iki satırla **değiştir** (aynı adı iki kez içe aktarmak sözdizimi hatasıdır):

```js
import {buildPanelModel, formatAccelerator, formatUntil, micRowModel, shouldReport, TABS, wantedKeybindings}
    from '../../extension/ubikit@furkan.github.io/panel/model.js';
import {appListSummary, appRow, inputPicker, isBoost, mixerModel, mixerSections, outputPicker, parsePercent,
    percentOf, showReset, structureKey} from '../../extension/ubikit@furkan.github.io/panel/mixer-model.js';
```

ve `if (failures > 0)` satırından önce:

```js
test('parsePercent matches the core vectors', () => {
    eq(parsePercent('75', 200), 0.75);
    eq(parsePercent('75%', 200), 0.75);
    eq(parsePercent(' 75 % ', 200), 0.75);
    eq(parsePercent('7,5', 200), 0.075);
    eq(parsePercent('250', 200), 2);
    eq(parsePercent('250', 100), 1);
    eq(parsePercent('-5', 200), 0);
    for (const bad of ['', '%', 'abc', 'NaN', 'inf', 'Infinity', '1e999', '5 5', '0x10'])
        eq(parsePercent(bad, 200), null);
});

test('percent, boost and reset', () => {
    eq(percentOf(0.996), 100);
    eq(isBoost(1.004), false);
    eq(isBoost(1.006), true);
    eq(showReset(1.0), false);
    eq(showReset(0.5), true);
});

const OUTPUTS = [
    {id: 'builtin', name: 'Built-in Audio', current: true, headphones: false},
    {id: 'spk', name: 'Speakers', current: false, headphones: false},
];

test('output picker marks the current device', () => {
    const m = outputPicker({devices: OUTPUTS, current: 'builtin'});
    eq(m.button, {kind: 'device', name: 'Built-in Audio'});
    eq(m.options.map(o => [o.id, o.current, o.checked]), [['builtin', true, true], ['spk', false, false]]);
    eq(m.empty, false);
    eq(outputPicker({devices: [], current: null}).button.kind, 'unavailable');
    eq(outputPicker({devices: [], current: null}).empty, true);
});

test('input picker keeps an unavailable preference', () => {
    const m = inputPicker({devices: [{id: 'mic', name: 'Mic', current: true}], selected: 'usb',
        preferred_unavailable: true});
    eq(m.options.map(o => [o.kind, o.id, o.checked]),
        [['default', '', false], ['device', 'mic', false], ['unavailable', 'usb', true]]);
    eq(m.button.kind, 'unavailable');
    eq(m.unavailable, true);
    eq(inputPicker({devices: [], selected: '', preferred_unavailable: false}).button.kind, 'default');
});

test('app row: boost, reset, muted and a missing route', () => {
    const r = appRow({key: 'a', persistent: true, name: 'A', icon: null, volume: 1.5, muted: false, playing: true,
        pinned: false, output: 'gone', output_available: false, streams: 1}, OUTPUTS);
    eq([r.percent, r.boost, r.showReset, r.routeMissing], [150, true, true, true]);
    eq(r.output.button.kind, 'unavailable');
    eq(r.output.options.map(o => [o.kind, o.id, o.checked]),
        [['default', '', false], ['device', 'builtin', false], ['device', 'spk', false], ['unavailable', 'gone', true]]);
    const d = appRow({key: 'b', persistent: true, name: 'B', icon: null, volume: 1, muted: true, playing: false,
        pinned: true, output: '', output_available: true, streams: 2}, OUTPUTS);
    eq([d.showReset, d.muted, d.output.button.kind], [false, true, 'default']);
});

test('apps in the list summary', () => {
    eq(appListSummary([{key: 'a', name: 'A', hidden: false}]), {kind: 'all'});
    eq(appListSummary([{key: 'a', name: 'A', hidden: true}, {key: 'b', name: 'B', hidden: true}]),
        {kind: 'hidden', count: 2});
});

const MIXER = {
    status: 'running', server: 'connected',
    output: {devices: OUTPUTS, current: 'builtin', volume: 0.58, muted: false, error: null},
    input: {devices: [], selected: '', preferred_unavailable: false, priority_active: false, volume: null,
        muted: false, locked: true, error: null},
    apps: [], app_list: [],
    options: {hide_inactive_apps: false, lower_volume_on_headphones_disconnect: false,
        headphones_disconnect_volume_percent: 25},
};

test('mixer model: locked input, empty list, reconnecting, error', () => {
    const m = mixerModel(MIXER);
    eq([m.kind, m.empty, m.input.locked, m.outputVolume], ['ok', true, true, 0.58]);
    eq(mixerModel({...MIXER, server: 'reconnecting'}).kind, 'reconnecting');
    eq(mixerModel({status: 'error', message: 'boom'}), {kind: 'error', message: 'boom'});
});

test('structure key ignores values but not structure', () => {
    const app = {key: 'a', persistent: true, name: 'A', icon: null, volume: 1, muted: false, playing: true,
        pinned: false, output: '', output_available: true, streams: 1};
    const a = structureKey(mixerModel({...MIXER, apps: [app]}));
    const b = structureKey(mixerModel({...MIXER, apps: [{...app, volume: 0.3, playing: false}]}));
    const c = structureKey(mixerModel({...MIXER, apps: [{...app, pinned: true}]}));
    eq(a === b, true);
    eq(a === c, false);
});

test('mixer sections embed the switcher and priority', () => {
    eq(mixerSections(new Set(['mixer', 'sound_output_switcher'])),
        {mixer: true, switcher: 'embedded', priority: null});
    eq(mixerSections(new Set(['audio_priority'])), {mixer: false, switcher: null, priority: 'standalone'});
});

test('keybindings follow running features with the shortcut on', () => {
    const states = new Map([
        ['mic_mute', {status: 'running', shortcut_enabled: true}],
        ['sound_output_switcher', {status: 'running', shortcut_enabled: false}],
    ]);
    eq(wantedKeybindings(states).map(k => k.key), ['ubikit-mic-mute-shortcut']);
    states.set('mic_mute', {status: 'stopped'});
    eq(wantedKeybindings(states), []);
});

test('formatAccelerator', () => {
    eq(formatAccelerator('<Control><Alt><Super>m'), 'Ctrl+Alt+Super+M');
    eq(formatAccelerator('<Primary><Shift>F10'), 'Ctrl+Shift+F10');
    eq(formatAccelerator(''), null);
    eq(formatAccelerator(undefined), null);
});

test('mic row model', () => {
    eq(micRowModel({status: 'running', muted: true, shortcut_enabled: true, shortcut: ['<Control><Alt><Super>m'],
        show_indicator: true}),
    {kind: 'ok', muted: true, sensitive: true, shortcut: 'Ctrl+Alt+Super+M', indicator: true});
    eq(micRowModel({status: 'running', muted: false, shortcut_enabled: false, shortcut: [], show_indicator: true}).shortcut,
        null);
    eq(micRowModel({status: 'error', message: 'x'}), {kind: 'error', message: 'x'});
    eq(micRowModel({status: 'stopped'}).sensitive, false);
    eq(micRowModel({status: 'running', server: 'reconnecting', muted: false}).sensitive, false);
});

test('errors repeat only after 5 s', () => {
    eq(shouldReport(null, 'a', 0), true);
    eq(shouldReport({text: 'a', time: 0}, 'a', 4999), false);
    eq(shouldReport({text: 'a', time: 0}, 'a', 5000), true);
    eq(shouldReport({text: 'a', time: 0}, 'b', 1), true);
});
```

Run: `make test-extension` → Expected: import hatasıyla FAIL.

- [ ] **Step 2: `panel/model.js` eklemeleri**

```js
export const KEYBINDINGS = [
    {feature: 'mic_mute', key: 'ubikit-mic-mute-shortcut', schema: 'io.github.furkan.Ubikit.mic-mute'},
    {feature: 'sound_output_switcher', key: 'ubikit-output-switcher-shortcut',
        schema: 'io.github.furkan.Ubikit.sound-output-switcher'},
];

/** Keybindings to register: running features with their shortcut switched on. */
export function wantedKeybindings(states) {
    return KEYBINDINGS.filter(k => {
        const s = states.get(k.feature);
        return s?.status === 'running' && s.shortcut_enabled === true;
    });
}

const MODIFIER_NAMES = {Control: 'Ctrl', Primary: 'Ctrl', Ctrl: 'Ctrl', Alt: 'Alt', Super: 'Super', Shift: 'Shift',
    Meta: 'Meta', Hyper: 'Hyper'};

/** '<Control><Alt><Super>m' → 'Ctrl+Alt+Super+M'. */
export function formatAccelerator(accel) {
    if (!accel)
        return null;
    const parts = [];
    let rest = accel;
    for (let m = rest.match(/^<([^>]+)>/); m; m = rest.match(/^<([^>]+)>/)) {
        parts.push(MODIFIER_NAMES[m[1]] ?? m[1]);
        rest = rest.slice(m[0].length);
    }
    if (!rest)
        return null;
    parts.push(rest.length === 1 ? rest.toUpperCase() : rest[0].toUpperCase() + rest.slice(1));
    return parts.join('+');
}

/** The Controls tab row of Mute Microphone. */
export function micRowModel(state) {
    if (state?.status === 'error')
        return {kind: 'error', message: state.message ?? ''};
    const running = state?.status === 'running' && state.server !== 'reconnecting';
    return {
        kind: 'ok',
        muted: running && state.muted === true,
        sensitive: running,
        shortcut: running && state.shortcut_enabled ? formatAccelerator(state.shortcut?.[0]) : null,
        indicator: state?.show_indicator !== false,
    };
}

/** Error notifications: the same text at most once per 5 s. */
export function shouldReport(last, text, now) {
    return !last || last.text !== text || now - last.time >= 5000;
}
```

- [ ] **Step 3: `panel/mixer-model.js`**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Pure view models for the Mixer tab. No GNOME imports, so gjs can test it.

export const SILENT = 0.001;
const NUMBER = /^[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?$/;

/** Same rules as ubikit_core::sound::percent::parse_percent. */
export function parsePercent(text, max) {
    let t = String(text ?? '').trim();
    if (t.endsWith('%'))
        t = t.slice(0, -1).trim();
    t = t.replace(',', '.');
    if (!NUMBER.test(t))
        return null;
    const n = Number(t);
    if (!Number.isFinite(n))
        return null;
    return Math.min(Math.max(n / 100, 0), max / 100);
}

export function percentOf(value) {
    return Math.round((value ?? 0) * 100);
}

export function isBoost(value) {
    return percentOf(value) > 100;
}

export function showReset(value) {
    return percentOf(value) !== 100;
}

export function outputPicker(output) {
    const devices = output?.devices ?? [];
    const current = devices.find(d => d.id === output?.current);
    return {
        button: current ? {kind: 'device', name: current.name} : {kind: 'unavailable', name: null},
        options: devices.map(d => ({id: d.id, name: d.name, current: d.current, checked: d.id === output.current})),
        empty: devices.length === 0,
    };
}

export function inputPicker(input) {
    const devices = input?.devices ?? [];
    const selected = input?.selected ?? '';
    const options = [{id: '', kind: 'default', name: null, current: false, checked: selected === ''}];
    for (const d of devices)
        options.push({id: d.id, kind: 'device', name: d.name, current: d.current, checked: d.id === selected});
    const unavailable = input?.preferred_unavailable === true;
    if (unavailable)
        options.push({id: selected, kind: 'unavailable', name: null, current: false, checked: true});
    let button = {kind: 'default', name: null};
    if (unavailable)
        button = {kind: 'unavailable', name: null};
    else if (selected !== '')
        button = {kind: 'device', name: devices.find(d => d.id === selected)?.name ?? selected};
    return {button, options, unavailable, empty: devices.length === 0};
}

export function appRow(app, outputs) {
    const options = [{id: '', kind: 'default', name: null, current: false, checked: app.output === ''}];
    for (const d of outputs ?? [])
        options.push({id: d.id, kind: 'device', name: d.name, current: d.current, checked: d.id === app.output});
    const routeMissing = app.output !== '' && app.output_available === false;
    if (routeMissing)
        options.push({id: app.output, kind: 'unavailable', name: null, current: false, checked: true});
    let button = {kind: 'default', name: null};
    if (routeMissing)
        button = {kind: 'unavailable', name: null};
    else if (app.output !== '')
        button = {kind: 'device', name: (outputs ?? []).find(d => d.id === app.output)?.name ?? app.output};
    return {
        key: app.key, name: app.name, icon: app.icon, volume: app.volume, percent: percentOf(app.volume),
        boost: isBoost(app.volume), showReset: showReset(app.volume), muted: app.muted === true,
        playing: app.playing === true, pinned: app.pinned === true, persistent: app.persistent === true,
        output: {button, options}, routeMissing,
    };
}

export function appListSummary(appList) {
    const count = (appList ?? []).filter(a => a.hidden).length;
    return count === 0 ? {kind: 'all'} : {kind: 'hidden', count};
}

export function mixerModel(state) {
    if (state?.status === 'error')
        return {kind: 'error', message: state.message ?? ''};
    if (state?.server === 'reconnecting')
        return {kind: 'reconnecting'};
    const output = state?.output ?? {};
    const input = state?.input ?? {};
    const apps = (state?.apps ?? []).map(a => appRow(a, output.devices));
    return {
        kind: 'ok',
        output: outputPicker(output),
        outputVolume: Math.min(output.volume ?? 0, 1),
        outputMuted: output.muted === true || (output.volume ?? 0) <= SILENT,
        outputHasVolume: output.volume !== null && output.volume !== undefined,
        outputError: output.error ?? null,
        input: {
            ...inputPicker(input),
            volume: input.volume ?? null,
            muted: input.muted === true || (input.volume ?? 0) <= SILENT,
            locked: input.locked === true,
            error: input.error ?? null,
            priorityActive: input.priority_active === true,
        },
        apps,
        empty: apps.length === 0,
        appList: {summary: appListSummary(state?.app_list), rows: state?.app_list ?? []},
        options: state?.options ?? {},
    };
}

export function mixerSections(installed) {
    const mixer = installed.has('mixer');
    const place = id => {
        if (!installed.has(id))
            return null;
        return mixer ? 'embedded' : 'standalone';
    };
    return {mixer, switcher: place('sound_output_switcher'), priority: place('audio_priority')};
}

/** Changes only when rows, pickers or sections change, not when values move. */
export function structureKey(model) {
    if (model.kind !== 'ok')
        return model.kind;
    return JSON.stringify([
        model.output.options.map(o => [o.id, o.current]),
        model.input.options.map(o => [o.kind, o.id, o.current]),
        model.outputHasVolume, model.input.volume === null,
        model.apps.map(a => [a.key, a.pinned, a.persistent, a.routeMissing,
            a.output.options.map(o => [o.kind, o.id])]),
        model.appList.rows.map(r => [r.key, r.hidden]),
        model.options.lower_volume_on_headphones_disconnect === true,
    ]);
}
```

- [ ] **Step 4: `dbus/client.js`**

IFACE'e ekle:

```xml
    <method name="GetState"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
```

Sınıfa `this._lastError = null;` (constructor) ve `import {shouldReport} from '../panel/model.js';`. `invoke` ve yeni `getState`:

```js
    _report(message) {
        const now = GLib.get_monotonic_time() / 1000;
        if (!shouldReport(this._lastError, message, now))
            return;
        this._lastError = {text: message, time: now};
        this._callbacks.onError(message);
    }

    /** Parsed result, or null after reporting the error. */
    async invoke(feature, action, args = {}) {
        if (!this._proxy || this._versionMismatch())
            return null;
        try {
            const [json] = await this._proxy.InvokeAsync(feature, action, JSON.stringify(args));
            return JSON.parse(json);
        } catch (e) {
            if (this._destroyed)
                return null;
            this._report(messageOf(e));
            this.refresh();
            return null;
        }
    }

    async getState(feature) {
        if (!this._proxy || this._versionMismatch())
            return null;
        try {
            const [json] = await this._proxy.GetStateAsync(feature);
            return JSON.parse(json);
        } catch (e) {
            console.warn(`Ubikit: ${e.message}`);
            return null;
        }
    }
```

`openSettings`'teki `this._callbacks.onError(messageOf(e))` → `this._report(messageOf(e))`.

- [ ] **Step 5: Çalıştır ve commit**

Run: `make test-extension && npx --no-install eslint extension tests/extension` → Expected: tüm `ok -` satırları, `FAIL` yok; eslint temiz.

Run: `make check` → Expected: PASS.

```bash
git add extension tests/extension
git commit -m "feat(extension): add sound view models, keybinding model and client additions

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 13: Eklenti — Mixer sekmesi, mikrofon satırı ve göstergesi, kısayollar ve OSD

Spec §9 (tamamı). Bu görev Görev 12'nin saf modellerini Shell bileşenlerine bağlar. Kısayol/OSD kodu (Shell API'leri plan başında doğrulandı) tam verilmiştir; bileşen yerleşimi kesin tarif + kilit kod parçalarıyla verilir.

**Files:**
- Create: `extension/ubikit@furkan.github.io/shortcuts.js`
- Create: `extension/ubikit@furkan.github.io/panel/sound-widgets.js`, `panel/mixer.js`, `panel/switcher.js`, `panel/priority.js`
- Create: `extension/ubikit@furkan.github.io/icons/ubikit-boost-symbolic.svg`
- Modify: `extension/ubikit@furkan.github.io/panel/indicator.js`, `stylesheet.css`
- Modify: `po/POTFILES` (+ `shortcuts.js`, `panel/sound-widgets.js`, `panel/mixer.js`, `panel/switcher.js`, `panel/priority.js`), `po/tr.po`

**Interfaces:**
- Consumes: Görev 12'nin `model.js` (`wantedKeybindings`, `formatAccelerator`, `micRowModel`, `KEYBINDINGS`) ve `mixer-model.js` dışa aktarımları; `UbikitClient.invoke()` (ayrıştırılmış dönüş), `openSettings(page)`.
- Produces:
  - `shortcuts.js`: `ShortcutManager` (`constructor(extension, client)`, `update(states: Map)`, `removeAll()`, `destroy()`), `showOsd(iconName, label)`, `showMicOutcome(outcome)`, `showSwitchOutcome(result)`.
  - `panel/mixer.js`: `MixerView` (`constructor({client, extension, section /* PopupMenuSection */})`, `update(states: Map, installed: Set<string>)`, `destroy()`).
  - `panel/switcher.js`: `buildSwitcherSection(section, state, client)`; `panel/priority.js`: `buildPrioritySection(section, state, client)`; `panel/sound-widgets.js`: `Collapsible`, `InlinePicker`, `PercentLabel`, `VolumeRow`, `AppRow`, `closeOpenPicker()`.
- D-Bus eylemleri (Görev 8–10): mixer `set_output, set_output_volume, set_input, set_input_volume, set_app_volume, toggle_app_mute, reset_app_volume, set_app_output, set_app_pinned, move_app, set_app_hidden, set_option, retry`; değiştirici `cycle, set_shortcut_enabled, set_selected`; öncelik `set_enabled, move`; mic `toggle, retry`.

- [ ] **Step 1: `shortcuts.js` (tam)**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Global shortcuts of the sound features and their on-screen feedback.
// Wayland gives no app-level key grabs, so the shell registers them.
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {wantedKeybindings} from './panel/model.js';

/** GNOME 46: show(monitorIndex, icon, label, level, maxLevel); -1 = every monitor. */
export function showOsd(iconName, label) {
    Main.osdWindowManager.show(-1, Gio.ThemedIcon.new(iconName), label, null);
}

export function showMicOutcome(outcome) {
    switch (outcome) {
    case 'muted':
        showOsd('microphone-disabled-symbolic', _('Microphone muted'));
        break;
    case 'unmuted':
        showOsd('audio-input-microphone-symbolic', _('Microphone on'));
        break;
    case 'partial_mute':
        showOsd('dialog-warning-symbolic', _('Some microphones could not be muted'));
        break;
    case 'partial_unmute':
        showOsd('dialog-warning-symbolic', _('Some microphones are still muted'));
        break;
    }
}

/** `result` is the cycle action's return value (state + outcome). */
export function showSwitchOutcome(result) {
    const outcome = result?.outcome;
    if (!outcome)
        return;
    if (outcome.switched && outcome.device) {
        showOsd(outcome.device.headphones ? 'audio-headphones-symbolic' : 'audio-speakers-symbolic',
            outcome.device.name);
    } else if (outcome.failed) {
        showOsd('dialog-warning-symbolic', result.error ?? _('Select at least one available output.'));
    }
}

export class ShortcutManager {
    constructor(extension, client) {
        this._extension = extension;
        this._client = client;
        this._bound = new Map();     // key → entry
        this._failed = new Set();    // keys Mutter refused; retried when the setting changes
        this._settings = new Map();  // schema id → {settings, ids: []}
        this._states = new Map();
    }

    _settingsFor(entry) {
        let slot = this._settings.get(entry.schema);
        if (!slot) {
            try {
                slot = {settings: this._extension.getSettings(entry.schema), ids: []};
            } catch (e) {
                console.warn(`Ubikit: ${entry.schema} is not installed: ${e.message}`);
                return null;
            }
            this._settings.set(entry.schema, slot);
        }
        if (!slot.ids.some(([key]) => key === entry.key)) {
            const id = slot.settings.connect(`changed::${entry.key}`, () => {
                this._failed.delete(entry.key);
                this.update(this._states);
            });
            slot.ids.push([entry.key, id]);
        }
        return slot.settings;
    }

    /** Adds and removes keybindings so they match the running features. */
    update(states) {
        this._states = states;
        const wanted = new Map(wantedKeybindings(states).map(entry => [entry.key, entry]));
        for (const key of [...this._bound.keys()]) {
            if (!wanted.has(key)) {
                Main.wm.removeKeybinding(key);
                this._bound.delete(key);
            }
        }
        for (const key of [...this._failed]) {
            if (!wanted.has(key))
                this._failed.delete(key);
        }
        for (const [key, entry] of wanted) {
            if (this._bound.has(key) || this._failed.has(key))
                continue;
            const settings = this._settingsFor(entry);
            if (!settings)
                continue;
            const action = Main.wm.addKeybinding(key, settings, Meta.KeyBindingFlags.IGNORE_AUTOREPEAT,
                Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW | Shell.ActionMode.POPUP,
                () => this._activate(entry.feature));
            const ok = action !== Meta.KeyBindingAction.NONE;
            if (ok)
                this._bound.set(key, entry);
            else
                this._failed.add(key);
            const reportedOk = (states.get(entry.feature)?.shortcut_error ?? null) === null;
            if (reportedOk !== ok)
                this._client.invoke(entry.feature, 'shortcut_status', {ok});
        }
    }

    async _activate(feature) {
        if (feature === 'mic_mute') {
            const result = await this._client.invoke('mic_mute', 'toggle');
            if (result)
                showMicOutcome(result.outcome);
        } else {
            const result = await this._client.invoke('sound_output_switcher', 'cycle');
            if (result)
                showSwitchOutcome(result);
        }
    }

    /** Service gone: drop every binding (they come back with the next state). */
    removeAll() {
        for (const key of this._bound.keys())
            Main.wm.removeKeybinding(key);
        this._bound.clear();
        this._failed.clear();
    }

    destroy() {
        this.removeAll();
        for (const {settings, ids} of this._settings.values()) {
            for (const [, id] of ids)
                settings.disconnect(id);
        }
        this._settings.clear();
    }
}
```

- [ ] **Step 2: `panel/sound-widgets.js`**

Tüm bileşenler `GObject.registerClass` ile tanımlanır; metinler `_()` ile. Kilit kurallar ve parçalar:

- **`closeOpenPicker()`**: modül düzeyindeki `let openPicker = null;` açık `InlinePicker`'ı kapatır (aynı anda tek seçici, §9.2).
- **`Collapsible`** (`PopupMenu.PopupBaseMenuItem` + gövde `PopupMenu.PopupMenuSection`): `constructor({id, title, icon})`; başlıkta `St.Label` + sağda `St.Icon({icon_name: 'pan-end-symbolic'})`; açıkken ok `pivot_point = new Graphene.Point({x: 0.5, y: 0.5}); rotation_angle_z = 90`. Açık/kapalı durum modül düzeyindeki `const expandedState = new Map()`'de oturum boyunca tutulur (`id` anahtarı). `activate` olayını ezerek menünün kapanmasını engelle: `activate(event) { this.toggle(); }` (üst sınıfı çağırma). Gövde `body` özelliğiyle dışarı verilir; `body.actor.visible = expanded`.
- **`InlinePicker`** (`PopupMenu.PopupBaseMenuItem`, `reactive: false`): sol `St.Icon` + ikincil renkli `St.Label` başlık ("Output"/"Microphone"), sağda `St.Button` (`St.BoxLayout` içinde `St.Label` — `clutter_text.ellipsize = Pango.EllipsizeMode.MIDDLE`, en çok `13em` — ve `pan-down-symbolic`). Düğme altındaki seçenekler ayrı bir `PopupMenuSection`'dadır (`options` özelliği); düğmeye basınca `closeOpenPicker()` + aç/kapa. `setOptions(list)` her seçenek için `PopupMenu.PopupMenuItem(label)` oluşturur, `item.setOrnament(o.checked ? PopupMenu.Ornament.CHECK : PopupMenu.Ornament.NONE)`; `activate` → `onSelect(o.id)` ve seçiciyi kapat. Etiketler: `kind === 'default'` → `_('Default')`; `'unavailable'` → `_('Output unavailable')` / `_('Microphone unavailable')` (kurucuya `unavailableLabel` verilir); cihaz → `o.current ? _('%s (current)').replace('%s', o.name) : o.name`. Boş liste: tek duyarsız satır (`emptyLabel`: `_('No outputs found')` / `_('No microphones found')`).
- **`PercentLabel`** (`St.Bin`): görüntü kipinde `St.Button({label: '75%'})`; tıklanınca bir `St.Entry` ile değiştirilir. Tam kod:

```js
export const PercentLabel = GObject.registerClass({
    Signals: {'committed': {param_types: [GObject.TYPE_DOUBLE]}},
}, class PercentLabel extends St.Bin {
    _init({max, width}) {
        super._init({style_class: 'ubikit-percent', x_align: Clutter.ActorAlign.END});
        this._max = max;
        this._value = 0;
        this.editing = false;
        this._button = new St.Button({style_class: 'ubikit-percent-button', can_focus: true});
        this._button.connect('clicked', () => this._edit());
        this.set_style(`width: ${width}em;`);
        this.set_child(this._button);
    }

    setValue(value) {
        this._value = value;
        if (!this.editing)
            this._button.label = _('{}%').replace('{}', String(percentOf(value)));
    }

    _edit() {
        this.editing = true;
        const entry = new St.Entry({text: String(percentOf(this._value)), can_focus: true,
            style_class: 'ubikit-percent-entry'});
        const text = entry.clutter_text;
        let done = false;
        const finish = commit => {
            if (done)
                return;
            done = true;
            const parsed = commit ? parsePercent(text.text, this._max) : null;
            if (commit && parsed === null)
                global.display.get_sound_player().play_from_theme('bell', _('Invalid percent'), null);
            this.editing = false;
            this.set_child(this._button);
            if (parsed !== null)
                this.emit('committed', parsed);
            this.setValue(parsed ?? this._value);
        };
        text.connect('activate', () => finish(true));
        text.connect('key-focus-out', () => finish(true));
        text.connect('key-press-event', (_actor, event) => {
            if (event.get_key_symbol() === Clutter.KEY_Escape) {
                finish(false);
                return Clutter.EVENT_STOP; // keep the menu open
            }
            return Clutter.EVENT_PROPAGATE;
        });
        this.set_child(entry);
        entry.grab_key_focus();
        text.set_selection(0, text.text.length);
    }
});
```

- **`VolumeRow`** (`PopupMenu.PopupBaseMenuItem`, `activate: false`): `St.Icon` (durağan, tıklanmaz) + `Slider` + `PercentLabel`. Kurucu: `{icon, mutedIcon, max /* 1 | 2 */, onChange(value, final)}`. Kaydırıcı kurulumu (sıra önemli — doğrulandı):

```js
        this.slider = new Slider(0);
        if (max > 1) {
            this.slider.maximum_value = max;  // first
            this.slider.overdrive_start = 1;  // then; otherwise BarLevel throws
        }
        this.dragging = false;
        this.slider.connect('drag-begin', () => (this.dragging = true));
        this.slider.connect('drag-end', () => {
            this.dragging = false;
            this._flush(true);
        });
        this.slider.connect('notify::value', () => {
            if (this._settingValue)
                return;
            this._pending = this.slider.value;
            this.percent.setValue(this._pending);
            if (!this._throttleId) {
                this._throttleId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 50, () => {
                    this._throttleId = 0;
                    this._flush(false);
                    return GLib.SOURCE_REMOVE;
                });
            }
        });
```

  `_flush(final)`: `_pending` varsa `onChange(_pending, final)` çağır ve temizle. `setValue(v, muted)`: `dragging` veya `percent.editing` iken **hiçbir şey yapma** (§9.2.3); aksi hâlde `_settingValue = true; slider.value = v; _settingValue = false;`, yüzde ve simge (`muted || v <= SILENT` → `mutedIcon`) güncellenir. `percent.connect('committed', (_l, v) => onChange(v, true))`. `destroy`'da `_throttleId` kaldırılır.
- **`AppRow`** (`PopupMenu.PopupBaseMenuItem`, `activate: false`): §9.2.1'deki düzen. Simge çözümleme (§9.2.2):

```js
function appIcon(key, iconName) {
    const system = Shell.AppSystem.get_default();
    const app = system.lookup_app(`${key}.desktop`) ?? system.lookup_heuristic_basename(key);
    if (app)
        return app.create_icon_texture(32);
    return new St.Icon({icon_name: iconName || 'application-x-executable-symbolic', icon_size: 32});
}
```

  Simgenin üstüne sağ alta `St.Widget({style_class: 'ubikit-playing-dot'})` (`playing` iken görünür) — ikisi `St.Widget` + `Clutter.BinLayout` içinde. Üst satır: ad (`St.Label`, orta kısaltma), `view-pin-symbolic` (sabitliyse), genişleyen boşluk, `view-more-symbolic` düğmesi (yalnızca `persistent`), çıkış seçici düğmesi (`InlinePicker` düğme bileşeni, en çok `9em`). Alt satır: `VolumeRow` (`max: 2`; boost'ta kaydırıcıya `ubikit-boost-slider`, etikete `ubikit-boost` sınıfı ve önüne `Gio.icon_new_for_string(`${extension.path}/icons/ubikit-boost-symbolic.svg`)` simgesi), "%100'e sıfırla" düğmesi (`edit-undo-symbolic`, `accessible_name`/ipucu `_('Reset to 100%')`, `showReset` değilse `visible = false`, boost'ta `ubikit-boost`), sessiz düğmesi (`audio-volume-high-symbolic`; `muted` iken `audio-volume-muted-symbolic` + `ubikit-mic-muted` kırmızı). `view-more` ve sağ tık (`button-press-event` ile `event.get_button() === Clutter.BUTTON_SECONDARY` → `EVENT_STOP`) satırın altına bir eylem şeridi (`PopupMenuSection`) açar: `_('Pin to Top')` / `_('Unpin')`, `_('Move Up')`, `_('Move Down')` (grubun ucundaysa `setSensitive(false)`; uçlar `MixerView` tarafından `isFirst/isLast` olarak verilir), `_('Hide from the List')`. `routeMissing` iken altta uyarı satırı: `dialog-warning-symbolic` + `_('Using default until this device returns.')`. `update(model)` yalnızca değerleri yerinde günceller (ad, simge noktası, kaydırıcı, yüzde, boost sınıfları, sıfırla görünürlüğü, sessiz simgesi, seçici düğme metni).

- [ ] **Step 3: `panel/switcher.js` ve `panel/priority.js`**

Her ikisi de verilen `PopupMenuSection`'ı doldurur (yeniden çizimde içeriği silinip baştan kurulur; bu bölümlerde sürgü yoktur):

- `buildSwitcherSection(section, state, client)` (§9.4): `PopupSwitchMenuItem(_('Switch outputs with shortcut'), state.shortcut_enabled)` → `toggled` → `invoke('sound_output_switcher', 'set_shortcut_enabled', {enabled})`; altında açıklama satırı `_('Choose outputs; the shortcut moves to the next available one.')` (duyarsız, `ubikit-secondary`). Açıkken: kısayol satırı `formatAccelerator(state.shortcut[0])` + `_('Settings…')` eylemi (`client.openSettings('sound_output_switcher')`); `shortcut_error` varsa uyarı satırı; `_('Outputs in cycle')` başlığı; her cihaz için `PopupMenuItem` (`Ornament.CHECK` seçiliyse; ad + `current` ise `_('%s (current)')`) → `set_selected {id, selected: !selected}`; cihaz yoksa `_('No outputs found')`; `state.error` varsa uyarı satırı. `status === 'error'` → ileti + `_('Try again')` (`retry`).
- `buildPrioritySection(section, state, client)` (§9.5): başlık `_('Audio priority')` (`view-list-ordered-symbolic`), açıklama `_('Devices are chosen in priority order. A higher-priority device takes over when it connects. When the active device disconnects, the next available one takes over.')`, iki alt bölüm (aralarında `PopupSeparatorMenuItem`): `_('Output priority')` + anahtar `_('Switch to the highest-priority output automatically')` (`set_enabled {kind:'output'}`), `_('Microphone priority')` + `_('Switch to the highest-priority microphone automatically')`. Satır: `${rank}. ${name}`; `available === false` → ikincil renk + altında turuncu `_('Unavailable')`; `current` → `ubikit-current` sınıfı (vurgu kenarlığı) + `_('Current')` rozeti; sağda `go-up-symbolic`/`go-down-symbolic` `St.Button`'ları (`accessible_name` `_('Move Up')`/`_('Move Down')`) → `move {kind, id, index: rank - 2}` / `{index: rank}` (`rank` 1 tabanlıdır); uçlarda duyarsız. Boş: `_('No outputs found')` / `_('No microphones found')`.

- [ ] **Step 4: `panel/mixer.js` (`MixerView`)**

- Kurucu `{client, extension, section}`; `section` göstergenin Mixer sekmesine ayırdığı kalıcı `PopupMenuSection`'dır. `section.actor.add_style_class_name('ubikit-mixer')`.
- `update(states, installed)`: `sections = mixerSections(installed)`; `model = mixerModel(states.get('mixer'))` (mixer kuruluysa); yapı anahtarı = `structureKey(model)` + `JSON.stringify(sections)` + değiştirici/öncelik durumlarının tam JSON'u (bu bölümlerde sürgü olmadığından her değişimde yeniden kurulabilirler) + açık/kapalı `Collapsible` ve açık seçici kimliği. Anahtar değiştiyse `_rebuild()`, değişmediyse `_refresh(model)` (yalnızca değerler; `VolumeRow.setValue` sürükleme/düzenleme sırasında kendini korur).
- `_rebuild()` sırası (§9.2): (1) Çıkış `InlinePicker` (`audio-speakers-symbolic`, `_('Output')`) → `set_output {id}`; çıkış `VolumeRow` (`max 1`, `audio-volume-high-symbolic` / `audio-volume-muted-symbolic`) → `set_output_volume {volume}`; `outputError` → uyarı satırı. (2) Mikrofon `InlinePicker` (`audio-input-microphone-symbolic`, `_('Microphone')`) → `set_input {id}`; `input.unavailable` → ileti `_('Using default until this microphone returns.')`; giriş `VolumeRow` (`max 1`, `audio-input-microphone-symbolic` / `microphone-disabled-symbolic`) → `set_input_volume`; `input.locked` → satır `setSensitive(false)`; `input.error` uyarı. (3) Ayraç; `model.kind === 'reconnecting'` → tek satır `_('Reconnecting to the sound server…')` ve diğer her şey duyarsız; `model.kind === 'error'` → ileti + `_('Try again')` (`retry`); `empty` → `_('Apps that use audio show up here')`; aksi hâlde her uygulama için `AppRow` (`isFirst/isLast` sabitleme grubu içinde hesaplanır). Eylemler: kaydırıcı → `set_app_volume {key, volume}`; sessiz → `toggle_app_mute`; sıfırla → `reset_app_volume`; seçici → `set_app_output {key, id}`; şerit → `set_app_pinned {key, pinned: !pinned}`, `move_app {key, delta: -1|1}`, `set_app_hidden {key, hidden: true}`. (4) Ayraç; `Collapsible({id: 'options', title: _('Options')})` gövdesi: `PopupSwitchMenuItem(_('Hide inactive apps'))` → `set_option {name: 'hide_inactive_apps'}`; `PopupSwitchMenuItem(_('Lower volume when headphones disconnect'))` + açıklama `_('Sets the output volume when wired or Bluetooth headphones disconnect.')`; açıkken `_('Volume after disconnect')` satırı: `−` düğmesi (`list-remove-symbolic`), sağa yaslı `_('{}%')` etiketi, `+` (`list-add-symbolic`) → `set_option {name: 'headphones_disconnect_volume_percent', value: percent ∓ 5}` (10–100); `sections.switcher === 'embedded'` → bir `PopupMenuSection` + `buildSwitcherSection`; `sections.priority === 'embedded'` → iç içe `Collapsible({id: 'priority', title: _('Audio priority')})` + `buildPrioritySection`; son olarak `_('Apps in the list')` satırı: sağda `summary.kind === 'all'` → `_('All')`, aksi `_('Hidden: %d').replace('%d', count)`; tıklayınca (yine `Collapsible`, `id: 'app-list'`) her `appList.rows` için `PopupMenuItem` (`Ornament.CHECK` = görünür) → `set_app_hidden {key, hidden: !hidden}`.
- `mixer` kurulu değilse: `sections.switcher === 'standalone'` / `sections.priority === 'standalone'` bölümleri doğrudan `section`'a eklenir.
- `destroy()`: `section.removeAll()` ve bekleyen zamanlayıcılar.

- [ ] **Step 5: `panel/indicator.js` değişiklikleri**

- Düğme içeriği: `this._box = new St.BoxLayout({style_class: 'panel-status-indicators-box'})`; içine mevcut Ubikit simgesi ve `this._micIcon = new St.Icon({icon_name: 'microphone-disabled-symbolic', style_class: 'system-status-icon ubikit-mic-muted', visible: false})`; `this.add_child(this._box)`.
- `this._mixerSection = new PopupMenu.PopupMenuSection()` `this._content`'ten hemen sonra menüye eklenir; `this._mixerView = new MixerView({client: this._client, extension, section: this._mixerSection})` (istemci oluşturulduktan sonra). `this._shortcuts = new ShortcutManager(extension, this._client)`.
- İstemci geri çağrıları: `onCatalog` ve `onState` sonunda `this._shortcuts.update(this._states)` ve `this._updateMicIcon()`; `onHealth` içinde `serviceDown || versionMismatch` ise `this._shortcuts.removeAll()` ve `this._micIcon.visible = false`.
- `_updateMicIcon()`: `const s = this._states.get('mic_mute'); this._micIcon.visible = s?.status === 'running' && s.muted === true && s.show_indicator !== false;`
- `_render()`: `model.kind === 'ok' && model.tab === 'mixer' && !model.empty` iken `this._content.actor.hide(); this._mixerSection.actor.show(); this._mixerView.update(this._states, installedSet)` (`installedSet` = katalogdaki `installed && implemented` kimlikler) — Mixer sekmesinde `_content` boşaltılmaz ve `MixerView` yerinde günceller. Diğer sekmelerde `_mixerSection.actor.hide()`, `_content.actor.show()` ve mevcut çizim.
- Kontroller sekmesinde `row.id === 'mic_mute'` → `_renderMicMute(row)`: `micRowModel(row.state)`; `kind === 'error'` → Keep Awake'teki gibi ileti + `_('Try again')`. Aksi hâlde `PopupMenu.PopupImageMenuItem(model.muted ? _('Unmute Microphone') : _('Mute Microphone'), model.muted ? 'microphone-disabled-symbolic' : 'audio-input-microphone-symbolic')`; `model.shortcut` varsa sağa `St.Label({text: model.shortcut, style_class: 'ubikit-secondary', x_expand: true, x_align: Clutter.ActorAlign.END})`; `setSensitive(model.sensitive)`; `activate` → `const r = await this._client.invoke('mic_mute', 'toggle'); if (r) showMicOutcome(r.outcome);`. `model.muted` iken altında duyarsız `_('Microphone muted')` satırı (`ubikit-warning-text`).
- `destroy()`: `this._shortcuts?.destroy()`, `this._mixerView?.destroy()` (istemciden önce).
- Mixer sekmesinde `buildPanelModel` satırları `mixer`, `sound_output_switcher`, `audio_priority` olabilir; `MixerView` bunları `installedSet` ile kendi düzenler (`model.rows` burada kullanılmaz).

- [ ] **Step 6: Stil ve simge**

`stylesheet.css`'e ekle:

```css
.ubikit-mixer { min-width: 24em; }
.ubikit-secondary { color: rgba(255, 255, 255, 0.6); }
.ubikit-warning-text { color: #e66100; font-size: 0.9em; }
.ubikit-boost { color: #e5a50a; }
.ubikit-boost-slider { -barlevel-overdrive-color: #e5a50a; }
.ubikit-mic-muted { color: #e01b24; }
.ubikit-playing-dot { background-color: #2ec27e; border-radius: 4px; width: 8px; height: 8px; }
.ubikit-percent-button { font-feature-settings: "tnum"; padding: 0 2px; }
.ubikit-percent-entry { min-width: 3em; }
.ubikit-current { border: 1px solid -st-accent-color; border-radius: 6px; }
.ubikit-badge { font-size: 0.8em; padding: 0 6px; border-radius: 999px; background-color: rgba(255, 255, 255, 0.12); }
```

`icons/ubikit-boost-symbolic.svg` (özgün, 16×16 şimşek):

```xml
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
  <path fill="#bebebe" d="M9.5 1 3 9h4l-1 6 6.5-8h-4z"/>
</svg>
```

- [ ] **Step 7: Çeviriler**

POTFILES'a yeni JS dosyalarını ekle; `make check-po`; §11 sözlüğüne göre çevir. Yeni JS msgid'leri ve Türkçeleri: "Microphone muted" → "Mikrofon sessizde", "Microphone on" → "Mikrofon açık", "Some microphones could not be muted" → "Bazı mikrofonlar sessize alınamadı", "Some microphones are still muted" → "Bazı mikrofonlar hâlâ sessizde", "Select at least one available output." → "En az bir kullanılabilir çıkış seçin.", "Default" → "Varsayılan", "Output unavailable" → "Çıkış kullanılamıyor", "Microphone unavailable" → "Mikrofon kullanılamıyor", "%s (current)" → "%s (geçerli)", "No outputs found" → "Çıkış bulunamadı", "No microphones found" → "Mikrofon bulunamadı", "{}%" → "%{}", "Invalid percent" → "Geçersiz yüzde", "Reset to 100%" → "%100'e sıfırla", "Pin to Top" → "Üste Sabitle", "Unpin" → "Sabitlemeyi Kaldır", "Move Up" → "Yukarı Taşı", "Move Down" → "Aşağı Taşı", "Hide from the List" → "Listeden Gizle", "Using default until this device returns." → "Bu cihaz geri gelene kadar varsayılan kullanılıyor.", "Using default until this microphone returns." → "Bu mikrofon geri gelene kadar varsayılan kullanılıyor.", "Output" → "Çıkış", "Microphone" → "Mikrofon", "Reconnecting to the sound server…" → "Ses sunucusuna yeniden bağlanılıyor…", "Apps that use audio show up here" → "Ses kullanan uygulamalar burada görünür", "Options" → "Seçenekler", "Hide inactive apps" → "Etkin olmayan uygulamaları gizle", "Lower volume when headphones disconnect" → "Kulaklık çıkarılınca sesi kıs", "Sets the output volume when wired or Bluetooth headphones disconnect." → "Kablolu veya Bluetooth kulaklık ayrıldığında çıkış sesini ayarlar.", "Volume after disconnect" → "Ayrıldıktan sonraki ses", "Apps in the list" → "Listedeki uygulamalar", "All" → "Tümü", "Hidden: %d" → "Gizli: %d", "Switch outputs with shortcut" → "Kısayolla çıkış değiştir", "Choose outputs; the shortcut moves to the next available one." → "Çıkışları seçin; kısayol sıradaki kullanılabilir çıkışa geçer.", "Settings…" → "Ayarlar…", "Outputs in cycle" → "Döngüdeki çıkışlar", "Audio priority" → "Ses önceliği", "Devices are chosen in priority order. …" → "Cihazlar öncelik sırasıyla seçilir. Daha yüksek öncelikli bir cihaz bağlandığında etkin olur. Etkin cihaz ayrıldığında sıradaki kullanılabilir cihaz devralır.", "Output priority" → "Çıkış önceliği", "Microphone priority" → "Mikrofon önceliği", "Switch to the highest-priority output automatically" → "Otomatik olarak en yüksek öncelikli çıkışa geç", "Switch to the highest-priority microphone automatically" → "Otomatik olarak en yüksek öncelikli mikrofona geç", "Unavailable" → "Kullanılamıyor", "Current" → "Geçerli", "Mute Microphone" → "Mikrofonu Sessize Al", "Unmute Microphone" → "Mikrofonun Sesini Aç". ("Try again" ve "Mixer" Aşama 0'dan çevrili.)

- [ ] **Step 8: Doğrulama ve commit**

Run: `make check` → Expected: PASS (eslint temiz, gjs model testleri geçer).

Elle duman (iç içe oturum; gerçek kurulum Görev 17'de): `make nested-shell` ile açılan pencerede bir terminal açıp `UBIKIT_AUDIO_BACKEND=fake UBIKIT_AUDIO_FAKE_FIXTURE="$(cat <<'J'
{"sinks":[{"id":"builtin","description":"Built-in Audio"}],"default_sink":"builtin","streams":[{"id":1,"props":{"application.id":"firefox","application.name":"Firefox"}}]}
J
)" ~/.local/bin/ubikitd &` çalıştır (önce `make install`), eklentiyi `gnome-extensions enable ubikit@furkan.github.io` ile aç; Mixer sekmesinde bir satır, sürgü ve seçiciler görünmeli; `journalctl --user -f /usr/bin/gnome-shell` veya iç içe oturumun çıktısında JS hatası olmamalı.

```bash
git add extension po
git commit -m "feat(extension): add the Mixer tab, microphone row and indicator, shortcuts and OSD

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 14: Ayarlar uygulaması — ortak bileşenler, ön ayar öneri satırı, Çıkış Değiştirici / Ses Cihazı Önceliği / Mikrofonu Sessize Al sayfaları

Spec §2.6 (öneri), §10, §13.6. Plan kararı 3: öneri `adw::Banner` yerine iki düğmeli satırdır.

**Files:**
- Modify: `crates/ubikit-settings/src/client.rs`, `src/window.rs`, `src/hub.rs`, `src/main.rs` (modüller + CSS sağlayıcı)
- Create: `crates/ubikit-settings/src/live.rs`, `src/shortcut_row.rs`, `src/device_list.rs`, `src/preset_offer.rs`, `src/output_switcher.rs`, `src/audio_priority.rs`, `src/mic_mute.rs`
- Modify: `po/POTFILES` (+ yeni dosyalar), `po/tr.po`

**Interfaces:**
- Consumes: D-Bus `Invoke`, `GetState`, `FeatureStateChanged` (Aşama 0 API), Görev 9–10 eylemleri ve durum JSON'ları; GSettings anahtarları (Görev 2).
- Produces:
  - `client.rs`: proxy'ye `fn invoke(&self, feature: &str, action: &str, args_json: &str) -> zbus::Result<String>`, `fn get_state(&self, feature: &str) -> zbus::Result<String>`, `#[zbus(signal)] fn feature_state_changed(&self, feature: String, state: String)`. `has_page(id)` = `matches!(id, "keep_awake" | "mixer" | "sound_output_switcher" | "audio_priority" | "mic_mute")`.
  - `live.rs`: `pub fn watch(proxy: UbikitProxy<'static>, feature: &'static str, owner: &gtk::Widget, on_state: impl Fn(Value) + 'static)`; `pub async fn invoke(proxy: &UbikitProxy<'_>, feature: &str, action: &str, args: Value) -> Result<Value, String>`; `pub fn status_banner() -> adw::Banner`; `pub fn show_status(banner: &adw::Banner, state: &Value, retry: impl Fn() + 'static)`.
  - `shortcut_row.rs`: `pub enum Verdict { Accept, Cancel, Wait, Reject }`; `pub fn verdict(key_name: &str, has_primary_modifier: bool, printable: bool) -> Verdict`; `pub fn shortcut_row(settings: &gio::Settings, key: &'static str, title: &str) -> adw::ActionRow`.
  - `device_list.rs`: `pub struct ListItem { pub id: String, pub title: String, pub subtitle: Option<String>, pub current: bool, pub dimmed: bool }`; `pub fn drop_index(from: usize, to: usize, after: bool) -> usize`; `pub struct DeviceList` (`new(on_move: Rc<dyn Fn(String, usize)>) -> Rc<DeviceList>`, `widget() -> gtk::ListBox`, `update(&self, items: &[ListItem])`).
  - `preset_offer.rs`: `pub fn pending_offer(catalog: &Catalog, last_preset: &str, offered: &[String]) -> Vec<String>`; `pub struct OfferRow` (`new(proxy, toast) -> OfferRow`, `widget() -> adw::PreferencesGroup`, `update(&self, catalog: &Catalog)`).
  - Sayfalar: `output_switcher::build(proxy) -> gtk::Widget`, `audio_priority::build(proxy) -> gtk::Widget`, `mic_mute::build(proxy) -> gtk::Widget`.

- [ ] **Step 1: Saf yardımcıların testleri (önce başarısız)**

`client.rs` testinde `pages_need_install_implementation_and_a_page` sonunu değiştir:

```rust
        assert!(has_page("keep_awake"));
        for id in ["mixer", "sound_output_switcher", "audio_priority", "mic_mute"] {
            assert!(has_page(id), "{id}");
        }
        assert!(!has_page("music_block"));
```

`shortcut_row.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_need_a_modifier_unless_they_are_not_printable() {
        assert_eq!(verdict("m", true, true), Verdict::Accept);
        assert_eq!(verdict("m", false, true), Verdict::Reject);
        assert_eq!(verdict("F10", false, false), Verdict::Accept);
        assert_eq!(verdict("Control_L", true, false), Verdict::Wait);
        assert_eq!(verdict("Shift_R", false, false), Verdict::Wait);
        assert_eq!(verdict("Escape", false, false), Verdict::Cancel);
        assert_eq!(verdict("Escape", true, false), Verdict::Accept);
    }
}
```

`device_list.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_positions_account_for_the_removed_row() {
        assert_eq!(drop_index(0, 2, false), 1); // before row 2, after removing row 0
        assert_eq!(drop_index(0, 2, true), 2);
        assert_eq!(drop_index(3, 0, false), 0);
        assert_eq!(drop_index(3, 0, true), 1);
        assert_eq!(drop_index(1, 1, true), 1);
    }
}
```

`preset_offer.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use ubikit_core::runtime::Runtime;
    use ubikit_core::settings::MemoryBackend;

    fn catalog(implemented: &[&str], installed: &[&str]) -> Catalog {
        let mut v = Runtime::new(MemoryBackend::with_defaults(), Vec::new()).catalog_json(&|s: &str| s.to_string());
        for f in v["features"].as_array_mut().unwrap() {
            let id = f["id"].as_str().unwrap().to_string();
            f["implemented"] = json!(implemented.contains(&id.as_str()));
            f["installed"] = json!(installed.contains(&id.as_str()));
        }
        Catalog::parse(&v.to_string()).unwrap()
    }

    #[test]
    fn offers_new_implemented_features_of_the_last_preset_once() {
        let c = catalog(&["keep_awake", "mixer", "sound_output_switcher", "mic_mute"], &["keep_awake", "mixer"]);
        assert_eq!(pending_offer(&c, "essential", &[]), ["sound_output_switcher", "mic_mute"]);
        assert_eq!(pending_offer(&c, "essential", &["mic_mute".into()]), ["sound_output_switcher"]);
        assert!(pending_offer(&c, "", &[]).is_empty());
        assert!(pending_offer(&c, "battery", &[]).is_empty());
        assert!(pending_offer(&c, "nope", &[]).is_empty());
    }
}
```

Run: `cargo test -p ubikit-settings` → Expected: FAIL.

- [ ] **Step 2: Saf yardımcıları uygula**

```rust
// shortcut_row.rs (part)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    Cancel,
    /// Only a modifier so far: keep listening.
    Wait,
    Reject,
}

const MODIFIER_KEYS: [&str; 14] = [
    "Shift_L", "Shift_R", "Control_L", "Control_R", "Alt_L", "Alt_R", "Super_L", "Super_R",
    "Meta_L", "Meta_R", "Hyper_L", "Hyper_R", "ISO_Level3_Shift", "Caps_Lock",
];

/// `has_primary_modifier`: Ctrl, Alt or Super held (Shift alone does not count).
pub fn verdict(key_name: &str, has_primary_modifier: bool, printable: bool) -> Verdict {
    if MODIFIER_KEYS.contains(&key_name) {
        return Verdict::Wait;
    }
    if key_name == "Escape" && !has_primary_modifier {
        return Verdict::Cancel;
    }
    if printable && !has_primary_modifier {
        return Verdict::Reject;
    }
    Verdict::Accept
}
```

```rust
// device_list.rs (part)
/// Final index of a row dragged from `from` and dropped before/after the row at `to`.
pub fn drop_index(from: usize, to: usize, after: bool) -> usize {
    let target = if after { to + 1 } else { to };
    if from < target { target - 1 } else { target }
}
```

```rust
// preset_offer.rs (part)
/// Features of the last preset that exist now, are not installed and were
/// never offered (§2.6): presets[last].features ∩ implemented − installed − offered.
pub fn pending_offer(catalog: &Catalog, last_preset: &str, offered: &[String]) -> Vec<String> {
    let Some(preset) = catalog.presets.iter().find(|p| p.id == last_preset) else {
        return Vec::new();
    };
    preset
        .features
        .iter()
        .filter(|id| {
            catalog.features.iter().any(|f| &f.id == *id && f.implemented && !f.installed)
                && !offered.contains(id)
        })
        .cloned()
        .collect()
}
```

Run: `cargo test -p ubikit-settings` → Expected: PASS.

- [ ] **Step 3: `client.rs`, `live.rs`**

Proxy'ye Interfaces'teki üç öğeyi ekle. `live.rs`:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Live feature state for settings pages: GetState once, then follow
//! FeatureStateChanged until the page is destroyed.

use adw::prelude::*;
use futures_util::StreamExt;
use gettextrs::gettext;
use serde_json::Value;

use crate::client::{error_text, UbikitProxy};

pub fn watch(proxy: UbikitProxy<'static>, feature: &'static str, owner: &gtk::Widget, on_state: impl Fn(Value) + 'static) {
    let owner = owner.downgrade();
    glib::spawn_future_local(async move {
        let Ok(mut changes) = proxy.receive_feature_state_changed().await else { return };
        if let Ok(text) = proxy.get_state(feature).await {
            if owner.upgrade().is_none() {
                return;
            }
            if let Ok(state) = serde_json::from_str(&text) {
                on_state(state);
            }
        }
        while let Some(signal) = changes.next().await {
            if owner.upgrade().is_none() {
                break;
            }
            let Ok(args) = signal.args() else { continue };
            if args.feature() != feature {
                continue;
            }
            if let Ok(state) = serde_json::from_str(args.state()) {
                on_state(state);
            }
        }
    });
}

pub async fn invoke(proxy: &UbikitProxy<'_>, feature: &str, action: &str, args: Value) -> Result<Value, String> {
    let text = proxy.invoke(feature, action, &args.to_string()).await.map_err(|e| error_text(&e))?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

pub fn status_banner() -> adw::Banner {
    adw::Banner::builder().revealed(false).build()
}

/// error → message + "Try Again"; reconnecting → message, no button.
pub fn show_status(banner: &adw::Banner, state: &Value, retry: impl Fn() + 'static) {
    if state["status"] == "error" {
        banner.set_title(&glib::markup_escape_text(state["message"].as_str().unwrap_or_default()));
        banner.set_button_label(Some(&gettext("Try Again")));
        banner.connect_button_clicked(move |_| retry());
        banner.set_revealed(true);
    } else if state["server"] == "reconnecting" {
        banner.set_title(&gettext("Reconnecting to the sound server…"));
        banner.set_button_label(None);
        banner.set_revealed(true);
    } else {
        banner.set_revealed(false);
    }
}
```

(`connect_button_clicked` her çağrıda yeni bağlantı ekler: `show_status`'u yalnızca durum `error`'a **geçtiğinde** çağır veya bağlantı kimliğini `RefCell<Option<SignalHandlerId>>`'de tutup önce kopar — ikincisini uygula.) Sayfa iskeleti: `gtk::Box` (dikey) = `[status_banner, adw::PreferencesPage]`; sayfa işlevleri bu `Box`'ı döndürür.

- [ ] **Step 4: `shortcut_row.rs` ve `device_list.rs` bileşenleri**

- `shortcut_row(settings, key, title)`: `adw::ActionRow` (`activatable: true`) + sonek `gtk::ShortcutLabel` (`accelerator` = `settings.strv(key).first()`, yoksa `disabled_text` `_('Disabled')`); `settings.connect_changed(Some(key), …)` etiketi günceller. Etkinleşince `adw::Dialog` (başlık `_('Set Shortcut')`, gövde `adw::StatusPage` `_('Press a new shortcut')`, alt metin `_('Press Escape to cancel.')`) açılır; `gtk::EventControllerKey::connect_key_pressed(|_, key, _, state| …)`: `let mods = state & gtk::accelerator_get_default_mod_mask(); let primary = mods.intersects(CONTROL_MASK | ALT_MASK | SUPER_MASK); let name = key.name().unwrap_or_default(); let printable = key.to_unicode().is_some_and(|c| !c.is_control());` → `verdict(&name, primary, printable)`: `Accept` ve `gtk::accelerator_valid(key.to_lower(), mods)` → `settings.set_strv(key, [gtk::accelerator_name(key.to_lower(), mods)])` + kapat; `Cancel` → kapat; `Reject` → alt metni `_('Use Ctrl, Alt or Super with a letter or number.')` yap; `Wait` → bir şey yapma. Her durumda `glib::Propagation::Stop`.
- `DeviceList`: `gtk::ListBox` (`selection_mode: None`, `css_classes: ["boxed-list"]`). `update(items)` satırları yeniden kurar: her satır `adw::ActionRow` (başlık `"{n}. {title}"`, alt başlık `subtitle`, `dimmed` → `dim-label`), `current` → sonek `gtk::Label` `_('Current')` (`css_classes: ["accent", "caption"]`), sonek `gtk::MenuButton` (`view-more-symbolic`, `flat`) içinde `gio::Menu` öğeleri `_('Move Up')`/`_('Move Down')` — eylemler satıra eklenen `gio::SimpleActionGroup` ("row.up", "row.down") ile, uçlarda devre dışı. Sürükle-bırak: satıra `gtk::DragSource` (`actions: MOVE`, `connect_prepare` → `ContentProvider::for_value(&(index as u32).to_value())`), `gtk::DropTarget::new(u32::static_type(), MOVE)`; `connect_drop(|t, v, _x, y| { let from = v.get::<u32>()?; let after = y > row.height() as f64 / 2.0; on_move(id_of(from), drop_index(from, to, after)) })`. `on_move(id, index)` çağıranın D-Bus eylemini gönderir.

- [ ] **Step 5: Öneri satırı ve Özellik Merkezi**

`OfferRow::new(proxy, toast)`: `adw::PreferencesGroup` içinde tek `adw::ActionRow` (başlık `_('New features were added to your preset: {}')` — `{}` = bekleyen adlar, virgülle), sonekler `gtk::Button` `_('Install')` (`suggested-action`) ve `_('Not Now')` (`flat`). `update(catalog)`: kök şemayı `schemas::open(ROOT_SCHEMA)` ile aç; `last-preset` ve `preset-offered` oku; `pending_offer` boşsa `group.set_visible(false)`. "Kur": bekleyen her kimlik için `proxy.set_installed(id, true)` (sırayla, hata → toast), sonra `preset-offered = offered ∪ pending` yaz; "Şimdi değil": yalnızca `preset-offered`'a ekle. İkisinden sonra satırı gizle. `Hub::new` sayfanın en başına (`presets_group`'tan önce) `OfferRow`'un grubunu ekler; `Hub::update` `offer.update(catalog)` çağırır.

- [ ] **Step 6: Üç sayfa**

Her sayfa `pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget`: şema yoksa Keep Awake'teki "Settings Are Missing" durumu; ilk grup `adw::SwitchRow` `_('Enabled')` (bağlı: `enabled`). Canlı bölümler `live::watch(proxy, ID, &page_box, …)` ile durum geldikçe güncellenir; eylemler `glib::spawn_future_local` + `live::invoke` ile, hata → `adw::Toast`.

- **`output_switcher.rs`** (`sound_output_switcher`): `adw::SwitchRow` `_('Switch outputs with shortcut')` (bağlı: `shortcut-enabled`; değişince ayrıca `set_shortcut_enabled` çağır ki boş seçim tohumlansın), `shortcut_row(settings, "ubikit-output-switcher-shortcut", &gettext("Shortcut"))`, `shortcut_error` varsa `adw::ActionRow` uyarı (`dialog-warning-symbolic`), `_('Outputs in cycle')` grubu: her cihaz için `adw::ActionRow` + `gtk::CheckButton` (aktif = `selected`; başlık ad + `current` ise `_('%s (current)')`) → `set_selected`; cihaz yoksa `_('No outputs found')`; `error` varsa uyarı satırı. Açıklama: `_('Choose outputs; the shortcut moves to the next available one.')`.
- **`audio_priority.rs`**: açıklama §9.5 metni; iki grup `_('Output priority')` / `_('Microphone priority')`: `adw::SwitchRow` (bağlı `output-enabled` / `input-enabled`, başlıklar §9.5) + `DeviceList` (`ListItem { id, title: name, subtitle: (!available).then(|| gettext("Unavailable")), current, dimmed: !available }`, `on_move` → `move {kind, id, index}`); boş liste `_('No outputs found')` / `_('No microphones found')`.
- **`mic_mute.rs`**: büyük `gtk::Button` (`pill`, `suggested-action` / `destructive-action`) `_('Mute Microphone')` / `_('Unmute Microphone')` → `toggle`; sessizken altında turuncu `_('Microphone muted')` (`warning` sınıfı); açıklama `_('Turns your microphone off in every app with one click or a shortcut.')`; `adw::SwitchRow` `_('Show in the top bar while muted')` + alt başlık `_('While this feature mutes the microphone, a red, crossed-out microphone appears next to the Ubikit icon.')` (bağlı `show-indicator`); `adw::SwitchRow` `_('Global shortcut')` (bağlı `shortcut-enabled`); `shortcut_row(settings, "ubikit-mic-mute-shortcut", &gettext("Shortcut"))`; `shortcut_error` uyarısı.

`window.rs` `page_widget`: `"sound_output_switcher" => output_switcher::build(proxy)`, `"audio_priority" => audio_priority::build(proxy)`, `"mic_mute" => mic_mute::build(proxy)` (mixer Görev 15'te). `window.rs` testindeki kenar çubuğu beklentisi değişmez (yalnızca `keep_awake` uydurulmuş). `main.rs`: yeni modüller + uygulama başlangıcında `gtk::CssProvider` ile `.ubikit-boost { color: #e5a50a; } scale.ubikit-boost trough highlight { background: #e5a50a; }` yükle (`gtk::style_context_add_provider_for_display(&gdk::Display::default().unwrap(), &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION)`, `connect_startup` içinde).

- [ ] **Step 7: Çeviriler, denetim, commit**

POTFILES'a yeni dosyaları ekle; `make check-po`; çevir (§11 sözlüğü): "Disabled" → "Devre dışı", "Set Shortcut" → "Kısayol Ayarla", "Press a new shortcut" → "Yeni kısayola basın", "Press Escape to cancel." → "İptal etmek için Esc'e basın.", "Use Ctrl, Alt or Super with a letter or number." → "Bir harf veya rakamla Ctrl, Alt ya da Super kullanın.", "New features were added to your preset: {}" → "Ön ayarınıza yeni özellikler eklendi: {}", "Install" → "Kur", "Not Now" → "Şimdi Değil", "Shortcut" → "Kısayol", "Global shortcut" → "Genel kısayol", "Show in the top bar while muted" → "Sessizdeyken üst barda göster", "While this feature mutes…" → "Bu özellik mikrofonu sessize aldığında Ubikit simgesinin yanında kırmızı, üstü çizili bir mikrofon görünür.", "Turns your microphone off in every app with one click or a shortcut." → "Mikrofonunuzu tek tıkla veya kısayolla tüm uygulamalarda kapatır.", diğerleri Görev 13 listesindeki karşılıklarıyla aynı.

Run: `make check` → Expected: PASS. Elle: `cargo run -p ubikit-settings -- --page=mic_mute` (servis çalışırken) sayfayı açar; düğme sessize alır.

```bash
git add crates/ubikit-settings po
git commit -m "feat(settings): add sound pages, live state, shortcut recorder and the preset offer

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 15: Ayarlar uygulaması — Ses Mikseri sayfası

Spec §10 (Ses Mikseri maddesi), §5.1.5 (sürükle-bırak = `place_app`), §9.2.4 (yüzde kuralları).

**Files:**
- Create: `crates/ubikit-settings/src/mixer.rs`
- Modify: `crates/ubikit-settings/src/main.rs` (`mod mixer;`), `src/window.rs` (`"mixer" => mixer::build(proxy)`)
- Modify: `po/POTFILES`, `po/tr.po`

**Interfaces:**
- Consumes: `live::{watch, invoke, status_banner, show_status}`, `device_list::drop_index` (Görev 14); `ubikit_core::sound::percent::{parse_percent, percent_text, is_unity}`; mixer durum JSON'u ve eylemleri (Görev 8).
- Produces: `mixer::build(proxy: UbikitProxy<'static>) -> gtk::Widget`; saf yardımcılar `pub fn percent_label(value: f64) -> String` (`"{n}%"` çevrilmiş şablonla) ve `pub fn app_rows_key(state: &Value) -> String` (yapı anahtarı: uygulama anahtarları + sabitleme + kalıcılık + çıkış listesi kimlikleri).

- [ ] **Step 1: Saf yardımcı testleri (önce başarısız)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn percent_labels_round() {
        assert_eq!(percent_label(0.996), "100%");
        assert_eq!(percent_label(1.505), "151%");
    }

    #[test]
    fn structure_key_ignores_values() {
        let a = json!({"apps": [{"key": "a", "pinned": false, "persistent": true, "volume": 1.0}],
                       "output": {"devices": [{"id": "x"}]}});
        let mut b = a.clone();
        b["apps"][0]["volume"] = json!(0.2);
        let mut c = a.clone();
        c["apps"][0]["pinned"] = json!(true);
        assert_eq!(app_rows_key(&a), app_rows_key(&b));
        assert_ne!(app_rows_key(&a), app_rows_key(&c));
    }
}
```

Run: `cargo test -p ubikit-settings mixer` → Expected: FAIL.

- [ ] **Step 2: Uygula**

```rust
pub fn percent_label(value: f64) -> String {
    gettext("{}%").replace("{}", &percent_text(value).to_string())
}

pub fn app_rows_key(state: &Value) -> String {
    let apps: Vec<Value> = state["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| json!([a["key"], a["pinned"], a["persistent"], a["output"], a["output_available"]]))
        .collect();
    let outputs: Vec<&Value> = state["output"]["devices"].as_array().into_iter().flatten().map(|d| &d["id"]).collect();
    json!([apps, outputs, state["app_list"]]).to_string()
}
```

Sayfa (`build`), `gtk::Box` = `[status_banner, adw::PreferencesPage]`, gruplar:

1. **`_('Output')`**: `adw::ComboRow` (`gtk::StringList`, cihaz adları; geçerli seçili; seçim değişince — yalnızca kullanıcı değiştirdiyse, programatik güncellemeyi bir `Cell<bool>` bayrağıyla ayırt et — `set_output {id}`); seviye satırı `adw::ActionRow` + `gtk::Scale::with_range(Horizontal, 0.0, 1.0, 0.01)` (`hexpand`) + `gtk::EditableLabel` (`percent_label`; `connect_editing_notify` editing biterken metni `parse_percent(text, 100)` ile oku: `None` → `widget.error_bell()` ve eski değeri geri yaz; aksi → `set_output_volume`); `output.error` → uyarı satırı; cihaz yoksa `_('No outputs found')`.
2. **`_('Microphone')`**: aynı düzen; ComboRow ilk öğe `_('Default')`, `preferred_unavailable` iken ek `_('Microphone unavailable')` öğesi seçili + alt başlık `_('Using default until this microphone returns.')`; seviye `set_input_volume`; `locked` iken satır duyarsız; `priority_active` iken ComboRow geçerli girişi gösterir.
3. **`_('Apps')`**: her uygulama bir `adw::ActionRow`: önek `gtk::Image` (`icon` adı ya da `application-x-executable-symbolic`; `gio::DesktopAppInfo::new(&format!("{key}.desktop"))` bulunursa onun simgesi), başlık ad (+ `view-pin-symbolic` sabitliyse), gövdede `gtk::Scale` 0–2 (`add_mark(1.0, Bottom, None)`, değer >1.005 iken `ubikit-boost` CSS sınıfı), `gtk::EditableLabel` (`parse_percent(text, 200)`), `gtk::DropDown::from_strings` (`_('Default')`, çıkış adları, rota yoksa ek `_('Output unavailable')`) → `set_app_output {key, id}`, sıfırla `gtk::Button` (`edit-undo-symbolic`, ipucu `_('Reset to 100%')`, `%100`'de gizli) → `reset_app_volume`, sessiz `gtk::ToggleButton` (`audio-volume-muted-symbolic`) → `toggle_app_mute`, `gtk::MenuButton` (`view-more-symbolic`) menüsü: `_('Pin to Top')`/`_('Unpin')`, `_('Move Up')`, `_('Move Down')`, `_('Hide from the List')` (kalıcı olmayanda menü yok). Rota cihazı yoksa alt başlık `_('Using default until this device returns.')`. Sürükle-bırak (yalnızca kalıcı satırlar): `DragSource` anahtarı taşır; `DropTarget` üstteki/alttaki yarıya göre `place_app {key, target, after}`; hedef farklı sabitleme grubundaysa bırakma reddedilir (`connect_accept`/`drop` içinde `false`). Kaydırıcı: `connect_change_value` her değişimde değeri saklar ve 50 ms'lik tek bir `glib::timeout_add_local_once` ile en sonuncuyu `set_app_volume` olarak gönderir; satır son yerel değişiminden sonraki 500 ms boyunca gelen durum değerlerini yok sayar (sürükleme sırasında zıplama olmasın). Boş: `_('Apps that use audio show up here')`.
4. **`_('Options')`**: `adw::SwitchRow` `_('Hide inactive apps')` (bağlı `hide-inactive-apps`); `adw::ExpanderRow` `_('Lower volume when headphones disconnect')` (`show_enable_switch: true`, `enable_expansion` bağlı `lower-volume-on-headphones-disconnect`, alt başlık §9.2 açıklaması) içinde `adw::SpinRow::with_range(10.0, 100.0, 5.0)` `_('Volume after disconnect')` (bağlı `headphones-disconnect-volume-percent`).
5. **`_('Apps in the list')`** `adw::ExpanderRow` (alt başlık `_('All')` / `_('Hidden: {}')`): `app_list` için `adw::ActionRow` + `gtk::CheckButton` (aktif = görünür) → `set_app_hidden {key, hidden: !active}`.

Güncelleme: `live::watch` her durumda `app_rows_key` + çıkış/giriş kimlik listesi değiştiyse grupları yeniden kurar, aksi hâlde yalnızca değerleri (`Scale::set_value`, etiketler, düğme görünürlükleri, seçili öğeler) — programatik değişiklikler `Cell<bool>` "updating" bayrağıyla eylem göndermez.

Run: `cargo test -p ubikit-settings` → Expected: PASS.

- [ ] **Step 3: Çeviriler, denetim, commit**

POTFILES'a `mixer.rs`; `make check-po`; yeni msgid'ler: "Apps" → "Uygulamalar", "Hidden: {}" → "Gizli: {}", "{}%" (Rust) → "%{}"; diğerleri Görev 13 ile aynı karşılıklar.

Run: `make check` → Expected: PASS. Elle: servis çalışırken `cargo run -p ubikit-settings -- --page=mixer`; bir akış çalarken (`pw-play` ile) satır görünür, sürgü `wpctl get-volume <id>` değerini değiştirir, sürükle-bırak sırayı değiştirir ve sabitleme sınırını geçemez.

```bash
git add crates/ubikit-settings po
git commit -m "feat(settings): add the Volume Mixer page

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 16: Dil tamamlığı ve paketleme

Spec §7.2 (bağımlılıklar), §11, §14 madde 18'in otomatik kısmı.

**Files:**
- Modify: `crates/ubikitd/Cargo.toml` (`[package.metadata.deb]`), `README.md`
- Modify: `po/POTFILES`, `po/tr.po` (son denetim)

**Interfaces:**
- Consumes: Görev 1–15'in tüm kullanıcı metinleri.
- Produces: eksiksiz Türkçe çeviri; `.deb` `depends` satırı `pipewire-bin` içerir.

- [ ] **Step 1: POTFILES eksik dosya denetimi**

Run:
```bash
comm -23 <(grep -rlE '\b(gettext|n_)\("|[^a-zA-Z_]_\(' crates/*/src extension --include=*.rs --include=*.js | sort) <(sort po/POTFILES)
```
Expected: boş çıktı. Bir dosya listelenirse `po/POTFILES`'a ekle (yalnızca kullanıcı metni içerenler; test yardımcıları değil).

- [ ] **Step 2: Türkçe tamlık ve sözlük uyumu**

Run: `make check-po` → Expected: `tr: N translated messages.` (untranslated/fuzzy yok).

Run (sözlük tutarlılığı, §11): 
```bash
grep -n -B1 -E 'msgstr ".*(Volume Mixer|Output Switcher|Microphone|Output unavailable|Reconnecting)' po/tr.po
```
Expected: çıktı yok (İngilizce kalmış msgstr yok). Ayrıca `po/tr.po`'da şu çiftleri gözle doğrula: "Default" → "Varsayılan", "(current)" içeren girdiler → "(geçerli)", "Unavailable" → "Kullanılamıyor", "Current" → "Geçerli", "Loading…" → "Yükleniyor…". Vorssaint'in "Mute off" HUD metni Ubikit'te "Microphone on" → "Mikrofon açık"tır.

- [ ] **Step 3: Paket meta verisi**

`crates/ubikitd/Cargo.toml`:

```toml
extended-description = """\
Ubikit puts the utilities you choose behind one GNOME top bar menu. \
It ships the Features hub, Keep Awake, a per-app volume mixer, an output \
switcher, audio device priority and a microphone mute."""
depends = "$auto, gnome-shell (>= 46), pipewire-bin"
```

(`libpulse0` `$auto` ile gelir; `pw-metadata` `pipewire-bin`'dedir.)

- [ ] **Step 4: README**

`## Status` bölümünü güncelle: "**Phase 1 (sound).** Volume Mixer, Output Switcher, Audio Device Priority and Mute Microphone work today, next to Keep Awake." `## Build` bağımlılık listesine `libpulse-dev` ekle; çalışma zamanı notu: "PipeWire with pipewire-pulse and WirePlumber (Ubuntu's default); `pw-metadata` from `pipewire-bin`." `## Develop`'a: "`make smoke-audio` runs an optional check against this session's PipeWire; it creates and removes its own null sinks." Bilinen farklar (spec §15 sonu) için kısa bir "Known differences" alt başlığı: sınırlayıcısız boost, akışı olmayan uygulamaların listede görünmemesi, aynı ses kartında jak değişiminde geri yükleme yapılmaması.

- [ ] **Step 5: Paket yapımı ve commit**

Run: `make check && make deb` → Expected: `target/debian/ubikit_*.deb` oluşur; `dpkg-deb -I target/debian/ubikit_*.deb | grep Depends` çıktısı `pipewire-bin` ve `libpulse0` içerir; `dpkg-deb -c target/debian/ubikit_*.deb | grep -E 'ubikit-boost-symbolic.svg|mixer-model.js|shortcuts.js'` üç dosyayı da gösterir.

```bash
git add crates/ubikitd/Cargo.toml README.md po
git commit -m "chore: complete Turkish translations and package the sound features

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 17: Kabul çalıştırması (Aşama 1 tamam)

Spec §14 (1–20). Bu makinede, kullanıcının gerçek oturumunda yapılır. Önce yardımcı betik eklenir; sonra her madde komutlarıyla doğrulanır. UI maddeleri elle gözlenir (panel/ayarlar). Başarısız madde → ilgili görevin dosyasında düzelt, `make check` ile doğrula, ayrı bir `fix:` commit'i at ve maddeyi baştan tekrarla.

**Files:**
- Create: `tests/audio/pw-fixtures.sh`
- Modify (gerekirse): kabul sırasında bulunan hataların dosyaları

**Interfaces:**
- Consumes: kurulu Ubikit (`make install` + oturumu kapatıp açma), `wpctl`, `pw-cli`, `pw-play`, `pw-dump`, `pw-metadata`, `pw-link`, `jq`, `gdbus`, `pidstat`, `python3` (hepsi kurulu; `pactl` yok).
- Produces: `tests/audio/pw-fixtures.sh` yardımcıları: `ubk_node PROP VALUE`, `ubk_sink NAME DESC [EK]`, `ubk_source NAME DESC`, `ubk_play APP_ID APP_NAME [TARGET]`, `ubk_destroy NAME`, `ubk_invoke FEATURE ACTION JSON`, `ubk_state FEATURE`, `ubk_save_defaults`, `ubk_cleanup`.

- [ ] **Step 1: `tests/audio/pw-fixtures.sh`**

```bash
#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Helpers for the Phase 1 acceptance run (spec §14). Usage:
#   source tests/audio/pw-fixtures.sh
# They only touch nodes named ubikit-test-* and streams started here, and
# ubk_cleanup puts the default output and input back.

UBK_RUN="${XDG_RUNTIME_DIR:-/tmp}"
UBK_SILENCE="$UBK_RUN/ubikit-silence.wav"
UBK_PIDS="$UBK_RUN/ubikit-fixture-pids"
UBK_DEFAULTS="$UBK_RUN/ubikit-fixture-defaults"

# PipeWire global id of the first node whose PROP equals VALUE.
ubk_node() {
    pw-dump | jq -r --arg p "$1" --arg v "$2" \
        '[.[] | select(.type == "PipeWire:Interface:Node" and .info.props[$p] == $v) | .id][0] // empty'
}

_ubk_wait_node() {
    local i
    for i in $(seq 50); do
        [[ -n "$(ubk_node node.name "$1")" ]] && return 0
        sleep 0.1
    done
    echo "node $1 did not appear" >&2
    return 1
}

# ubk_sink NAME DESC [EXTRA_PROPS]
ubk_sink() {
    pw-cli create-node adapter "{ factory.name=support.null-audio-sink node.name=$1 node.description=\"$2\" media.class=Audio/Sink object.linger=true audio.position=[FL FR] ${3:-} }" >/dev/null
    _ubk_wait_node "$1"
}

# ubk_source NAME DESC
ubk_source() {
    pw-cli create-node adapter "{ factory.name=support.null-audio-sink node.name=$1 node.description=\"$2\" media.class=Audio/Source/Virtual object.linger=true audio.position=[FL FR] }" >/dev/null
    _ubk_wait_node "$1"
}

ubk_destroy() {
    local id
    id="$(ubk_node node.name "$1")"
    [[ -n "$id" ]] && pw-cli destroy "$id" >/dev/null
}

_ubk_silence() {
    [[ -f "$UBK_SILENCE" ]] && return 0
    python3 - "$UBK_SILENCE" <<'PY'
import sys, wave
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(48000)
    w.writeframes(b"\0" * 48000 * 4 * 120)
PY
}

# ubk_play APP_ID APP_NAME [TARGET] — 120 s of silence in the background; prints the PID.
ubk_play() {
    _ubk_silence
    local target=()
    [[ -n "${3:-}" ]] && target=(--target "$3")
    pw-play -P "{ application.id = \"$1\" application.name = \"$2\" }" "${target[@]}" "$UBK_SILENCE" >/dev/null 2>&1 &
    echo $! >>"$UBK_PIDS"
    echo $!
}

_ubk_unwrap() {
    python3 -c 'import ast, sys; print(ast.literal_eval(sys.stdin.read().strip())[0])'
}

# ubk_invoke FEATURE ACTION JSON → the result JSON
ubk_invoke() {
    gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit \
        --method io.github.furkan.Ubikit1.Invoke "$1" "$2" "${3:-{\}}" | _ubk_unwrap
}

# ubk_state FEATURE → the state JSON
ubk_state() {
    gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit \
        --method io.github.furkan.Ubikit1.GetState "$1" | _ubk_unwrap
}

_ubk_default_id() {
    wpctl inspect "$1" 2>/dev/null | sed -n '1s/^id \([0-9]*\),.*/\1/p'
}

ubk_save_defaults() {
    printf '%s %s\n' "$(_ubk_default_id @DEFAULT_AUDIO_SINK@)" "$(_ubk_default_id @DEFAULT_AUDIO_SOURCE@)" >"$UBK_DEFAULTS"
}

ubk_cleanup() {
    if [[ -f "$UBK_PIDS" ]]; then
        xargs -r kill 2>/dev/null <"$UBK_PIDS"
        rm -f "$UBK_PIDS"
    fi
    pw-dump | jq -r '.[] | select(.type == "PipeWire:Interface:Node"
        and ((.info.props["node.name"] // "") | startswith("ubikit-test-"))) | .id' |
        xargs -r -n1 pw-cli destroy >/dev/null
    if [[ -f "$UBK_DEFAULTS" ]]; then
        local sink source
        read -r sink source <"$UBK_DEFAULTS"
        [[ -n "$sink" ]] && wpctl set-default "$sink"
        [[ -n "$source" ]] && wpctl set-default "$source"
        rm -f "$UBK_DEFAULTS"
    fi
}
```

`chmod +x tests/audio/pw-fixtures.sh`. Run: `bash -n tests/audio/pw-fixtures.sh && source tests/audio/pw-fixtures.sh && ubk_save_defaults && ubk_sink ubikit-test-probe "Ubikit Probe" && ubk_node node.name ubikit-test-probe && ubk_cleanup && cat "$XDG_RUNTIME_DIR/ubikit-fixture-defaults" 2>/dev/null; wpctl status | grep -c ubikit-test` → Expected: bir sayı (düğüm kimliği), ardından `0`.

```bash
git add tests/audio/pw-fixtures.sh
git commit -m "test: add PipeWire fixture helpers for the Phase 1 acceptance run

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

- [ ] **Step 2: Hazırlık**

```bash
make check && make smoke-audio
make install
```
Oturumu kapatıp aç (Wayland eklenti yüklemesi). Ardından her terminalde: `cd <repo> && source tests/audio/pw-fixtures.sh && ubk_save_defaults`.

- [ ] **Step 3: Kabul maddeleri** (her madde: komutlar → beklenen)

1. `make check` ve `make smoke-audio` → ikisi de temiz (Step 2).
2. Ayarlar → Özellik Merkezi: dört ses özelliğinin anahtarı var; `music_block` "Not available on Ubuntu"/"Ubuntu'da desteklenmiyor". Aşama 0'dan `essential` kullanıcısı benzetimi: `gsettings set io.github.furkan.Ubikit preset-offered "[]"; gsettings set io.github.furkan.Ubikit last-preset essential; gsettings set io.github.furkan.Ubikit installed-features "['keep_awake']"` → `systemctl --user restart ubikitd` → Özellik Merkezi'nin üstünde "Ön ayarınıza yeni özellikler eklendi: Ses Mikseri, Çıkış Değiştirici, Mikrofonu Sessize Al" satırı; "Kur" → `gsettings get io.github.furkan.Ubikit installed-features` üçünü de içerir; uygulamayı kapatıp açınca satır yoktur.
3. Mixer sekmesi: Çıkış seçicide "Built-in Audio Analog Stereo (geçerli)"; `wpctl get-volume @DEFAULT_AUDIO_SINK@` panel sürgüsüyle ±%1 aynı; sürgüyü %40'a çek → `wpctl get-volume @DEFAULT_AUDIO_SINK@` → `Volume: 0.40`.
4. `ubk_play ubikit.test.b "Ubikit B"; ubk_play ubikit.test.a "Ubikit A"` → 1 s içinde iki satır, sıra A, B; ikisinde yeşil nokta. `ubk_state mixer | jq -r '.apps[].key'` → `ubikit.test.a` sonra `ubikit.test.b`.
5. A'yı %50 yap (sürgü veya etikete `50` yaz) → `wpctl get-volume $(ubk_node application.id ubikit.test.a)` → `Volume: 0.79`; B → `1.00`; en geç 1 s sonra `dconf read /io/github/furkan/Ubikit/features/mixer/app-volumes` `"ubikit.test.a":0.5` içerir. "%100'e sıfırla" → girdi silinir (`'{}'`), sıfırla düğmesi kaybolur.
6. A'yı %150 → sürgü ve etiket amber + şimşek; `wpctl get-volume …a` → `1.14`. A'nın sessiz düğmesi → `0.00` ve kayıt `0`; tekrar → `1.14`.
7. `pkill -f 'ubikit.test.a'` (veya `kill` ile A'nın PID'i) ve `ubk_play ubikit.test.a "Ubikit A"` → 1 s içinde `wpctl get-volume $(ubk_node application.id ubikit.test.a)` → `1.14`.
8. `ubk_sink ubikit-test-spk "Ubikit Test Speakers"`; A'nın çıkış seçicisi → "Ubikit Test Speakers": `pw-link -l | grep -A2 'Ubikit A'` A'nın çıkış portlarını `ubikit-test-spk`'ya bağlı gösterir; `dconf read …/app-outputs` `"ubikit.test.a":"ubikit-test-spk"`. `ubk_destroy ubikit-test-spk` → A varsayılana düşer; satırda "Çıkış kullanılamıyor" + "Bu cihaz geri gelene kadar varsayılan kullanılıyor."; `app-outputs` kaydı durur. `ubk_sink ubikit-test-spk "Ubikit Test Speakers"` → 1 s içinde `pw-link -l` A'yı yeniden `ubikit-test-spk`'ya bağlı gösterir.
9. Mixer çıkış seçicisinden "Ubikit Test Speakers" → `dconf read …/app-outputs` → `'{}'`; `app-volumes` aynı; `pw-metadata -n default | grep "id:$(ubk_node application.id ubikit.test.a) "` hedef girdisi göstermez; `wpctl set-default $(ubk_node node.name alsa_output.pci-0000_00_1f.3.analog-stereo)` → `pw-link -l` A'yı yerleşik çıkışa bağlı gösterir.
10. "Etkin olmayan uygulamaları gizle" açık → çalan, özelleştirilmemiş B görünür kalır. A → "Listeden Gizle": satır kaybolur; `wpctl get-volume …a` → `1.00`; `dconf read …/app-volumes` A'nın değerini hâlâ içerir; "Listedeki uygulamalar" altbilgisi "Gizli: 1"; A'yı işaretle → satır döner ve `wpctl` → `1.14`.
11. B → "Üste Sabitle" → B en üstte; A'nın "Yukarı Taşı"sı duyarsız (sabitleme sınırı). Ayarlar → Ses Mikseri sayfasında sürükle-bırak aynı kurallarla çalışır. A ve B'yi kapatıp (`ubk_cleanup` değil, yalnızca `kill` PID'leri) yeniden `ubk_play` ile açınca sıra korunur.
12. Kulaklık koruması: seçeneği aç (%25). `ubk_sink ubikit-test-hp "Ubikit Test Headphones" 'device.form-factor=headphone'`; `ubk_destroy ubikit-test-spk; ubk_sink ubikit-test-spk "Ubikit Test Speakers" 'priority.session=3000'`; `wpctl set-volume $(ubk_node node.name ubikit-test-spk) 0.8`; Mixer'dan varsayılanı "Ubikit Test Headphones" yap; `ubk_destroy ubikit-test-hp` → `wpctl get-volume $(ubk_node node.name ubikit-test-spk)` → `0.25`. Kulaklığı yeniden oluştur ve varsayılan yap → spk `0.80`. Aynı deneyi tekrarla ama kulaklık dönmeden önce `wpctl set-volume <spk> 0.5` → kulaklık dönünce spk `0.50` kalır.
13. Çıkış değiştirici: "Kısayolla çıkış değiştir" aç → `ubk_state sound_output_switcher | jq '.devices[] | select(.selected) | .id'` geçerli çıkışı gösterir. İki test sink'ini seç; `Ctrl+Alt+Super+S` → varsayılan seçim sırasıyla döner ve sarar (`wpctl status`'ta `*`), her basışta cihaz adlı OSD; `dconf read …/app-outputs` `'{}'`. Seçili sink'leri yok et → basış "En az bir kullanılabilir çıkış seçin." OSD'si ve panelde uyarı.
14. Ses önceliği: kur → `ubk_state audio_priority | jq -r '.output.devices[].id'` geçerli cihazla başlar; varsayılan değişmez. `ubk_sink ubikit-test-x "Ubikit Test X"` → ~2 s sonra listenin sonunda (kartsız → sanal). Panelde X için "Yukarı Taşı" ile 1. sıraya al → 0.25 s içinde `wpctl inspect @DEFAULT_AUDIO_SINK@ | grep node.name` → `ubikit-test-x`. `wpctl set-default <yerleşik-id>` → değişmez (elle seçim kalır). `ubk_destroy ubikit-test-x; ubk_sink ubikit-test-x "Ubikit Test X"` → ~0.25 s sonra X varsayılan.
15. Mikrofonu sessize al: `ubk_source ubikit-test-mic "Ubikit Test Mic"`; kısayolu aç; `Ctrl+Alt+Super+M` → `wpctl get-volume $(ubk_node node.name ubikit-test-mic)` `[MUTED]` içerir; OSD "Mikrofon sessizde"; üst barda kırmızı mikrofon. Sessizken `ubk_source ubikit-test-mic2 "Ubikit Test Mic 2"` → hemen `[MUTED]`. `systemctl --user restart ubikitd` → ikisi hâlâ `[MUTED]`, gösterge duruyor, `cat ~/.local/state/ubikit/mic-mute.json` `"muted":true`. Tekrar kısayol → test mikrofonları açık; **yerleşik mikrofon** (`wpctl get-volume @DEFAULT_AUDIO_SOURCE@` testten önce `[MUTED]` idi) sessiz kalır. `wpctl set-default $(ubk_node node.name ubikit-test-mic)`; sessize al; `wpctl set-mute $(ubk_node node.name ubikit-test-mic) 0` → `ubk_state mic_mute | jq .muted` → `false`, test-mic2 açılır, gösterge kaybolur. Sessizken Ayarlar → Mikrofonu Sessize Al → "Etkin" kapat → hiçbir test mikrofonu `[MUTED]` değil; aynısını özelliği kaldırarak tekrarla.
16. Tercih edilen mikrofon: Mixer'da "Ubikit Test Mic" seç → `wpctl inspect @DEFAULT_AUDIO_SOURCE@ | grep node.name` → `ubikit-test-mic`. `ubk_destroy ubikit-test-mic` → seçicide "Mikrofon kullanılamıyor" + "Bu mikrofon geri gelene kadar varsayılan kullanılıyor."; yeniden oluştur → yeniden varsayılan. Mixer'ı kaldır → özgün varsayılan source geri gelir. Ses önceliği giriş açıkken seçici geçerli girişi gösterir ve seçim doğrudan uygulanır.
17. `systemctl --user restart pipewire-pulse` → panelde kısa süre "Ses sunucusuna yeniden bağlanılıyor…"; 5 s içinde normal; `wpctl get-volume $(ubk_node application.id ubikit.test.a)` kayıtlı kazancı (ör. `1.14`) gösterir (akış yeniden başlamışsa yeniden `ubk_play`).
18. `LANGUAGE=tr` (oturum dili Türkçe ise doğrudan): panel, OSD'ler ve dört ayarlar sayfasında İngilizce metin kalmaz; `make check-po` geçer.
19. Devir işleri: servis kapalıyken değil, oturum açılışında panel ilk açılışta "Yükleniyor…" gösterir. `gdbus call --session --dest io.github.furkan.Ubikit1 --object-path /io/github/furkan/Ubikit --method io.github.furkan.Ubikit1.OpenSettings ''` sonrası `systemctl --user list-units 'app-io.github.furkan.Ubikit-*'` kapsamı gösterir. `ubk_invoke mixer nope '{}'` → hata metni "Bilinmeyen eylem: nope". `./packaging/uninstall.sh` açık ayarlar penceresini kapatır (sonra `make install` ile geri kur). `systemd-run` başarısızlığı: `PATH` içinde başarısız dönen sahte bir `systemd-run` ile servisi başlat (`systemctl --user set-environment PATH=/tmp/fakebin:$PATH; systemctl --user restart ubikitd`, `/tmp/fakebin/systemd-run` = `#!/bin/sh\nexit 1`) → `OpenSettings` → `journalctl --user -u ubikitd -n 20` "ubikit-settings exited with exit status: 1" içerir; sonra `systemctl --user unset-environment PATH && systemctl --user restart ubikitd`.
20. Boşta enerji: akış yokken (`ubk_cleanup`), mixer kurulu → `pidstat -p $(pidof ubikitd) 60 1` ortalama `%CPU` < 0.1. Dört ses özelliğini kaldır → `wpctl status` "Clients" listesinde "Ubikit" yok.

- [ ] **Step 4: Temizlik ve kapanış**

Run: `ubk_cleanup && wpctl status | grep -c ubikit-test` → Expected: `0`; varsayılan çıkış/giriş testten önceki gibi.

Kabul sırasında düzeltme yapıldıysa her biri kendi `fix:` commit'indedir. Son olarak:

```bash
git log --oneline feat/asama-1 | head -30
```

Expected: Görev 1–17 commit'leri ve varsa düzeltmeler; çalışma ağacı temiz (`git status`).

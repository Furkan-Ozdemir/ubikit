# Ubikit — Yol Haritası ve Aşama 0 (Temel) Tasarımı

- **Tarih:** 2026-10-12
- **Durum:** Onaylandı (yol haritası + Aşama 0 bölüm 1–3)
- **Kaynak:** [vorssaint/vorssaint-utils](https://github.com/vorssaint/vorssaint-utils) (macOS, Swift, ~295k satır, GPL-3.0-or-later)
- **Hedef platform:** Ubuntu 24.04 LTS, GNOME Shell 46, Wayland

## 1. Amaç ve kapsam

Ubikit, Vorssaint'in Ubuntu'ya yönelik **bağımsız ve resmî olmayan** bir portudur: tek bir üst bar
ikonunun arkasında, kullanıcının yalnızca istediği özellikleri kurduğu bir yardımcı araç seti.
Hesap, telemetri ve abonelik yoktur.

Kaynak koddan hiçbir satır taşınamaz (AppKit/CoreAudio/ScreenCaptureKit); her özellik Linux
API'leriyle sıfırdan yazılır. Proje aşamalara bölünür; **her aşama kendi spec → plan → uygulama
döngüsüne sahiptir** ve sonunda kurulabilir, çalışan bir sürüm üretir. Bu doküman yol haritasını ve
yalnızca **Aşama 0 (Temel)** tasarımını kapsar.

### Lisans ve marka

- Lisans: **GPL-3.0-or-later**; her kaynak dosyada `SPDX-License-Identifier` başlığı.
- Vorssaint `TRADEMARKS.md` gereği ad, logo, ikon, paket kimliği ve görsel kimlik kullanılmaz.
  Uygulama kimliği `io.github.furkan.Ubikit`, ikon özgündür.
- README: "Vorssaint'ten esinlenen bağımsız Linux portu; Vorssaint ile bağlantılı veya onaylı değildir."

## 2. Mimari

Hibrit yapı: GNOME Shell eklentisi + Rust servis + ayrı Rust ayarlar uygulaması, aralarında D-Bus.

```
┌──────────────── GNOME Shell (gnome-shell süreci) ────────────────┐
│ ubikit@furkan.github.io  (GJS, ESM)                              │
│  • üst bar ikonu + sekmeli panel                                 │
│  • Shell tarafı özellikler (pencere, Island, kısayol… Aşama 3+)  │
└───────────────┬──────────────────────────────────┬───────────────┘
                │ D-Bus (session)                  │ GSettings (kısayol, Aşama 1+)
┌───────────────▼──────────────┐   ┌───────────────▼───────────────┐
│ ubikitd (Rust, glib + zbus)  │   │ ubikit-settings (Rust, GTK4/   │
│  • katalog, runtime          │◄──┤ libadwaita 1.5)                │
│  • daemon tarafı özellikler  │   │  • Ayarlar, Özellik Merkezi,   │
│  • GSettings yazar/dinler    │   │    ilk kurulum sihirbazı       │
└──────────────────────────────┘   └────────────────────────────────┘
```

Gerekçeler:

- **Wayland** genel giriş dinlemeyi, pencere yönetimini ve ekran yakalamayı uygulamalara kapatır;
  bunlar yalnızca Shell eklentisi (veya portal / evdev) üzerinden yapılabilir.
- **Ağır işler Shell dışında** çalışır; bir özellik takılırsa masaüstü donmaz.
- **Rust**: sürekli açık servis için düşük bellek (~10 MB), Aşama 4'teki evdev/uinput giriş yolunda
  düşük gecikme, uzun soluklu projede tip güvenliği, tek ikili dağıtım.
- **Ayarlar ayrı ikili**: pencere kapalıyken GTK belleğe yüklenmez; servis hafif kalır.
- **Servis GLib ana döngüsünde çalışır** (tokio yok): GSettings değişiklik bildirimleri zaten GLib
  döngüsü ister; zbus (`async-io`) çalıştırıcıdan bağımsızdır. D-Bus çağrıları zbus'ın iç
  iş parçacığında alınır, kanal üzerinden ana iş parçacığındaki runtime'a iletilir.
- GNOME Shell eklentileri yalnızca GJS ile yazılabildiği için eklenti JavaScript'tir.
- Eklenti servisle **yalnızca D-Bus** üzerinden konuşur; ayar okumaz/yazmaz. Tek istisna (Aşama 1+):
  `Main.wm.addKeybinding`'e kısayol anahtarını içeren `Gio.Settings` nesnesini vermek.

## 3. Yol haritası

| Aşama | İçerik | Ana Linux bileşenleri |
|---|---|---|
| **0. Temel** | Panel, Özellik Merkezi, ön ayarlar, ayarlar + dışa/içe aktarma, sihirbaz, TR/EN, kurulum, Keep Awake (kanıt özelliği) | GSettings, D-Bus, gettext, GNOME SessionManager |
| **1. Ses** | Uygulama başına ses + %100 üstü, uygulama başına çıkış, çıkış değiştirici, mikrofon araçları | PipeWire / PulseAudio |
| **2. Sistem** | CPU/GPU/RAM/sıcaklık/pil/güç, grafikler, üst bar göstergeleri, ağ + hız testi, uyarılar, bağlı cihazlar | `/proc`, hwmon, UPower, nvidia-smi/amdgpu |
| **3. Pencereler** | Pencere yerleştirme, ekranlar arası taşıma, konum geri yükleme, uygulama değiştirici, son pencerede çıkma, Ctrl+Q/W koruması, Dock tıklamaları/önizleme | Mutter (eklenti) |
| **4. Klavye/Fare** | Kısaltmalar, ivme, doğrusal/yumuşak kaydırma, odak-fare, kaydırma yönü, yan tuşlar, tuş atama, debounce, Super tuşu, kısayol yöneticisi | gsettings, evdev/uinput yardımcısı |
| **5. Pano/Dosyalar** | Pano geçmişi, otomatik temizleme, düz yapıştırma, Raf, Nautilus kısayolları, URL temizleme, paket yükleyici | Shell pano API, Nautilus eklentisi |
| **6. Günlük araçlar** | Komut Çubuğu, hızlı panel, hızlı ayarlar, dairesel menü, not defteri, temizlik modu, duvar kağıdı | MPRIS, Shell UI |
| **7. Yakalama** | Ekran görüntüsü + editör, kayıt, kamera, OCR/QR, renk seçici, medya araçları | Portal/Shell Screenshot, GStreamer, tesseract, zbar, ffmpeg |
| **8. Uygulama yönetimi** | Güncellemeler, temizleyici, mesajlaşma indirmeleri, kaldırıcı, paket yöneticisi, port yöneticisi, süreç sonlandırma | PackageKit, apt/snap/flatpak, `ss` |
| **9. Enerji/Ekran** | Ekran başına parlaklık, uykuda Bluetooth; **deneysel** fan kontrolü | logind, ddcutil, BlueZ, hwmon pwm + polkit |
| **10. Dynamic Island** | Dynamic Island + tüm uzantıları (`island*`), AI ajan takibi (`island_agents`) | MPRIS, Shell UI |

> **Karar (2026-10-13):** Dynamic Island özellikleri en sona bırakıldı; Aşama 6 Dynamic Island'sız ilerler, Island ve AI ajan takibi yeni Aşama 10'dur.

> **Karar (2026-10-14):** Aşama 4 (Klavye/Fare) yapılmayacak; sıra 5 → 3 → 6 → 7 → 8 → 9 → 10. `mouse_keyboard` grubundaki Aşama 4 girdileri katalogda uygulanmamış kalır ve Özellik Merkezi'nde "Planlanmadı" rozetiyle gösterilir (ayrıntı: [Aşama 5 spec'i §2](2026-10-14-ubikit-asama5-pano-dosyalar-design.md)).

> **Karar (2026-10-28):** Aşama 3 ve 10 yapılmayacak; Aşama 6'da yalnız `quick_launcher`, `quick_toggles`, `cleaning_mode` ve `scratchpad` yapılır (`radial_menu`, `command_bar`, `wallpaper` yapılmayacak); sıra 6 → 7 → 8 → 9. Planlanmayan ve `support = none` girdiler katalogda saklı kimlik olarak kalır ama hiçbir kullanıcı yüzeyinde gösterilmez; "Planlanmadı" rozeti kalkar (ayrıntı: [Aşama 6 spec'i §2](2026-10-28-ubikit-asama6-gunluk-araclar-design.md)).

**Ubuntu'da olmayanlar:** Music engelleyici, XDR ekstra parlaklık, sabit Space sırası (GNOME'da
zaten sabit), Finder F2 (Nautilus'ta yerleşik), yeşil düğmeyle tam ekran (GNOME maximize zaten
böyle). **Değişenler:** Homebrew → apt/snap/flatpak, Finder → Nautilus, DMG → .deb/AppImage.

## 4. Özellik kataloğu

Katalog `ubikit-core` içinde tek kaynak olarak tanımlanır; eklenti ve ayarlar uygulaması onu
`GetCatalog()` üzerinden alır. ID'ler kalıcıdır: eklenebilir, **asla yeniden adlandırılmaz**.

Her girdi şu alanları taşır:

| Alan | Tip | Açıklama |
|---|---|---|
| `id` | `snake_case` string | Kalıcı kimlik |
| `group` | enum | Hub bölümü (aşağıdaki sırayla) |
| `side` | `shell` \| `daemon` \| `both` | Kodun çalıştığı yer |
| `energy` | enum | `idle`, `polling`, `input`, `pointer`, `capture` — açıkken neyi canlı tuttuğu (statik, ölçüm değil) |
| `permissions` | liste | `input_group`, `uinput`, `i2c`, `polkit`, `portal_screencast`, `camera` |
| `support` | `full` \| `partial` \| `none` | Ubuntu'daki karşılık düzeyi |
| `phase` | 0–10 | Uygulanacağı aşama |
| `implemented` | bool | Bu sürümde kurulabilir mi |
| `panel_tab` | `mixer` \| `system` \| `controls` \| `tools` \| yok | Paneldeki yeri |

Gruplar (hub sırası): `windows_dock`, `mouse_keyboard`, `clipboard_files`, `sound`,
`energy_display`, `tools`, `dynamic_island`, `monitor`.

Tam katalog:

| Grup | ID → aşama (destek) |
|---|---|
| windows_dock | `switcher`→3 · `dock_preview`→3 (partial) · `dock_click`→3 (partial) · `window_maximizer` (none) · `window_layout`→3 · `auto_quit`→3 · `spaces_order` (none) |
| mouse_keyboard | `scroll_inverter`→4 · `scroll_horizontal`→4 · `focus_follows_mouse`→4 · `smooth_scroll`→4 (partial) · `linear_scroll`→4 (partial) · `mouse_acceleration`→4 · `mouse_navigation`→4 · `mouse_button_shortcuts`→4 · `middle_click`→4 · `mouse_click_debounce`→4 · `keyboard_debounce`→4 · `text_snippets`→4 (partial) · `super_key`→4 · `quit_window_protection`→3 (partial) |
| clipboard_files | `clipboard_history`→5 · `paste_plain`→5 · `nautilus_cut_paste`→5 (partial) · `nautilus_rename` (none) · `shelf`→5 · `url_cleaner`→5 · `package_installer`→5 (partial) |
| sound | `mixer`→1 · `sound_output_switcher`→1 · `audio_priority`→1 · `mic_mute`→1 · `music_block` (none) |
| energy_display | `keep_awake`→**0** · `brightness`→9 · `extra_brightness` (none) · `bluetooth_sleep`→9 |
| tools | `quick_launcher`→6 · `quick_toggles`→6 · `color_picker`→7 · `screen_ocr`→7 · `cleaning_mode`→6 · `media_tools`→7 · `cleaner`→8 · `uninstaller`→8 · `package_manager`→8 · `app_updates`→8 · `screenshot`→7 · `camera_preview`→7 · `radial_menu`→6 · `scratchpad`→6 · `command_bar`→6 · `screen_recorder`→7 · `wallpaper`→6 · `kill_process`→8 · `port_manager`→8 |
| dynamic_island | `island`→10 (partial: çentik yok, üst-orta simülasyon) · `island_calendar`→10 · `island_notifications`→10 · `island_gestures`→10 · `island_timer`→10 · `island_accessories`→10 · `island_lyrics`→10 · `island_queue`→10 (partial) · `island_live_equalizer`→10 · `island_downloads`→10 · `island_agents`→10 · `island_watch`→10 · `island_mascot`→10 |
| monitor | `monitor_cpu`→2 · `monitor_gpu`→2 (partial) · `monitor_memory`→2 · `monitor_network`→2 · `monitor_disk`→2 · `monitor_power`→2 · `connected_devices`→2 · `fan_control`→9 (partial, deneysel) |

Belirtilmeyen destek düzeyi `full`'dur. Aşama 0'da yalnızca `keep_awake` için `implemented = true`.

### Ön ayarlar

| Ön ayar | Özellikler |
|---|---|
| `essential` | `mixer`, `keep_awake`, `monitor_cpu`, `monitor_gpu`, `monitor_memory`, `monitor_network`, `monitor_disk`, `monitor_power` |
| `windows` | `switcher`, `window_layout`, `dock_preview`, `dock_click` |
| `battery` | `monitor_cpu`, `monitor_memory`, `monitor_power` |

Ön ayar uygulamak: listedeki **uygulanmış** özellikleri kurar, listede olmayan kurulu özellikleri
kaldırır. Henüz uygulanmamış özellikler sessizce atlanır. Kaldırma ayar silmez; yeniden kurulumda
ayarlar geri gelir. Uygulanan ön ayarın **kimliği** ayrıca `last-preset` anahtarına kaydedilir; yeni bir
aşamada uygulanan özellik bu listede ise kullanıcıya "Ön ayarınıza yeni özellik eklendi, kurulsun
mu?" önerilir (Aşama 1+; ayrıntı: Aşama 1 spec'i §2, `preset-offered` anahtarı).

## 5. Depo yapısı

```
ubikit/
├─ Cargo.toml                       workspace
├─ crates/
│  ├─ ubikit-core/                  saf Rust, UI ve D-Bus bağımsız
│  │  └─ src/{catalog,presets,runtime,settings,export}.rs
│  ├─ ubikitd/                      servis: glib ana döngüsü + zbus (async-io) + tracing(journald)
│  │  └─ src/{main,app,api,gio_backend,launcher,logging,i18n}.rs, src/features/keep_awake.rs
│  └─ ubikit-settings/              gtk4-rs + libadwaita-rs (feature v1_5)
│     └─ src/{main,hub,wizard,pages/keep_awake}.rs
├─ extension/ubikit@furkan.github.io/
│  ├─ metadata.json  extension.js  stylesheet.css
│  ├─ panel/{indicator,tabs,model}.js
│  └─ dbus/client.js
├─ data/
│  ├─ io.github.furkan.Ubikit.gschema.xml
│  ├─ io.github.furkan.Ubikit.service       (D-Bus aktivasyonu → systemd)
│  ├─ ubikitd.service                       (systemd user unit)
│  ├─ io.github.furkan.Ubikit.desktop       (ubikit-settings)
│  └─ icons/                                (özgün SVG)
├─ po/  POTFILES  tr.po
├─ packaging/  install.sh  uninstall.sh
├─ tests/  dbus_integration.rs  extension/ (gjs testleri)
├─ Makefile   (build, check, install, nested-shell)
├─ LICENSE  README.md
```

## 6. Ayarlar (GSettings)

Şema `io.github.furkan.Ubikit`, yol `/io/github/furkan/Ubikit/`:

| Anahtar | Tip | Varsayılan | Yazan |
|---|---|---|---|
| `installed-features` | `as` | `[]` | **yalnızca ubikitd** (`SetInstalled`/`ApplyPreset`) |
| `has-onboarded` | `b` | `false` | ubikit-settings (sihirbaz sonu) |
| `last-preset` | `s` | `''` | ubikitd |

Her özellik bir alt şemaya sahiptir: `io.github.furkan.Ubikit.<id-kebab>` →
`/io/github/furkan/Ubikit/features/<id-kebab>/`. Her alt şemada `enabled (b, true)` bulunur.

`keep-awake` alt şeması:

| Anahtar | Tip | Varsayılan | Anlam |
|---|---|---|---|
| `enabled` | `b` | `true` | Özellik açık (kurulu + açık ⇒ servis çalışır) |
| `default-duration-minutes` | `u` | `0` | Panelden açılınca süre; `0` = süresiz |
| `prevent-idle` | `b` | `true` | Ekran kararmasını/kilitlenmeyi engelle |
| `prevent-suspend` | `b` | `true` | Uykuya geçmeyi engelle |

Kurulu bilgisi açık/kapalı ayarının **üstünde** bir katmandır: kaldırılan özellik hiç yüklenmez,
ayarları korunur.

Büyük veri (sonraki aşamalar) `~/.local/share/ubikit/<feature>/` altında tutulur.

### Dışa / içe aktarma

```json
{ "format": "ubikit-settings", "version": 1,
  "keys": { "io.github.furkan.Ubikit/installed-features": ["keep_awake"],
            "io.github.furkan.Ubikit.keep-awake/default-duration-minutes": 30 } }
```

İçe aktarma önce **tümünü doğrular**: biçim/sürüm hatalıysa hiçbir şey değişmez; bilinmeyen
şema/anahtarlar raporlanıp atlanır; tip uyuşmayan değer → tüm içe aktarma reddedilir.
`installed-features` içe aktarılırken `SetInstalled` yolundan geçer (yalnızca servis yazar kuralı).

## 7. D-Bus arayüzü

Bus adı / arayüz `io.github.furkan.Ubikit1`, nesne `/io/github/furkan/Ubikit`.

```
Methods
  GetCatalog()                              → s   JSON nesne: { groups, presets, features } — features:
                                                  katalog girdileri + installed, enabled, state
  SetInstalled(s id, b installed)                 bilinmeyen/uygulanmamış id → D-Bus hatası
  ApplyPreset(s preset)
  Invoke(s feature, s action, s args_json)  → s   özellik kurulu+çalışır değilse → hata
  GetState(s feature)                       → s
  OpenSettings(s page)                            ubikit-settings --page=<page>
  ExportSettings()                          → s
  ImportSettings(s json)                    → s   rapor: { applied, skipped: [...] }
Signals
  FeatureStateChanged(s feature, s state_json)
  CatalogChanged()
Properties
  ApiVersion  u  (=1)
```

Hata adları `io.github.furkan.Ubikit1.Error.{UnknownFeature,NotImplemented,NotRunning,InvalidArgs,InvalidImport,Failed}`.

Ortak durum JSON'u: `{ "status": "stopped" | "running" | "error", "message"?: string, ... }` +
özelliğe özgü alanlar. Keep Awake: `{ "active": bool, "until": unix_seconds | null }`.

## 8. Çalışma zamanı

```rust
#[async_trait(?Send)]   // her şey ana iş parçacığında
pub trait Feature {
    fn id(&self) -> &'static str;
    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String>;
    async fn stop(&mut self);
    async fn invoke(&mut self, ctx: &FeatureCtx<'_>, action: &str, args: Value) -> Result<Value, InvokeError>;
    async fn settings_changed(&mut self, _ctx: &FeatureCtx<'_>) {}
    fn state(&self) -> serde_json::Map<String, Value>;
}
```

- Runtime, `installed-features` ve her özelliğin `enabled` anahtarını dinler. Hedef durum =
  kurulu ∧ açık. Hedef değişince `start`/`stop` çağrılır.
- `start` hatası → özellik `error` durumuna geçer, mesaj saklanır; diğer özellikler etkilenmez.
  `Invoke(feature,"retry")` yeniden `start` dener.
- Durum her değiştiğinde `FeatureStateChanged` yayınlanır.
- Servis SIGTERM aldığında tüm çalışan özellikler için `stop()` çağrılır.
- Durum makinesi `ubikit-core`'da bir `SettingsBackend` trait'i üzerinden yazılır
  (gerçek: `gio::Settings`; test: bellek içi sahte).

### Keep Awake (kanıt özelliği)

- Eylemler: `toggle`, `activate {minutes?}`, `deactivate`.
- Aktifleşince `org.gnome.SessionManager.Inhibit(app_id="io.github.furkan.Ubikit",
  toplevel_xid=0, reason, flags)` çağrılır; flags = `prevent-suspend`→4 (suspend) | `prevent-idle`→8 (idle).
  Dönen cookie saklanır; kapatılınca `Uninhibit(cookie)`.
- Süreli kullanımda GLib zamanlayıcısı süre dolunca `expire {token}` gönderir; eski token'lar yok sayılır.
- `activate` ayrıca test amaçlı `seconds` argümanı kabul eder (`minutes`'tan önceliklidir).
- Servis çökerse D-Bus bağlantısı kopar ve GNOME engeli kendiliğinden kaldırır.
- Inhibit ayarları aktifken değişirse engel yeni bayraklarla yenilenir.

## 9. GNOME Shell eklentisi

- `metadata.json`: `uuid = ubikit@furkan.github.io`, `shell-version = ["46","47","48"]`
  (yalnızca 46 test edilir; diğerleri "en iyi çaba").
- `enable()`: üst bar ikonu (PanelMenu.Button) + D-Bus proxy (`Gio.DBusProxy`, aktivasyon açık).
  `disable()`: tüm sinyal bağlantıları, zamanlayıcılar ve UI nesneleri temizlenir (EGO kuralları).
- Panel: dört sekme — **Mixer · Sistem · Kontroller · Araçlar**. Her sekme `panel_tab`'ı eşleşen
  **kurulu** özellikleri gösterir; boş sekme "Özellik Merkezi'nden özellik kur" bağlantısı gösterir.
  Alt satırda "Ayarlar" düğmesi → `OpenSettings("")`.
- Keep Awake satırı (Kontroller): anahtar + kalan süre; uzun tıklama/alt menü: 15 dk, 1 sa, 3 sa, süresiz.
- Panel modeli (`panel/model.js`) saf fonksiyondur: `(catalogJson, states) → sekme/satır modeli`;
  gjs ile birim testine tabidir.
- Servis erişilemezse panelde tek satır: "Ubikit servisi çalışmıyor" + "Yeniden başlat"
  (`systemctl --user restart ubikitd`). `ApiVersion ≠ 1` → "Sürüm uyuşmazlığı, Ubikit'i güncelleyin";
  başka çağrı yapılmaz.

## 10. Ayarlar uygulaması (ubikit-settings)

- `Adw.Application`, `Adw.NavigationSplitView`: kenar çubuğunda "Özellik Merkezi", "Genel"
  ve kurulu özelliklerin sayfaları.
- **Özellik Merkezi:** üstte ön ayar kartları; altta gruplara ayrılmış `Adw.ActionRow`'lar —
  ad, açıklama, enerji rozeti, izin rozetleri, kur/kaldır anahtarı.
  `implemented = false` → anahtar yerine "Yakında · Aşama N" rozeti.
  `support = none` → gri satır, "Ubuntu'da desteklenmiyor".
  Kur/kaldır → `SetInstalled`; liste `CatalogChanged` ile tazelenir.
- **Genel:** dışa aktar / içe aktar (dosya seçici, JSON), içe aktarma raporu diyaloğu.
- **Keep Awake sayfası:** varsayılan süre, ekran kararmasını engelle, uykuyu engelle.
- **Sihirbaz:** `has-onboarded = false` iken servis ilk açılışta `ubikit-settings --wizard`
  başlatır. Adımlar: Hoş geldin → Ön ayar seç (veya "Kendim seçeceğim") → İzinler (yalnızca
  seçilenler izin istiyorsa) → Bitti. Bitti'de `has-onboarded = true`.
- `--page=<id>` ile doğrudan bir sayfa açılır; zaten açıksa mevcut pencere öne gelir
  (`GApplication` tekil örnek).

## 11. Hata yönetimi

| Durum | Davranış |
|---|---|
| Servis yok / çöktü | Panelde hata satırı + yeniden başlat. systemd `Restart=always`, `RestartSec=1`, `StartLimitBurst=5`, `StartLimitIntervalSec=60` (`on-failure` temiz SIGTERM çıkışında yeniden başlatmaz). |
| Tek özellik hatası | Yalnızca o özellik `error`; hub + panelde mesaj ve "Tekrar dene". |
| API sürüm uyuşmazlığı | Panelde uyarı, çağrı yapılmaz. |
| Bozuk içe aktarma | Hiçbir şey değişmez; hata diyaloğu. |
| Bilinmeyen içe aktarma anahtarı | Atlanır, raporda listelenir. |
| GNOME ≠ 46 | Yüklenir; belgelenmiş "en iyi çaba". |
| Kapanış | Tüm `stop()`; sistem kaynakları bırakılır. |

Günlükler: `tracing` → journald (`journalctl --user -u ubikitd`). Ağ bağlantısı yok, telemetri yok.

## 12. Dil desteği

Kaynak dil İngilizce; ilk çeviri Türkçe. Rust: `gettext-rs`, alan adı `ubikit`.
Eklenti: `this.initTranslations('ubikit')`. Tek `po/` dizini, `xgettext` ile `ubikit.pot`
(Rust + JS kaynakları). Katalog adları/açıklamaları çevrilebilir dizgilerdir.

## 13. Test stratejisi

| Katman | Ne | Nasıl |
|---|---|---|
| `ubikit-core` | Katalog bütünlüğü (benzersiz ID, geçerli grup/sekme, ön ayarlar yalnızca var olan ID'leri içerir, `implemented ⇒ support ≠ none`), ön ayar uygulama, runtime durum makinesi (kurulu × açık, hata yalıtımı, retry), dışa/içe aktarma gidiş-dönüş + reddetme durumları | `cargo test`, bellek içi `SettingsBackend` |
| `ubikitd` | `GetCatalog`, `SetInstalled`, `Invoke`, sinyaller, hata adları; Keep Awake'in `Inhibit`/`Uninhibit` çağrıları ve zamanlayıcı | `dbus-run-session` içinde gerçek bus + sahte `org.gnome.SessionManager` (zbus ile test içinde), `GSETTINGS_BACKEND=memory`, kısa gerçek süre (`seconds` argümanı) |
| Eklenti | Lint; `panel/model.js` birim testleri | `eslint`, `gjs -m tests/extension/run.js` |
| Elle kabul | Panel, sihirbaz, Keep Awake | `make nested-shell` → `dbus-run-session gnome-shell --nested --wayland` |

`make check` = `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test && npm run lint && gjs testleri`.

## 14. Kurulum ve paketleme

- **Derleme bağımlılıkları** (kullanıcı kurar):
  `sudo apt install pkg-config libgtk-4-dev libadwaita-1-dev libclang-dev gettext`
  (`libpulse-dev` Aşama 1'de gerekir; PipeWire'a pipewire-pulse üzerinden PulseAudio protokolüyle bağlanılır).
- **`make install` / `packaging/install.sh`** (kullanıcı düzeyi, sudo yok):
  - `cargo build --release` → `~/.local/bin/{ubikitd,ubikit-settings}`
  - eklenti → `~/.local/share/gnome-shell/extensions/ubikit@furkan.github.io/` (eklenti kendi
    `schemas/` dizinini taşımaz; `getSettings()` varsayılan şema kaynağını kullanır)
  - şema → `~/.local/share/glib-2.0/schemas/` + `glib-compile-schemas`
  - D-Bus aktivasyonu → `~/.local/share/dbus-1/services/io.github.furkan.Ubikit1.service`
    (`SystemdService=ubikitd.service`)
  - systemd → `~/.config/systemd/user/ubikitd.service` + `systemctl --user daemon-reload`
  - `.desktop` + ikon → `~/.local/share/{applications,icons}`
  - `gnome-extensions enable ubikit@furkan.github.io`
  - Wayland'de ilk kurulum sonrası **oturumu kapatıp açma** gerektiğini bildirir.
- **`packaging/uninstall.sh`**: hepsini geri alır; `--purge` ile `dconf reset -f /io/github/furkan/Ubikit/`
  ve `~/.local/share/ubikit`.
- **Aşama 0 sonu:** `cargo-deb` ile sistem geneli `.deb` (`/usr/bin`, `/usr/share/...`).

## 15. Kabul kriterleri (Aşama 0 tamam)

1. `make install` başarılı; oturum yeniden açıldıktan sonra üst barda Ubikit ikonu görünür.
2. İlk açılışta sihirbaz çıkar; seçilen ön ayar uygulanır (Aşama 0'da yalnızca `keep_awake` kurulur).
3. Özellik Merkezi tüm kataloğu gösterir; Keep Awake kurulup kaldırılabilir; uygulanmamışlar
   "Yakında · Aşama N" gösterir.
4. Panelden Keep Awake açılınca `gnome-session-inhibit --list` girdiyi gösterir; ekran kararmaz,
   sistem uykuya geçmez. Süreli modda süre dolunca engel kalkar.
5. `systemctl --user kill ubikitd` sonrası panel hata durumunu gösterir; servis kendiliğinden
   geri gelir ve panel toparlanır.
6. Ayarlar dışa aktarılıp sıfırlandıktan sonra içe aktarılınca aynı duruma döner.
7. `make check` temiz geçer.

## 16. Kapsam dışı (Aşama 0)

Keep Awake dışındaki tüm özellikler; Keep Awake'in kapak kapalı / uygulama / güç / harici ekran
koşulları (Aşama 9'da genişletilir); `.deb` dışındaki paket biçimleri (Flatpak, PPA);
GNOME dışı masaüstleri.

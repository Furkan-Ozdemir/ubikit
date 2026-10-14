# Ubikit Aşama 2 (Sistem) Uygulama Planı

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Katalogdaki yedi izleyici özelliğini (`monitor_cpu`, `monitor_gpu`, `monitor_memory`, `monitor_network`, `monitor_disk`, `monitor_power`, `connected_devices`) Vorssaint davranışına en yakın biçimde uçtan uca çalışır hâle getirmek: talep güdümlü örnekleme, panelin Sistem sekmesi, üst bar göstergeleri, uyarılar, isteğe bağlı salt okunur yönetici yardımcısı ve ayarlar uygulamasında tek "Sistem İzleyici" sayfası.

**Architecture:** Bütün ölçüm kuralları `ubikit-core::monitor::*` içinde saf, birim testli fonksiyonlardır (ham metin/yapı girer, görünüm çıkar). `ubikitd` tek bir paylaşılan `MetricsHub` tutar: kiralamalardan (`watch`) ve uyarı ihtiyaçlarından bir örnekleme planı hesaplar, yalnızca gereken türleri `SystemSource`/`PowerSource`/`DiskService`/`PrivilegedSource` trait'leri üzerinden okur ve özelliklere `Msg::Internal{action:"_metrics"}` gönderir; özelliklerin `state()`'i hub'ı okur ve runtime'ın `published` farkı sinyalleri üretir. Ayrıcalıklı ölçümler (RAPL, `smartctl`) ayrı `ubikit-privileged-helper` ikilisindedir (system bus, polkit, sertleştirilmiş systemd birimi). GNOME Shell eklentisi Sistem sekmesini (bölüm çubuğu, kartlar, cairo grafikleri, ayrıntı görünümü) ve göstergeleri çizer; ayarlar uygulaması tek sayfada göstergeleri, panel düzenini, uyarıları, erişim satırlarını ve yardımcı kurulumunu yönetir.

**Tech Stack:** Aşama 1 yığını (Rust 1.93, zbus 5.19, glib/gio 0.22, gtk4 0.11 `v4_14`, libadwaita 0.9 `v1_5`, serde, thiserror 2, async-trait, async-channel 2, futures 0.3, tracing, gettext-rs 0.8, libpulse; GJS 1.80 ESM, ESLint 9) + **libc 0.2** (`ubikitd`), yeni crate `ubikit-privileged-helper` (zbus, serde, serde_json); çalışma zamanı: UPower, UDisks2, polkit 124 (`pkexec`), glib-networking 2.80, isteğe bağlı `smartmontools`.

**Spec:** `docs/superpowers/specs/2026-10-13-ubikit-asama2-sistem-design.md` (bu planda `§n` o dokümanın bölümüdür). Davranış kaynağı: `docs/research/vorssaint-system-monitor.md` (`R§n`). Stil referansı: `docs/superpowers/plans/2026-10-13-ubikit-asama1-ses.md`.

## Doğrulama notları (plan yazılırken bu makinede yapıldı)

Sonda projeleri depo dışında: `/tmp/claude-1000/p2probe` (Rust, `cargo build --offline`, zbus 5.19.0 / gio·glib 0.22.10 / libc 0.2.190 — hepsi Cargo.lock'ta zaten sabit) ve `/tmp/claude-1000/p2probe-js` (GNOME Shell 46.0 JS'i `gresource extract /usr/lib/gnome-shell/libshell-14.so` ile çıkarıldı; gjs 1.80.2).

**Dosya biçimleri (bu makineden, çözümleyici testleri bunları kullanır):**
- `/proc/stat` ilk satır `cpu  1347750 932 409475 4163509 56295 0 5262 0 246124 0` (10 alan; 8'i kullanılır, `guest*` user/nice içinde), 12 `cpuN` satırı. `/proc/uptime` = `5122.84 41635.13`.
- `/proc/meminfo`: istenen bütün anahtarlar var, `Zswap:`/`Zswapped:` 0 kB; satır = `ad:` + boşluk + sayı + isteğe bağlı ` kB`. `/proc/pressure/memory`:
  `some avg10=0.00 avg60=0.00 avg300=0.02 total=6424463` / `full avg10=0.00 avg60=0.00 avg300=0.01 total=4817219`. zram yok, `/sys/module/zswap/parameters/enabled` = `N`.
- `/proc/net/dev`: 2 başlık satırı; veri `    lo: 2261231909 1145144 0 0 …` (16 sayı; `split_once(':')` sonrası rx_bytes = 0., tx_bytes = 8. sayı). `enp59s0`: `type`=1, `device` bağlantısı var, `wireless/` yok, uevent'te DEVTYPE **yok**. `wlp0s20f3`: `type`=1, `wireless/` var, `DEVTYPE=wlan`. `lo`: `type`=772, `device` yok. → Wi-Fi/Ethernet ayrımı `wireless/` ile yapılır (ikisi de ARPHRD_ETHER=1).
- `/proc/diskstats` (çekirdek 7.0, 20 alan): `8 18 sdb2 1214971 358709 59701418 … 159546 897195 50550720 …` — 1 tabanlı: 3=ad, 6=okunan sektör, 10=yazılan sektör.
- `/proc/self/mountinfo`: `/` = `33 2 8:18 / / rw,relatime shared:1 - ext4 /dev/sdb2 rw`; `/boot/efi` = `83 33 8:17 / /boot/efi rw,relatime shared:108 - vfat /dev/sdb1 rw,…`; snap = `58 33 7:9 / /snap/firefox/8995 ro,nodev,relatime shared:31 - squashfs /dev/loop9 ro,…`. İsteğe bağlı alan sayısı değişken → `-` ayırıcısı **konumla** bulunur. Kaçışlı yol yok (sentetik `\040`/`\134` testi geçti).
- `/sys/dev/block/8:18` → `…/block/sdb/sdb2`, `partition`=2 → üst dizin `sdb` ana disktir; `slaves/` yalnız tam disklerde (boş). `/sys/block/sdb/removable`=0. `/run/udev/data/b8:18`: `E:ID_FS_UUID=…`, `E:ID_FS_TYPE=ext4`, **ID_FS_LABEL yok**.
- hwmon: `acpitz_0`, `pch_cannonlake_1`, `iwlwifi_1_8`, `coretemp` (`Package id 0`, `Core 0..5`, `temp*_input` m°C), `nouveau` (`device` → `0000:01:00.0`, temp1 68000), `BAT0`, `AC`, `ucsi_source_psy_USBC000:001`, `hidpp_battery_0` (sıcaklıksız). PCI olmayan hwmon aygıtlarında `power/runtime_status` = `unsupported`.
- DRM: `card1` = `0000:00:02.0` i915, `boot_vga`=1, runtime `active`, `gpu_busy_percent` yok, hwmon yok, ad "CoffeeLake-H GT2 [UHD Graphics 630]" (`/run/udev/data/+pci:0000:00:02.0` `E:ID_MODEL_FROM_DATABASE=`). `card2` = `0000:01:00.0` nouveau, **`boot_vga` dosyası yok** (→ false), hwmon7, ad "GP107M [GeForce GTX 1050 Ti Mobile]".
- powercap: `intel-rapl:0` (package-0, alt alanlar core/uncore/dram), `intel-rapl:1` (psys), `intel-rapl-mmio:0` (package-0 kopyası). `energy_uj` `-r-------- root` (kullanıcı okuyamaz), `max_energy_range_uj` ve `name` herkese açık.
- power_supply: `AC` (Mains, online=1), `BAT0`, `hidpp_battery_0` (scope=Device), `ucsi-source-psy-USBC000:001` (USB, online=0, voltage_now=5000000 µV, current_now=0, voltage_max=5000000, current_max=0).
- USB (`:` içerenler atlanır; `<dev>/port/connect_type` var, kök hub'larda `port` yok): `1-2` 046d:c52b sınıf 00 `removable`/`hotplug` "USB Receiver" · "Logitech"; `1-5` web kamerası `fixed`/`hardwired`; `1-9` parmak izi `fixed`/`hardwired`; `1-14` BT 8087:0aaa `fixed`/`not used`; `usb1`/`usb2` 1d6b kök hub sınıf 09.
- DRM fdinfo: kendi uid'imizin 364 sürecinde tam tarama (stat + dri fd readlink) **23,9 ms** (release), 43 dri fd. gnome-shell'in card1'de 5 fd'si **aynı** `drm-client-id: 19` → `(drm-pdev, drm-client-id)` ile tekilleştirme şart. i915 anahtarları: `drm-driver: i915`, `drm-client-id`, `drm-pdev: 0000:00:02.0`, `drm-total-system0: 404224 KiB`, `drm-engine-{render,copy,video,video-enhance}: <n> ns`; **`drm-engine-capacity-*` yok** (→ 1). **nouveau fd'lerinde hiç `drm-*` anahtarı yok.**
- cgroup: gnome-shell `0::/user.slice/user-1000.slice/user@1000.service/session.slice/org.gnome.Shell@wayland.service`; GNOME'dan açılan uygulama `…/app.slice/app-gnome-copyq-2904.scope`; kaçış `app-gnome-org.gnome.Evolution\x2dalarm\x2dnotify-2442.scope`; snap servisi `…/app.slice/snap.snapd-desktop-integration.snapd-desktop-integration.service`; çekirdek iş parçacığı (pid 3) `0::/`, `statm` sıfır. `/proc/<pid>/stat`: comm ilk `(` ile **son** `)` arası, alanlar `)`'tan 2 sonra başlar (alan N = `rest[N-3]`). `statm` sayfa (`PAGESIZE`=4096), `smaps_rollup` `Pss:  748 kB`. Yalnız stat taraması 366 süreçte **5,2 ms**.
- libc: `sysconf(_SC_CLK_TCK)`=100; **tr_TR yerel ayarı kurulu değil** (`locale -a`: C.utf8, en_US.utf8) → `,` ayırıcı yalnız birim test vektörleriyle sınanır. `statvfs("/")`: f_blocks=60984407, f_bfree=21923288, f_bavail=18807244, f_frsize=4096. `getifaddrs`: `ifa_flags` `u32`; `IFF_UP|IFF_RUNNING` `as u32` ile.

**zbus 5.19 (system bus, salt okunur çağrılar çalıştı):**
- UPower `EnumerateDevices`/`GetDisplayDevice`; `org.freedesktop.UPower.Device` tipleri: `Type:u PowerSupply:b Online:b State:u Percentage:d BatteryLevel:u EnergyRate:d TimeToEmpty:x Capacity:d ChargeCycles:i Temperature:d Model:s NativePath:s IsPresent:b`. BAT0: Type 2, State 1, Percentage 23, EnergyRate 0.0152, **Capacity 2.71**, ChargeCycles −1, Temperature 0. `zbus::fdo::PropertiesProxy::builder(&sys).destination(..)?.path(..)?.build().await?` + `get_all(InterfaceName::from_static_str_unchecked("org.freedesktop.UPower.Device"))` → `HashMap<String, OwnedValue>`; `receive_properties_changed()`; `#[zbus(signal)] fn device_added/device_removed(&self, device: OwnedObjectPath)`.
- UDisks2 `ObjectManagerProxy::get_managed_objects()`; Block: `Device:ay` (**NUL ile biter**), `Drive:o` (**yol seri numarası içerir — asla gösterilmez/döndürülmez**), `IdUUID:s`, `IdLabel:s`; Drive.Ata: `SmartSupported:b SmartFailing:b SmartTemperature:d` (**Kelvin**, 318.15) `SmartPowerOnSeconds:t`; Drive: `Removable:b Ejectable:b CanPowerOff:b`. `Filesystem.Unmount(a{sv})`, `Drive.Eject(a{sv})`, `Drive.PowerOff(a{sv})` derlendi (çağrılmadı).
- Yardımcı servis iskeleti derlendi ve oturum bus'ında çalıştı: `#[zbus(header)] hdr: Header<'_>` → `hdr.sender()`; `DBusProxy::get_connection_unix_user(BusName::Unique(..)) -> zbus::fdo::Result<u32>` (**özel hata enum'u `From<zbus::fdo::Error>` ister**); polkit `CheckAuthorization` imzası `(sa{sv})sa{ss}us → (bba{ss})`; gelen iletinin bayrağı `hdr.primary().flags().contains(zbus::message::Flags::AllowInteractiveAuth)`. İstemci: `proxy.call_with_flags::<_, _, R>("Grant", zbus::proxy::MethodFlags::AllowInteractiveAuth.into(), &(cap,))` → `Result<Option<R>>`. **zbus 5.19'da çağrı başına zaman aşımı yok** (`Builder::method_timeout` bağlantı başına) → 120 s `futures_util::future::select(call, glib::timeout_future(..))` ile. `pkcheck version 124`.
- Bildirim `Notify(s,u,s,s,s,as,a{sv},i)->u` derlendi (çağrılmadı); ipuçları `desktop-entry` (s), `urgency` (`Value::from(1u8)`).

**GIO TLS HTTP (tek küçük istek):** `gio::SocketClient::new(); set_tls(true); set_timeout(20)` → `connect_to_host_future("speed.cloudflare.com", 443)` 105 ms, `HTTP/1.1 200 OK`. Dönen `SocketConnection` bir `GTcpWrapperConnection`'dır; **`conn.socket()` doğrudan TCP soketidir** (`AsRawFd`). `libc`'de `SIOCOUTQ` **yok** → `libc::TIOCOUTQ` (0x5411, aynı değer); TLS şifreli baytları sayar. `output_stream().write_all_future(Vec<u8>, Priority)` → `Ok((buf, written, partial_err))`; `input_stream().read_future(Vec<u8>, Priority)` → `Ok((buf, n))`, hata `Err((buf, e))`. `*_future` Cancellable almaz; future'ı düşürmek iptal eder → zaman kutusu `select(fut, glib::timeout_future(d))`. `glib-networking 2.80.0` kurulu.

**Diğer:** `glib::timeout_add_seconds_local(u32, FnMut()->ControlFlow)`, `timeout_add_local_once`, `spawn_future_local`, `timeout_future` var. `gio::Subprocess::newv(&[OsStr], STDOUT_PIPE|STDERR_SILENCE)` + `gio::DataInputStream::new(&p.stdout_pipe().unwrap()).read_line_utf8_future(Priority)` → `Result<Option<GString>>` çalıştı. `systemd-analyze security --offline=true`: spec birimi **2,7**, Görev 12'deki altı ek satırla **1,3**. `/usr/sbin/smartctl` **kurulu değil**. dbus-daemon 1.14 `<standard_system_servicedirs/>` (`/usr/local/share/dbus-1/system-services` dahil) ve `/etc/dbus-1/system.d`'yi okur; systemd birim yolu `/usr/local/lib/systemd/system`'i içerir.

**GNOME Shell 46 (çıkarılan kaynaklar):**
- `Main.panel.addToStatusArea(role, indicator, position=0, box='right')` (panel.js:935); `position` sağ kutuda indeks, 0 = en sol; yok edilen gösterge `statusArea`'dan silinir (:927). `PanelMenu.Button._init(menuAlignment, nameText, dontCreateMenu)`; `dontCreateMenu=true` iken `menu` bir **`PopupDummyMenu`**'dur (null değil).
- **`PanelMenu.ButtonBox.vfunc_allocate` yalnızca ilk çocuğu yerleştirir** → göstergeler mevcut `this._box`'ın (indicator.js:46) **içine** eklenir.
- **`_onOpenStateChanged` her açılışta `menu.actor.style`'ı `max-height` ile ezer** (panelMenu.js:187) → %70 sınırı iç `St.ScrollView`'a `style` ile verilir. `getWorkAreaForMonitor()` fiziksel piksel döndürür; `St.ThemeContext.get_for_stage(global.stage).scale_factor`'a bölünür.
- `St.DrawingArea`: `repaint` sinyali veya `vfunc_repaint()`; `const cr = this.get_context()`; `const [w, h] = this.get_surface_size()`; `cr.$dispose()`; `queue_repaint()`. `import Cairo from 'cairo'`; `setDash([3,3],0)`/`setDash([],0)`, `getDash` yok. `get_theme_node().get_foreground_color()` → `Clutter.Color` (0–255 `red/green/blue/alpha`); `cr.setSourceColor()` yalnızca Shell içinde (environment.js:275) yamalıdır.
- **`-st-accent-color` yok** (47'de geldi); bu makinede Yaru-dark, vurgu turuncu `#E95420`. Gerçek vurgu: gizli `St.Widget({style_class: 'slider'})`'ın tema düğümünden `get_color('-barlevel-active-background-color')`.
- PangoCairo typelib var ama Shell kullanmaz; Shell çizim üstü metni `St.Label` çocuklarıyla yapar → grafik ölçek etiketi `St.Label` (Plan kararı 9).
- `St.ScrollView({child, vscrollbar_policy, hscrollbar_policy})`, `set_child`; **`add_actor` yok**; `St.BoxLayout` yalnız `vertical` (orientation yok); `Clutter.FlowLayout({orientation: Clutter.Orientation.HORIZONTAL, column_spacing, row_spacing, homogeneous})` var. `label.clutter_text.get_layout().get_pixel_size()` → `[w, h]`; `clutter_text.selectable` var (etiket `reactive: true` ister).
- `Shell.AppSystem.get_default().lookup_app(id)`, `lookup_heuristic_basename`, `app.activate()`, `app.get_icon()`; `Gio.AppInfo.launch_default_for_uri(uri, global.create_app_launch_context(0, -1))`.
- `extension.js` dışa aktarımları: `Extension, gettext, ngettext, pgettext, InjectionManager`; `getSettings(id)` varsayılan şema kaynağına düşer (`~/.local/share/glib-2.0/schemas` dahil).
- Simgeler (Adwaita+Yaru): `battery-level-{0..90}[-charging]-symbolic`, `battery-level-100-symbolic`, **`battery-level-100-charged-symbolic`** (Adwaita'da `-100-charging` yok), `network-transmit-receive-symbolic`, `drive-harddisk-symbolic`, `drive-removable-media-symbolic`, `media-eject-symbolic`, `battery-full-charged-symbolic`, `computer-symbolic`. **Yok:** `temperature-symbolic`, `processor-symbolic`, `memory-symbolic`, `utilities-system-monitor-symbolic` (Adwaita) → özgün SVG'ler (Görev 15).

## Plan kararları (spec'ten küçük sapmalar; gerekçeli)

1. **`po/` yalnızca Görev 19'undur.** Paralel ajanlar aynı `po/tr.po`'yu düzenleyemez; `make check-po` `po/ubikit.pot` ve `po/tr.po`'yu yeniden yazar. Bu yüzden Görev 1–18 `make check` yerine kapsamlı denetimleri (`cargo fmt --all --check`, ilgili crate'te `clippy`/`test`, gerekiyorsa `make test-extension`) çalıştırır; `po/`'da değişiklik olursa `git checkout -- po/` ile geri alır. Yeni kaynak dosyaları `po/POTFILES`'a Görev 19 ekler; kullanıcı metinleri her görevde `gettext`/`_()` ile işaretlenir.
2. **Modül iskeletleri önceden açılır.** Görev 1 `ubikit-core/src/monitor/` altında bütün modül dosyalarını (yalnız SPDX + `//!` satırı) ve `mod.rs`'teki `pub mod` bildirimlerini, Görev 7 `ubikitd/src/metrics/` iskeletini, Görev 8 yedi özellik dosyasının iskeletini oluşturur. Böylece paralel görevler yalnız kendi dosyalarını doldurur.
3. **`ProcSource` testleri** (spec §14.2 "sysroot-dell") depoda kalıcı bir sysfs kopyası yerine test içinde `tempdir`'e kurulan küçük ağaçla yapılır; içerikler bu makinenin yukarıdaki örnekleridir. Gerekçe: sysfs sembolik bağlantıları ve seri numaraları/MAC'ler depoya girmesin.
4. **Hub kaynaklı async sonuçlar** (UPower değişimi, yardımcı `ReadPower`, SMART) hub'ın okumalarını günceller ve `_metrics` ile bildirilir (spec'teki `_smart`/`_power_helper` yerine tek yol). Özelliklerin kendi görevleri `_speed`, `_eject`, `_access` kullanır.
5. Hız testi yürütücüsü `crates/ubikitd/src/metrics/speed.rs`'tedir; `Clock` trait'i `sleep()` de sağlar, sahte saat beklemeden ilerler (deterministik testler).
6. Erişim eylemleri (`grant_access`/`revoke_access`/`refresh_access`) disk ve güç için ortak `features/monitor_access.rs`'tedir.
7. Yardımcının test ortam değişkenleri (`UBIKIT_HELPER_BUS`, `UBIKIT_HELPER_ROOT`, `UBIKIT_HELPER_STATE`, `UBIKIT_HELPER_SMARTCTL`) **yalnızca `cfg(debug_assertions)`** derlemelerinde okunur; sürüm ikilisi root olarak asla ortamdan yol almaz.
8. `SIOCOUTQ` yerine `libc::TIOCOUTQ` (aynı ioctl numarası; libc'de `SIOCOUTQ` adı yok).
9. Grafik ölçek etiketi PangoCairo yerine grafiğin üstüne bindirilmiş `St.Label`'dır (Shell'in kendi deseni, tema/ölçek uyumlu).
10. Vurgu rengi `-st-accent-color` olmadığı için çalışma anında gizli `.slider` tema düğümünden okunur; okunamazsa `#3584e4`.
11. `boot_vga` dosyası yoksa `false`; `drm-engine-capacity-<sınıf>` yoksa 1.
12. Göstergeler Ubikit düğmesinin **tek** çocuğu olan `this._box`'a, simgenin soluna eklenir (ButtonBox yalnız ilk çocuğu yerleştirir).
13. Pil %100 + şarj simgesi `battery-level-100-charged-symbolic`.
14. Biçimlendirme fonksiyonları çevrilen kalıpları (`"{}%"`, `"{}d {}h"`…) bir `Locale` değeriyle alır; çekirdek ve gjs-testli JS modeli gettext'e bağımlı olmaz.
15. D-Bus entegrasyon testleri yeni `crates/ubikitd/tests/dbus_monitor.rs`'tedir; `dbus_api.rs`'teki ortak düzen `tests/support/mod.rs`'e taşınır.
16. JS testleri: mevcut `tests/extension/run.js` değişmez; yeni testler bağımsız `tests/extension/*.test.js` dosyalarıdır (`tests/extension/harness.js`), Makefile hepsini çalıştırır.
17. `monitor` ortak şemasının yolu `/io/github/furkan/Ubikit/monitor/`'dür (özellik şeması değil); `tests/schema_xml.rs` bu tek istisnayı ve `<choices>`'ı denetler.
18. Bağlı Aygıtlar sayısı için `connected_devices` durumuna geçmiş eklenmez (spec §7: `history` → `UnknownAction`).

## Global Constraints

Aşama 0/1'den (aynen geçerli):

- Hedef: Ubuntu 24.04 LTS, GNOME Shell 46, Wayland. `metadata.json` `shell-version`: `["46","47","48"]`.
- Lisans GPL-3.0-or-later; **her kaynak dosyanın ilk satırı** dile uygun yorumla `SPDX-License-Identifier: GPL-3.0-or-later` (XML/.policy/.conf/.service dosyalarında `<!-- … -->` veya `#`).
- Vorssaint adı, logosu, ikonları kullanılmaz. Uygulama kimliği `io.github.furkan.Ubikit`; D-Bus adı/arayüzü `io.github.furkan.Ubikit1`, nesne yolu `/io/github/furkan/Ubikit`; eklenti UUID `ubikit@furkan.github.io`; gettext alanı `ubikit`.
- Kök GSettings şeması `io.github.furkan.Ubikit` (`/io/github/furkan/Ubikit/`); özellik şemaları `io.github.furkan.Ubikit.<id-kebab>` (`/io/github/furkan/Ubikit/features/<id-kebab>/`); **yeni ortak şema** `io.github.furkan.Ubikit.monitor` (`/io/github/furkan/Ubikit/monitor/`).
- `installed-features` yalnızca `ubikitd` tarafından yazılır. Katalog ID'leri kalıcıdır.
- Servis tokio KULLANMAZ; GLib ana döngüsü + zbus varsayılan (`async-io`). **ubikitd'de yeni iş parçacığı yoktur** (D26); uzun işler `glib::spawn_future_local` + `_` iç eylemleri. Runtime hiçbir uzun işlemi `await` etmez.
- Kaynak dil İngilizce; kullanıcıya görünen her dizgi çevrilebilir (`gettext`, statiklerde `n_()`, JS'te `_()`/`ngettext()`; `{}` yer tutucuları `crate::i18n::fill` ile, JS'te `%s`/`%d` + **fonksiyonlu** `replace`).
- **Ağ erişimi yok, telemetri yok** — tek istisna kullanıcının tıkladığı hız testi (`speed.cloudflare.com:443`, §4.10).
- D-Bus API sürümü **1** kalır (yalnız eklemeler). `_` önekli eylemler yalnız `Msg::Internal` ile gelir (`api.rs` dışarıdan reddeder). D-Bus'tan çıkan her hata metni oluşturulduğu yerde çevrilir.
- Commit mesajları İngilizce, Conventional Commits; her commit şu satırla biter: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Derleme bağımlılıkları kurulu (`pkg-config libgtk-4-dev libadwaita-1-dev libclang-dev gettext libpulse-dev`); görevler sudo çalıştırmaz.

Aşama 2'ye özgü:

- **Yeni bağımlılıklar:** workspace'e `libc = "0.2"` (Görev 1, `ubikitd` için); yeni crate `crates/ubikit-helper` (paket adı `ubikit-privileged-helper`; bağımlılık yalnız `zbus`, `serde`, `serde_json`; `#![forbid(unsafe_code)]`). Başka crate eklenmez (HTTP = GIO + glib-networking).
- **Sabitler:** geçmiş halkası 120 örnek; örnekleme aralığı `I` ∈ {1,2,5}; kiralama TTL'i `panel`/`detail`/`settings` 15 s (yenileme 5 s), `topbar` 60 s (yenileme 20 s); GPU ertelenmiş okuma 900 ms; uyarı sürekliliği 12 s; CPU boşluk sınırı 12,5 s, ağ 10 s, disk 15 s; süreç tabanı `max(30 s, 4×I)`; bellek uygulamaları önbelleği 8 s; SMART en çok 300 s'de bir; yardımcı `ReadPower` penceresi ≥ 1 s, 0,1 W; yardımcı 60 s boşta çıkar; `Grant` 120 s.
- **JSON sayı yuvarlama (§7):** kesirler 3 ondalık, sıcaklık ve watt 1 ondalık, bayt ve B/s tam sayı; bilinmeyen `null`. Yardımcılar `ubikit_core::monitor::{round3, round1}`.
- **Tipler:** çekirdekteki girdi/görünüm yapıları `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]` + uygun olanlarda `Default` ve `#[serde(default)]` taşır (sahte kaynak JSON'u ve durum JSON'u aynı yapılardan geçer).
- **Ayrıcalık:** ubikitd root olmaz, `sudo`/`pkexec` çağırmaz; `pkexec` yalnız ayarlar uygulamasından, kullanıcının "Kur ve yetki ver" onayıyla. Yardımcı salt okunurdur (kendi `grants.json`'u hariç dosya yazmaz), ham `energy_uj` ve disk seri/modeli döndürmez, keyfi yol kabul etmez.
- **Gizlilik:** UDisks sürücü nesne yolları seri numarası içerir — durum JSON'una, günlüğe veya UI'a asla yazılmaz.

Aşama 1'de öğrenilenler (bağlayıcı):

- **Testlerde yeniden eşitleme yardımcıları doğru kullanılır.** Aşama 1'de `Change::ALL` yanlışlıkla `connection: true` taşıyıp yeniden bağlanma yolunu tetikledi; doğru yardımcı `resync()` idi. Aşama 2'nin karşılığı: özellik testlerinde `_metrics` argümanı **elle kurulmaz**; hub `hub.tick_now()` ile ilerletilir, oluşan gerçek iletiler `MonitorHarness::drain()` ile alınıp `invoke` edilir (elle `{"plan": true}` göndermek dondurulmuş görünümü yanlışlıkla yeniden hesaplatır, `plan: false` ise erişim değişikliklerini gizler). Sahte saat `advance(ms)` ile, async işler `spawner.run()` ile ilerletilir; kiralamalar 15/60 s'de biter, uzun testler kiralamayı yeniler.
- **`Snapshot::default()` gölgelemesi:** bir modülde aynı adlı tip içe aktarılmışsa (ör. `audio::Snapshot` ↔ başka bir `Snapshot`) varsayılanı `Default::default()` ile al; yeni sahte kaynakta durum tipi **`FakeSnapshot`** adını taşır, `Snapshot` adı kullanılmaz.
- **GTK sayfaları:** bir sayfanın alt öğe işleyicileri kendi köküne/öğelerine yalnızca **zayıf** referans (`downgrade()`) tutar; **bir sinyal işleyicisi bağlandığı öğeyi asla yakalamaz** (argümanı kullanır); izleyiciler (`live::watch`, kiralama yenileyici, `gio::Settings::connect_changed`) sayfa `destroy` olunca durur/bağlantı keser.
- **`adw::ActionRow`/`ExpanderRow` başlığı kullanıcı/sistem metniyse `.use_markup(false)` `.title(..)`'dan ÖNCE ayarlanır** (builder'da sıra önemlidir).
- **JS `String.prototype.replace` ikinci argümanı daima fonksiyondur** (`s.replace('%s', () => v)`), `$`-kalıpları metni bozmasın.
- **Saf JS modelleri** (`*-model.js`, `monitor-format.js`, `leases.js`'in saf kısmı) hiçbir `gi://`/`resource:///` içe aktarmaz; gjs ile Shell dışında test edilir.
- **GNOME 46'da `-st-accent-color` yoktur** (Plan kararı 10).
- **Runtime durum değişikliklerini `published` farkıyla yayınlar:** `state()`'i paylaşılan hub'ı okuyan özellik doğrudur; aynı tikte değişen başka özelliğin durumu ilk çağrıda yayınlanır, sonraki çağrı yinelemez.
- **Paralel ajan kuralları:** her görev yalnız "Files" listesindeki yolları değiştirir; `git add` yalnız kendi dosyalarıyla yapılır (asla `git add -A`/`.`); `git commit` `.git/index.lock` hatası verirse 2 s bekleyip en çok 5 kez yeniden dener; başka görevin dosyasındaki derleme hatasını düzeltmez, raporlar. Paralel gruptaki görevler testleri kendi crate'iyle sınırlar (`cargo test -p <crate>`), çünkü komşu crate yarım olabilir.
- **`po/ubikit.pot`'ta yalnız tarih satırı değişmişse** (`POT-Creation-Date`) değişiklik geri alınır (`git checkout -- po/ubikit.pot`); bu satır tek başına commit'lenmez.
- **Ayarlar araması (feat/asama-2'de birleşti):** yeni her Sistem İzleyici satırı `crates/ubikit-settings/src/search.rs` `ENTRIES` kaydına eklenir ve kararlı bir widget adı taşır (`.name("<row_id>")` / `set_widget_name`); kayıt testi (`every_feature_page_has_entries` vb.) bunu zorlar. Ayrıntı Görev 17/18'de.
- **Depo tabanı:** dal `feat/asama-2` (8fe9c86, Aşama 1 + ayarlar araması birleşik). `crates/ubikit-settings/src/{search,landing}.rs` mevcuttur.
- **GJS/Shell API'leri GNOME 46 kaynaklarına karşı doğrulanır** (`gresource list/extract /usr/lib/gnome-shell/libshell-14.so`; çıkarılmış kopya `/tmp/claude-1000/p2probe-js/shell/org/gnome/shell/`). Bu planda adı geçmeyen bir Shell API'si kullanılacaksa önce orada aranır.

## Görev bağımlılıkları ve paralellik

| Görev | Başlık | Önce bitmesi gerekenler | Birlikte çalışabilir |
|---|---|---|---|
| 1 | Çekirdek temeli: katalog, şemalar, tipler, tercihler, erişim | — | — (tek başına) |
| 2 | Biçimlendirme (Rust + JS, ortak vektörler) | 1 | 3, 4, 5, 6, 12 |
| 3 | Zaman kuralları: plan, yumuşatma, geçmiş, uyarı kapısı | 1 | 2, 4, 5, 6, 12 |
| 4 | Çözümleyiciler I: CPU, sıcaklık, GPU, bellek, USB | 1 | 2, 3, 5, 6, 12 |
| 5 | Çözümleyiciler II: ağ, disk, güç, süreçler | 1 | 2, 3, 4, 6, 12 |
| 6 | HTTP/1.1 çözümleyici + hız testi durum makinesi | 1 | 2, 3, 4, 5, 12 |
| 7 | Servis sözleşmeleri, `FakeSystem`, kiralamalar, `testing.rs` | 3, 4, 5, 6 | 12, 14 |
| 8 | `MetricsHub` + `monitor_common` | 7 | 9, 12, 14, 15, 17 |
| 9 | Gerçek kaynaklar (procfs, nvidia-smi, UPower, UDisks, bildirim, TLS, yardımcı istemcisi) | 7 | 8, 10, 11, 12, 14–17 |
| 10 | Özellikler A: CPU, GPU, Bellek, Bağlı Aygıtlar | 2, 8 | 9, 11, 12, 14–17 |
| 11 | Özellikler B: Ağ + hız testi, Disk + çıkarma, Güç + erişim | 2, 6, 8 | 9, 10, 12, 14–17 |
| 12 | Yönetici yardımcısı + polkit + systemd + paketleme | 1 | 2–11, 14–18 |
| 13 | Servis bağlama + D-Bus entegrasyon testleri | 9, 10, 11, 12 | 14–18 |
| 14 | Eklenti saf modelleri + çekirdek gösterge metinleri | 2 | 3–13 |
| 15 | Eklenti Sistem sekmesi, grafikler, ayrıntı görünümü | 14 | 7–13, 17, 18 |
| 16 | Eklenti üst bar göstergeleri | 15 | 7–13, 17, 18 |
| 17 | Ayarlar I: yönlendirme, sayfa, Üst barda, Panelde | 14 | 7–13, 15, 16 |
| 18 | Ayarlar II: Ölçümler ve uyarılar, Özellikler, erişim, yardımcı kurulumu | 17 | 13, 15, 16 |
| 19 | Çeviriler, README, kabul çalıştırması | hepsi | — |

**Dosya sahipliği (paylaşılan dosyalar tek sahipli):** kök `Cargo.toml` → Görev 1 (`libc`) ve Görev 12 (`members`); `Cargo.lock` → Görev 1 ve 12; `Makefile` → Görev 1 (`test-extension` döngüsü), 12 (yardımcı hedefleri, yardımcı testi), 13 (`dbus_monitor`); `crates/ubikitd/Cargo.toml` → Görev 1 (`libc`), 12 (`[package.metadata.deb]`); `crates/ubikitd/src/main.rs`/`app.rs` → Görev 7 ve 13; `crates/ubikitd/src/features/mod.rs` → Görev 8 ve 13; `extension/.../panel/indicator.js` ve `stylesheet.css` → Görev 15 ve 16; `crates/ubikit-settings/src/{client,window,device_list,audio_priority,main}.rs` → Görev 17; `crates/ubikit-settings/src/search.rs` → Görev 17 ve 18 (18 yalnız `ENTRIES`'e ekler); `extension/.../dbus/client.js` → Görev 15; `panel/readout-model.js` ve `tests/extension/readout-model.test.js` → Görev 14 ve 16; `packaging/` → Görev 12; `po/` ve `README.md` → Görev 19.

## Dosya haritası

```
Cargo.toml                                  + libc (T1), + crates/ubikit-helper (T12)
Makefile                                    test-extension döngüsü (T1); install-helper, uninstall-helper, helper testi (T12); dbus_monitor (T13)
data/io.github.furkan.Ubikit.gschema.xml    monitor şeması + 7 özellik şeması (T1)
data/helper/                                yardımcının D-Bus/systemd/polkit dosyaları (T12)
crates/ubikit-core/src/
  catalog.rs  settings.rs  lib.rs           (T1)
  monitor/mod.rs  prefs.rs  access.rs       (T1)
  monitor/format.rs                         (T2)
  monitor/{plan,smooth,history,alerts}.rs   (T3)
  monitor/{cpu,thermal,gpu,memory,usb}.rs   (T4)
  monitor/{network,disk,power,procs}.rs     (T5)
  monitor/{http,speedtest}.rs               (T6)
  monitor/readouts.rs                       (T14)
crates/ubikit-core/tests/schema_xml.rs      (T1)
tests/vectors/monitor-format.json           (T2)
tests/vectors/monitor-readouts.json         (T14)
crates/ubikitd/src/
  main.rs  app.rs  testing.rs (audio/testing.rs'ten taşınır)            (T7, T13)
  metrics/{mod,fake,leases}.rs                                         (T7)
  metrics/hub.rs                                                       (T8)
  metrics/{procfs,nvidia,upower,udisks,notify,http,helper}.rs          (T9)
  metrics/speed.rs                                                     (T11)
  features/mod.rs                                                      (T8 iskelet, T13 kayıt)
  features/monitor_common.rs  features/test_support.rs (+metrics yardımcıları)  (T8)
  features/{monitor_cpu,monitor_gpu,monitor_memory,connected_devices}.rs (T10)
  features/{monitor_network,monitor_disk,monitor_power,monitor_access}.rs (T11)
crates/ubikitd/tests/support/mod.rs  tests/dbus_api.rs  tests/dbus_monitor.rs   (T13)
crates/ubikit-helper/                        (T12)
packaging/{install,uninstall,deb-assets}.sh  (T12)
extension/ubikit@furkan.github.io/
  dbus/client.js                            (T15)
  panel/{monitor-format}.js                 (T2)
  panel/{lease-model,system-model,graph-model,readout-model}.js   (T14; readout-model +holdBlocks T16)
  panel/{system,system-widgets,graph,leases}.js  icons/ubikit-{cpu,gpu,memory,thermometer,usb}-symbolic.svg  (T15)
  panel/readouts.js                         (T16)
  panel/indicator.js  stylesheet.css        (T15, T16)
tests/extension/harness.js                  (T1)
tests/extension/{monitor-format,system-model,graph-model,readout-model}.test.js  (T2, T14; readout-model T16 ekler)
crates/ubikit-settings/src/
  client.rs  window.rs  search.rs  device_list.rs  audio_priority.rs  main.rs   (T17; search.rs ENTRIES T18 ekler)
  monitor/{mod,snapshot,lease,preview,topbar,panel_layout}.rs   (T17; T18 dosyalarının iskeletleri de T17)
  monitor/{readings,alerts,features,access,helper_install}.rs  (T18)
tests/monitor/fixtures.sh                   (T19)
po/POTFILES  po/tr.po  po/ubikit.pot  README.md            (T19)
```

---
### Task 1: Çekirdek temeli — katalog, şemalar, ortak tipler, tercihler, erişim

Spec §2, §5, §6.1 (mod/prefs/access), §6.5 (ihtiyaç sözlüğü), §9.5 (erişim durumları). Bu görev tek başına çalışır; bittiğinde Görev 2–6 ve 12 paralel başlayabilir.

**Files:**
- Modify: `Cargo.toml` (workspace deps `+ libc = "0.2"`), `crates/ubikitd/Cargo.toml` ve `crates/ubikit-settings/Cargo.toml` (`+ libc.workspace = true`; ayarlar uygulaması Görev 17'de ondalık ayırıcıyı okur — kilit dosyası değişikliği burada toplu yapılsın diye), `Cargo.lock` (cargo günceller)
- Modify: `crates/ubikit-core/src/lib.rs` (`+ pub mod monitor;`)
- Modify: `crates/ubikit-core/src/catalog.rs` (yedi izleyici: ad/açıklama/destek, `.done()`; testler)
- Modify: `crates/ubikit-core/src/settings.rs` (sabitler, `schema_defaults`, `u32_range`, `str_choices`, `MemoryBackend::range_check`, testler)
- Modify: `crates/ubikit-core/src/transfer.rs:175` ve `:212` (31 → 84, 30 → 83), `crates/ubikit-core/src/runtime.rs:810`, `crates/ubikitd/tests/dbus_api.rs:322` (anahtar sayısı 31 → 84)
- Modify: `crates/ubikit-core/tests/schema_xml.rs` (monitor yolu istisnası + `<choices>` denetimi)
- Modify: `data/io.github.furkan.Ubikit.gschema.xml` (8 yeni şema)
- Create: `crates/ubikit-core/src/monitor/mod.rs`, `monitor/prefs.rs`, `monitor/access.rs`
- Create (iskelet, yalnız SPDX + `//!` satırı): `monitor/{alerts,cpu,disk,format,gpu,history,http,memory,network,plan,power,procs,readouts,smooth,speedtest,thermal,usb}.rs`
- Create: `tests/extension/harness.js`; Modify: `Makefile` (`test-extension`)

**Interfaces:**
- Consumes: `ubikit_core::settings::{SettingsBackend, MemoryBackend, get_*}`, `catalog::schema_id`.
- Produces (`ubikit_core::settings`): `MONITOR_SCHEMA = "io.github.furkan.Ubikit.monitor"`; anahtar sabitleri `MON_INTERVAL`, `MON_TEMPERATURE_UNIT`, `MON_SPEED_UNIT`, `MON_MEMORY_METRIC`, `MON_GRAPH_SCALE`, `MON_GRAPH_KEYS: [&str; 7]`, `MON_SECTION_ORDER`, `MON_SYSTEM_ORDER`, `MON_NETWORK_ORDER`, `MON_DISK_ORDER`, `MON_POWER_ORDER`, `MON_HIDDEN`, `MON_READOUT_ORDER`, `MON_READOUTS`, `MON_APPEARANCE`, `MON_BAR_NORMAL`, `MON_BAR_ELEVATED`, `MON_BAR_CRITICAL`, `MON_BAR_MEDIUM`, `MON_BAR_HIGH`, `MON_COMBINE_TEMPS`, `MON_SEPARATE`, `MON_SPACING`, `MON_HIDE_ICON`, `MON_MEMORY_STYLE`, `MON_DISK_STYLE`, `MON_UPLOAD_FIRST`, `MON_COOLDOWN`; özellik anahtarları `ALERT_USAGE`, `ALERT_USAGE_THRESHOLD`, `ALERT_TEMPERATURE`, `ALERT_TEMPERATURE_THRESHOLD`, `ALERT_CRITICAL_PRESSURE`, `ALERT_LOW_SPACE`, `ALERT_FREE_PERCENT`, `DISK_EJECT_EXCLUDED`, `ALERT_LOW_BATTERY`, `ALERT_BATTERY_PERCENT`, `ALERT_BATTERY_TEMPERATURE`, `ALERT_BATTERY_TEMPERATURE_THRESHOLD`; `pub fn str_choices(schema: &str, key: &str) -> Option<&'static [&'static str]>`.
- Produces (`ubikit_core::monitor`): `type Mono = Duration`; `enum Family {Cpu, Gpu, Memory, Network, Disk, Power, Usb}` (`ALL`, `feature_id()`, `from_feature()`); `enum Kind` (18 tür, `ALL`, `as_str()`, `parse()`, `targets() -> (u32, Option<u32>)`); `enum Client {Panel, Detail, Settings, Topbar}` (`parse`, `as_str`, `is_foreground`, `ttl`); `enum Need` (14, `as_str`, `allowed(Family)`, `parse(Family,&str)`); `type Needs = BTreeSet<Need>`; `parse_needs(Family, &[String]) -> Result<Needs, String>`; `enum Sampling {Idle, Background, Foreground}` (`as_str`); `struct Lease {family, client, needs}`; `round3`, `round1`, `num3(Option<f64>) -> Value`, `num1`, `int(Option<f64>) -> Value`.
- Produces (`monitor::prefs`): blok/bölüm/gösterge sabitleri, `TemperatureUnit`, `SpeedUnit`, `MemoryMetric`, `Appearance`, `Spacing`, `MemoryStyle`, `DiskStyle`, `Graphs`, `MonitorPrefs::read(&dyn SettingsBackend)`, `AlertPrefs::read`, `clean_order`, `clean_choice`, `clean_color`, `clean_thresholds`, `clean_hidden`, `clean_excluded`, `blocks_of`.
- Produces (`monitor::access`): `Capability {SystemPower, DiskHealth}`, `AccessState`, `Reason`, `Access`, `HelperState`, `CapStatus`, `HelperStatus`, `HELPER_VERSION = 1`, `parse_status(&str) -> HelperStatus`, `access_for(..) -> Access`.

- [ ] **Step 1: Bağımlılık ve iskeletler**

Kök `Cargo.toml` `[workspace.dependencies]` sonuna `libc = "0.2"`; `crates/ubikitd/Cargo.toml` ve `crates/ubikit-settings/Cargo.toml` `[dependencies]`'ine alfabetik yere `libc.workspace = true`. `crates/ubikit-core/src/lib.rs`'e `pub mod monitor;` (alfabetik: `feature` ile `paths` arasına).

İskelet dosyaları şu iki satırla oluştur (her biri kendi modül adını taşır):

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Filled by a later task of the Phase 2 plan (see monitor/mod.rs).
```

`alerts.rs cpu.rs disk.rs format.rs gpu.rs history.rs http.rs memory.rs network.rs plan.rs power.rs procs.rs readouts.rs smooth.rs speedtest.rs thermal.rs usb.rs`.

- [ ] **Step 2: `monitor/mod.rs` testleri (önce)**

`crates/ubikit-core/src/monitor/mod.rs`'in sonuna gelecek testler:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn families_map_to_catalog_ids() {
        for f in Family::ALL {
            assert_eq!(Family::from_feature(f.feature_id()), Some(f));
            assert!(crate::catalog::find(f.feature_id()).is_some(), "{f:?}");
        }
        assert_eq!(Family::Usb.feature_id(), "connected_devices");
        assert_eq!(Family::from_feature("fan_control"), None);
    }

    #[test]
    fn kinds_round_trip_and_have_spec_targets() {
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.as_str()), Some(k));
        }
        assert_eq!(Kind::CpuTemp.as_str(), "cpu_temp");
        assert_eq!(Kind::Peripherals.targets(), (15, Some(60)));
        assert_eq!(Kind::Usb.targets(), (2, Some(10)));
        assert_eq!(Kind::Cores.targets(), (1, None));
        assert_eq!(Kind::Smart.targets(), (300, None));
        assert_eq!(Kind::ProcsMem.targets(), (8, None));
        assert_eq!(Kind::DiskIo.targets(), (1, Some(10)));
    }

    #[test]
    fn needs_are_validated_per_family() {
        let ok = parse_needs(Family::Cpu, &["usage".into(), "cores".into(), "usage".into()]);
        assert_eq!(ok, Ok(Needs::from([Need::Usage, Need::Cores])));
        assert_eq!(
            parse_needs(Family::Gpu, &["cores".into()]),
            Err("cores".to_string())
        );
        assert_eq!(Need::parse(Family::Power, "energy_apps"), Some(Need::EnergyApps));
        assert_eq!(Need::parse(Family::Usb, "devices"), Some(Need::Devices));
        assert_eq!(Need::parse(Family::Network, "apps"), None);
    }

    #[test]
    fn clients_have_ttls() {
        assert_eq!(Client::parse("topbar"), Some(Client::Topbar));
        assert_eq!(Client::Topbar.ttl(), std::time::Duration::from_secs(60));
        assert_eq!(Client::Panel.ttl(), std::time::Duration::from_secs(15));
        assert!(Client::Settings.is_foreground());
        assert!(!Client::Topbar.is_foreground());
        assert_eq!(Client::parse("island"), None);
    }

    #[test]
    fn json_numbers_are_rounded() {
        assert_eq!(num3(Some(0.23149)), json!(0.231));
        assert_eq!(num1(Some(67.04)), json!(67.0));
        assert_eq!(int(Some(1023.6)), json!(1024));
        assert_eq!(num3(None), json!(null));
        assert_eq!(num3(Some(f64::NAN)), json!(null));
        assert_eq!(int(Some(-3.0)), json!(0));
    }
}
```

Run: `cargo test -p ubikit-core monitor::tests` → derleme hatası (tipler yok).

- [ ] **Step 3: `monitor/mod.rs` uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! System monitor rules (spec §4): pure functions over raw text and small
//! structs. Nothing here touches files, D-Bus or GLib, so every rule is
//! unit-tested with text captured on the target machine.

pub mod access;
pub mod alerts;
pub mod cpu;
pub mod disk;
pub mod format;
pub mod gpu;
pub mod history;
pub mod http;
pub mod memory;
pub mod network;
pub mod plan;
pub mod power;
pub mod prefs;
pub mod procs;
pub mod readouts;
pub mod smooth;
pub mod speedtest;
pub mod thermal;
pub mod usb;

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Monotonic time since an arbitrary origin. CLOCK_MONOTONIC stops during
/// suspend, so a resume reads as a gap, never as a spike (§4.2).
pub type Mono = Duration;

/// One per monitor feature (§4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Cpu,
    Gpu,
    Memory,
    Network,
    Disk,
    Power,
    Usb,
}

impl Family {
    pub const ALL: [Family; 7] = [
        Family::Cpu,
        Family::Gpu,
        Family::Memory,
        Family::Network,
        Family::Disk,
        Family::Power,
        Family::Usb,
    ];

    pub fn feature_id(self) -> &'static str {
        match self {
            Family::Cpu => "monitor_cpu",
            Family::Gpu => "monitor_gpu",
            Family::Memory => "monitor_memory",
            Family::Network => "monitor_network",
            Family::Disk => "monitor_disk",
            Family::Power => "monitor_power",
            Family::Usb => "connected_devices",
        }
    }

    pub fn from_feature(id: &str) -> Option<Family> {
        Family::ALL.into_iter().find(|f| f.feature_id() == id)
    }
}

/// What one sampling step reads (§4.1 table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Cpu,
    Cores,
    CpuTemp,
    Gpu,
    GpuTemp,
    Memory,
    Network,
    Addresses,
    DiskUsage,
    DiskIo,
    Power,
    SystemPower,
    Peripherals,
    Usb,
    ProcsCpu,
    ProcsGpu,
    ProcsMem,
    Smart,
}

impl Kind {
    pub const ALL: [Kind; 18] = [
        Kind::Cpu,
        Kind::Cores,
        Kind::CpuTemp,
        Kind::Gpu,
        Kind::GpuTemp,
        Kind::Memory,
        Kind::Network,
        Kind::Addresses,
        Kind::DiskUsage,
        Kind::DiskIo,
        Kind::Power,
        Kind::SystemPower,
        Kind::Peripherals,
        Kind::Usb,
        Kind::ProcsCpu,
        Kind::ProcsGpu,
        Kind::ProcsMem,
        Kind::Smart,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Cpu => "cpu",
            Kind::Cores => "cores",
            Kind::CpuTemp => "cpu_temp",
            Kind::Gpu => "gpu",
            Kind::GpuTemp => "gpu_temp",
            Kind::Memory => "memory",
            Kind::Network => "network",
            Kind::Addresses => "addresses",
            Kind::DiskUsage => "disk_usage",
            Kind::DiskIo => "disk_io",
            Kind::Power => "power",
            Kind::SystemPower => "system_power",
            Kind::Peripherals => "peripherals",
            Kind::Usb => "usb",
            Kind::ProcsCpu => "procs_cpu",
            Kind::ProcsGpu => "procs_gpu",
            Kind::ProcsMem => "procs_mem",
            Kind::Smart => "smart",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Target seconds (foreground, background); `None` = never read in the
    /// background (§4.1).
    pub fn targets(self) -> (u32, Option<u32>) {
        match self {
            Kind::Cpu | Kind::Memory | Kind::Network | Kind::SystemPower => (1, Some(1)),
            Kind::Cores | Kind::Addresses | Kind::ProcsCpu | Kind::ProcsGpu => (1, None),
            Kind::CpuTemp | Kind::GpuTemp | Kind::Power => (1, Some(15)),
            Kind::Gpu | Kind::DiskUsage | Kind::DiskIo => (1, Some(10)),
            Kind::Peripherals => (15, Some(60)),
            Kind::Usb => (2, Some(10)),
            Kind::ProcsMem => (8, None),
            Kind::Smart => (300, None),
        }
    }
}

/// Who holds a lease (§6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Client {
    Panel,
    Detail,
    Settings,
    Topbar,
}

impl Client {
    pub fn parse(s: &str) -> Option<Client> {
        match s {
            "panel" => Some(Client::Panel),
            "detail" => Some(Client::Detail),
            "settings" => Some(Client::Settings),
            "topbar" => Some(Client::Topbar),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Client::Panel => "panel",
            Client::Detail => "detail",
            Client::Settings => "settings",
            Client::Topbar => "topbar",
        }
    }

    /// Panel, detail view and settings page are full monitoring surfaces.
    pub fn is_foreground(self) -> bool {
        self != Client::Topbar
    }

    pub fn ttl(self) -> Duration {
        Duration::from_secs(if self == Client::Topbar { 60 } else { 15 })
    }
}

/// One entry of the `needs` vocabulary (§6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Need {
    Usage,
    Temperature,
    Cores,
    Apps,
    Uptime,
    Rates,
    Addresses,
    Activity,
    Smart,
    Battery,
    Power,
    Peripherals,
    EnergyApps,
    Devices,
}

impl Need {
    pub fn as_str(self) -> &'static str {
        match self {
            Need::Usage => "usage",
            Need::Temperature => "temperature",
            Need::Cores => "cores",
            Need::Apps => "apps",
            Need::Uptime => "uptime",
            Need::Rates => "rates",
            Need::Addresses => "addresses",
            Need::Activity => "activity",
            Need::Smart => "smart",
            Need::Battery => "battery",
            Need::Power => "power",
            Need::Peripherals => "peripherals",
            Need::EnergyApps => "energy_apps",
            Need::Devices => "devices",
        }
    }

    pub fn allowed(f: Family) -> &'static [Need] {
        match f {
            Family::Cpu => &[Need::Usage, Need::Temperature, Need::Cores, Need::Apps, Need::Uptime],
            Family::Gpu => &[Need::Usage, Need::Temperature, Need::Apps],
            Family::Memory => &[Need::Usage, Need::Apps],
            Family::Network => &[Need::Rates, Need::Addresses],
            Family::Disk => &[Need::Usage, Need::Activity, Need::Smart],
            Family::Power => &[Need::Battery, Need::Power, Need::Peripherals, Need::EnergyApps],
            Family::Usb => &[Need::Devices],
        }
    }

    pub fn parse(f: Family, s: &str) -> Option<Need> {
        Need::allowed(f).iter().copied().find(|n| n.as_str() == s)
    }
}

pub type Needs = BTreeSet<Need>;

/// Parses a `needs` list; the error is the first unknown item.
pub fn parse_needs(f: Family, items: &[String]) -> Result<Needs, String> {
    items
        .iter()
        .map(|s| Need::parse(f, s).ok_or_else(|| s.clone()))
        .collect()
}

/// `sampling` field of every monitor state (§7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sampling {
    #[default]
    Idle,
    Background,
    Foreground,
}

impl Sampling {
    pub fn as_str(self) -> &'static str {
        match self {
            Sampling::Idle => "idle",
            Sampling::Background => "background",
            Sampling::Foreground => "foreground",
        }
    }
}

/// A consumer's declaration of what it shows (§6.5). Expiry lives in the
/// daemon's lease table.
#[derive(Clone, Debug, PartialEq)]
pub struct Lease {
    pub family: Family,
    pub client: Client,
    pub needs: Needs,
}

pub fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

pub fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Fractions in states: three decimals, `null` when unknown (§7).
pub fn num3(v: Option<f64>) -> Value {
    v.filter(|v| v.is_finite()).map_or(Value::Null, |v| Value::from(round3(v)))
}

/// Temperatures and watts: one decimal.
pub fn num1(v: Option<f64>) -> Value {
    v.filter(|v| v.is_finite()).map_or(Value::Null, |v| Value::from(round1(v)))
}

/// Bytes and byte rates: whole, never negative.
pub fn int(v: Option<f64>) -> Value {
    v.filter(|v| v.is_finite())
        .map_or(Value::Null, |v| Value::from(v.max(0.0).round() as u64))
}
```

Run: `cargo test -p ubikit-core monitor::tests` → PASS (5 test).

- [ ] **Step 4: Ayar sabitleri, varsayılanlar, aralıklar, seçenekler — testler**

`settings.rs` testlerine ekle / değiştir:

```rust
    #[test]
    fn defaults_are_loaded() {
        let b = MemoryBackend::with_defaults();
        // … mevcut ilk dört assert aynen …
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
            ]
        );
        // … keys(ROOT_SCHEMA) assert aynen …
        let total: usize = b.schemas().iter().map(|s| b.keys(s).len()).sum();
        assert_eq!(total, 84);
        assert_eq!(b.keys(MONITOR_SCHEMA).len(), 34);
    }

    #[test]
    fn monitor_defaults_match_the_spec() {
        let b = MemoryBackend::with_defaults();
        let m = MONITOR_SCHEMA;
        assert_eq!(get_u32(&b, m, MON_INTERVAL), Some(2));
        assert_eq!(get_str(&b, m, MON_TEMPERATURE_UNIT).as_deref(), Some("celsius"));
        assert_eq!(get_str(&b, m, MON_SPEED_UNIT).as_deref(), Some("bytes"));
        assert_eq!(get_str(&b, m, MON_MEMORY_METRIC).as_deref(), Some("used"));
        for key in MON_GRAPH_KEYS {
            assert_eq!(get_bool(&b, m, key), Some(true), "{key}");
        }
        assert_eq!(
            get_str_list(&b, m, MON_SECTION_ORDER),
            Some(vec!["system".into(), "network".into(), "disk".into(), "power".into()])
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
        assert_eq!(get_u32(&b, &power, ALERT_BATTERY_TEMPERATURE_THRESHOLD), Some(40));
        assert_eq!(b.keys(&catalog::schema_id("connected_devices")), vec!["enabled"]);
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
        assert_eq!(u32_range(&cpu, ALERT_TEMPERATURE_THRESHOLD), Some((70, 105)));
        assert_eq!(
            u32_range(&catalog::schema_id("monitor_power"), ALERT_BATTERY_PERCENT),
            Some((5, 50))
        );
        assert!(!b.range_check(m, MON_INTERVAL, &SettingValue::U32(6)));
        // In range but not one of 1/2/5: allowed by the schema, cleaned on read (§5.3).
        assert!(b.range_check(m, MON_INTERVAL, &SettingValue::U32(3)));
        assert_eq!(str_choices(m, MON_DISK_STYLE), Some(&["percent", "free", "used"][..]));
        assert_eq!(str_choices(m, MON_BAR_NORMAL), None);
        assert!(!b.range_check(m, MON_TEMPERATURE_UNIT, &SettingValue::Str("kelvin".into())));
        assert!(b.range_check(m, MON_TEMPERATURE_UNIT, &SettingValue::Str("fahrenheit".into())));
    }
```

`transfer.rs:175`, `runtime.rs:810` ve `crates/ubikitd/tests/dbus_api.rs:322`'deki `31` → `84`; `transfer.rs:212`'deki `plan.values.len()` beklentisi `30` → `83`. `transfer.rs` testlerine ekle:

```rust
    #[test]
    fn a_choice_outside_the_list_rejects_the_import() {
        let b = MemoryBackend::with_defaults();
        let text = json!({
            "format": FORMAT, "version": VERSION,
            "keys": {"io.github.furkan.Ubikit.monitor/temperature-unit": "kelvin"}
        })
        .to_string();
        assert_eq!(
            plan_import(&b, &text, &yes),
            Err(ImportError::OutOfRange(
                "io.github.furkan.Ubikit.monitor/temperature-unit".into()
            ))
        );
    }
```

Run: `cargo test -p ubikit-core settings` → FAIL (sabitler yok).

- [ ] **Step 5: `settings.rs` uygulaması**

Sabitler (mevcut sabitlerin altına):

```rust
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
```

`schema_defaults()` vektörünün sonuna (sıra testte sabit):

```rust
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
                (MON_SECTION_ORDER, list(&["system", "network", "disk", "power"])),
                (MON_SYSTEM_ORDER, list(&["temps", "usage", "memory", "uptime", "connected-devices"])),
                (MON_NETWORK_ORDER, list(&["speed", "totals", "addresses", "test"])),
                (MON_DISK_ORDER, list(&["usage", "activity", "smart", "protection", "tools"])),
                (
                    MON_POWER_ORDER,
                    list(&["charge", "temperature", "system", "adapter", "battery", "remaining", "health", "peripherals"]),
                ),
                (MON_HIDDEN, list(&[])),
                (
                    MON_READOUT_ORDER,
                    list(&[
                        "cpu", "cpu-temperature", "gpu", "gpu-temperature", "memory", "battery",
                        "battery-time", "battery-temperature", "peripheral-battery", "network",
                        "disk-usage", "disk-activity", "connected-devices", "power",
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
        (catalog::schema_id("monitor_gpu"), vec![(KEY_ENABLED, SettingValue::Bool(true))]),
        (
            catalog::schema_id("monitor_memory"),
            vec![
                (KEY_ENABLED, SettingValue::Bool(true)),
                (ALERT_CRITICAL_PRESSURE, SettingValue::Bool(false)),
            ],
        ),
        (catalog::schema_id("monitor_network"), vec![(KEY_ENABLED, SettingValue::Bool(true))]),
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
        (catalog::schema_id("connected_devices"), vec![(KEY_ENABLED, SettingValue::Bool(true))]),
```

(`cargo fmt` uzun satırları böler; elle hizalama gerekmez.)

`u32_range` başına:

```rust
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
```

Yeni fonksiyon (`u32_range`'in altına):

```rust
/// The `<choices>` of a string key, if the schema declares them (§5.3).
pub fn str_choices(schema: &str, key: &str) -> Option<&'static [&'static str]> {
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
```

`MemoryBackend::range_check`:

```rust
    fn range_check(&self, schema: &str, key: &str, value: &SettingValue) -> bool {
        match (u32_range(schema, key), str_choices(schema, key), value) {
            (Some((min, max)), _, SettingValue::U32(n)) => (min..=max).contains(n),
            (_, Some(choices), SettingValue::Str(s)) => choices.contains(&s.as_str()),
            _ => true,
        }
    }
```

- [ ] **Step 6: gschema.xml**

`data/io.github.furkan.Ubikit.gschema.xml`'de son `</schema>` ile `</schemalist>` arasına (sıra önemli değil ama okunur olsun diye bu sıra):

```xml
  <schema id="io.github.furkan.Ubikit.monitor" path="/io/github/furkan/Ubikit/monitor/">
    <key name="interval-seconds" type="u">
      <range min="1" max="5"/>
      <default>2</default>
      <summary>Seconds between updates (1, 2 or 5)</summary>
    </key>
    <key name="temperature-unit" type="s">
      <choices><choice value="celsius"/><choice value="fahrenheit"/></choices>
      <default>'celsius'</default>
      <summary>Temperature unit</summary>
    </key>
    <key name="network-speed-unit" type="s">
      <choices><choice value="bytes"/><choice value="bits"/></choices>
      <default>'bytes'</default>
      <summary>Network speed unit</summary>
    </key>
    <key name="memory-metric" type="s">
      <choices><choice value="used"/><choice value="app"/></choices>
      <default>'used'</default>
      <summary>Measure memory as used memory or app memory</summary>
    </key>
    <key name="graph-scale" type="b"><default>true</default><summary>Show the graph scale</summary></key>
    <key name="graph-cpu" type="b"><default>true</default><summary>CPU graph</summary></key>
    <key name="graph-gpu" type="b"><default>true</default><summary>GPU graph</summary></key>
    <key name="graph-memory" type="b"><default>true</default><summary>Memory graph</summary></key>
    <key name="graph-network" type="b"><default>true</default><summary>Network graph</summary></key>
    <key name="graph-disk" type="b"><default>true</default><summary>Disk graph</summary></key>
    <key name="graph-power" type="b"><default>true</default><summary>System power graph</summary></key>
    <key name="graph-battery" type="b"><default>true</default><summary>Battery graph</summary></key>
    <key name="panel-section-order" type="as">
      <default>['system', 'network', 'disk', 'power']</default>
      <summary>Order of the System tab sections</summary>
    </key>
    <key name="panel-system-order" type="as">
      <default>['temps', 'usage', 'memory', 'uptime', 'connected-devices']</default>
      <summary>Order of the System section blocks</summary>
    </key>
    <key name="panel-network-order" type="as">
      <default>['speed', 'totals', 'addresses', 'test']</default>
      <summary>Order of the Network section blocks</summary>
    </key>
    <key name="panel-disk-order" type="as">
      <default>['usage', 'activity', 'smart', 'protection', 'tools']</default>
      <summary>Order of the Disks section blocks</summary>
    </key>
    <key name="panel-power-order" type="as">
      <default>['charge', 'temperature', 'system', 'adapter', 'battery', 'remaining', 'health', 'peripherals']</default>
      <summary>Order of the Power section blocks</summary>
    </key>
    <key name="panel-hidden" type="as">
      <default>[]</default>
      <summary>Hidden sections (section:ID) and blocks (SECTION:BLOCK)</summary>
    </key>
    <key name="readout-order" type="as">
      <default>['cpu', 'cpu-temperature', 'gpu', 'gpu-temperature', 'memory', 'battery', 'battery-time', 'battery-temperature', 'peripheral-battery', 'network', 'disk-usage', 'disk-activity', 'connected-devices', 'power']</default>
      <summary>Order of the top bar readouts</summary>
    </key>
    <key name="readouts" type="as">
      <default>[]</default>
      <summary>Readouts shown in the top bar</summary>
    </key>
    <key name="readout-appearance" type="s">
      <choices><choice value="values"/><choice value="bars"/></choices>
      <default>'values'</default>
      <summary>Usage display: values or bars</summary>
    </key>
    <key name="readout-bar-normal-color" type="s"><default>'#64D2FF'</default><summary>Bar color below the medium limit</summary></key>
    <key name="readout-bar-elevated-color" type="s"><default>'#FFD60A'</default><summary>Bar color from the medium limit</summary></key>
    <key name="readout-bar-critical-color" type="s"><default>'#FF453A'</default><summary>Bar color from the high limit</summary></key>
    <key name="readout-bar-medium-threshold" type="u">
      <range min="1" max="99"/>
      <default>70</default>
      <summary>Medium limit, percent</summary>
    </key>
    <key name="readout-bar-high-threshold" type="u">
      <range min="2" max="100"/>
      <default>90</default>
      <summary>High limit, percent</summary>
    </key>
    <key name="readout-combine-temperatures" type="b"><default>true</default><summary>Combine usage and temperature</summary></key>
    <key name="readout-separate" type="b"><default>false</default><summary>Separate readouts into their own top bar items</summary></key>
    <key name="readout-spacing" type="s">
      <choices><choice value="compact"/><choice value="standard"/></choices>
      <default>'compact'</default>
      <summary>Top bar spacing</summary>
    </key>
    <key name="readout-hide-icon" type="b"><default>false</default><summary>Hide the Ubikit icon while readouts are shown</summary></key>
    <key name="readout-memory-style" type="s">
      <choices><choice value="percent"/><choice value="dot"/><choice value="both"/></choices>
      <default>'percent'</default>
      <summary>Memory readout style</summary>
    </key>
    <key name="readout-disk-style" type="s">
      <choices><choice value="percent"/><choice value="free"/><choice value="used"/></choices>
      <default>'percent'</default>
      <summary>Disk readout style</summary>
    </key>
    <key name="readout-network-upload-first" type="b"><default>false</default><summary>Show upload above download</summary></key>
    <key name="alert-cooldown-minutes" type="u">
      <range min="2" max="60"/>
      <default>15</default>
      <summary>Repeat the same alert after (2, 5, 15, 30 or 60 minutes)</summary>
    </key>
  </schema>
  <schema id="io.github.furkan.Ubikit.monitor-cpu" path="/io/github/furkan/Ubikit/features/monitor-cpu/">
    <key name="enabled" type="b"><default>true</default><summary>Enabled</summary></key>
    <key name="alert-usage" type="b"><default>false</default><summary>High CPU alert</summary></key>
    <key name="alert-usage-threshold" type="u"><range min="50" max="100"/><default>90</default><summary>High CPU limit, percent</summary></key>
    <key name="alert-temperature" type="b"><default>false</default><summary>High CPU temperature alert</summary></key>
    <key name="alert-temperature-threshold" type="u"><range min="70" max="105"/><default>90</default><summary>CPU temperature limit, °C</summary></key>
  </schema>
  <schema id="io.github.furkan.Ubikit.monitor-gpu" path="/io/github/furkan/Ubikit/features/monitor-gpu/">
    <key name="enabled" type="b"><default>true</default><summary>Enabled</summary></key>
  </schema>
  <schema id="io.github.furkan.Ubikit.monitor-memory" path="/io/github/furkan/Ubikit/features/monitor-memory/">
    <key name="enabled" type="b"><default>true</default><summary>Enabled</summary></key>
    <key name="alert-critical-pressure" type="b"><default>false</default><summary>Critical memory pressure alert</summary></key>
  </schema>
  <schema id="io.github.furkan.Ubikit.monitor-network" path="/io/github/furkan/Ubikit/features/monitor-network/">
    <key name="enabled" type="b"><default>true</default><summary>Enabled</summary></key>
  </schema>
  <schema id="io.github.furkan.Ubikit.monitor-disk" path="/io/github/furkan/Ubikit/features/monitor-disk/">
    <key name="enabled" type="b"><default>true</default><summary>Enabled</summary></key>
    <key name="alert-low-space" type="b"><default>false</default><summary>Low disk space alert</summary></key>
    <key name="alert-free-percent" type="u"><range min="5" max="30"/><default>10</default><summary>Low disk space limit, percent free</summary></key>
    <key name="eject-excluded" type="as"><default>[]</default><summary>Drives Eject All never ejects (name, UUID or mount path)</summary></key>
  </schema>
  <schema id="io.github.furkan.Ubikit.monitor-power" path="/io/github/furkan/Ubikit/features/monitor-power/">
    <key name="enabled" type="b"><default>true</default><summary>Enabled</summary></key>
    <key name="alert-low-battery" type="b"><default>false</default><summary>Low battery alert</summary></key>
    <key name="alert-battery-percent" type="u"><range min="5" max="50"/><default>15</default><summary>Low battery limit, percent</summary></key>
    <key name="alert-battery-temperature" type="b"><default>false</default><summary>High battery temperature alert</summary></key>
    <key name="alert-battery-temperature-threshold" type="u"><range min="30" max="50"/><default>40</default><summary>Battery temperature limit, °C</summary></key>
  </schema>
  <schema id="io.github.furkan.Ubikit.connected-devices" path="/io/github/furkan/Ubikit/features/connected-devices/">
    <key name="enabled" type="b"><default>true</default><summary>Enabled</summary></key>
  </schema>
```

`crates/ubikit-core/tests/schema_xml.rs`:
- `use ubikit_core::settings::{schema_defaults, str_choices, u32_range, SettingValue};`
- Yol: `let expected_path = if id == "io.github.furkan.Ubikit" { "/io/github/furkan/Ubikit/".to_string() } else if id == "io.github.furkan.Ubikit.monitor" { "/io/github/furkan/Ubikit/monitor/".to_string() } else { format!(…features…) };`
- `Spec` tipini `(String, String, Option<(u32, u32)>, Option<Vec<String>>)` yap; XML tarafında
  `let choices = key.children().find(|n| n.has_tag_name("choices")).map(|c| c.children().filter(|n| n.has_tag_name("choice")).map(|n| n.attribute("value").unwrap().to_string()).collect::<Vec<_>>());`,
  beklenen tarafta `str_choices(&schema, key).map(|c| c.iter().map(|s| s.to_string()).collect())`.

Run: `make schemas && cargo test -p ubikit-core` → `settings`, `transfer`, `schema_xml_matches_defaults` PASS. `make schemas` hata verirse (`--strict`) XML'i düzelt.

- [ ] **Step 7: Katalog (test önce)**

`catalog.rs` testlerinde `implemented_set_matches_phase_one`'ı şu iki testle değiştir:

```rust
    #[test]
    fn implemented_set_matches_phase_two() {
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
                "keep_awake",
                "monitor_cpu",
                "monitor_gpu",
                "monitor_memory",
                "monitor_network",
                "monitor_disk",
                "monitor_power",
                "connected_devices",
            ]
        );
        let ka = find("keep_awake").unwrap();
        assert_eq!(ka.phase, 0);
        assert_eq!(ka.panel_tab, Some(PanelTab::Controls));
    }

    #[test]
    fn monitor_entries_match_phase_two() {
        let expected = [
            ("monitor_cpu", Support::Full, "CPU", "Processor usage and temperature."),
            ("monitor_gpu", Support::Partial, "GPU", "Graphics usage and temperature."),
            ("monitor_memory", Support::Full, "Memory", "Memory use and pressure."),
            ("monitor_network", Support::Partial, "Network", "Network speed and usage."),
            ("monitor_disk", Support::Full, "Disks", "Disk space and activity."),
            ("monitor_power", Support::Partial, "Power", "Battery, power and charging."),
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
```

Uygulama: yedi girdide `n_("…")` ad/açıklamaları tablodaki İngilizce metinlerle değiştir, `monitor_network` ve `monitor_power` için `FULL` → `PARTIAL`, her girdinin kapanışına `.done()` ekle (`f(...)` → `f(...).done()`, mevcut desen: satır 549 vb.).

Run: `cargo test -p ubikit-core catalog` → PASS.

- [ ] **Step 8: `monitor/prefs.rs` testleri (önce)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::schema_id;
    use crate::settings::{MemoryBackend, SettingValue, SettingsBackend};

    fn set(b: &mut MemoryBackend, schema: &str, key: &str, v: SettingValue) {
        b.set(schema, key, v).unwrap();
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn defaults_read_back_unchanged() {
        let p = MonitorPrefs::read(&MemoryBackend::with_defaults());
        assert_eq!(p.interval, 2);
        assert_eq!(p.temperature_unit, TemperatureUnit::Celsius);
        assert_eq!(p.speed_unit, SpeedUnit::Bytes);
        assert_eq!(p.section_order, strs(SECTIONS));
        assert_eq!(p.block_order("power"), strs(POWER_BLOCKS));
        assert_eq!(p.readout_order, strs(READOUTS));
        assert!(p.readouts.is_empty());
        assert_eq!(p.bar_colors, ["#64D2FF".to_string(), "#FFD60A".into(), "#FF453A".into()]);
        assert_eq!((p.bar_medium, p.bar_high), (70, 90));
        assert_eq!(p.cooldown_minutes, 15);
        assert_eq!(p, MonitorPrefs::default());
    }

    #[test]
    fn values_outside_the_allowed_set_fall_back_to_defaults() {
        let mut b = MemoryBackend::with_defaults();
        set(&mut b, MONITOR_SCHEMA, MON_INTERVAL, SettingValue::U32(3));
        set(&mut b, MONITOR_SCHEMA, MON_COOLDOWN, SettingValue::U32(7));
        set(&mut b, MONITOR_SCHEMA, MON_BAR_NORMAL, SettingValue::Str("#12ab3c".into()));
        set(&mut b, MONITOR_SCHEMA, MON_BAR_ELEVATED, SettingValue::Str("red".into()));
        let p = MonitorPrefs::read(&b);
        assert_eq!(p.interval, 2);
        assert_eq!(p.cooldown_minutes, 15);
        assert_eq!(p.bar_colors[0], "#12AB3C");
        assert_eq!(p.bar_colors[1], "#FFD60A");
        // Reading never writes back (§5.3).
        assert_eq!(
            b.get(MONITOR_SCHEMA, MON_INTERVAL),
            Some(SettingValue::U32(3))
        );
    }

    #[test]
    fn thresholds_keep_high_above_medium() {
        assert_eq!(clean_thresholds(70, 90), (70, 90));
        assert_eq!(clean_thresholds(50, 51), (50, 51));
        assert_eq!(clean_thresholds(80, 80), (70, 90));
        assert_eq!(clean_thresholds(0, 90), (70, 90));
        assert_eq!(clean_thresholds(70, 101), (70, 90));
    }

    #[test]
    fn orders_drop_unknown_and_duplicates_and_append_missing() {
        let stored = strs(&["power", "bogus", "disk", "power"]);
        assert_eq!(
            clean_order(&stored, SECTIONS),
            strs(&["power", "disk", "system", "network"])
        );
        assert_eq!(clean_order(&[], SECTIONS), strs(SECTIONS));
    }

    #[test]
    fn hidden_and_readouts_ignore_unknown_items() {
        let mut b = MemoryBackend::with_defaults();
        set(
            &mut b,
            MONITOR_SCHEMA,
            MON_HIDDEN,
            SettingValue::StrList(strs(&["section:disk", "system:cpu-cores", "power:fan", "x"])),
        );
        set(
            &mut b,
            MONITOR_SCHEMA,
            MON_READOUTS,
            SettingValue::StrList(strs(&["power", "fan-speed", "cpu"])),
        );
        let p = MonitorPrefs::read(&b);
        assert_eq!(
            p.hidden.iter().cloned().collect::<Vec<_>>(),
            strs(&["section:disk", "system:cpu-cores"])
        );
        // Readouts follow readout-order, not the stored order.
        assert_eq!(p.readouts, strs(&["cpu", "power"]));
    }

    #[test]
    fn alert_prefs_need_the_switch_and_a_valid_threshold() {
        let mut b = MemoryBackend::with_defaults();
        assert_eq!(AlertPrefs::read(&b), AlertPrefs::default());
        let cpu = schema_id("monitor_cpu");
        set(&mut b, &cpu, ALERT_USAGE, SettingValue::Bool(true));
        set(&mut b, &cpu, ALERT_USAGE_THRESHOLD, SettingValue::U32(40)); // below 50
        set(&mut b, &cpu, ALERT_TEMPERATURE, SettingValue::Bool(true));
        set(&mut b, &cpu, ALERT_TEMPERATURE_THRESHOLD, SettingValue::U32(75));
        let power = schema_id("monitor_power");
        set(&mut b, &power, ALERT_LOW_BATTERY, SettingValue::Bool(true));
        let a = AlertPrefs::read(&b);
        assert_eq!(a.cpu_usage, Some(90));
        assert_eq!(a.cpu_temperature, Some(75));
        assert_eq!(a.battery_low, Some(15));
        assert_eq!(a.disk_free, None);
        assert!(!a.memory_critical);
    }

    #[test]
    fn excluded_drives_are_trimmed_deduplicated_and_capped() {
        let mut list = strs(&["  USB Stick ", "usb stick", "", "/media/x"]);
        list.extend((0..100).map(|i| format!("d{i}")));
        let out = clean_excluded(&list);
        assert_eq!(&out[..2], &strs(&["USB Stick", "/media/x"])[..]);
        assert_eq!(out.len(), 64);
    }

    #[test]
    fn units_parse_with_defaults() {
        assert_eq!(TemperatureUnit::parse("fahrenheit"), TemperatureUnit::Fahrenheit);
        assert_eq!(TemperatureUnit::parse("kelvin"), TemperatureUnit::Celsius);
        assert_eq!(SpeedUnit::parse("bits"), SpeedUnit::Bits);
        assert_eq!(SpeedUnit::parse("Bits"), SpeedUnit::Bytes);
        assert_eq!(DiskStyle::parse("free").as_str(), "free");
    }
}
```

- [ ] **Step 9: `monitor/prefs.rs` uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Monitor preferences read from GSettings and cleaned (§5.3): values the
//! schema allows but Vorssaint does not (interval 3, cooldown 7, a bad
//! color) fall back to the default instead of being clamped. Cleaning never
//! writes the key back; the next user change fixes it.

use std::collections::{BTreeMap, BTreeSet};

use crate::catalog::schema_id;
use crate::settings::{
    get_bool, get_str, get_str_list, get_u32, MemoryBackend, SettingsBackend,
    ALERT_BATTERY_PERCENT, ALERT_BATTERY_TEMPERATURE, ALERT_BATTERY_TEMPERATURE_THRESHOLD,
    ALERT_CRITICAL_PRESSURE, ALERT_FREE_PERCENT, ALERT_LOW_BATTERY, ALERT_LOW_SPACE,
    ALERT_TEMPERATURE, ALERT_TEMPERATURE_THRESHOLD, ALERT_USAGE, ALERT_USAGE_THRESHOLD,
    MONITOR_SCHEMA, MON_APPEARANCE, MON_BAR_CRITICAL, MON_BAR_ELEVATED, MON_BAR_HIGH,
    MON_BAR_MEDIUM, MON_BAR_NORMAL, MON_COMBINE_TEMPS, MON_COOLDOWN, MON_DISK_ORDER,
    MON_DISK_STYLE, MON_GRAPH_KEYS, MON_GRAPH_SCALE, MON_HIDDEN, MON_HIDE_ICON, MON_INTERVAL,
    MON_MEMORY_METRIC, MON_MEMORY_STYLE, MON_NETWORK_ORDER, MON_POWER_ORDER, MON_READOUTS,
    MON_READOUT_ORDER, MON_SECTION_ORDER, MON_SEPARATE, MON_SPACING, MON_SPEED_UNIT,
    MON_SYSTEM_ORDER, MON_TEMPERATURE_UNIT, MON_UPLOAD_FIRST,
};

pub const SECTIONS: &[&str] = &["system", "network", "disk", "power"];
pub const SYSTEM_BLOCKS: &[&str] = &["temps", "usage", "memory", "uptime", "connected-devices"];
pub const NETWORK_BLOCKS: &[&str] = &["speed", "totals", "addresses", "test"];
pub const DISK_BLOCKS: &[&str] = &["usage", "activity", "smart", "protection", "tools"];
pub const POWER_BLOCKS: &[&str] = &[
    "charge", "temperature", "system", "adapter", "battery", "remaining", "health", "peripherals",
];
/// Rows of the usage block that can be hidden as `system:<row>`.
pub const SYSTEM_ROWS: &[&str] = &["cpu", "gpu", "cpu-cores"];
pub const READOUTS: &[&str] = &[
    "cpu", "cpu-temperature", "gpu", "gpu-temperature", "memory", "battery", "battery-time",
    "battery-temperature", "peripheral-battery", "network", "disk-usage", "disk-activity",
    "connected-devices", "power",
];
pub const INTERVALS: &[u32] = &[1, 2, 5];
pub const COOLDOWNS: &[u32] = &[2, 5, 15, 30, 60];
pub const DEFAULT_COLORS: [&str; 3] = ["#64D2FF", "#FFD60A", "#FF453A"];
pub const MAX_EXCLUDED: usize = 64;

pub fn blocks_of(section: &str) -> &'static [&'static str] {
    match section {
        "system" => SYSTEM_BLOCKS,
        "network" => NETWORK_BLOCKS,
        "disk" => DISK_BLOCKS,
        "power" => POWER_BLOCKS,
        _ => &[],
    }
}

/// Every choice key maps to one of these; `parse` never fails (unknown →
/// default), `as_str` gives the stored text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TemperatureUnit {
    #[default]
    Celsius,
    Fahrenheit,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SpeedUnit {
    #[default]
    Bytes,
    Bits,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MemoryMetric {
    #[default]
    Used,
    App,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Appearance {
    #[default]
    Values,
    Bars,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Spacing {
    #[default]
    Compact,
    Standard,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MemoryStyle {
    #[default]
    Percent,
    Dot,
    Both,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DiskStyle {
    #[default]
    Percent,
    Free,
    Used,
}

macro_rules! texts {
    ($name:ident: $($variant:ident = $text:literal),+) => {
        impl $name {
            pub fn parse(s: &str) -> $name {
                match s {
                    $($text => $name::$variant,)+
                    _ => $name::default(),
                }
            }
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)+
                }
            }
        }
    };
}

texts!(TemperatureUnit: Celsius = "celsius", Fahrenheit = "fahrenheit");
texts!(SpeedUnit: Bytes = "bytes", Bits = "bits");
texts!(MemoryMetric: Used = "used", App = "app");
texts!(Appearance: Values = "values", Bars = "bars");
texts!(Spacing: Compact = "compact", Standard = "standard");
texts!(MemoryStyle: Percent = "percent", Dot = "dot", Both = "both");
texts!(DiskStyle: Percent = "percent", Free = "free", Used = "used");

#[derive(Clone, Debug, PartialEq)]
pub struct Graphs {
    pub cpu: bool,
    pub gpu: bool,
    pub memory: bool,
    pub network: bool,
    pub disk: bool,
    pub power: bool,
    pub battery: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorPrefs {
    pub interval: u32,
    pub temperature_unit: TemperatureUnit,
    pub speed_unit: SpeedUnit,
    pub memory_metric: MemoryMetric,
    pub graph_scale: bool,
    pub graphs: Graphs,
    pub section_order: Vec<String>,
    /// Section id → cleaned block order.
    pub block_orders: BTreeMap<String, Vec<String>>,
    pub hidden: BTreeSet<String>,
    pub readout_order: Vec<String>,
    /// Enabled readouts, in `readout_order` order.
    pub readouts: Vec<String>,
    pub appearance: Appearance,
    /// Normal, elevated, critical; `#RRGGBB` upper case.
    pub bar_colors: [String; 3],
    pub bar_medium: u32,
    pub bar_high: u32,
    pub combine_temperatures: bool,
    pub separate: bool,
    pub spacing: Spacing,
    pub hide_icon: bool,
    pub memory_style: MemoryStyle,
    pub disk_style: DiskStyle,
    pub upload_first: bool,
    pub cooldown_minutes: u32,
}

impl Default for MonitorPrefs {
    fn default() -> Self {
        MonitorPrefs::read(&MemoryBackend::with_defaults())
    }
}

impl MonitorPrefs {
    pub fn read(b: &dyn SettingsBackend) -> MonitorPrefs {
        let m = MONITOR_SCHEMA;
        let flag = |key: &str, default: bool| get_bool(b, m, key).unwrap_or(default);
        let text = |key: &str| get_str(b, m, key).unwrap_or_default();
        let list = |key: &str| get_str_list(b, m, key).unwrap_or_default();
        let graph = |i: usize| flag(MON_GRAPH_KEYS[i], true);
        let mut block_orders = BTreeMap::new();
        for (section, key) in [
            ("system", MON_SYSTEM_ORDER),
            ("network", MON_NETWORK_ORDER),
            ("disk", MON_DISK_ORDER),
            ("power", MON_POWER_ORDER),
        ] {
            block_orders.insert(section.to_string(), clean_order(&list(key), blocks_of(section)));
        }
        let readout_order = clean_order(&list(MON_READOUT_ORDER), READOUTS);
        let enabled: BTreeSet<String> = list(MON_READOUTS).into_iter().collect();
        let readouts = readout_order
            .iter()
            .filter(|id| enabled.contains(*id))
            .cloned()
            .collect();
        let (bar_medium, bar_high) = clean_thresholds(
            get_u32(b, m, MON_BAR_MEDIUM).unwrap_or(70),
            get_u32(b, m, MON_BAR_HIGH).unwrap_or(90),
        );
        MonitorPrefs {
            interval: clean_choice(get_u32(b, m, MON_INTERVAL).unwrap_or(2), INTERVALS, 2),
            temperature_unit: TemperatureUnit::parse(&text(MON_TEMPERATURE_UNIT)),
            speed_unit: SpeedUnit::parse(&text(MON_SPEED_UNIT)),
            memory_metric: MemoryMetric::parse(&text(MON_MEMORY_METRIC)),
            graph_scale: flag(MON_GRAPH_SCALE, true),
            graphs: Graphs {
                cpu: graph(0),
                gpu: graph(1),
                memory: graph(2),
                network: graph(3),
                disk: graph(4),
                power: graph(5),
                battery: graph(6),
            },
            section_order: clean_order(&list(MON_SECTION_ORDER), SECTIONS),
            block_orders,
            hidden: clean_hidden(&list(MON_HIDDEN)),
            readout_order,
            readouts,
            appearance: Appearance::parse(&text(MON_APPEARANCE)),
            bar_colors: [
                clean_color(&text(MON_BAR_NORMAL), DEFAULT_COLORS[0]),
                clean_color(&text(MON_BAR_ELEVATED), DEFAULT_COLORS[1]),
                clean_color(&text(MON_BAR_CRITICAL), DEFAULT_COLORS[2]),
            ],
            bar_medium,
            bar_high,
            combine_temperatures: flag(MON_COMBINE_TEMPS, true),
            separate: flag(MON_SEPARATE, false),
            spacing: Spacing::parse(&text(MON_SPACING)),
            hide_icon: flag(MON_HIDE_ICON, false),
            memory_style: MemoryStyle::parse(&text(MON_MEMORY_STYLE)),
            disk_style: DiskStyle::parse(&text(MON_DISK_STYLE)),
            upload_first: flag(MON_UPLOAD_FIRST, false),
            cooldown_minutes: clean_choice(
                get_u32(b, m, MON_COOLDOWN).unwrap_or(15),
                COOLDOWNS,
                15,
            ),
        }
    }

    pub fn block_order(&self, section: &str) -> Vec<String> {
        self.block_orders.get(section).cloned().unwrap_or_default()
    }
}

/// Known ids in stored order, without repeats, then the missing ones in
/// canonical order.
pub fn clean_order(stored: &[String], canonical: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in stored {
        if canonical.contains(&id.as_str()) && !out.contains(id) {
            out.push(id.clone());
        }
    }
    for id in canonical {
        if !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
    }
    out
}

pub fn clean_choice(value: u32, allowed: &[u32], default: u32) -> u32 {
    if allowed.contains(&value) {
        value
    } else {
        default
    }
}

/// `#RRGGBB`, upper-cased; anything else is the default.
pub fn clean_color(stored: &str, default: &str) -> String {
    let valid = stored.len() == 7
        && stored.starts_with('#')
        && stored[1..].chars().all(|c| c.is_ascii_hexdigit());
    if valid {
        stored.to_ascii_uppercase()
    } else {
        default.to_string()
    }
}

/// Medium 1–99, high 2–100 and high ≥ medium + 1; otherwise both default.
pub fn clean_thresholds(medium: u32, high: u32) -> (u32, u32) {
    if (1..=99).contains(&medium) && (2..=100).contains(&high) && high > medium {
        (medium, high)
    } else {
        (70, 90)
    }
}

fn known_hidden(item: &str) -> bool {
    match item.split_once(':') {
        Some(("section", id)) => SECTIONS.contains(&id),
        Some(("system", id)) => SYSTEM_BLOCKS.contains(&id) || SYSTEM_ROWS.contains(&id),
        Some((section, id)) => blocks_of(section).contains(&id),
        None => false,
    }
}

pub fn clean_hidden(stored: &[String]) -> BTreeSet<String> {
    stored.iter().filter(|i| known_hidden(i)).cloned().collect()
}

/// `eject-excluded`: trimmed, case-insensitively unique, at most 64.
pub fn clean_excluded(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in list {
        let item = item.trim();
        if item.is_empty() || out.iter().any(|o| o.eq_ignore_ascii_case(item)) {
            continue;
        }
        out.push(item.to_string());
        if out.len() == MAX_EXCLUDED {
            break;
        }
    }
    out
}

/// Each alert: `Some(threshold)` when switched on (§3.11).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlertPrefs {
    pub cpu_usage: Option<u32>,
    pub cpu_temperature: Option<u32>,
    pub memory_critical: bool,
    pub disk_free: Option<u32>,
    pub battery_low: Option<u32>,
    pub battery_temperature: Option<u32>,
}

impl AlertPrefs {
    pub fn read(b: &dyn SettingsBackend) -> AlertPrefs {
        let on = |feature: &str, key: &str| {
            get_bool(b, &schema_id(feature), key).unwrap_or(false)
        };
        let limit = |feature: &str, key: &str, range: (u32, u32), default: u32| {
            let v = get_u32(b, &schema_id(feature), key).unwrap_or(default);
            if (range.0..=range.1).contains(&v) {
                v
            } else {
                default
            }
        };
        let alert = |feature: &str, switch: &str, key: &str, range, default| {
            on(feature, switch).then(|| limit(feature, key, range, default))
        };
        AlertPrefs {
            cpu_usage: alert("monitor_cpu", ALERT_USAGE, ALERT_USAGE_THRESHOLD, (50, 100), 90),
            cpu_temperature: alert(
                "monitor_cpu",
                ALERT_TEMPERATURE,
                ALERT_TEMPERATURE_THRESHOLD,
                (70, 105),
                90,
            ),
            memory_critical: on("monitor_memory", ALERT_CRITICAL_PRESSURE),
            disk_free: alert("monitor_disk", ALERT_LOW_SPACE, ALERT_FREE_PERCENT, (5, 30), 10),
            battery_low: alert(
                "monitor_power",
                ALERT_LOW_BATTERY,
                ALERT_BATTERY_PERCENT,
                (5, 50),
                15,
            ),
            battery_temperature: alert(
                "monitor_power",
                ALERT_BATTERY_TEMPERATURE,
                ALERT_BATTERY_TEMPERATURE_THRESHOLD,
                (30, 50),
                40,
            ),
        }
    }

    pub fn any(&self) -> bool {
        self.cpu_usage.is_some()
            || self.cpu_temperature.is_some()
            || self.memory_critical
            || self.disk_free.is_some()
            || self.battery_low.is_some()
            || self.battery_temperature.is_some()
    }
}
```

Testlerde kullanılan `MONITOR_SCHEMA`, `MON_*` ve `ALERT_*` sabitleri `use super::*` ile gelir (üst modül içe aktarıyor).

Run: `cargo test -p ubikit-core monitor::prefs` → PASS.

- [ ] **Step 10: `monitor/access.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Privileged-measurement access states (spec §9.5): what the helper says,
//! what the service can pre-check without it, and the fixed "no button" notes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Family;

pub const HELPER_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    SystemPower,
    DiskHealth,
}

impl Capability {
    pub const ALL: [Capability; 2] = [Capability::SystemPower, Capability::DiskHealth];

    pub fn as_str(self) -> &'static str {
        match self {
            Capability::SystemPower => "system_power",
            Capability::DiskHealth => "disk_health",
        }
    }

    pub fn parse(s: &str) -> Option<Capability> {
        Capability::ALL.into_iter().find(|c| c.as_str() == s)
    }

    pub fn family(self) -> Family {
        match self {
            Capability::SystemPower => Family::Power,
            Capability::DiskHealth => Family::Disk,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessState {
    Granted,
    NeedsPermission,
    Pending,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Driver,
    Hardware,
    MissingTool,
    NotSupported,
}

/// One `access` entry of a monitor state.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Access {
    pub state: AccessState,
    pub reason: Option<Reason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
}

impl Access {
    pub fn new(state: AccessState) -> Access {
        Access { state, reason: None, subject: None }
    }

    pub fn unavailable(reason: Reason) -> Access {
        Access { state: AccessState::Unavailable, reason: Some(reason), subject: None }
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("access serializes")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperState {
    #[default]
    Missing,
    Installed,
    Outdated,
    Unreachable,
}

impl HelperState {
    pub fn as_str(self) -> &'static str {
        match self {
            HelperState::Missing => "missing",
            HelperState::Installed => "installed",
            HelperState::Outdated => "outdated",
            HelperState::Unreachable => "unreachable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CapStatus {
    pub supported: bool,
    pub granted: bool,
    #[serde(default)]
    pub reason: Option<Reason>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HelperStatus {
    pub state: HelperState,
    pub caps: BTreeMap<Capability, CapStatus>,
}

#[derive(Deserialize)]
struct StatusJson {
    version: u32,
    #[serde(default)]
    caps: BTreeMap<String, CapStatus>,
}

/// Parses `GetStatus()` (§9.2). Another version is `outdated`; text that is
/// not a status at all is `unreachable`.
pub fn parse_status(json: &str) -> HelperStatus {
    let Ok(parsed) = serde_json::from_str::<StatusJson>(json) else {
        return HelperStatus { state: HelperState::Unreachable, caps: BTreeMap::new() };
    };
    if parsed.version != HELPER_VERSION {
        return HelperStatus { state: HelperState::Outdated, caps: BTreeMap::new() };
    }
    let caps = parsed
        .caps
        .into_iter()
        .filter_map(|(k, v)| Capability::parse(&k).map(|c| (c, v)))
        .collect();
    HelperStatus { state: HelperState::Installed, caps }
}

/// §9.5: the dialog is open → pending; an installed helper decides;
/// otherwise the service's own pre-check (RAPL zone names, smartctl path)
/// tells "unavailable" from "needs permission", so a helper that could not
/// help is never offered.
pub fn access_for(
    cap: Capability,
    helper: &HelperStatus,
    precheck: Result<(), Reason>,
    pending: bool,
) -> Access {
    if pending {
        return Access::new(AccessState::Pending);
    }
    if helper.state == HelperState::Installed {
        return match helper.caps.get(&cap) {
            Some(c) if !c.supported => Access::unavailable(c.reason.unwrap_or(Reason::Hardware)),
            Some(c) if c.granted => Access::new(AccessState::Granted),
            _ => Access::new(AccessState::NeedsPermission),
        };
    }
    match precheck {
        Err(reason) => Access::unavailable(reason),
        Ok(()) => Access::new(AccessState::NeedsPermission),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn installed(granted: bool, supported: bool, reason: Option<Reason>) -> HelperStatus {
        HelperStatus {
            state: HelperState::Installed,
            caps: BTreeMap::from([(
                Capability::SystemPower,
                CapStatus { supported, granted, reason },
            )]),
        }
    }

    #[test]
    fn status_json_is_parsed_and_versions_are_checked() {
        let s = parse_status(
            r#"{"version":1,"caps":{"system_power":{"supported":true,"granted":true,"reason":null},
                "disk_health":{"supported":false,"granted":false,"reason":"missing_tool"},
                "future_cap":{"supported":true,"granted":false}}}"#,
        );
        assert_eq!(s.state, HelperState::Installed);
        assert_eq!(s.caps.len(), 2);
        assert_eq!(s.caps[&Capability::DiskHealth].reason, Some(Reason::MissingTool));
        assert_eq!(parse_status(r#"{"version":2,"caps":{}}"#).state, HelperState::Outdated);
        assert_eq!(parse_status("nope").state, HelperState::Unreachable);
    }

    #[test]
    fn access_follows_section_9_5() {
        let none = HelperStatus::default();
        let cap = Capability::SystemPower;
        assert_eq!(access_for(cap, &none, Ok(()), true).state, AccessState::Pending);
        assert_eq!(access_for(cap, &none, Ok(()), false).state, AccessState::NeedsPermission);
        assert_eq!(
            access_for(cap, &none, Err(Reason::Hardware), false),
            Access::unavailable(Reason::Hardware)
        );
        assert_eq!(
            access_for(cap, &installed(true, true, None), Err(Reason::Hardware), false).state,
            AccessState::Granted
        );
        assert_eq!(
            access_for(cap, &installed(false, true, None), Ok(()), false).state,
            AccessState::NeedsPermission
        );
        assert_eq!(
            access_for(cap, &installed(false, false, Some(Reason::MissingTool)), Ok(()), false),
            Access::unavailable(Reason::MissingTool)
        );
    }

    #[test]
    fn access_serializes_like_the_spec() {
        assert_eq!(
            Access::new(AccessState::NeedsPermission).to_json(),
            json!({"state": "needs_permission", "reason": null})
        );
        let mut a = Access::unavailable(Reason::Driver);
        a.subject = Some("0000:01:00.0".into());
        assert_eq!(
            a.to_json(),
            json!({"state": "unavailable", "reason": "driver", "subject": "0000:01:00.0"})
        );
        assert_eq!(Capability::parse("disk_health"), Some(Capability::DiskHealth));
        assert_eq!(Capability::DiskHealth.family(), Family::Disk);
    }
}
```

Run: `cargo test -p ubikit-core monitor::access` → PASS.

- [ ] **Step 11: JS test düzeni**

`tests/extension/harness.js`:

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Shared harness for the standalone tests/extension/*.test.js files.
// Each file imports it, calls test() for each case and done() at the end.
/* global TextDecoder */
import GLib from 'gi://GLib';
import System from 'system';

let failures = 0;

export function test(name, fn) {
    try {
        fn();
        print(`ok - ${name}`);
    } catch (e) {
        failures++;
        printerr(`FAIL - ${name}: ${e.message}`);
    }
}

export function eq(actual, expected) {
    const a = JSON.stringify(actual);
    const b = JSON.stringify(expected);
    if (a !== b)
        throw new Error(`expected ${b}, got ${a}`);
}

export function ok(condition, message = 'expected true') {
    if (!condition)
        throw new Error(message);
}

/** Reads a JSON file relative to the repository root. */
export function readJson(relative) {
    const here = GLib.path_get_dirname(GLib.filename_from_uri(import.meta.url)[0]);
    const path = GLib.build_filenamev([here, '..', '..', relative]);
    const [, bytes] = GLib.file_get_contents(path);
    return JSON.parse(new TextDecoder().decode(bytes));
}

export function done() {
    if (failures > 0) {
        printerr(`${failures} test(s) failed`);
        System.exit(1);
    }
}
```

`Makefile` `test-extension` hedefi:

```make
test-extension:
	gjs -m tests/extension/run.js
	for f in tests/extension/*.test.js; do \
		[ -e "$$f" ] || continue; \
		gjs -m "$$f" || exit 1; \
	done
```

Run: `make test-extension` → mevcut testler `ok`, hata yok (henüz `.test.js` yok).

- [ ] **Step 12: Tam doğrulama ve commit**

Run:
```bash
cargo fmt --all
make schemas
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
make test-extension
npx --no-install eslint extension tests/extension
git status --short po/   # boş olmalı
```
Expected: hepsi temiz; `cargo test` çıktısında `implemented_set_matches_phase_two`, `monitor_entries_match_phase_two`, `schema_xml_matches_defaults`, `matches_the_memory_backend_and_validates_writes` geçer.

```bash
git add Cargo.toml Cargo.lock crates/ubikitd/Cargo.toml crates/ubikit-settings/Cargo.toml crates/ubikit-core/src/lib.rs \
  crates/ubikit-core/src/catalog.rs crates/ubikit-core/src/settings.rs \
  crates/ubikit-core/src/transfer.rs crates/ubikit-core/src/runtime.rs \
  crates/ubikit-core/src/monitor crates/ubikit-core/tests/schema_xml.rs \
  crates/ubikitd/tests/dbus_api.rs data/io.github.furkan.Ubikit.gschema.xml \
  tests/extension/harness.js Makefile
git commit -m "feat(core): add the system monitor catalog entries, schemas and shared types

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 2: Biçimlendirme — Rust ve JS, ortak test vektörleri

Spec §4.4, R§1.4, D11. Rust (`monitor::format`) bildirim metinleri ve ayarlar önizlemesi için; JS (`panel/monitor-format.js`) panel ve göstergeler için. İkisi aynı `tests/vectors/monitor-format.json`'u okur. **Paralel grup A** (3, 4, 5, 6, 12 ile).

**Files:**
- Modify: `crates/ubikit-core/src/monitor/format.rs` (iskeleti doldur)
- Create: `tests/vectors/monitor-format.json`
- Create: `extension/ubikit@furkan.github.io/panel/monitor-format.js`
- Create: `tests/extension/monitor-format.test.js`

**Interfaces:**
- Consumes: `monitor::prefs::{SpeedUnit, TemperatureUnit}`, `monitor::round1` (Görev 1); `tests/extension/harness.js` (Görev 1).
- Produces (Rust, `ubikit_core::monitor::format`):
  ```rust
  pub struct Locale { pub radix: char, pub percent: String, pub days_hours: String,
                      pub hours_minutes: String, pub minutes: String, pub remaining: String }
  impl Locale { pub fn english(radix: char) -> Locale }
  pub enum CeilingKind { Percent, ByteRate, Watts }
  pub fn bytes(v: f64, loc: &Locale) -> String;            // "1.5 KB"
  pub fn bytes_rate(v: f64, loc: &Locale) -> String;       // "1.5 KB/s"
  pub fn disk_size(v: f64, precise: bool, loc: &Locale) -> String; // "245 GB", "14.88 TB"
  pub fn compact_rate(v: f64, loc: &Locale) -> String;     // "1.2M" (≤ 5 karakter)
  pub fn bits_rate(v: f64, loc: &Locale) -> String;        // B/s girer: "12 Kbps"
  pub fn compact_bits(v: f64, loc: &Locale) -> String;     // "320Kb"
  pub fn speed(v: f64, unit: SpeedUnit, loc: &Locale) -> String;
  pub fn compact_speed(v: f64, unit: SpeedUnit, loc: &Locale) -> String;
  pub fn percent(f: f64, loc: &Locale) -> String;          // 0..1 girer
  pub fn watts(w: f64, loc: &Locale) -> String;            // "8.5 W"
  pub fn compact_watts(w: f64) -> String;                  // "9W"
  pub fn temperature(c: f64, unit: TemperatureUnit) -> String;         // "67 °C"
  pub fn compact_temperature(c: f64, unit: TemperatureUnit) -> String; // "67°"
  pub fn uptime(secs: f64, loc: &Locale) -> String;
  pub fn remaining(secs: f64, loc: &Locale) -> String;
  pub fn mbps(v: f64, loc: &Locale) -> String;
  pub fn graph_ceiling(peak: f64, step: f64) -> f64;
  pub fn network_ceiling(peak_bytes: f64, unit: SpeedUnit) -> f64;
  pub fn ceiling_label(kind: CeilingKind, ceiling: f64, unit: SpeedUnit, loc: &Locale) -> String;
  ```
- Produces (JS, `panel/monitor-format.js`, saf, içe aktarmasız): aynı fonksiyonlar camelCase adlarla — `bytes, bytesRate, diskSize, compactRate, bitsRate, compactBits, speed, compactSpeed, percent, watts, compactWatts, temperature, compactTemperature, uptime, remaining, mbps, graphCeiling, networkCeiling, ceilingLabel`, ayrıca `englishLocale(radix)` ve `regionRadix()`. Locale nesnesi `{radix, percent, days_hours, hours_minutes, minutes, remaining}`; `unit` dizgileri `'bytes'|'bits'`, `'celsius'|'fahrenheit'`; `ceilingLabel` türü `'percent'|'byte_rate'|'watts'`.

- [ ] **Step 1: Test vektörleri**

`tests/vectors/monitor-format.json`:

```json
{
  "locales": {
    "en": {"radix": ".", "percent": "{}%", "days_hours": "{}d {}h", "hours_minutes": "{}h {}min",
           "minutes": "{}min", "remaining": "{}h {}m"},
    "en_comma": {"radix": ",", "percent": "{}%", "days_hours": "{}d {}h", "hours_minutes": "{}h {}min",
                 "minutes": "{}min", "remaining": "{}h {}m"},
    "tr": {"radix": ",", "percent": "%{}", "days_hours": "{}g {}sa", "hours_minutes": "{}sa {}dk",
           "minutes": "{}dk", "remaining": "{}sa {}dk"}
  },
  "cases": [
    {"fn": "bytes", "args": [1536], "loc": "en", "out": "1.5 KB"},
    {"fn": "bytes", "args": [1536], "loc": "en_comma", "out": "1,5 KB"},
    {"fn": "bytes", "args": [10240], "loc": "en", "out": "10 KB"},
    {"fn": "bytes", "args": [1000000000], "loc": "en", "out": "954 MB"},
    {"fn": "bytes", "args": [1048575], "loc": "en", "out": "1.0 MB"},
    {"fn": "bytes", "args": [0], "loc": "en", "out": "0 B"},
    {"fn": "bytes", "args": [512], "loc": "en", "out": "512 B"},
    {"fn": "bytes", "args": [1023.6], "loc": "en", "out": "1.0 KB"},
    {"fn": "bytesRate", "args": [1023.6], "loc": "en", "out": "1.0 KB/s"},
    {"fn": "bytesRate", "args": [2097152], "loc": "en", "out": "2.0 MB/s"},
    {"fn": "diskSize", "args": [245000000000, false], "loc": "en", "out": "245 GB"},
    {"fn": "diskSize", "args": [1000000000000, false], "loc": "en", "out": "1.0 TB"},
    {"fn": "diskSize", "args": [14880000000000, true], "loc": "en", "out": "14.88 TB"},
    {"fn": "diskSize", "args": [249792131072, false], "loc": "en", "out": "250 GB"},
    {"fn": "diskSize", "args": [80885092352, false], "loc": "en", "out": "81 GB"},
    {"fn": "diskSize", "args": [1500000000, false], "loc": "tr", "out": "1,5 GB"},
    {"fn": "compactRate", "args": [0], "loc": "en", "out": "0B"},
    {"fn": "compactRate", "args": [327680], "loc": "en", "out": "320K"},
    {"fn": "compactRate", "args": [1258291.2], "loc": "en", "out": "1.2M"},
    {"fn": "compactRate", "args": [1022], "loc": "en", "out": "1022B"},
    {"fn": "compactRate", "args": [1023.6], "loc": "en", "out": "1.0K"},
    {"fn": "compactRate", "args": [10199.04], "loc": "en", "out": "10K"},
    {"fn": "compactRate", "args": [1258291.2], "loc": "en_comma", "out": "1,2M"},
    {"fn": "bitsRate", "args": [1500], "loc": "en", "out": "12 Kbps"},
    {"fn": "bitsRate", "args": [1200000], "loc": "en", "out": "9.6 Mbps"},
    {"fn": "bitsRate", "args": [125000000], "loc": "en", "out": "1.0 Gbps"},
    {"fn": "bitsRate", "args": [0], "loc": "en", "out": "0 bps"},
    {"fn": "compactBits", "args": [100], "loc": "en", "out": "800b"},
    {"fn": "compactBits", "args": [40000], "loc": "en", "out": "320Kb"},
    {"fn": "compactBits", "args": [1200000], "loc": "en", "out": "9.6Mb"},
    {"fn": "compactBits", "args": [1250000], "loc": "en", "out": "10Mb"},
    {"fn": "compactBits", "args": [1000000000], "loc": "en", "out": "8.0Gb"},
    {"fn": "speed", "args": [1500, "bits"], "loc": "en", "out": "12 Kbps"},
    {"fn": "speed", "args": [1500, "bytes"], "loc": "en", "out": "1.5 KB/s"},
    {"fn": "compactSpeed", "args": [40000, "bits"], "loc": "en", "out": "320Kb"},
    {"fn": "compactSpeed", "args": [327680, "bytes"], "loc": "en", "out": "320K"},
    {"fn": "percent", "args": [0.42], "loc": "en", "out": "42%"},
    {"fn": "percent", "args": [0.42], "loc": "tr", "out": "%42"},
    {"fn": "percent", "args": [1.7], "loc": "en", "out": "100%"},
    {"fn": "percent", "args": [-0.2], "loc": "en", "out": "0%"},
    {"fn": "watts", "args": [8.5], "loc": "en", "out": "8.5 W"},
    {"fn": "watts", "args": [23.4], "loc": "en", "out": "23 W"},
    {"fn": "watts", "args": [8.5], "loc": "tr", "out": "8,5 W"},
    {"fn": "watts", "args": [9.97], "loc": "en", "out": "10 W"},
    {"fn": "compactWatts", "args": [9.4], "loc": "en", "out": "9W"},
    {"fn": "temperature", "args": [67.04, "celsius"], "loc": "en", "out": "67 °C"},
    {"fn": "temperature", "args": [67.0, "fahrenheit"], "loc": "en", "out": "153 °F"},
    {"fn": "temperature", "args": [21.0, "celsius"], "loc": "en_comma", "out": "21 °C"},
    {"fn": "compactTemperature", "args": [67.4, "celsius"], "loc": "en", "out": "67°"},
    {"fn": "compactTemperature", "args": [30.0, "fahrenheit"], "loc": "en", "out": "86°"},
    {"fn": "uptime", "args": [273600], "loc": "en", "out": "3d 4h"},
    {"fn": "uptime", "args": [18720], "loc": "en", "out": "5h 12min"},
    {"fn": "uptime", "args": [420], "loc": "en", "out": "7min"},
    {"fn": "uptime", "args": [273600], "loc": "tr", "out": "3g 4sa"},
    {"fn": "remaining", "args": [11100], "loc": "en", "out": "3h 5m"},
    {"fn": "remaining", "args": [3600], "loc": "tr", "out": "1sa 0dk"},
    {"fn": "remaining", "args": [59], "loc": "tr", "out": "0sa 1dk"},
    {"fn": "mbps", "args": [93.43], "loc": "en", "out": "93.4"},
    {"fn": "mbps", "args": [412.4], "loc": "en", "out": "412"},
    {"fn": "mbps", "args": [93.43], "loc": "tr", "out": "93,4"},
    {"fn": "graphCeiling", "args": [1363148.8, 1024], "loc": "en", "out": 2097152},
    {"fn": "graphCeiling", "args": [614400, 1024], "loc": "en", "out": 1048576},
    {"fn": "graphCeiling", "args": [12.4, 1000], "loc": "en", "out": 20},
    {"fn": "graphCeiling", "args": [20, 1000], "loc": "en", "out": 20},
    {"fn": "graphCeiling", "args": [0, 1000], "loc": "en", "out": 1},
    {"fn": "networkCeiling", "args": [2000, "bits"], "loc": "en", "out": 2500},
    {"fn": "networkCeiling", "args": [1500, "bytes"], "loc": "en", "out": 2048},
    {"fn": "ceilingLabel", "args": ["byte_rate", 2500, "bits"], "loc": "en", "out": "20 Kbps"},
    {"fn": "ceilingLabel", "args": ["byte_rate", 2048, "bytes"], "loc": "en", "out": "2.0 KB/s"},
    {"fn": "ceilingLabel", "args": ["watts", 20, "bytes"], "loc": "en", "out": "20 W"},
    {"fn": "ceilingLabel", "args": ["percent", 1, "bytes"], "loc": "tr", "out": "%100"}
  ]
}
```

- [ ] **Step 2: Rust testleri (önce)**

`format.rs` sonuna:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn locale(v: &Value) -> Locale {
        let s = |k: &str| v[k].as_str().unwrap().to_string();
        Locale {
            radix: s("radix").chars().next().unwrap(),
            percent: s("percent"),
            days_hours: s("days_hours"),
            hours_minutes: s("hours_minutes"),
            minutes: s("minutes"),
            remaining: s("remaining"),
        }
    }

    fn speed_unit(s: &str) -> SpeedUnit {
        SpeedUnit::parse(s)
    }

    fn call(f: &str, a: &[Value], loc: &Locale) -> Value {
        let n = |i: usize| a[i].as_f64().unwrap();
        let s = |i: usize| a[i].as_str().unwrap();
        let t = |i: usize| TemperatureUnit::parse(s(i));
        let text = |x: String| Value::from(x);
        match f {
            "bytes" => text(bytes(n(0), loc)),
            "bytesRate" => text(bytes_rate(n(0), loc)),
            "diskSize" => text(disk_size(n(0), a[1].as_bool().unwrap(), loc)),
            "compactRate" => text(compact_rate(n(0), loc)),
            "bitsRate" => text(bits_rate(n(0), loc)),
            "compactBits" => text(compact_bits(n(0), loc)),
            "speed" => text(speed(n(0), speed_unit(s(1)), loc)),
            "compactSpeed" => text(compact_speed(n(0), speed_unit(s(1)), loc)),
            "percent" => text(percent(n(0), loc)),
            "watts" => text(watts(n(0), loc)),
            "compactWatts" => text(compact_watts(n(0))),
            "temperature" => text(temperature(n(0), t(1))),
            "compactTemperature" => text(compact_temperature(n(0), t(1))),
            "uptime" => text(uptime(n(0), loc)),
            "remaining" => text(remaining(n(0), loc)),
            "mbps" => text(mbps(n(0), loc)),
            "graphCeiling" => Value::from(graph_ceiling(n(0), n(1))),
            "networkCeiling" => Value::from(network_ceiling(n(0), speed_unit(s(1)))),
            "ceilingLabel" => {
                let kind = match s(0) {
                    "percent" => CeilingKind::Percent,
                    "byte_rate" => CeilingKind::ByteRate,
                    _ => CeilingKind::Watts,
                };
                text(ceiling_label(kind, n(1), speed_unit(s(2)), loc))
            }
            other => panic!("unknown vector function {other}"),
        }
    }

    #[test]
    fn shared_vectors() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/vectors/monitor-format.json");
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let cases = doc["cases"].as_array().unwrap();
        assert!(cases.len() >= 70);
        for case in cases {
            let loc = locale(&doc["locales"][case["loc"].as_str().unwrap()]);
            let f = case["fn"].as_str().unwrap();
            let got = call(f, case["args"].as_array().unwrap(), &loc);
            let want = &case["out"];
            match (got.as_f64(), want.as_f64()) {
                (Some(g), Some(w)) => assert!((g - w).abs() < 1e-6, "{f} {case}: got {g}"),
                _ => assert_eq!(&got, want, "{f} {case}"),
            }
        }
    }

    #[test]
    fn compact_rates_never_exceed_five_characters() {
        let loc = Locale::english('.');
        let mut v = 0.1;
        while v < 1e14 {
            assert!(compact_rate(v, &loc).chars().count() <= 5, "{v}: {}", compact_rate(v, &loc));
            assert!(compact_bits(v, &loc).chars().count() <= 5, "{v}: {}", compact_bits(v, &loc));
            v *= 1.37;
        }
    }

    #[test]
    fn non_finite_values_never_panic() {
        let loc = Locale::english('.');
        assert_eq!(bits_rate(f64::NAN, &loc), "0 bps");
        assert_eq!(bytes(f64::INFINITY, &loc), "0 B");
        assert_eq!(percent(f64::NAN, &loc), "0%");
        assert_eq!(compact_rate(-5.0, &loc), "0B");
    }
}
```

Run: `cargo test -p ubikit-core monitor::format` → derleme hatası.

- [ ] **Step 3: Rust uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Number formats of the monitor (§4.4, R§1.4). The panel's JS twin
//! (panel/monitor-format.js) reads the same vectors, so both stay identical.
//! Translated patterns come in through `Locale`; this module never calls
//! gettext.

use super::prefs::{SpeedUnit, TemperatureUnit};
use super::round1;

/// The region's decimal separator and the translated `{}` patterns.
#[derive(Clone, Debug, PartialEq)]
pub struct Locale {
    pub radix: char,
    /// `"{}%"`; Turkish `"%{}"`.
    pub percent: String,
    /// `"{}d {}h"`.
    pub days_hours: String,
    /// `"{}h {}min"`.
    pub hours_minutes: String,
    /// `"{}min"`.
    pub minutes: String,
    /// Battery time left, `"{}h {}m"`.
    pub remaining: String,
}

impl Locale {
    pub fn english(radix: char) -> Locale {
        Locale {
            radix,
            percent: "{}%".into(),
            days_hours: "{}d {}h".into(),
            hours_minutes: "{}h {}min".into(),
            minutes: "{}min".into(),
            remaining: "{}h {}m".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CeilingKind {
    Percent,
    ByteRate,
    Watts,
}

const BYTE_UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB", "PB"];
const COMPACT_UNITS: &[&str] = &["B", "K", "M", "G", "T", "P"];
const BIT_UNITS: &[&str] = &["bps", "Kbps", "Mbps", "Gbps", "Tbps"];
const COMPACT_BIT_UNITS: &[&str] = &["b", "Kb", "Mb", "Gb", "Tb"];
const CEILING_STEPS: [f64; 9] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];

fn fill(pattern: &str, args: &[&str]) -> String {
    let mut args = args.iter();
    let mut out = String::new();
    for (i, part) in pattern.split("{}").enumerate() {
        if i > 0 {
            out.push_str(args.next().copied().unwrap_or("{}"));
        }
        out.push_str(part);
    }
    out
}

fn radix(text: String, loc: &Locale) -> String {
    if loc.radix == '.' {
        text
    } else {
        text.replace('.', &loc.radix.to_string())
    }
}

fn finite(v: f64) -> f64 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

/// One decimal under 10, none from 10; the unit is promoted on the
/// *rounded* number (1023.6 B → "1.0 KB", never "1024 B"). The first unit is
/// always whole when `first_whole`.
fn scale(value: f64, base: f64, units: &'static [&'static str], first_whole: bool) -> (String, &'static str) {
    let mut v = finite(value);
    let mut i = 0;
    loop {
        let whole = (i == 0 && first_whole) || round1(v) >= 10.0;
        let shown = if whole { v.round() } else { round1(v) };
        if shown >= base && i + 1 < units.len() {
            v /= base;
            i += 1;
            continue;
        }
        let text = if whole { format!("{}", shown as u64) } else { format!("{shown:.1}") };
        return (text, units[i]);
    }
}

pub fn bytes(v: f64, loc: &Locale) -> String {
    let (n, unit) = scale(v, 1024.0, BYTE_UNITS, true);
    radix(format!("{n} {unit}"), loc)
}

pub fn bytes_rate(v: f64, loc: &Locale) -> String {
    format!("{}/s", bytes(v, loc))
}

/// Base 1000 ("245 GB"); `precise` shows two decimals in TB and PB.
pub fn disk_size(v: f64, precise: bool, loc: &Locale) -> String {
    let (n, unit) = scale(v, 1000.0, BYTE_UNITS, true);
    if precise && (unit == "TB" || unit == "PB") {
        let power = if unit == "TB" { 4 } else { 5 };
        let exact = finite(v) / 1000f64.powi(power);
        return radix(format!("{exact:.2} {unit}"), loc);
    }
    radix(format!("{n} {unit}"), loc)
}

pub fn compact_rate(v: f64, loc: &Locale) -> String {
    let (n, unit) = scale(v, 1024.0, COMPACT_UNITS, true);
    radix(format!("{n}{unit}"), loc)
}

pub fn bits_rate(v: f64, loc: &Locale) -> String {
    let (n, unit) = scale(finite(v) * 8.0, 1000.0, BIT_UNITS, true);
    radix(format!("{n} {unit}"), loc)
}

pub fn compact_bits(v: f64, loc: &Locale) -> String {
    let (n, unit) = scale(finite(v) * 8.0, 1000.0, COMPACT_BIT_UNITS, true);
    radix(format!("{n}{unit}"), loc)
}

pub fn speed(v: f64, unit: SpeedUnit, loc: &Locale) -> String {
    match unit {
        SpeedUnit::Bytes => bytes_rate(v, loc),
        SpeedUnit::Bits => bits_rate(v, loc),
    }
}

pub fn compact_speed(v: f64, unit: SpeedUnit, loc: &Locale) -> String {
    match unit {
        SpeedUnit::Bytes => compact_rate(v, loc),
        SpeedUnit::Bits => compact_bits(v, loc),
    }
}

pub fn percent(f: f64, loc: &Locale) -> String {
    let f = if f.is_finite() { f.clamp(0.0, 1.0) } else { 0.0 };
    fill(&loc.percent, &[&((f * 100.0).round() as u32).to_string()])
}

pub fn watts(w: f64, loc: &Locale) -> String {
    let w = finite(w);
    let text = if round1(w) >= 10.0 {
        format!("{} W", w.round() as u64)
    } else {
        format!("{:.1} W", round1(w))
    };
    radix(text, loc)
}

pub fn compact_watts(w: f64) -> String {
    format!("{}W", finite(w).round() as u64)
}

fn degrees(c: f64, unit: TemperatureUnit) -> f64 {
    match unit {
        TemperatureUnit::Celsius => c,
        TemperatureUnit::Fahrenheit => c * 9.0 / 5.0 + 32.0,
    }
}

pub fn temperature(c: f64, unit: TemperatureUnit) -> String {
    let symbol = match unit {
        TemperatureUnit::Celsius => "°C",
        TemperatureUnit::Fahrenheit => "°F",
    };
    format!("{:.0} {symbol}", degrees(c, unit))
}

pub fn compact_temperature(c: f64, unit: TemperatureUnit) -> String {
    format!("{:.0}°", degrees(c, unit))
}

pub fn uptime(secs: f64, loc: &Locale) -> String {
    let s = finite(secs) as u64;
    let (d, h, m) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60);
    if d >= 1 {
        fill(&loc.days_hours, &[&d.to_string(), &h.to_string()])
    } else if h >= 1 {
        fill(&loc.hours_minutes, &[&h.to_string(), &m.to_string()])
    } else {
        fill(&loc.minutes, &[&m.to_string()])
    }
}

/// `Int(secs / 60)`, at least one minute; hours are not zero-padded.
pub fn remaining(secs: f64, loc: &Locale) -> String {
    let minutes = ((finite(secs) / 60.0) as u64).max(1);
    fill(&loc.remaining, &[&(minutes / 60).to_string(), &(minutes % 60).to_string()])
}

pub fn mbps(v: f64, loc: &Locale) -> String {
    let v = finite(v);
    if v < 100.0 {
        radix(format!("{:.1}", round1(v)), loc)
    } else {
        format!("{}", v.round() as u64)
    }
}

/// The peak rounded up to 1, 2, 5, 10, 20, 50, 100, 200, 500 × step^k.
pub fn graph_ceiling(peak: f64, step: f64) -> f64 {
    let peak = finite(peak);
    let mut scale = 1.0;
    loop {
        for m in CEILING_STEPS {
            if m * scale >= peak {
                return m * scale;
            }
        }
        scale *= step;
        if !scale.is_finite() {
            return peak;
        }
    }
}

/// In bits mode the ceiling is rounded in bits but plotted in bytes.
pub fn network_ceiling(peak_bytes: f64, unit: SpeedUnit) -> f64 {
    match unit {
        SpeedUnit::Bytes => graph_ceiling(peak_bytes, 1024.0),
        SpeedUnit::Bits => graph_ceiling(finite(peak_bytes) * 8.0, 1000.0) / 8.0,
    }
}

pub fn ceiling_label(kind: CeilingKind, ceiling: f64, unit: SpeedUnit, loc: &Locale) -> String {
    match kind {
        CeilingKind::Percent => percent(1.0, loc),
        CeilingKind::ByteRate => speed(ceiling, unit, loc),
        CeilingKind::Watts => watts(ceiling, loc),
    }
}
```

Run: `cargo test -p ubikit-core monitor::format` → 3 test PASS. Bir vektör tutmazsa vektörü değil kuralı düzelt (vektörler spec örnekleridir).

- [ ] **Step 4: JS testi (önce)**

`tests/extension/monitor-format.test.js`:

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Runs the shared monitor-format vectors against the panel's formatter.
import * as F from '../../extension/ubikit@furkan.github.io/panel/monitor-format.js';
import {done, eq, ok, readJson, test} from './harness.js';

const doc = readJson('tests/vectors/monitor-format.json');

function call(fn, args, loc) {
    switch (fn) {
    case 'diskSize': return F.diskSize(args[0], args[1], loc);
    case 'speed': return F.speed(args[0], args[1], loc);
    case 'compactSpeed': return F.compactSpeed(args[0], args[1], loc);
    case 'compactWatts': return F.compactWatts(args[0]);
    case 'temperature': return F.temperature(args[0], args[1]);
    case 'compactTemperature': return F.compactTemperature(args[0], args[1]);
    case 'graphCeiling': return F.graphCeiling(args[0], args[1]);
    case 'networkCeiling': return F.networkCeiling(args[0], args[1]);
    case 'ceilingLabel': return F.ceilingLabel(args[0], args[1], args[2], loc);
    default: return F[fn](args[0], loc);
    }
}

test('shared vectors', () => {
    ok(doc.cases.length >= 70, 'vector file is complete');
    for (const c of doc.cases) {
        const got = call(c.fn, c.args, doc.locales[c.loc]);
        if (typeof c.out === 'number')
            ok(Math.abs(got - c.out) < 1e-6, `${c.fn}(${c.args}) = ${got}, want ${c.out}`);
        else
            eq(`${c.fn}: ${got}`, `${c.fn}: ${c.out}`);
    }
});

test('compact rates stay within five characters', () => {
    const loc = F.englishLocale('.');
    for (let v = 0.1; v < 1e14; v *= 1.37) {
        ok(F.compactRate(v, loc).length <= 5, `${v} → ${F.compactRate(v, loc)}`);
        ok(F.compactBits(v, loc).length <= 5, `${v} → ${F.compactBits(v, loc)}`);
    }
});

test('non-finite values never throw', () => {
    const loc = F.englishLocale('.');
    eq(F.bitsRate(NaN, loc), '0 bps');
    eq(F.bytes(Infinity, loc), '0 B');
    eq(F.percent(NaN, loc), '0%');
    eq(F.compactRate(-5, loc), '0B');
});

test('region radix is a single character', () => {
    eq(F.regionRadix().length, 1);
});

done();
```

Run: `gjs -m tests/extension/monitor-format.test.js` → hata (modül yok).

- [ ] **Step 5: JS uygulaması**

`extension/ubikit@furkan.github.io/panel/monitor-format.js`:

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Number formats of the monitor (spec §4.4). Pure, no imports: the Rust twin
// (ubikit-core monitor::format) reads the same tests/vectors file.
// A locale is {radix, percent, days_hours, hours_minutes, minutes, remaining};
// the patterns hold `{}` placeholders and come from gettext in the view.

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
const COMPACT_UNITS = ['B', 'K', 'M', 'G', 'T', 'P'];
const BIT_UNITS = ['bps', 'Kbps', 'Mbps', 'Gbps', 'Tbps'];
const COMPACT_BIT_UNITS = ['b', 'Kb', 'Mb', 'Gb', 'Tb'];
const CEILING_STEPS = [1, 2, 5, 10, 20, 50, 100, 200, 500];

export function englishLocale(radix) {
    return {radix, percent: '{}%', days_hours: '{}d {}h', hours_minutes: '{}h {}min',
        minutes: '{}min', remaining: '{}h {}m'};
}

/** The region's decimal separator (not the UI language). */
export function regionRadix() {
    try {
        const part = new Intl.NumberFormat().formatToParts(1.5).find(p => p.type === 'decimal');
        return part?.value ?? '.';
    } catch {
        return '.';
    }
}

function fill(pattern, args) {
    let i = 0;
    return pattern.split('{}').reduce((out, part, index) =>
        index === 0 ? part : `${out}${args[i++] ?? '{}'}${part}`, '');
}

function radix(text, loc) {
    return loc.radix === '.' ? text : text.replaceAll('.', () => loc.radix);
}

function finite(v) {
    return Number.isFinite(v) ? Math.max(v, 0) : 0;
}

function round1(v) {
    return Math.round(v * 10) / 10;
}

function scale(value, base, units, firstWhole) {
    let v = finite(value);
    let i = 0;
    for (;;) {
        const whole = (i === 0 && firstWhole) || round1(v) >= 10;
        const shown = whole ? Math.round(v) : round1(v);
        if (shown >= base && i + 1 < units.length) {
            v /= base;
            i++;
            continue;
        }
        return [whole ? String(shown) : shown.toFixed(1), units[i]];
    }
}

export function bytes(v, loc) {
    const [n, unit] = scale(v, 1024, BYTE_UNITS, true);
    return radix(`${n} ${unit}`, loc);
}

export function bytesRate(v, loc) {
    return `${bytes(v, loc)}/s`;
}

export function diskSize(v, precise, loc) {
    const [n, unit] = scale(v, 1000, BYTE_UNITS, true);
    if (precise && (unit === 'TB' || unit === 'PB')) {
        const exact = finite(v) / 1000 ** (unit === 'TB' ? 4 : 5);
        return radix(`${exact.toFixed(2)} ${unit}`, loc);
    }
    return radix(`${n} ${unit}`, loc);
}

export function compactRate(v, loc) {
    const [n, unit] = scale(v, 1024, COMPACT_UNITS, true);
    return radix(`${n}${unit}`, loc);
}

export function bitsRate(v, loc) {
    const [n, unit] = scale(finite(v) * 8, 1000, BIT_UNITS, true);
    return radix(`${n} ${unit}`, loc);
}

export function compactBits(v, loc) {
    const [n, unit] = scale(finite(v) * 8, 1000, COMPACT_BIT_UNITS, true);
    return radix(`${n}${unit}`, loc);
}

export function speed(v, unit, loc) {
    return unit === 'bits' ? bitsRate(v, loc) : bytesRate(v, loc);
}

export function compactSpeed(v, unit, loc) {
    return unit === 'bits' ? compactBits(v, loc) : compactRate(v, loc);
}

export function percent(f, loc) {
    const c = Number.isFinite(f) ? Math.min(Math.max(f, 0), 1) : 0;
    return fill(loc.percent, [String(Math.round(c * 100))]);
}

export function watts(w, loc) {
    const v = finite(w);
    return radix(round1(v) >= 10 ? `${Math.round(v)} W` : `${round1(v).toFixed(1)} W`, loc);
}

export function compactWatts(w) {
    return `${Math.round(finite(w))}W`;
}

function degrees(c, unit) {
    return unit === 'fahrenheit' ? c * 9 / 5 + 32 : c;
}

export function temperature(c, unit) {
    return `${degrees(c, unit).toFixed(0)} ${unit === 'fahrenheit' ? '°F' : '°C'}`;
}

export function compactTemperature(c, unit) {
    return `${degrees(c, unit).toFixed(0)}°`;
}

export function uptime(secs, loc) {
    const s = Math.floor(finite(secs));
    const d = Math.floor(s / 86400);
    const h = Math.floor(s % 86400 / 3600);
    const m = Math.floor(s % 3600 / 60);
    if (d >= 1)
        return fill(loc.days_hours, [String(d), String(h)]);
    if (h >= 1)
        return fill(loc.hours_minutes, [String(h), String(m)]);
    return fill(loc.minutes, [String(m)]);
}

export function remaining(secs, loc) {
    const minutes = Math.max(1, Math.floor(finite(secs) / 60));
    return fill(loc.remaining, [String(Math.floor(minutes / 60)), String(minutes % 60)]);
}

export function mbps(v, loc) {
    const x = finite(v);
    return x < 100 ? radix(round1(x).toFixed(1), loc) : String(Math.round(x));
}

export function graphCeiling(peak, step) {
    const p = finite(peak);
    for (let s = 1; Number.isFinite(s); s *= step) {
        for (const m of CEILING_STEPS) {
            if (m * s >= p)
                return m * s;
        }
    }
    return p;
}

export function networkCeiling(peakBytes, unit) {
    return unit === 'bits' ? graphCeiling(finite(peakBytes) * 8, 1000) / 8 : graphCeiling(peakBytes, 1024);
}

export function ceilingLabel(kind, ceiling, unit, loc) {
    if (kind === 'percent')
        return percent(1, loc);
    if (kind === 'watts')
        return watts(ceiling, loc);
    return speed(ceiling, unit, loc);
}
```

Not: `toFixed(0)` ve Rust `{:.0}` tam .5'te farklı yuvarlayabilir; vektörler bu sınırdan kaçınır.

Run: `gjs -m tests/extension/monitor-format.test.js` → 4 `ok`.

- [ ] **Step 6: Doğrulama ve commit**

```bash
cargo fmt --all -- --check || cargo fmt --all
cargo clippy -p ubikit-core --all-targets -- -D warnings
cargo test -p ubikit-core monitor::format
make test-extension
npx --no-install eslint extension tests/extension
git add crates/ubikit-core/src/monitor/format.rs tests/vectors/monitor-format.json \
  extension/ubikit@furkan.github.io/panel/monitor-format.js tests/extension/monitor-format.test.js
git commit -m "feat(monitor): add the shared number formats with cross-language vectors

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 3: Zaman kuralları — örnekleme planı, taşıma/yumuşatma, geçmiş, uyarı kapısı

Spec §4.1, §4.2, §4.3, §4.15; Vorssaint plan/kadans testleri (R§8) ve `SustainedAlertGate` vektörleri. **Paralel grup A.**

**Files:**
- Modify: `crates/ubikit-core/src/monitor/plan.rs`, `monitor/smooth.rs`, `monitor/history.rs`, `monitor/alerts.rs` (iskeletleri doldur)

**Interfaces:**
- Consumes: `monitor::{Family, Kind, Need, Needs, Lease, Client, Sampling, Mono, round1, round3}` (Görev 1).
- Produces (`monitor::plan`):
  ```rust
  pub struct PlanInput<'a> { pub running: &'a BTreeSet<Family>, pub leases: &'a [Lease],
                             pub alerts: &'a BTreeMap<Family, Needs>, pub interval: u32, pub power_granted: bool }
  #[derive(Clone, Debug, Default, PartialEq)]
  pub struct SamplingPlan { pub interval: u32, pub foreground: bool, pub strides: BTreeMap<Kind, u32>,
                            pub wake_ticks: u32 /* 0 = no timer */, pub sampling: BTreeMap<Family, Sampling> }
  impl SamplingPlan { pub fn compute(&PlanInput) -> SamplingPlan; pub fn is_empty(&self) -> bool;
                      pub fn period(&self) -> Option<Duration>; pub fn sampling_of(&self, Family) -> Sampling;
                      pub fn has(&self, Kind) -> bool }
  pub fn kinds_for(f: Family, need: Need, gpu_running: bool, power_granted: bool) -> Vec<Kind>;
  #[derive(Clone, Debug, Default)] pub struct DueTracker { .. }
  impl DueTracker { pub fn advance(&mut self, ticks: u32); pub fn due(&self, &SamplingPlan, now: Mono) -> Vec<Kind>;
                    pub fn mark(&mut self, Kind, stride: u32, now: Mono); pub fn forget(&mut self, Kind);
                    pub fn last_read(&self, Kind) -> Option<Mono> }
  pub const GPU_DEFER: Duration = 900 ms;
  ```
- Produces (`monitor::smooth`): `Carry<T>` (`new(max_misses, max_age: Option<Duration>)`, `fresh(T, Mono)`, `miss(Mono) -> Option<T>`, `value() -> Option<&T>`, `read_at() -> Option<Mono>`, `clear()`), `CPU_CARRY_MISSES = 3`, `MEMORY_CARRY = (4, 12 s)`, `GpuSmoother` (`new()`, `push(Option<f64>, Mono) -> Option<f64>`), `valid_temperature(c, chip: bool) -> bool`, `TemperatureCache` (`new(chip: bool)`, `update(Option<f64>, now, stride_secs: u32) -> Option<(f64, Mono /*real read time*/)>`).
- Produces (`monitor::history`): `HISTORY_LEN = 120`, `enum Series {Cpu, Gpu, Memory, MemoryApp, NetDown, NetUp, DiskRead, DiskWrite, Power, Battery}` (`as_str`, `family`, `round`), `Ring` (f64 değerler), `HistorySet` (`push(&[(Series, f64)])`, `seq(Family) -> u64`, `point_json(Family) -> Value`, `series_json(Family) -> Value`, `len(Series) -> usize`, `clear(Family)`).
- Produces (`monitor::alerts`): `SUSTAIN = 12 s`, `SustainedGate` (`should_alert(Option<f64>, f64, Option<Mono>) -> bool`, `reset()`), `enum AlertKind {Cpu, CpuTemperature, Memory, Disk, Battery, BatteryTemperature}` (`as_str`), `Cooldown` (`try_fire(AlertKind, Mono, minutes: u32) -> bool`), `low_disk<'a>(&'a [(String, u64, u64)], u32) -> Option<&'a str>`, `low_battery(present, charging, charge: Option<f64>, threshold: u32) -> bool`, `LOW_DISK_MIN_TOTAL = 10_000_000_000`.

- [ ] **Step 1: `plan.rs` testleri (önce)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::{Client, Lease, Need};

    fn lease(family: Family, client: Client, needs: &[Need]) -> Lease {
        Lease { family, client, needs: needs.iter().copied().collect() }
    }

    fn all() -> BTreeSet<Family> {
        Family::ALL.into_iter().collect()
    }

    fn plan(running: &BTreeSet<Family>, leases: &[Lease], alerts: &BTreeMap<Family, Needs>, i: u32, granted: bool) -> SamplingPlan {
        SamplingPlan::compute(&PlanInput { running, leases, alerts, interval: i, power_granted: granted })
    }

    fn none() -> BTreeMap<Family, Needs> {
        BTreeMap::new()
    }

    #[test]
    fn nothing_is_read_without_a_consumer() {
        let p = plan(&all(), &[], &none(), 2, false);
        assert!(p.is_empty());
        assert_eq!(p.wake_ticks, 0);
        assert_eq!(p.period(), None);
        assert_eq!(p.sampling_of(Family::Cpu), Sampling::Idle);
    }

    #[test]
    fn usb_is_read_only_while_a_surface_shows_it() {
        let p = plan(&all(), &[lease(Family::Usb, Client::Panel, &[Need::Devices])], &none(), 2, false);
        assert_eq!(p.strides.get(&Kind::Usb), Some(&1));
        let p = plan(&all(), &[lease(Family::Usb, Client::Topbar, &[Need::Devices])], &none(), 2, false);
        assert_eq!(p.strides.get(&Kind::Usb), Some(&5));
        let p = plan(&all(), &[lease(Family::Cpu, Client::Panel, &[Need::Usage])], &none(), 2, false);
        assert!(!p.has(Kind::Usb));
    }

    #[test]
    fn cores_need_a_foreground_cpu_lease_asking_for_them() {
        let topbar = plan(&all(), &[lease(Family::Cpu, Client::Topbar, &[Need::Usage, Need::Cores])], &none(), 2, false);
        assert!(topbar.has(Kind::Cpu) && !topbar.has(Kind::Cores));
        let panel = plan(&all(), &[lease(Family::Cpu, Client::Panel, &[Need::Usage])], &none(), 2, false);
        assert!(!panel.has(Kind::Cores));
        let cores = plan(&all(), &[lease(Family::Cpu, Client::Panel, &[Need::Cores])], &none(), 2, false);
        assert!(cores.has(Kind::Cores));
        let alerts = BTreeMap::from([(Family::Cpu, Needs::from([Need::Usage]))]);
        assert!(!plan(&all(), &[], &alerts, 2, false).has(Kind::Cores));
    }

    #[test]
    fn a_family_that_is_not_running_is_never_read() {
        let running = BTreeSet::from([Family::Memory]);
        let p = plan(
            &running,
            &[lease(Family::Cpu, Client::Settings, &[Need::Usage, Need::Temperature])],
            &BTreeMap::from([(Family::Cpu, Needs::from([Need::Usage]))]),
            2,
            false,
        );
        assert!(p.is_empty());
        assert!(!p.foreground);
    }

    #[test]
    fn background_cadences_follow_the_table() {
        let leases = [
            lease(Family::Power, Client::Topbar, &[Need::Peripherals]),
            lease(Family::Cpu, Client::Topbar, &[Need::Temperature]),
            lease(Family::Disk, Client::Topbar, &[Need::Usage, Need::Activity]),
        ];
        let p = plan(&all(), &leases, &none(), 2, false);
        assert!(!p.foreground);
        assert_eq!(p.strides[&Kind::Peripherals], 30); // once a minute
        assert_eq!(p.strides[&Kind::CpuTemp], 8); // ceil(15 / 2)
        assert_eq!(p.strides[&Kind::DiskUsage], 5); // 10 s, below the 15 s disk gap
        assert_eq!(p.strides[&Kind::DiskIo], 5);
        assert_eq!(p.wake_ticks, 1); // gcd(30, 8, 5)
        let p = plan(&all(), &leases[..1], &none(), 2, false);
        assert_eq!(p.wake_ticks, 30);
        assert_eq!(p.period(), Some(Duration::from_secs(60)));
        let p = plan(&all(), &[leases[0].clone(), leases[2].clone()], &none(), 2, false);
        assert_eq!(p.wake_ticks, 5);
    }

    #[test]
    fn foreground_reads_every_tick() {
        let leases = [
            lease(Family::Cpu, Client::Panel, &[Need::Usage]),
            lease(Family::Disk, Client::Topbar, &[Need::Usage]),
            lease(Family::Power, Client::Topbar, &[Need::Peripherals]),
        ];
        let p = plan(&all(), &leases, &none(), 2, false);
        assert!(p.foreground);
        assert_eq!(p.strides[&Kind::Cpu], 1);
        assert_eq!(p.strides[&Kind::DiskUsage], 1);
        assert_eq!(p.strides[&Kind::Peripherals], 8); // ceil(15 / 2)
        assert_eq!(p.wake_ticks, 1);
        assert_eq!(p.period(), Some(Duration::from_secs(2)));
    }

    #[test]
    fn system_power_needs_the_capability() {
        let leases = [lease(Family::Power, Client::Topbar, &[Need::Power])];
        let p = plan(&all(), &leases, &none(), 2, false);
        assert!(p.has(Kind::Power) && !p.has(Kind::SystemPower));
        let p = plan(&all(), &leases, &none(), 2, true);
        assert_eq!(p.strides[&Kind::SystemPower], 1);
    }

    #[test]
    fn alerts_sample_at_the_background_cadence() {
        let alerts = BTreeMap::from([
            (Family::Cpu, Needs::from([Need::Temperature])),
            (Family::Disk, Needs::from([Need::Usage])),
        ]);
        let p = plan(&all(), &[], &alerts, 2, false);
        assert!(!p.foreground);
        assert_eq!(p.strides[&Kind::CpuTemp], 8);
        assert_eq!(p.strides[&Kind::DiskUsage], 5);
        assert_eq!(p.sampling_of(Family::Cpu), Sampling::Background);
        assert_eq!(p.sampling_of(Family::Memory), Sampling::Idle);
    }

    #[test]
    fn energy_apps_read_gpu_processes_only_when_the_gpu_monitor_runs() {
        let leases = [lease(Family::Power, Client::Panel, &[Need::EnergyApps])];
        let p = plan(&all(), &leases, &none(), 1, false);
        assert!(p.has(Kind::ProcsCpu) && p.has(Kind::ProcsGpu));
        let running: BTreeSet<_> = all().into_iter().filter(|f| *f != Family::Gpu).collect();
        let p = plan(&running, &leases, &none(), 1, false);
        assert!(p.has(Kind::ProcsCpu) && !p.has(Kind::ProcsGpu));
        let topbar = [lease(Family::Power, Client::Topbar, &[Need::EnergyApps])];
        assert!(plan(&all(), &topbar, &none(), 1, false).is_empty());
    }

    #[test]
    fn sampling_is_reported_per_family() {
        let leases = [
            lease(Family::Cpu, Client::Panel, &[Need::Usage]),
            lease(Family::Memory, Client::Topbar, &[Need::Usage]),
        ];
        let p = plan(&all(), &leases, &none(), 5, false);
        assert_eq!(p.sampling_of(Family::Cpu), Sampling::Foreground);
        assert_eq!(p.sampling_of(Family::Memory), Sampling::Background);
        assert_eq!(p.sampling_of(Family::Gpu), Sampling::Idle);
        assert_eq!(p.strides[&Kind::Memory], 1);
        assert_eq!(p.strides[&Kind::Cpu], 1);
    }

    #[test]
    fn process_memory_reads_every_eight_seconds() {
        let leases = [lease(Family::Memory, Client::Panel, &[Need::Usage, Need::Apps])];
        assert_eq!(plan(&all(), &leases, &none(), 2, false).strides[&Kind::ProcsMem], 4);
        assert_eq!(plan(&all(), &leases, &none(), 5, false).strides[&Kind::ProcsMem], 2);
    }

    #[test]
    fn due_tracker_uses_ticks_and_age() {
        let leases = [lease(Family::Usb, Client::Topbar, &[Need::Devices])];
        let p = plan(&all(), &leases, &none(), 2, false); // usb stride 5
        let mut d = DueTracker::default();
        let t = |s: u64| Duration::from_secs(s);
        assert_eq!(d.due(&p, t(0)), vec![Kind::Usb]); // never read
        d.mark(Kind::Usb, 5, t(0));
        d.advance(1);
        assert!(d.due(&p, t(2)).is_empty());
        d.advance(4);
        assert_eq!(d.due(&p, t(10)), vec![Kind::Usb]);
        d.mark(Kind::Usb, 5, t(10));
        // An immediate re-plan tick (no advance) waits unless the read is old.
        assert!(d.due(&p, t(15)).is_empty());
        assert_eq!(d.due(&p, t(20)), vec![Kind::Usb]);
        assert_eq!(d.last_read(Kind::Usb), Some(t(10)));
        d.forget(Kind::Usb);
        assert_eq!(d.due(&p, t(11)), vec![Kind::Usb]);
    }
}
```

Run: `cargo test -p ubikit-core monitor::plan` → derleme hatası.

- [ ] **Step 2: `plan.rs` uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The demand-driven sampling plan (§4.1): which kinds to read, how often,
//! and when the timer must wake. Rules mirror Vorssaint's plan tests.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use super::{Family, Kind, Lease, Mono, Need, Needs, Sampling};

/// The tick that opens the panel skips GPU kinds; this one-shot reads them.
pub const GPU_DEFER: Duration = Duration::from_millis(900);

pub struct PlanInput<'a> {
    pub running: &'a BTreeSet<Family>,
    pub leases: &'a [Lease],
    /// Needs of the alerts that are switched on, per family (rule 8).
    pub alerts: &'a BTreeMap<Family, Needs>,
    /// Seconds per tick, 1, 2 or 5.
    pub interval: u32,
    /// The `system_power` capability is granted (rule 6).
    pub power_granted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SamplingPlan {
    pub interval: u32,
    /// A panel, detail or settings lease exists (rule 3).
    pub foreground: bool,
    /// Kind → read every `stride` ticks.
    pub strides: BTreeMap<Kind, u32>,
    /// Timer period in ticks (gcd of the strides); 0 = no timer.
    pub wake_ticks: u32,
    pub sampling: BTreeMap<Family, Sampling>,
}

/// Kinds one need reads (§6.5 table).
pub fn kinds_for(f: Family, need: Need, gpu_running: bool, power_granted: bool) -> Vec<Kind> {
    use Family as F;
    use Kind as K;
    match (f, need) {
        (F::Cpu, Need::Usage | Need::Uptime) => vec![K::Cpu],
        (F::Cpu, Need::Temperature) => vec![K::CpuTemp],
        (F::Cpu, Need::Cores) => vec![K::Cores],
        (F::Cpu, Need::Apps) => vec![K::ProcsCpu],
        (F::Gpu, Need::Usage) => vec![K::Gpu],
        (F::Gpu, Need::Temperature) => vec![K::GpuTemp],
        (F::Gpu, Need::Apps) => vec![K::ProcsGpu],
        (F::Memory, Need::Usage) => vec![K::Memory],
        (F::Memory, Need::Apps) => vec![K::ProcsMem],
        (F::Network, Need::Rates) => vec![K::Network],
        (F::Network, Need::Addresses) => vec![K::Addresses],
        (F::Disk, Need::Usage) => vec![K::DiskUsage],
        (F::Disk, Need::Activity) => vec![K::DiskIo],
        (F::Disk, Need::Smart) => vec![K::Smart],
        (F::Power, Need::Battery) => vec![K::Power],
        (F::Power, Need::Power) if power_granted => vec![K::Power, K::SystemPower],
        (F::Power, Need::Power) => vec![K::Power],
        (F::Power, Need::Peripherals) => vec![K::Peripherals],
        (F::Power, Need::EnergyApps) if gpu_running => vec![K::ProcsCpu, K::ProcsGpu],
        (F::Power, Need::EnergyApps) => vec![K::ProcsCpu],
        (F::Usb, Need::Devices) => vec![K::Usb],
        _ => Vec::new(),
    }
}

/// Kinds without a background target: cores, addresses, process tables,
/// SMART (rules 4, 5, 7).
fn foreground_only(k: Kind) -> bool {
    k.targets().1.is_none()
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

fn raise(map: &mut BTreeMap<Family, Sampling>, f: Family, s: Sampling) {
    let slot = map.entry(f).or_insert(Sampling::Idle);
    if s == Sampling::Foreground || *slot == Sampling::Idle {
        *slot = s;
    }
}

impl SamplingPlan {
    pub fn compute(input: &PlanInput<'_>) -> SamplingPlan {
        let interval = input.interval.max(1);
        let live = |f: &Family| input.running.contains(f);
        let foreground = input
            .leases
            .iter()
            .any(|l| l.client.is_foreground() && live(&l.family));
        let gpu_running = input.running.contains(&Family::Gpu);
        let mut targets: BTreeMap<Kind, u32> = BTreeMap::new();
        let mut sampling = BTreeMap::new();
        let mut want = |k: Kind, fg_request: bool, f: Family, sampling: &mut BTreeMap<Family, Sampling>| {
            if foreground_only(k) && !fg_request {
                return;
            }
            let (fg, bg) = k.targets();
            let secs = if foreground {
                fg
            } else {
                match bg {
                    Some(bg) => bg,
                    None => return,
                }
            };
            targets
                .entry(k)
                .and_modify(|t| *t = (*t).min(secs))
                .or_insert(secs);
            raise(sampling, f, if fg_request { Sampling::Foreground } else { Sampling::Background });
        };
        for lease in input.leases.iter().filter(|l| live(&l.family)) {
            for need in &lease.needs {
                for k in kinds_for(lease.family, *need, gpu_running, input.power_granted) {
                    want(k, lease.client.is_foreground(), lease.family, &mut sampling);
                }
            }
        }
        for (family, needs) in input.alerts.iter().filter(|(f, _)| live(f)) {
            for need in needs {
                for k in kinds_for(*family, *need, gpu_running, input.power_granted) {
                    want(k, false, *family, &mut sampling);
                }
            }
        }
        let strides: BTreeMap<Kind, u32> = targets
            .into_iter()
            .map(|(k, secs)| (k, secs.div_ceil(interval).max(1)))
            .collect();
        let wake_ticks = strides.values().fold(0, |acc, s| gcd(acc, *s));
        SamplingPlan { interval, foreground, strides, wake_ticks, sampling }
    }

    pub fn is_empty(&self) -> bool {
        self.strides.is_empty()
    }

    pub fn period(&self) -> Option<Duration> {
        (self.wake_ticks > 0)
            .then(|| Duration::from_secs(u64::from(self.wake_ticks * self.interval)))
    }

    pub fn sampling_of(&self, f: Family) -> Sampling {
        self.sampling.get(&f).copied().unwrap_or_default()
    }

    pub fn has(&self, k: Kind) -> bool {
        self.strides.contains_key(&k)
    }
}

/// Which planned kinds are due: never read, the tick counter reached the
/// kind's next tick, or the last read is at least one stride old (so an
/// immediate re-plan tick does not wait for the counter).
#[derive(Clone, Debug, Default)]
pub struct DueTracker {
    tick: u64,
    next: BTreeMap<Kind, u64>,
    last: BTreeMap<Kind, Mono>,
}

impl DueTracker {
    pub fn advance(&mut self, ticks: u32) {
        self.tick += u64::from(ticks);
    }

    pub fn due(&self, plan: &SamplingPlan, now: Mono) -> Vec<Kind> {
        plan.strides
            .iter()
            .filter(|(k, stride)| match self.last.get(k) {
                None => true,
                Some(at) => {
                    let age = now.saturating_sub(*at);
                    self.tick >= self.next.get(k).copied().unwrap_or(0)
                        || age >= Duration::from_secs(u64::from(**stride * plan.interval))
                }
            })
            .map(|(k, _)| *k)
            .collect()
    }

    pub fn mark(&mut self, k: Kind, stride: u32, now: Mono) {
        self.next.insert(k, self.tick + u64::from(stride));
        self.last.insert(k, now);
    }

    pub fn forget(&mut self, k: Kind) {
        self.next.remove(&k);
        self.last.remove(&k);
    }

    pub fn last_read(&self, k: Kind) -> Option<Mono> {
        self.last.get(&k).copied()
    }
}
```

Not: `want` closure'ı `sampling`'i argüman olarak alır, çünkü `targets`'ı ödünç alırken ikinci bir değiştirilebilir ödünç gerekir. Borrow denetleyicisi yine şikâyet ederse `want`'ı serbest bir `fn want(targets: &mut …, sampling: &mut …, foreground: bool, k, fg_request, f)` yap.

Run: `cargo test -p ubikit-core monitor::plan` → 12 test PASS.

- [ ] **Step 3: `smooth.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Carry-over and smoothing of what the UI sees (§4.2, R§1.3).

use std::time::Duration;

use super::Mono;

pub const CPU_CARRY_MISSES: u32 = 3;
pub const MEMORY_CARRY: (u32, Duration) = (4, Duration::from_secs(12));
const TEMPERATURE_MISSES: u32 = 4;

/// Keeps the last good value through a few failed reads.
#[derive(Clone, Debug)]
pub struct Carry<T> {
    value: Option<T>,
    read_at: Option<Mono>,
    misses: u32,
    max_misses: u32,
    max_age: Option<Duration>,
}

impl<T: Clone> Carry<T> {
    pub fn new(max_misses: u32, max_age: Option<Duration>) -> Self {
        Carry { value: None, read_at: None, misses: 0, max_misses, max_age }
    }

    pub fn fresh(&mut self, value: T, now: Mono) {
        self.value = Some(value);
        self.read_at = Some(now);
        self.misses = 0;
    }

    /// A failed read: the old value while within the limits, then `None`.
    pub fn miss(&mut self, now: Mono) -> Option<T> {
        self.misses += 1;
        let too_old = match (self.max_age, self.read_at) {
            (Some(max), Some(at)) => now.saturating_sub(at) > max,
            _ => false,
        };
        if self.misses > self.max_misses || too_old {
            self.clear();
        }
        self.value.clone()
    }

    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    /// When the carried value was really read (never the carry time).
    pub fn read_at(&self) -> Option<Mono> {
        self.read_at
    }

    pub fn clear(&mut self) {
        self.value = None;
        self.read_at = None;
        self.misses = 0;
    }
}

/// GPU usage: clamped to 0..1; rising at most +0.20 per sample, falling as
/// `prev × 0.35 + raw × 0.65`; the first sample is raw; 3 misses carried.
#[derive(Clone, Debug)]
pub struct GpuSmoother {
    carry: Carry<f64>,
}

impl Default for GpuSmoother {
    fn default() -> Self {
        GpuSmoother { carry: Carry::new(3, None) }
    }
}

impl GpuSmoother {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, raw: Option<f64>, now: Mono) -> Option<f64> {
        let Some(raw) = raw.filter(|r| r.is_finite()) else {
            return self.carry.miss(now);
        };
        let raw = raw.clamp(0.0, 1.0);
        let shown = match self.carry.value().copied() {
            None => raw,
            Some(prev) if raw > prev => raw.min(prev + 0.20),
            Some(prev) => prev * 0.35 + raw * 0.65,
        };
        self.carry.fresh(shown, now);
        Some(shown)
    }
}

/// Valid: above 1 and below 125 °C; CPU and GPU chips also at least 10 °C.
pub fn valid_temperature(c: f64, chip: bool) -> bool {
    c.is_finite() && c > 1.0 && c < 125.0 && (!chip || c >= 10.0)
}

/// Reuses the last valid reading for ≤ 4 misses and ≤ max(12 s, 2.2 ×
/// stride). The returned time is the real read time, so a carried value can
/// never age into a sustained alert.
#[derive(Clone, Debug)]
pub struct TemperatureCache {
    chip: bool,
    value: Option<(f64, Mono)>,
    misses: u32,
}

impl TemperatureCache {
    pub fn new(chip: bool) -> Self {
        TemperatureCache { chip, value: None, misses: 0 }
    }

    pub fn update(&mut self, raw: Option<f64>, now: Mono, stride_secs: u32) -> Option<(f64, Mono)> {
        if let Some(c) = raw.filter(|c| valid_temperature(*c, self.chip)) {
            self.value = Some((c, now));
            self.misses = 0;
            return self.value;
        }
        self.misses += 1;
        let max_age = Duration::from_secs(12).max(Duration::from_secs_f64(2.2 * f64::from(stride_secs)));
        match self.value {
            Some((_, at)) if self.misses <= TEMPERATURE_MISSES && now.saturating_sub(at) <= max_age => {
                self.value
            }
            _ => {
                self.value = None;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: f64) -> Mono {
        Duration::from_secs_f64(s)
    }

    #[test]
    fn carry_holds_three_misses_then_drops() {
        let mut c = Carry::new(CPU_CARRY_MISSES, None);
        c.fresh(0.5, t(0.0));
        assert_eq!(c.miss(t(1.0)), Some(0.5));
        assert_eq!(c.miss(t(2.0)), Some(0.5));
        assert_eq!(c.miss(t(3.0)), Some(0.5));
        assert_eq!(c.miss(t(4.0)), None);
        assert_eq!(c.read_at(), None);
    }

    #[test]
    fn memory_carry_also_stops_after_twelve_seconds() {
        let mut c = Carry::new(MEMORY_CARRY.0, Some(MEMORY_CARRY.1));
        c.fresh(1u64, t(0.0));
        assert_eq!(c.miss(t(12.0)), Some(1));
        assert_eq!(c.miss(t(12.5)), None);
    }

    #[test]
    fn gpu_smoothing_formula() {
        let mut g = GpuSmoother::new();
        assert_eq!(g.push(Some(0.5), t(0.0)), Some(0.5)); // first is raw
        assert_eq!(g.push(Some(1.0), t(1.0)), Some(0.7)); // +0.20 cap
        let falling = g.push(Some(0.1), t(2.0)).unwrap();
        assert!((falling - (0.7 * 0.35 + 0.1 * 0.65)).abs() < 1e-9);
        assert_eq!(g.push(Some(3.0), t(3.0)).map(|v| v <= 1.0), Some(true));
        let held = g.push(None, t(4.0));
        assert!(held.is_some());
        g.push(None, t(5.0));
        g.push(None, t(6.0));
        assert_eq!(g.push(None, t(7.0)), None);
    }

    #[test]
    fn temperature_validity() {
        assert!(valid_temperature(67.0, true));
        assert!(!valid_temperature(9.0, true));
        assert!(valid_temperature(9.0, false));
        assert!(!valid_temperature(125.0, false));
        assert!(!valid_temperature(1.0, false));
        assert!(!valid_temperature(f64::NAN, false));
    }

    #[test]
    fn temperature_cache_keeps_the_real_read_time() {
        let mut c = TemperatureCache::new(true);
        assert_eq!(c.update(Some(70.0), t(0.0), 1), Some((70.0, t(0.0))));
        assert_eq!(c.update(None, t(1.0), 1), Some((70.0, t(0.0))));
        assert_eq!(c.update(Some(500.0), t(2.0), 1), Some((70.0, t(0.0))));
        // 12 s minimum window even with a 1 s stride.
        assert_eq!(c.update(None, t(12.5), 1), None);
        // A 15 s background stride allows 33 s.
        let mut bg = TemperatureCache::new(true);
        bg.update(Some(60.0), t(0.0), 15);
        assert_eq!(bg.update(None, t(30.0), 15), Some((60.0, t(0.0))));
        bg.update(None, t(31.0), 15);
        bg.update(None, t(32.0), 15);
        bg.update(None, t(32.5), 15);
        assert_eq!(bg.update(None, t(32.9), 15), None); // fifth miss
    }
}
```

Run: `cargo test -p ubikit-core monitor::smooth` → PASS.

- [ ] **Step 4: `history.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! 120-sample graph history (§4.3). Only fresh samples are pushed; each
//! family counts pushes in `seq` and remembers the values of the last push
//! (`point`) so clients can append without fetching the whole history.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{Map, Value};

use super::{round1, round3, Family};

pub const HISTORY_LEN: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Series {
    Cpu,
    Gpu,
    Memory,
    MemoryApp,
    NetDown,
    NetUp,
    DiskRead,
    DiskWrite,
    Power,
    Battery,
}

impl Series {
    pub const ALL: [Series; 10] = [
        Series::Cpu,
        Series::Gpu,
        Series::Memory,
        Series::MemoryApp,
        Series::NetDown,
        Series::NetUp,
        Series::DiskRead,
        Series::DiskWrite,
        Series::Power,
        Series::Battery,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Series::Cpu => "cpu",
            Series::Gpu => "gpu",
            Series::Memory => "memory",
            Series::MemoryApp => "memory_app",
            Series::NetDown => "net_down",
            Series::NetUp => "net_up",
            Series::DiskRead => "disk_read",
            Series::DiskWrite => "disk_write",
            Series::Power => "power",
            Series::Battery => "battery",
        }
    }

    pub fn family(self) -> Family {
        match self {
            Series::Cpu => Family::Cpu,
            Series::Gpu => Family::Gpu,
            Series::Memory | Series::MemoryApp => Family::Memory,
            Series::NetDown | Series::NetUp => Family::Network,
            Series::DiskRead | Series::DiskWrite => Family::Disk,
            Series::Power | Series::Battery => Family::Power,
        }
    }

    /// §7 rounding: fractions 3 decimals, watts 1, byte rates whole.
    pub fn round(self, v: f64) -> f64 {
        match self {
            Series::Cpu | Series::Gpu | Series::Memory | Series::MemoryApp | Series::Battery => {
                round3(v.clamp(0.0, 1.0))
            }
            Series::Power => round1(v.max(0.0)),
            _ => v.max(0.0).round(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Ring {
    values: VecDeque<f64>,
}

impl Ring {
    pub fn push(&mut self, v: f64) {
        if self.values.len() == HISTORY_LEN {
            self.values.pop_front();
        }
        self.values.push_back(v);
    }

    /// Oldest first.
    pub fn values(&self) -> Vec<f64> {
        self.values.iter().copied().collect()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct HistorySet {
    rings: BTreeMap<Series, Ring>,
    seq: BTreeMap<Family, u64>,
    point: BTreeMap<Family, BTreeMap<Series, f64>>,
}

impl HistorySet {
    /// Pushes fresh samples; non-finite values are skipped. Every family that
    /// received one gets `seq + 1` and a new `point`.
    pub fn push(&mut self, samples: &[(Series, f64)]) {
        let mut points: BTreeMap<Family, BTreeMap<Series, f64>> = BTreeMap::new();
        for (series, v) in samples.iter().filter(|(_, v)| v.is_finite()) {
            let v = series.round(*v);
            self.rings.entry(*series).or_default().push(v);
            points.entry(series.family()).or_default().insert(*series, v);
        }
        for (family, point) in points {
            *self.seq.entry(family).or_insert(0) += 1;
            self.point.insert(family, point);
        }
    }

    pub fn seq(&self, f: Family) -> u64 {
        self.seq.get(&f).copied().unwrap_or(0)
    }

    pub fn len(&self, s: Series) -> usize {
        self.rings.get(&s).map_or(0, Ring::len)
    }

    /// `{"cpu": 0.231}`: the values pushed at the current `seq`.
    pub fn point_json(&self, f: Family) -> Value {
        let map: Map<String, Value> = self
            .point
            .get(&f)
            .into_iter()
            .flatten()
            .map(|(s, v)| (s.as_str().to_string(), Value::from(*v)))
            .collect();
        Value::Object(map)
    }

    /// `{"cpu": [..]}`, oldest first, every series of the family.
    pub fn series_json(&self, f: Family) -> Value {
        let map: Map<String, Value> = Series::ALL
            .into_iter()
            .filter(|s| s.family() == f)
            .map(|s| {
                let values = self.rings.get(&s).map(Ring::values).unwrap_or_default();
                let values: Vec<Value> = values.into_iter().map(Value::from).collect();
                (s.as_str().to_string(), Value::Array(values))
            })
            .collect();
        Value::Object(map)
    }

    /// The feature stopped: its rings and point go; `seq` keeps counting so
    /// clients notice the gap and refetch.
    pub fn clear(&mut self, f: Family) {
        self.rings.retain(|s, _| s.family() != f);
        self.point.remove(&f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ring_keeps_the_newest_120() {
        let mut r = Ring::default();
        for i in 0..130 {
            r.push(f64::from(i));
        }
        let v = r.values();
        assert_eq!(v.len(), 120);
        assert_eq!(v[0], 10.0);
        assert_eq!(v[119], 129.0);
    }

    #[test]
    fn seq_and_point_follow_pushes_per_family() {
        let mut h = HistorySet::default();
        h.push(&[(Series::Cpu, 0.23149), (Series::NetDown, 1234.6)]);
        assert_eq!(h.seq(Family::Cpu), 1);
        assert_eq!(h.seq(Family::Network), 1);
        assert_eq!(h.seq(Family::Gpu), 0);
        assert_eq!(h.point_json(Family::Cpu), json!({"cpu": 0.231}));
        assert_eq!(h.point_json(Family::Network), json!({"net_down": 1235.0}));
        h.push(&[(Series::Memory, 0.5), (Series::MemoryApp, 0.25)]);
        assert_eq!(h.seq(Family::Cpu), 1);
        assert_eq!(h.point_json(Family::Memory), json!({"memory": 0.5, "memory_app": 0.25}));
        h.push(&[(Series::Cpu, f64::NAN)]);
        assert_eq!(h.seq(Family::Cpu), 1);
    }

    #[test]
    fn series_json_lists_every_series_of_the_family() {
        let mut h = HistorySet::default();
        h.push(&[(Series::DiskRead, 10.0)]);
        h.push(&[(Series::DiskRead, 20.0), (Series::DiskWrite, 5.0)]);
        assert_eq!(
            h.series_json(Family::Disk),
            json!({"disk_read": [10.0, 20.0], "disk_write": [5.0]})
        );
        h.clear(Family::Disk);
        assert_eq!(h.series_json(Family::Disk), json!({"disk_read": [], "disk_write": []}));
        assert_eq!(h.seq(Family::Disk), 2);
        assert_eq!(h.point_json(Family::Disk), json!({}));
    }
}
```

Run: `cargo test -p ubikit-core monitor::history` → PASS.

- [ ] **Step 5: `alerts.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Alert rules (§3.11, §4.15, R§5): a 12-second sustained gate over distinct
//! fresh readings, per-kind repeat limits, and the disk/battery conditions.

use std::collections::BTreeMap;
use std::time::Duration;

use super::Mono;

pub const SUSTAIN: Duration = Duration::from_secs(12);
pub const LOW_DISK_MIN_TOTAL: u64 = 10_000_000_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SustainedGate {
    held_since: Option<Mono>,
    last_read_at: Option<Mono>,
}

impl SustainedGate {
    /// Below the threshold, a missing reading or a missing time resets the
    /// window; the same `read_at` again (a carried value) is ignored.
    pub fn should_alert(&mut self, reading: Option<f64>, threshold: f64, read_at: Option<Mono>) -> bool {
        let (Some(v), Some(at)) = (reading, read_at) else {
            self.reset();
            return false;
        };
        if v.is_nan() || v < threshold {
            self.reset();
            return false;
        }
        if self.last_read_at == Some(at) {
            return false;
        }
        self.last_read_at = Some(at);
        let since = *self.held_since.get_or_insert(at);
        at.saturating_sub(since) >= SUSTAIN
    }

    pub fn reset(&mut self) {
        self.held_since = None;
        self.last_read_at = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlertKind {
    Cpu,
    CpuTemperature,
    Memory,
    Disk,
    Battery,
    BatteryTemperature,
}

impl AlertKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AlertKind::Cpu => "cpu",
            AlertKind::CpuTemperature => "cpu_temperature",
            AlertKind::Memory => "memory",
            AlertKind::Disk => "disk",
            AlertKind::Battery => "battery",
            AlertKind::BatteryTemperature => "battery_temperature",
        }
    }
}

/// Per-kind repeat limit. In memory only; recorded when a send is *tried*
/// (D28), so a failing notification service cannot loop.
#[derive(Clone, Debug, Default)]
pub struct Cooldown {
    last: BTreeMap<AlertKind, Mono>,
}

impl Cooldown {
    pub fn try_fire(&mut self, kind: AlertKind, now: Mono, minutes: u32) -> bool {
        let window = Duration::from_secs(u64::from(minutes) * 60);
        if let Some(at) = self.last.get(&kind) {
            if now.saturating_sub(*at) < window {
                return false;
            }
        }
        self.last.insert(kind, now);
        true
    }
}

/// The first volume of at least 10 GB, in display order, decides; returns
/// its name when its free share is below `threshold` percent.
pub fn low_disk(volumes: &[(String, u64, u64)], threshold: u32) -> Option<&str> {
    let (name, total, available) = volumes.iter().find(|(_, total, _)| *total >= LOW_DISK_MIN_TOTAL)?;
    let free = *available as f64 / *total as f64 * 100.0;
    (free < f64::from(threshold)).then_some(name.as_str())
}

/// Has a battery, is not charging and is at or below the threshold.
pub fn low_battery(present: bool, charging: bool, charge: Option<f64>, threshold: u32) -> bool {
    present
        && !charging
        && charge.is_some_and(|c| c.is_finite() && (c * 100.0).round() <= f64::from(threshold))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: u64) -> Option<Mono> {
        Some(Duration::from_secs(s))
    }

    #[test]
    fn sustained_gate_matches_vorssaint() {
        let mut g = SustainedGate::default();
        assert!(!g.should_alert(Some(99.0), 90.0, t(100)));
        assert!(!g.should_alert(Some(99.0), 90.0, t(108)));
        assert!(g.should_alert(Some(99.0), 90.0, t(112)));
    }

    #[test]
    fn the_same_reading_never_alerts() {
        let mut g = SustainedGate::default();
        for _ in 0..60 {
            assert!(!g.should_alert(Some(99.0), 90.0, t(100)));
        }
    }

    #[test]
    fn cooling_resets_the_window() {
        let mut g = SustainedGate::default();
        g.should_alert(Some(99.0), 90.0, t(100));
        g.should_alert(Some(80.0), 90.0, t(108));
        assert!(!g.should_alert(Some(99.0), 90.0, t(112)));
        assert!(!g.should_alert(Some(99.0), 90.0, t(120)));
        assert!(g.should_alert(Some(99.0), 90.0, t(124)));
    }

    #[test]
    fn missing_reading_or_time_never_alerts() {
        let mut g = SustainedGate::default();
        g.should_alert(Some(99.0), 90.0, t(100));
        assert!(!g.should_alert(None, 90.0, t(120)));
        assert!(!g.should_alert(Some(99.0), 90.0, None));
        assert!(!g.should_alert(Some(f64::NAN), 90.0, t(130)));
    }

    #[test]
    fn cooldown_is_per_kind() {
        let mut c = Cooldown::default();
        let s = |x: u64| Duration::from_secs(x);
        assert!(c.try_fire(AlertKind::Cpu, s(0), 2));
        assert!(!c.try_fire(AlertKind::Cpu, s(60), 2));
        assert!(c.try_fire(AlertKind::Disk, s(60), 2));
        assert!(c.try_fire(AlertKind::Cpu, s(120), 2));
    }

    #[test]
    fn low_disk_checks_the_first_large_volume() {
        let vols = vec![
            ("Small".to_string(), 8_000_000_000, 1),
            ("System".to_string(), 250_000_000_000, 20_000_000_000),
            ("Data".to_string(), 1_000_000_000_000, 1),
        ];
        assert_eq!(low_disk(&vols, 10), Some("System")); // 8 % free
        assert_eq!(low_disk(&vols, 5), None); // only the first large one counts
    }

    #[test]
    fn low_battery_needs_a_discharging_battery() {
        assert!(low_battery(true, false, Some(0.15), 15));
        assert!(!low_battery(true, true, Some(0.05), 15));
        assert!(!low_battery(false, false, Some(0.05), 15));
        assert!(!low_battery(true, false, Some(0.16), 15));
        assert!(!low_battery(true, false, None, 15));
    }
}
```

Run: `cargo test -p ubikit-core monitor::alerts` → PASS.

- [ ] **Step 6: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikit-core --all-targets -- -D warnings
cargo test -p ubikit-core monitor::
git add crates/ubikit-core/src/monitor/plan.rs crates/ubikit-core/src/monitor/smooth.rs \
  crates/ubikit-core/src/monitor/history.rs crates/ubikit-core/src/monitor/alerts.rs
git commit -m "feat(monitor): add the sampling plan, carry-over, history and alert gate

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 4: Çözümleyiciler I — CPU, sıcaklık, GPU, bellek, USB

Spec §4.5, §4.6, §4.7, §4.8, §4.13. Girdiler bu makineden alınmış metin örnekleridir (Doğrulama notları). **Paralel grup A.**

**Files:**
- Modify: `crates/ubikit-core/src/monitor/cpu.rs`, `monitor/thermal.rs`, `monitor/gpu.rs`, `monitor/memory.rs`, `monitor/usb.rs`

**Interfaces:**
- Consumes: `monitor::Mono` (Görev 1).
- Produces (`monitor::cpu`): `type Ticks = [u64; 8]` (user, nice, system, idle, iowait, irq, softirq, steal); `CpuTimes { total: Ticks, cores: Vec<Ticks> }`; `parse_proc_stat(&str) -> Option<CpuTimes>`; `busy(&Ticks) -> u64`; `usage(&Ticks, &Ticks) -> Option<f64>`; `core_usage(&[Ticks], &[Ticks]) -> Vec<Option<f64>>`; `CPU_MAX_GAP = 12.5 s`; `CpuMeter::update(&mut self, Ticks, Mono) -> Option<f64>`, `reset()`; `CoreMeter::update(&mut self, Vec<Ticks>, Mono) -> Option<Vec<Option<f64>>>`, `reset()`; `GroupKind {Cpu, Performance, Efficiency}` (serde snake); `CoreGroup { kind, count, cores: Vec<usize>, weight: f32 }`; `parse_cpu_list(&str) -> Option<Vec<usize>>`; `topology_groups(ncores, core_list: Option<&str>, atom_list: Option<&str>) -> Vec<CoreGroup>`; `parse_uptime(&str) -> Option<f64>`.
- Produces (`monitor::thermal`): `TempInput { label: Option<String>, celsius: f64 }`; `HwmonReading { name, device: Option<String> /*PCI adresi*/, temps: Vec<TempInput>, asleep: bool }`; `GPU_HWMON`; `is_not_cpu(name) -> bool`; `cpu_temperature(&[HwmonReading], zones: &[(String, f64)]) -> Option<f64>`; `gpu_temperature(&HwmonReading) -> Option<f64>`.
- Produces (`monitor::gpu`): `GpuInfo { pci, card, driver, name: Option<String>, boot_vga, asleep, amd_busy: Option<f64> }`; `UsageSource {Amdgpu, NvidiaSmi, Fdinfo}` (serde snake, `as_str`); `FDINFO_DRIVERS`; `usage_source(driver, nvidia_available) -> Option<UsageSource>`; `DrmClientSample { pid, pdev, client_id, engines: BTreeMap<String,u64>, capacity: BTreeMap<String,u32> }`; `parse_fdinfo(pid, &str) -> Option<DrmClientSample>`; `FdinfoUsage { per_gpu: BTreeMap<String,f64>, per_pid: BTreeMap<u32,f64> /*%*/ }`; `FdinfoMeter::update(&mut self, &[DrmClientSample], Mono, max_gap: Duration) -> Option<FdinfoUsage>`; `NvidiaReading { pci, usage: Option<f64>, temperature: Option<f64> }`; `parse_nvidia_csv(&str) -> Option<NvidiaReading>`; `normalize_pci(&str) -> String`; `primary_gpu(&[GpuInfo], impl Fn(&GpuInfo) -> bool) -> Option<usize>`; `display_name(&GpuInfo) -> String`; `GpuView { id, name, driver, primary, usage, usage_source, temperature, asleep }` (Serialize).
- Produces (`monitor::memory`): `MemInfo {total, available: Option<u64>, free, anon, cached, buffers, sreclaimable, shmem, swap_total, swap_free, zswap: Option<u64>}` (bayt) + `effective_available()`; `parse_meminfo(&str) -> Option<MemInfo>`; `MemoryView {total, used, app, cached, compressed: Option<u64>, swap_used: Option<u64>, swap_total: Option<u64>}`; `memory_view(&MemInfo, zram: Option<u64>, zswap_enabled: bool) -> MemoryView`; `Psi {some_avg10, full_avg10: Option<f64>}`; `parse_psi(&str) -> Option<Psi>`; `Pressure {Normal, Caution, Critical}` (serde snake, `as_str`); `pressure_level(Option<&Psi>, Option<&MemInfo>) -> Option<Pressure>`.
- Produces (`monitor::usb`): `UsbView { sysname, vendor: u16, product: u16, class: u8, serial: Option<String>, name: Option<String>, manufacturer: Option<String>, removable: Option<String>, connect_type: Option<String>, busnum: u32, devpath: String }`; `UsbDevice { id, name, vendor: Option<String> }` (Serialize); `connected_devices(&[UsbView]) -> Vec<UsbDevice>`.
- Bütün girdi yapıları `Clone, Debug, Default, PartialEq, Serialize, Deserialize` + `#[serde(default)]` taşır (Görev 7'nin sahte kaynağı bunları JSON'dan okur).

- [ ] **Step 1: `cpu.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! CPU usage from /proc/stat, core topology and uptime (§4.5). Busy is
//! user+nice+system+irq+softirq+steal; iowait counts as idle (D13).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

/// user, nice, system, idle, iowait, irq, softirq, steal.
pub type Ticks = [u64; 8];

pub const CPU_MAX_GAP: Duration = Duration::from_millis(12_500);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuTimes {
    pub total: Ticks,
    pub cores: Vec<Ticks>,
}

/// `cpu` and `cpuN` lines; missing trailing fields (old kernels) read as 0.
pub fn parse_proc_stat(text: &str) -> Option<CpuTimes> {
    let mut total = None;
    let mut cores = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(name) = fields.next() else { continue };
        let Some(index) = name.strip_prefix("cpu") else { continue };
        let mut t = [0u64; 8];
        for slot in t.iter_mut() {
            *slot = match fields.next() {
                Some(v) => v.parse().ok()?,
                None => 0,
            };
        }
        if index.is_empty() {
            total = Some(t);
        } else if index.parse::<usize>().is_ok() {
            cores.push(t);
        }
    }
    Some(CpuTimes { total: total?, cores })
}

pub fn busy(t: &Ticks) -> u64 {
    t[0] + t[1] + t[2] + t[5] + t[6] + t[7]
}

fn idle(t: &Ticks) -> u64 {
    t[3] + t[4]
}

/// Counter difference that survives a 32-bit wrap.
fn delta(prev: u64, cur: u64) -> u64 {
    if cur >= prev {
        cur - prev
    } else {
        u64::from((cur as u32).wrapping_sub(prev as u32))
    }
}

/// Busy share between two samples; `None` when nothing was counted.
pub fn usage(prev: &Ticks, cur: &Ticks) -> Option<f64> {
    let b = delta(busy(prev), busy(cur));
    let total = b + delta(idle(prev), idle(cur));
    (total > 0).then(|| (b as f64 / total as f64).clamp(0.0, 1.0))
}

/// Per core; a core whose counters did not move is `None`, not 0.
pub fn core_usage(prev: &[Ticks], cur: &[Ticks]) -> Vec<Option<f64>> {
    cur.iter()
        .enumerate()
        .map(|(i, c)| prev.get(i).and_then(|p| usage(p, c)))
        .collect()
}

/// The first sample is only a baseline; more than 12.5 s since the last
/// one (sleep, or CPU not needed) gives no value and a new baseline.
#[derive(Clone, Debug, Default)]
pub struct CpuMeter {
    prev: Option<(Ticks, Mono)>,
}

impl CpuMeter {
    pub fn update(&mut self, cur: Ticks, now: Mono) -> Option<f64> {
        let out = match self.prev {
            Some((p, at)) if now.saturating_sub(at) <= CPU_MAX_GAP => usage(&p, &cur),
            _ => None,
        };
        self.prev = Some((cur, now));
        out
    }

    pub fn reset(&mut self) {
        self.prev = None;
    }
}

#[derive(Clone, Debug, Default)]
pub struct CoreMeter {
    prev: Option<(Vec<Ticks>, Mono)>,
}

impl CoreMeter {
    pub fn update(&mut self, cur: Vec<Ticks>, now: Mono) -> Option<Vec<Option<f64>>> {
        let out = match &self.prev {
            Some((p, at)) if now.saturating_sub(*at) <= CPU_MAX_GAP && p.len() == cur.len() => {
                Some(core_usage(p, &cur))
            }
            _ => None,
        };
        self.prev = Some((cur, now));
        out
    }

    pub fn reset(&mut self) {
        self.prev = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    Cpu,
    Performance,
    Efficiency,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CoreGroup {
    pub kind: GroupKind,
    pub count: usize,
    /// Logical CPU indexes, ascending.
    pub cores: Vec<usize>,
    /// Width weight of the group's bars (1.25 performance, 1.0 otherwise).
    pub weight: f32,
}

/// `0-7,16` → [0..=7, 16]; `None` when malformed.
pub fn parse_cpu_list(s: &str) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for part in s.trim().split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
                if a > b {
                    return None;
                }
                out.extend(a..=b);
            }
            None => out.push(part.parse().ok()?),
        }
    }
    out.sort_unstable();
    out.dedup();
    Some(out)
}

/// Intel hybrid (`/sys/devices/cpu_core/cpus` + `cpu_atom/cpus`) gives
/// Performance and Efficiency groups when the two lists exactly cover the
/// cores in /proc/stat; anything else is one "CPU" group.
pub fn topology_groups(ncores: usize, core_list: Option<&str>, atom_list: Option<&str>) -> Vec<CoreGroup> {
    let single = || {
        vec![CoreGroup {
            kind: GroupKind::Cpu,
            count: ncores,
            cores: (0..ncores).collect(),
            weight: 1.0,
        }]
    };
    let (Some(p), Some(e)) = (core_list.and_then(parse_cpu_list), atom_list.and_then(parse_cpu_list)) else {
        return single();
    };
    let mut all: Vec<usize> = p.iter().chain(e.iter()).copied().collect();
    all.sort_unstable();
    if p.is_empty() || e.is_empty() || all != (0..ncores).collect::<Vec<_>>() {
        return single();
    }
    vec![
        CoreGroup { kind: GroupKind::Performance, count: p.len(), cores: p, weight: 1.25 },
        CoreGroup { kind: GroupKind::Efficiency, count: e.len(), cores: e, weight: 1.0 },
    ]
}

/// First field of /proc/uptime, seconds (includes suspend).
pub fn parse_uptime(text: &str) -> Option<f64> {
    text.split_whitespace().next()?.parse().ok().filter(|v: &f64| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "cpu  1347750 932 409475 4163509 56295 0 5262 0 246124 0\n\
cpu0 112000 80 34000 347000 4700 0 3000 0 20000 0\n\
cpu1 112100 70 34100 346900 4690 0 200 0 20100 0\n\
intr 123 0 0\nctxt 456\n";

    fn t(s: f64) -> Mono {
        Duration::from_secs_f64(s)
    }

    #[test]
    fn parses_the_total_and_core_lines() {
        let c = parse_proc_stat(STAT).unwrap();
        assert_eq!(c.total, [1347750, 932, 409475, 4163509, 56295, 0, 5262, 0]);
        assert_eq!(c.cores.len(), 2);
        assert_eq!(busy(&c.total), 1347750 + 932 + 409475 + 5262);
        assert!(parse_proc_stat("intr 1 2\n").is_none());
        let short = parse_proc_stat("cpu 1 2 3 4\n").unwrap();
        assert_eq!(short.total, [1, 2, 3, 4, 0, 0, 0, 0]);
    }

    #[test]
    fn iowait_counts_as_idle() {
        let a = [100, 0, 0, 100, 0, 0, 0, 0];
        let b = [150, 0, 0, 100, 50, 0, 0, 0];
        assert_eq!(usage(&a, &b), Some(0.5));
        assert_eq!(usage(&a, &a), None);
    }

    #[test]
    fn a_still_core_is_none_and_wraps_are_survived() {
        let prev = vec![[10, 0, 0, 10, 0, 0, 0, 0], [u32::MAX as u64 - 5, 0, 0, 10, 0, 0, 0, 0]];
        let cur = vec![[10, 0, 0, 10, 0, 0, 0, 0], [4, 0, 0, 20, 0, 0, 0, 0]];
        let u = core_usage(&prev, &cur);
        assert_eq!(u[0], None);
        assert_eq!(u[1], Some(10.0 / 20.0));
    }

    #[test]
    fn meter_needs_a_baseline_and_drops_long_gaps() {
        let mut m = CpuMeter::default();
        let a = [100, 0, 0, 100, 0, 0, 0, 0];
        let b = [200, 0, 0, 100, 0, 0, 0, 0];
        let c = [300, 0, 0, 200, 0, 0, 0, 0];
        assert_eq!(m.update(a, t(0.0)), None);
        assert_eq!(m.update(b, t(2.0)), Some(1.0));
        // 60 s later: no value, only a new baseline (SystemMonitorCPUTests).
        assert_eq!(m.update(c, t(62.0)), None);
        assert_eq!(m.update([400, 0, 0, 200, 0, 0, 0, 0], t(64.0)), Some(1.0));
        let mut cores = CoreMeter::default();
        assert_eq!(cores.update(vec![a, a], t(0.0)), None);
        assert_eq!(cores.update(vec![b, a], t(1.0)), Some(vec![Some(1.0), None]));
    }

    #[test]
    fn topology_is_hybrid_only_when_the_lists_match() {
        let g = topology_groups(12, None, None);
        assert_eq!((g.len(), g[0].kind, g[0].count), (1, GroupKind::Cpu, 12));
        let h = topology_groups(20, Some("0-11"), Some("12-19"));
        assert_eq!(h[0].kind, GroupKind::Performance);
        assert_eq!((h[0].count, h[0].weight), (12, 1.25));
        assert_eq!((h[1].kind, h[1].count), (GroupKind::Efficiency, 8));
        // Lists that do not cover /proc/stat fall back to one group.
        assert_eq!(topology_groups(20, Some("0-11"), Some("12-17")).len(), 1);
        assert_eq!(parse_cpu_list("0-3,8"), Some(vec![0, 1, 2, 3, 8]));
        assert_eq!(parse_cpu_list("3-1"), None);
        assert_eq!(parse_uptime("5122.84 41635.13\n"), Some(5122.84));
    }
}
```

Run: `cargo test -p ubikit-core monitor::cpu` → PASS.

- [ ] **Step 2: `thermal.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Picking CPU and GPU temperatures from hwmon (§4.6). The source reads
//! hwmon by name (numbers change between boots) and never opens the files
//! of a runtime-suspended GPU (`asleep`), so reading cannot wake it (D14).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TempInput {
    pub label: Option<String>,
    pub celsius: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HwmonReading {
    /// The hwmon `name` file (`coretemp`, `nouveau`, `acpitz_0` …).
    pub name: String,
    /// PCI address of the hwmon's device, when it is a PCI device.
    pub device: Option<String>,
    pub temps: Vec<TempInput>,
    /// A runtime-suspended GPU: temps were not read.
    pub asleep: bool,
}

pub const GPU_HWMON: &[&str] = &["amdgpu", "nouveau", "i915", "xe", "radeon"];
const NOT_CPU_PREFIXES: &[&str] = &["acpitz", "pch_", "iwlwifi", "nvme", "BAT"];

pub fn is_not_cpu(name: &str) -> bool {
    NOT_CPU_PREFIXES.iter().any(|p| name.starts_with(p))
}

fn labelled<'a>(h: &'a HwmonReading, pred: impl Fn(&str) -> bool + 'a) -> impl Iterator<Item = f64> + 'a {
    h.temps
        .iter()
        .filter(move |t| t.label.as_deref().is_some_and(&pred))
        .map(|t| t.celsius)
}

fn max(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.filter(|v| v.is_finite()).fold(None, |m, v| Some(m.map_or(v, |m: f64| m.max(v))))
}

/// coretemp: hottest `Core N`, else `Package id 0`; k10temp: Tdie, else
/// Tctl; zenpower: Tdie; cpu_thermal (ARM): hottest input; last resort the
/// `x86_pkg_temp` thermal zone. Validity is checked by the caller.
fn named<'a>(hwmons: &'a [HwmonReading], name: &'a str) -> impl Iterator<Item = &'a HwmonReading> + 'a {
    hwmons.iter().filter(move |h| h.name == name && !is_not_cpu(&h.name))
}

pub fn cpu_temperature(hwmons: &[HwmonReading], zones: &[(String, f64)]) -> Option<f64> {
    let by_label = |driver: &'static str, label: &'static str| {
        max(named(hwmons, driver).flat_map(move |h| labelled(h, move |l| l == label)))
    };
    let cores = max(named(hwmons, "coretemp").flat_map(|h| labelled(h, |l| l.starts_with("Core "))));
    cores
        .or_else(|| by_label("coretemp", "Package id 0"))
        .or_else(|| by_label("k10temp", "Tdie"))
        .or_else(|| by_label("k10temp", "Tctl"))
        .or_else(|| by_label("zenpower", "Tdie"))
        .or_else(|| max(named(hwmons, "cpu_thermal").flat_map(|h| h.temps.iter().map(|t| t.celsius))))
        .or_else(|| max(zones.iter().filter(|(ty, _)| ty == "x86_pkg_temp").map(|(_, c)| *c)))
}

/// The hottest input of one GPU hwmon (Vorssaint's largest `Tg*`).
pub fn gpu_temperature(h: &HwmonReading) -> Option<f64> {
    if h.asleep {
        return None;
    }
    max(h.temps.iter().map(|t| t.celsius))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hw(name: &str, temps: &[(Option<&str>, f64)]) -> HwmonReading {
        HwmonReading {
            name: name.into(),
            device: None,
            temps: temps
                .iter()
                .map(|(l, c)| TempInput { label: l.map(str::to_string), celsius: *c })
                .collect(),
            asleep: false,
        }
    }

    fn dell() -> Vec<HwmonReading> {
        vec![
            hw("acpitz_0", &[(None, 25.0)]),
            hw("pch_cannonlake_1", &[(None, 56.0)]),
            hw(
                "coretemp",
                &[
                    (Some("Package id 0"), 92.0),
                    (Some("Core 0"), 88.0),
                    (Some("Core 1"), 91.0),
                    (Some("Core 2"), 85.0),
                    (Some("Core 3"), 86.0),
                    (Some("Core 4"), 87.0),
                    (Some("Core 5"), 84.0),
                ],
            ),
            hw("iwlwifi_1_8", &[(None, 51.0)]),
            hw("nouveau", &[(None, 68.0)]),
        ]
    }

    #[test]
    fn the_hottest_core_wins_on_this_machine() {
        assert_eq!(cpu_temperature(&dell(), &[]), Some(91.0));
    }

    #[test]
    fn package_and_amd_fallbacks() {
        let pkg = [hw("coretemp", &[(Some("Package id 0"), 70.0)])];
        assert_eq!(cpu_temperature(&pkg, &[]), Some(70.0));
        let amd = [hw("k10temp", &[(Some("Tctl"), 70.0), (Some("Tdie"), 60.0)])];
        assert_eq!(cpu_temperature(&amd, &[]), Some(60.0));
        let tctl = [hw("k10temp", &[(Some("Tctl"), 70.0)])];
        assert_eq!(cpu_temperature(&tctl, &[]), Some(70.0));
        let zone = [("x86_pkg_temp".to_string(), 55.0), ("acpitz".into(), 99.0)];
        assert_eq!(cpu_temperature(&[], &zone), Some(55.0));
    }

    #[test]
    fn board_sensors_never_count_as_cpu() {
        let only_board = [hw("acpitz_0", &[(None, 25.0)]), hw("nvme", &[(Some("Composite"), 40.0)])];
        assert_eq!(cpu_temperature(&only_board, &[]), None);
    }

    #[test]
    fn a_sleeping_gpu_has_no_temperature() {
        let mut n = hw("nouveau", &[(None, 68.0), (None, 70.0)]);
        assert_eq!(gpu_temperature(&n), Some(70.0));
        n.asleep = true;
        n.temps.clear();
        assert_eq!(gpu_temperature(&n), None);
    }
}
```

Run: `cargo test -p ubikit-core monitor::thermal` → PASS.

- [ ] **Step 3: `gpu.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU usage sources (§4.7): amdgpu's busy percent, the NVIDIA driver's
//! nvidia-smi stream, or DRM fdinfo engine time of the user's own clients.
//! nouveau reports nothing (fdinfo has no drm-* keys on this machine).

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuInfo {
    /// `0000:00:02.0`.
    pub pci: String,
    /// `card1`.
    pub card: String,
    pub driver: String,
    /// `ID_MODEL_FROM_DATABASE` from udev.
    pub name: Option<String>,
    /// A missing `boot_vga` file reads as false.
    pub boot_vga: bool,
    /// `power/runtime_status` is `suspended`.
    pub asleep: bool,
    /// amdgpu `gpu_busy_percent`, 0–100.
    pub amd_busy: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageSource {
    Amdgpu,
    NvidiaSmi,
    Fdinfo,
}

impl UsageSource {
    pub fn as_str(self) -> &'static str {
        match self {
            UsageSource::Amdgpu => "amdgpu",
            UsageSource::NvidiaSmi => "nvidia_smi",
            UsageSource::Fdinfo => "fdinfo",
        }
    }
}

/// Drivers known to publish `drm-engine-*` in fdinfo.
pub const FDINFO_DRIVERS: &[&str] = &[
    "i915", "xe", "msm", "panfrost", "panthor", "v3d", "etnaviv", "lima", "asahi", "powervr",
];

pub fn usage_source(driver: &str, nvidia_available: bool) -> Option<UsageSource> {
    match driver {
        "amdgpu" => Some(UsageSource::Amdgpu),
        "nvidia" if nvidia_available => Some(UsageSource::NvidiaSmi),
        d if FDINFO_DRIVERS.contains(&d) => Some(UsageSource::Fdinfo),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrmClientSample {
    pub pid: u32,
    pub pdev: String,
    pub client_id: u64,
    /// Engine class → busy nanoseconds.
    pub engines: BTreeMap<String, u64>,
    /// Engine class → capacity (missing = 1).
    pub capacity: BTreeMap<String, u32>,
}

/// One `/proc/<pid>/fdinfo/<fd>` of a DRM fd; `None` without `drm-pdev` and
/// `drm-client-id` (e.g. nouveau).
pub fn parse_fdinfo(pid: u32, text: &str) -> Option<DrmClientSample> {
    let mut s = DrmClientSample { pid, ..Default::default() };
    let (mut pdev, mut client) = (None, None);
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match key.trim() {
            "drm-pdev" => pdev = Some(value.to_string()),
            "drm-client-id" => client = value.parse().ok(),
            k => {
                if let Some(class) = k.strip_prefix("drm-engine-capacity-") {
                    if let Ok(c) = value.parse() {
                        s.capacity.insert(class.to_string(), c);
                    }
                } else if let Some(class) = k.strip_prefix("drm-engine-") {
                    if let Some(ns) = value.strip_suffix(" ns").and_then(|n| n.trim().parse().ok()) {
                        s.engines.insert(class.to_string(), ns);
                    }
                }
            }
        }
    }
    s.pdev = pdev?;
    s.client_id = client?;
    Some(s)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FdinfoUsage {
    /// PCI address → busiest engine class, 0..1.
    pub per_gpu: BTreeMap<String, f64>,
    /// pid → percent of one GPU (busiest class of its clients), summed per pid.
    pub per_pid: BTreeMap<u32, f64>,
}

type ClientKey = (String, u64);

/// Engine time deltas between two scans. Several fds of one client share a
/// `(pdev, client-id)` and count once.
#[derive(Clone, Debug, Default)]
pub struct FdinfoMeter {
    prev: Option<(BTreeMap<ClientKey, DrmClientSample>, Mono)>,
}

impl FdinfoMeter {
    pub fn update(&mut self, samples: &[DrmClientSample], now: Mono, max_gap: Duration) -> Option<FdinfoUsage> {
        let mut cur: BTreeMap<ClientKey, DrmClientSample> = BTreeMap::new();
        for s in samples {
            cur.entry((s.pdev.clone(), s.client_id)).or_insert_with(|| s.clone());
        }
        let prev = self.prev.replace((cur, now));
        let (prev, at) = prev?;
        let dt = now.saturating_sub(at);
        if dt.is_zero() || dt > max_gap {
            return None;
        }
        let dt_ns = dt.as_nanos() as f64;
        let (cur, _) = self.prev.as_ref().expect("just stored");
        let mut class_busy: BTreeMap<(String, String), f64> = BTreeMap::new();
        let mut usage = FdinfoUsage::default();
        for (key, c) in cur {
            usage.per_gpu.entry(c.pdev.clone()).or_insert(0.0);
            let Some(p) = prev.get(key) else { continue };
            let mut client_max: f64 = 0.0;
            for (class, ns) in &c.engines {
                let before = p.engines.get(class).copied().unwrap_or(*ns);
                let cap = f64::from(c.capacity.get(class).copied().unwrap_or(1).max(1));
                let busy = ns.saturating_sub(before) as f64 / (dt_ns * cap);
                *class_busy.entry((c.pdev.clone(), class.clone())).or_insert(0.0) += busy;
                client_max = client_max.max(busy);
            }
            *usage.per_pid.entry(c.pid).or_insert(0.0) += (client_max * 100.0).min(100.0);
        }
        for ((pdev, _), busy) in class_busy {
            let slot = usage.per_gpu.entry(pdev).or_insert(0.0);
            *slot = slot.max(busy.clamp(0.0, 1.0));
        }
        Some(usage)
    }

    pub fn reset(&mut self) {
        self.prev = None;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NvidiaReading {
    pub pci: String,
    /// 0..1.
    pub usage: Option<f64>,
    pub temperature: Option<f64>,
}

/// `00000000:01:00.0` → `0000:01:00.0`, lower case.
pub fn normalize_pci(bus_id: &str) -> String {
    let id = bus_id.trim().to_ascii_lowercase();
    match id.split_once(':') {
        Some((domain, rest)) if domain.len() > 4 => format!("{}:{rest}", &domain[domain.len() - 4..]),
        _ => id,
    }
}

/// One line of `nvidia-smi --query-gpu=pci.bus_id,utilization.gpu,temperature.gpu
/// --format=csv,noheader,nounits`.
pub fn parse_nvidia_csv(line: &str) -> Option<NvidiaReading> {
    let mut f = line.split(',').map(str::trim);
    let pci = normalize_pci(f.next().filter(|s| !s.is_empty())?);
    let usage = f.next().and_then(|v| v.parse::<f64>().ok()).map(|v| (v / 100.0).clamp(0.0, 1.0));
    let temperature = f.next().and_then(|v| v.parse::<f64>().ok());
    Some(NvidiaReading { pci, usage, temperature })
}

/// Primary: the boot VGA device if it has a usage source, else the first
/// GPU that has one (D15).
pub fn primary_gpu(gpus: &[GpuInfo], has_source: impl Fn(&GpuInfo) -> bool) -> Option<usize> {
    gpus.iter()
        .position(|g| g.boot_vga && has_source(g))
        .or_else(|| gpus.iter().position(&has_source))
}

pub fn display_name(g: &GpuInfo) -> String {
    g.name.clone().unwrap_or_else(|| format!("GPU ({})", g.driver))
}

/// One entry of `monitor_gpu.gpus` (§7.2).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GpuView {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub primary: bool,
    pub usage: Option<f64>,
    pub usage_source: Option<UsageSource>,
    pub temperature: Option<f64>,
    pub asleep: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHELL_FD: &str = "pos:\t0\nflags:\t02100002\nmnt_id:\t26\nino:\t1027\n\
drm-driver:\ti915\ndrm-client-id:\t19\ndrm-pdev:\t0000:00:02.0\n\
drm-total-system0:\t404224 KiB\ndrm-shared-system0:\t148 MiB\n\
drm-engine-render:\t52830104170 ns\ndrm-engine-copy:\t0 ns\n\
drm-engine-video:\t0 ns\ndrm-engine-video-enhance:\t0 ns\n";

    fn ms(v: u64) -> Mono {
        Duration::from_millis(v)
    }

    fn client(pid: u32, id: u64, render_ns: u64) -> DrmClientSample {
        DrmClientSample {
            pid,
            pdev: "0000:00:02.0".into(),
            client_id: id,
            engines: BTreeMap::from([("render".into(), render_ns), ("copy".into(), 0)]),
            capacity: BTreeMap::new(),
        }
    }

    #[test]
    fn parses_i915_fdinfo_and_skips_nouveau() {
        let s = parse_fdinfo(2210, SHELL_FD).unwrap();
        assert_eq!((s.pid, s.pdev.as_str(), s.client_id), (2210, "0000:00:02.0", 19));
        assert_eq!(s.engines["render"], 52_830_104_170);
        assert_eq!(s.engines.len(), 4);
        assert!(s.capacity.is_empty());
        assert!(parse_fdinfo(1, "pos:\t0\nflags:\t02\nmnt_id:\t26\nino:\t9\n").is_none());
    }

    #[test]
    fn duplicate_fds_of_one_client_count_once() {
        let mut m = FdinfoMeter::default();
        let gap = Duration::from_secs(30);
        let first = [client(10, 19, 0), client(10, 19, 0), client(11, 20, 0)];
        assert_eq!(m.update(&first, ms(0), gap), None);
        // 250 ms of render in one second, seen through two fds of client 19.
        let second = [client(10, 19, 250_000_000), client(10, 19, 250_000_000), client(11, 20, 100_000_000)];
        let u = m.update(&second, ms(1000), gap).unwrap();
        assert!((u.per_gpu["0000:00:02.0"] - 0.35).abs() < 1e-9);
        assert!((u.per_pid[&10] - 25.0).abs() < 1e-9);
        assert!((u.per_pid[&11] - 10.0).abs() < 1e-9);
    }

    #[test]
    fn capacity_divides_and_gaps_rebase() {
        let mut m = FdinfoMeter::default();
        let gap = Duration::from_secs(30);
        let mut a = client(1, 1, 0);
        a.capacity.insert("render".into(), 2);
        let mut b = client(1, 1, 1_000_000_000);
        b.capacity.insert("render".into(), 2);
        m.update(&[a.clone()], ms(0), gap);
        let u = m.update(&[b.clone()], ms(1000), gap).unwrap();
        assert!((u.per_gpu["0000:00:02.0"] - 0.5).abs() < 1e-9);
        assert_eq!(m.update(&[a], ms(60_000), gap), None);
    }

    #[test]
    fn nvidia_csv_and_pci_ids() {
        let r = parse_nvidia_csv("00000000:01:00.0, 37, 54").unwrap();
        assert_eq!(r.pci, "0000:01:00.0");
        assert_eq!(r.usage, Some(0.37));
        assert_eq!(r.temperature, Some(54.0));
        let na = parse_nvidia_csv("00000000:01:00.0, [N/A], 40").unwrap();
        assert_eq!(na.usage, None);
        assert!(parse_nvidia_csv("").is_none());
    }

    #[test]
    fn sources_and_primary_selection() {
        assert_eq!(usage_source("i915", false), Some(UsageSource::Fdinfo));
        assert_eq!(usage_source("nouveau", true), None);
        assert_eq!(usage_source("nvidia", false), None);
        assert_eq!(usage_source("nvidia", true), Some(UsageSource::NvidiaSmi));
        let gpus = vec![
            GpuInfo { pci: "0000:00:02.0".into(), driver: "i915".into(), boot_vga: true, ..Default::default() },
            GpuInfo { pci: "0000:01:00.0".into(), driver: "nouveau".into(), ..Default::default() },
        ];
        let has = |g: &GpuInfo| usage_source(&g.driver, false).is_some();
        assert_eq!(primary_gpu(&gpus, has), Some(0));
        let reversed: Vec<_> = gpus.iter().rev().cloned().collect();
        assert_eq!(primary_gpu(&reversed, has), Some(1));
        assert_eq!(display_name(&gpus[1]), "GPU (nouveau)");
    }
}
```

Run: `cargo test -p ubikit-core monitor::gpu` → PASS. (Hesap: ikinci testte render sınıfı toplamı 0,25 + 0,10 = 0,35.)

- [ ] **Step 4: `memory.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory figures from /proc/meminfo and pressure from PSI (§4.8, D16, D18).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemInfo {
    pub total: u64,
    pub available: Option<u64>,
    pub free: u64,
    pub anon: u64,
    pub cached: u64,
    pub buffers: u64,
    pub sreclaimable: u64,
    pub shmem: u64,
    pub swap_total: u64,
    pub swap_free: u64,
    pub zswap: Option<u64>,
}

impl MemInfo {
    /// `MemAvailable`, or the old-kernel estimate.
    pub fn effective_available(&self) -> u64 {
        self.available.unwrap_or_else(|| {
            (self.free + self.cached + self.buffers + self.sreclaimable).saturating_sub(self.shmem)
        })
    }
}

/// Values are bytes (`kB` × 1024). `None` without `MemTotal`.
pub fn parse_meminfo(text: &str) -> Option<MemInfo> {
    let mut v: BTreeMap<&str, u64> = BTreeMap::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else { continue };
        let mut parts = rest.split_whitespace();
        let Some(Ok(n)) = parts.next().map(str::parse::<u64>) else { continue };
        let bytes = if parts.next() == Some("kB") { n * 1024 } else { n };
        v.insert(key.trim(), bytes);
    }
    let get = |k: &str| v.get(k).copied().unwrap_or(0);
    Some(MemInfo {
        total: *v.get("MemTotal")?,
        available: v.get("MemAvailable").copied(),
        free: get("MemFree"),
        anon: get("AnonPages"),
        cached: get("Cached"),
        buffers: get("Buffers"),
        sreclaimable: get("SReclaimable"),
        shmem: get("Shmem"),
        swap_total: get("SwapTotal"),
        swap_free: get("SwapFree"),
        zswap: v.get("Zswap").copied(),
    })
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryView {
    pub total: u64,
    /// `MemTotal − MemAvailable` (as `free` and GNOME show it).
    pub used: u64,
    /// `AnonPages`, never above `used`.
    pub app: u64,
    /// `Cached + Buffers + SReclaimable − Shmem`, never negative.
    pub cached: u64,
    /// zram plus enabled zswap; `None` when neither exists.
    pub compressed: Option<u64>,
    /// `None` without swap.
    pub swap_used: Option<u64>,
    pub swap_total: Option<u64>,
}

pub fn memory_view(m: &MemInfo, zram: Option<u64>, zswap_enabled: bool) -> MemoryView {
    let used = m.total.saturating_sub(m.effective_available()).min(m.total);
    let zswap = if zswap_enabled { m.zswap } else { None };
    let compressed = match (zram, zswap) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
    };
    let has_swap = m.swap_total > 0;
    MemoryView {
        total: m.total,
        used,
        app: m.anon.min(used),
        cached: (m.cached + m.buffers + m.sreclaimable).saturating_sub(m.shmem),
        compressed,
        swap_used: has_swap.then(|| m.swap_total.saturating_sub(m.swap_free)),
        swap_total: has_swap.then_some(m.swap_total),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Psi {
    pub some_avg10: f64,
    pub full_avg10: Option<f64>,
}

pub fn parse_psi(text: &str) -> Option<Psi> {
    let avg10 = |prefix: &str| {
        text.lines()
            .find(|l| l.starts_with(prefix))?
            .split_whitespace()
            .find_map(|f| f.strip_prefix("avg10="))?
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
    };
    Some(Psi { some_avg10: avg10("some ")?, full_avg10: avg10("full ") })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pressure {
    Normal,
    Caution,
    Critical,
}

impl Pressure {
    pub fn as_str(self) -> &'static str {
        match self {
            Pressure::Normal => "normal",
            Pressure::Caution => "caution",
            Pressure::Critical => "critical",
        }
    }
}

/// PSI: critical some ≥ 40 or full ≥ 10, caution some ≥ 10 or full ≥ 1.
/// Without PSI: available below 2 % critical, below 5 % caution.
pub fn pressure_level(psi: Option<&Psi>, mem: Option<&MemInfo>) -> Option<Pressure> {
    if let Some(p) = psi {
        let full = p.full_avg10.unwrap_or(0.0);
        return Some(if p.some_avg10 >= 40.0 || full >= 10.0 {
            Pressure::Critical
        } else if p.some_avg10 >= 10.0 || full >= 1.0 {
            Pressure::Caution
        } else {
            Pressure::Normal
        });
    }
    let m = mem.filter(|m| m.total > 0)?;
    let share = m.effective_available() as f64 / m.total as f64;
    Some(if share < 0.02 {
        Pressure::Critical
    } else if share < 0.05 {
        Pressure::Caution
    } else {
        Pressure::Normal
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "MemTotal:       16213997 kB\nMemFree:         1048576 kB\n\
MemAvailable:    7326281 kB\nBuffers:          400000 kB\nCached:          4000000 kB\n\
SwapCached:        10000 kB\nAnonPages:       6017580 kB\nShmem:            600000 kB\n\
SReclaimable:     118306 kB\nSwapTotal:       4194300 kB\nSwapFree:        2411700 kB\n\
Zswap:                 0 kB\nZswapped:              0 kB\nHugePages_Total:       0\n";

    const PSI: &str = "some avg10=0.00 avg60=0.00 avg300=0.02 total=6424463\n\
full avg10=0.00 avg60=0.00 avg300=0.01 total=4817219\n";

    #[test]
    fn meminfo_formulas() {
        let m = parse_meminfo(MEMINFO).unwrap();
        assert_eq!(m.total, 16213997 * 1024);
        let v = memory_view(&m, None, false);
        assert_eq!(v.used, (16213997 - 7326281) * 1024);
        assert_eq!(v.app, 6017580 * 1024);
        assert_eq!(v.cached, (4000000 + 400000 + 118306 - 600000) * 1024);
        assert_eq!(v.compressed, None); // no zram, zswap off
        assert_eq!(v.swap_used, Some((4194300 - 2411700) * 1024));
        assert_eq!(memory_view(&m, Some(5), true).compressed, Some(5));
        assert_eq!(memory_view(&m, None, true).compressed, Some(0));
    }

    #[test]
    fn edge_cases_stay_in_range() {
        let m = MemInfo { total: 100, available: Some(10), anon: 500, shmem: 9999, ..Default::default() };
        let v = memory_view(&m, None, false);
        assert_eq!((v.used, v.app, v.cached), (90, 90, 0));
        assert_eq!(v.swap_used, None);
        let old = MemInfo { total: 100, free: 10, cached: 30, shmem: 5, ..Default::default() };
        assert_eq!(old.effective_available(), 35);
        assert!(parse_meminfo("MemFree: 1 kB\n").is_none());
    }

    #[test]
    fn psi_levels() {
        let p = parse_psi(PSI).unwrap();
        assert_eq!(pressure_level(Some(&p), None), Some(Pressure::Normal));
        let lvl = |some, full| pressure_level(Some(&Psi { some_avg10: some, full_avg10: Some(full) }), None);
        assert_eq!(lvl(10.0, 0.0), Some(Pressure::Caution));
        assert_eq!(lvl(0.0, 1.0), Some(Pressure::Caution));
        assert_eq!(lvl(40.0, 0.0), Some(Pressure::Critical));
        assert_eq!(lvl(0.0, 10.0), Some(Pressure::Critical));
    }

    #[test]
    fn fallback_without_psi() {
        let m = |avail| MemInfo { total: 1000, available: Some(avail), ..Default::default() };
        assert_eq!(pressure_level(None, Some(&m(10))), Some(Pressure::Critical));
        assert_eq!(pressure_level(None, Some(&m(40))), Some(Pressure::Caution));
        assert_eq!(pressure_level(None, Some(&m(500))), Some(Pressure::Normal));
        assert_eq!(pressure_level(None, None), None);
    }
}
```

Run: `cargo test -p ubikit-core monitor::memory` → PASS.

- [ ] **Step 5: `usb.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! External USB peripherals (§3.8, §4.13, D24): no root hubs, hubs (class 9)
//! or billboards (0x11), nothing built in (`removable == fixed` or
//! `port/connect_type == hardwired`), non-zero ids.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsbView {
    /// Directory name under /sys/bus/usb/devices (`1-2`, `usb1`).
    pub sysname: String,
    pub vendor: u16,
    pub product: u16,
    pub class: u8,
    pub serial: Option<String>,
    /// `product` file.
    pub name: Option<String>,
    pub manufacturer: Option<String>,
    pub removable: Option<String>,
    pub connect_type: Option<String>,
    pub busnum: u32,
    pub devpath: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsbDevice {
    pub id: String,
    /// Empty when the device has no product string ("USB Device" in the UI).
    pub name: String,
    pub vendor: Option<String>,
}

fn is_root_hub(sysname: &str) -> bool {
    sysname.strip_prefix("usb").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn counts(d: &UsbView) -> bool {
    !d.sysname.contains(':')
        && !is_root_hub(&d.sysname)
        && d.vendor != 0
        && d.product != 0
        && d.class != 0x09
        && d.class != 0x11
        && d.removable.as_deref() != Some("fixed")
        && d.connect_type.as_deref() != Some("hardwired")
}

fn id_of(d: &UsbView) -> String {
    match d.serial.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(serial) => format!("{:04x}:{:04x}:{serial}", d.vendor, d.product),
        None => format!("{:04x}:{:04x}@{}-{}", d.vendor, d.product, d.busnum, d.devpath),
    }
}

/// Filtered, de-duplicated by id, sorted by name (case-insensitive) then id.
pub fn connected_devices(list: &[UsbView]) -> Vec<UsbDevice> {
    let mut out: Vec<UsbDevice> = Vec::new();
    for d in list.iter().filter(|d| counts(d)) {
        let id = id_of(d);
        if out.iter().any(|o| o.id == id) {
            continue;
        }
        out.push(UsbDevice {
            id,
            name: d.name.clone().unwrap_or_default().trim().to_string(),
            vendor: d.manufacturer.clone().map(|m| m.trim().to_string()).filter(|m| !m.is_empty()),
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(sysname: &str, vid: u16, pid: u16, class: u8, removable: &str, connect: Option<&str>, name: &str) -> UsbView {
        UsbView {
            sysname: sysname.into(),
            vendor: vid,
            product: pid,
            class,
            name: Some(name.into()),
            removable: Some(removable.into()),
            connect_type: connect.map(str::to_string),
            busnum: 1,
            devpath: sysname.trim_start_matches("1-").into(),
            ..Default::default()
        }
    }

    fn this_machine() -> Vec<UsbView> {
        let mut receiver = dev("1-2", 0x046d, 0xc52b, 0, "removable", Some("hotplug"), "USB Receiver");
        receiver.manufacturer = Some("Logitech".into());
        vec![
            dev("usb1", 0x1d6b, 0x0002, 9, "unknown", None, "xHCI Host Controller"),
            dev("usb2", 0x1d6b, 0x0003, 9, "unknown", None, "xHCI Host Controller"),
            receiver,
            dev("1-5", 0x0c45, 0x6718, 0xef, "fixed", Some("hardwired"), "Integrated_Webcam_HD"),
            dev("1-9", 0x27c6, 0x5381, 0xef, "fixed", Some("hardwired"), "Goodix Fingerprint"),
            dev("1-14", 0x8087, 0x0aaa, 0xe0, "fixed", Some("not used"), ""),
            dev("1-2:1.0", 0x046d, 0xc52b, 0, "removable", None, "USB Receiver"),
        ]
    }

    #[test]
    fn only_the_logitech_receiver_counts_here() {
        let out = connected_devices(&this_machine());
        assert_eq!(
            out,
            vec![UsbDevice {
                id: "046d:c52b@1-2".into(),
                name: "USB Receiver".into(),
                vendor: Some("Logitech".into()),
            }]
        );
    }

    #[test]
    fn hubs_billboards_and_zero_ids_are_skipped() {
        let hub = dev("1-3", 0x05e3, 0x0610, 9, "removable", Some("hotplug"), "Hub");
        let billboard = dev("1-4", 0x1234, 0x0001, 0x11, "removable", Some("hotplug"), "Billboard");
        let zero = dev("1-6", 0, 0x0001, 0, "removable", Some("hotplug"), "Zero");
        let hardwired_only = dev("1-7", 0x1111, 0x2222, 0, "removable", Some("hardwired"), "Cam");
        assert!(connected_devices(&[hub, billboard, zero, hardwired_only]).is_empty());
    }

    #[test]
    fn serials_ids_dedupe_and_order() {
        let mut a = dev("1-3", 0x0781, 0x5581, 0, "removable", Some("hotplug"), "ultra");
        a.serial = Some("4C53".into());
        let mut a_again = a.clone();
        a_again.sysname = "2-1".into();
        let b = dev("1-4", 0x046d, 0xc077, 0, "removable", Some("hotplug"), "Mouse");
        let nameless = UsbView { name: None, ..dev("1-5", 0x1209, 0x0001, 0, "removable", None, "") };
        let out = connected_devices(&[a, a_again, b, nameless]);
        let ids: Vec<_> = out.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["1209:0001@1-5", "046d:c077@1-4", "0781:5581:4C53"]);
        assert_eq!(out[0].name, "");
    }
}
```

Run: `cargo test -p ubikit-core monitor::usb` → PASS.

- [ ] **Step 6: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikit-core --all-targets -- -D warnings
cargo test -p ubikit-core monitor::
git add crates/ubikit-core/src/monitor/cpu.rs crates/ubikit-core/src/monitor/thermal.rs \
  crates/ubikit-core/src/monitor/gpu.rs crates/ubikit-core/src/monitor/memory.rs \
  crates/ubikit-core/src/monitor/usb.rs
git commit -m "feat(monitor): parse CPU, temperature, GPU, memory and USB readings

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 5: Çözümleyiciler II — ağ, disk, güç, süreçler

Spec §4.9, §4.11, §4.12, §4.14; R§3.4/3.5/3.6 test beklentileri. **Paralel grup A.**

**Files:**
- Modify: `crates/ubikit-core/src/monitor/network.rs`, `monitor/disk.rs`, `monitor/power.rs`, `monitor/procs.rs`

**Interfaces:**
- Consumes: `monitor::{Mono, round1}` (Görev 1).
- Produces (`monitor::network`): `NetCounters {rx, tx}`; `parse_net_dev(&str) -> BTreeMap<String, NetCounters>`; `NET_MAX_GAP = 10 s`; `RateMeter { pub session_down: u64, pub session_up: u64, .. }` + `update(Option<&BTreeMap<String, NetCounters>>, Mono) -> Option<(f64, f64)>`; `IfaceKind {Wifi, Ethernet, Wwan, Other}` (serde snake, `as_str`); `iface_kind(wireless, arphrd: Option<u32>, devtype: Option<&str>) -> IfaceKind`; `IfaceInfo {name, physical, kind, up_running, ipv4: Vec<String>}`; `Address {address, interface, kind}` (Serialize); `addresses(&[IfaceInfo]) -> Vec<Address>`; `physical_counters(&BTreeMap<String,NetCounters>, &[IfaceInfo]) -> BTreeMap<String,NetCounters>`.
- Produces (`monitor::disk`): `Mount {id, dev: String /*"8:18"*/, root, mount_point, fstype, source}`; `unescape_octal(&str) -> String`; `parse_mountinfo(&str) -> Vec<Mount>`; `allowed_fs(fstype, source) -> bool`; `hidden_mount(path) -> bool`; `candidate_mounts(&[Mount]) -> Vec<Mount>`; `fs_label(fstype, udev_type: Option<&str>) -> Option<String>`; `BlockInfo {name, dev: String, parent: Option<String>, slaves: Vec<String>, removable, usb, dm_name: Option<String>, label: Option<String>, uuid: Option<String>, fs_type: Option<String>}`; `physical_disks(name, &BTreeMap<String, BlockInfo>) -> Vec<String>`; `FsStat {blocks, bfree, bavail, frsize}`; `VolumeNames {root, home}`; `VolumeView {id, name, mount, fs, internal, ejectable, total, used, available, disks, uuid}` (Serialize; `disks`/`uuid` atlanır); `build_volumes(&[Mount], &BTreeMap<String,BlockInfo>, &dyn Fn(&str) -> Option<FsStat>, &VolumeNames) -> Vec<VolumeView>`; `DiskCounters {read, written}`; `parse_diskstats(&str) -> BTreeMap<String, DiskCounters>`; `DISK_MAX_GAP = 15 s`; `DiskRate {read, write}`; `IoMeter { pub session: BTreeMap<String, DiskCounters>, .. }` + `update(&BTreeMap<String, DiskCounters>, Mono) -> Option<BTreeMap<String, DiskRate>>`; `is_excluded(&VolumeView, &[String]) -> bool`; `SmartStatus {Verified, Failing, Unknown}`; `SmartView {status, temperature, power_on_hours, power_cycles, health, total_read, total_written}`; `smart_temperature(f64) -> Option<f64>`; `nvme_data_units(u64) -> u64`; `health_from_used(u64) -> u32`; `merge_smart(Option<SmartView>, Option<SmartView>) -> Option<SmartView>`.
- Produces (`monitor::power`): `UpDevice {path, kind, power_supply, online, state, percentage, battery_level, energy_rate, time_to_empty, capacity, charge_cycles, temperature, model, native_path, is_present}`; `UcsiReading {name, online, voltage_now, current_now, voltage_max, current_max}` (V, A); `PowerView {devices, display: Option<UpDevice>, ucsi}`; `BatteryState {Charging, External, Battery, Unknown}`; `BatteryView {present, charge, state, external_power, flow_watts, time_to_empty, calculating, health, cycles, temperature}`; `battery_view(&PowerView) -> BatteryView`; `AdapterView {connected, watts, max_watts}`; `adapter_view(&PowerView) -> AdapterView`; `PowerOrigin {Psys, Package, Battery}`; `PowerDomains {psys, package}`; `parse_power_domains(&str) -> Option<PowerDomains>`; `system_watts(Option<&PowerDomains>, &BatteryView) -> (Option<f64>, Option<PowerOrigin>)`; `PeripheralKind {Keyboard, Mouse, Trackpad, Audio, Device}` (`short()` → "KBD"…); `Peripheral {id, name, kind, percent}`; `peripherals(&PowerView) -> Vec<Peripheral>`; `glyph_tier(u32) -> u32`; `UNREASONABLE_HEALTH` günlük için `health_is_plausible(f64) -> bool`.
- Produces (`monitor::procs`): `ProcSample {pid, ppid, uid, comm, ticks: Option<u64>, cgroup: Option<String>, rss: Option<u64>, pss: Option<u64>}`; `PidStat {comm, ppid, ticks}`; `parse_pid_stat(&str) -> Option<PidStat>`; `parse_cgroup(&str) -> Option<String>`; `parse_statm_rss(&str, page: u64) -> Option<u64>`; `parse_smaps_pss(&str) -> Option<u64>`; `AppKey {App(String), Kernel, Exe(String)}` (`key()`, `app_id()`); `app_of(cgroup: Option<&str>, comm, pid, ppid) -> AppKey`; `ProcessMeter::update(&mut self, &[ProcSample], Mono, clk_tck: u64, ncpu: usize, interval: u32) -> Option<BTreeMap<u32, f64>>`; `AppGroup {key: AppKey, value: f64, comm: String}`; `group(&BTreeMap<u32, f64>, &[ProcSample], min: f64) -> Vec<AppGroup>`; `reconcile(Vec<AppGroup>, overall: f64, limit: usize) -> Vec<AppGroup>`; `MEMORY_CANDIDATES = 30`; `memory_candidates(&[ProcSample]) -> Vec<u32>`; `memory_values(&[ProcSample]) -> BTreeMap<u32, f64>`; `energy(&[AppGroup], &[AppGroup]) -> Vec<AppGroup>`; `AppItem {key, app_id: Option<String>, name, value}` (Serialize).
- Bütün girdi yapıları `Clone, Debug, Default, PartialEq, Serialize, Deserialize` + `#[serde(default)]`.

- [ ] **Step 1: `network.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Network rates and addresses (§4.9). Only interfaces with a sysfs `device`
//! link count (D17): no loopback, bridges, VPN tunnels or containers.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

pub const NET_MAX_GAP: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NetCounters {
    pub rx: u64,
    pub tx: u64,
}

/// `/proc/net/dev`: two header lines, then `name: rx_bytes … (8 more) tx_bytes …`.
pub fn parse_net_dev(text: &str) -> BTreeMap<String, NetCounters> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else { continue };
        let nums: Vec<u64> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        if nums.len() >= 9 {
            out.insert(name.trim().to_string(), NetCounters { rx: nums[0], tx: nums[8] });
        }
    }
    out
}

/// Byte rates between samples. The first sample and gaps over 10 s give
/// `None` and a new baseline; a counter that went back counts 0; session
/// totals only grow, and survive `None` ticks.
#[derive(Clone, Debug, Default)]
pub struct RateMeter {
    prev: Option<(BTreeMap<String, NetCounters>, Mono)>,
    pub session_down: u64,
    pub session_up: u64,
}

impl RateMeter {
    pub fn update(&mut self, counters: Option<&BTreeMap<String, NetCounters>>, now: Mono) -> Option<(f64, f64)> {
        let cur = counters?;
        let (prev, at) = self.prev.replace((cur.clone(), now))?;
        let dt = now.saturating_sub(at);
        if dt.is_zero() || dt > NET_MAX_GAP {
            return None;
        }
        let (mut down, mut up) = (0u64, 0u64);
        for (name, c) in cur {
            if let Some(p) = prev.get(name) {
                down += c.rx.saturating_sub(p.rx);
                up += c.tx.saturating_sub(p.tx);
            }
        }
        self.session_down += down;
        self.session_up += up;
        let secs = dt.as_secs_f64();
        Some((down as f64 / secs, up as f64 / secs))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IfaceKind {
    Wifi,
    Ethernet,
    Wwan,
    #[default]
    Other,
}

impl IfaceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            IfaceKind::Wifi => "wifi",
            IfaceKind::Ethernet => "ethernet",
            IfaceKind::Wwan => "wwan",
            IfaceKind::Other => "other",
        }
    }
}

/// Wi-Fi and Ethernet both report ARPHRD_ETHER (1) here; `wireless/` or
/// `DEVTYPE=wlan` tells them apart.
pub fn iface_kind(wireless: bool, arphrd: Option<u32>, devtype: Option<&str>) -> IfaceKind {
    if wireless || devtype == Some("wlan") {
        IfaceKind::Wifi
    } else if devtype == Some("wwan") {
        IfaceKind::Wwan
    } else if arphrd == Some(1) {
        IfaceKind::Ethernet
    } else {
        IfaceKind::Other
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IfaceInfo {
    pub name: String,
    /// Has a sysfs `device` link.
    pub physical: bool,
    pub kind: IfaceKind,
    /// IFF_UP and IFF_RUNNING.
    pub up_running: bool,
    pub ipv4: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Address {
    pub address: String,
    pub interface: String,
    pub kind: IfaceKind,
}

/// One row per IPv4 address of a physical, up-and-running interface,
/// sorted by address text.
pub fn addresses(ifaces: &[IfaceInfo]) -> Vec<Address> {
    let mut out: Vec<Address> = ifaces
        .iter()
        .filter(|i| i.physical && i.up_running)
        .flat_map(|i| {
            i.ipv4.iter().map(move |a| Address {
                address: a.clone(),
                interface: i.name.clone(),
                kind: i.kind,
            })
        })
        .collect();
    out.sort_by(|a, b| a.address.cmp(&b.address).then_with(|| a.interface.cmp(&b.interface)));
    out
}

/// Counters of physical interfaces only.
pub fn physical_counters(all: &BTreeMap<String, NetCounters>, ifaces: &[IfaceInfo]) -> BTreeMap<String, NetCounters> {
    all.iter()
        .filter(|(name, _)| ifaces.iter().any(|i| i.physical && &i.name == *name))
        .map(|(n, c)| (n.clone(), *c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NET_DEV: &str = "Inter-|   Receive                                                |  Transmit\n \
face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    \
lo: 2261231909 1145144 0 0 0 0 0 0 2261231909 1145144 0 0 0 0 0 0\n\
wlp0s20f3: 9000000 7000 0 0 0 0 0 0 1000000 5000 0 0 0 0 0 0\n";

    fn s(secs: u64) -> Mono {
        Duration::from_secs(secs)
    }

    fn one(rx: u64, tx: u64) -> BTreeMap<String, NetCounters> {
        BTreeMap::from([("wlp0s20f3".to_string(), NetCounters { rx, tx })])
    }

    #[test]
    fn parses_proc_net_dev() {
        let c = parse_net_dev(NET_DEV);
        assert_eq!(c["lo"], NetCounters { rx: 2261231909, tx: 2261231909 });
        assert_eq!(c["wlp0s20f3"], NetCounters { rx: 9000000, tx: 1000000 });
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn rates_need_a_baseline_and_survive_missing_reads() {
        let mut m = RateMeter::default();
        assert_eq!(m.update(Some(&one(0, 0)), s(0)), None);
        assert_eq!(m.update(Some(&one(2000, 1000)), s(2)), Some((1000.0, 500.0)));
        assert_eq!(m.update(None, s(3)), None);
        assert_eq!((m.session_down, m.session_up), (2000, 1000));
        // The baseline was kept through the failed read.
        assert_eq!(m.update(Some(&one(4000, 1000)), s(4)), Some((1000.0, 0.0)));
    }

    #[test]
    fn long_gaps_and_counter_resets_never_spike() {
        let mut m = RateMeter::default();
        m.update(Some(&one(1000, 1000)), s(0));
        assert_eq!(m.update(Some(&one(900_000, 900_000)), s(14)), None);
        assert_eq!(m.update(Some(&one(901_000, 900_000)), s(15)), Some((1000.0, 0.0)));
        // The interface came back with fresh counters.
        assert_eq!(m.update(Some(&one(10, 10)), s(16)), Some((0.0, 0.0)));
        assert_eq!(m.session_down, 1000);
    }

    #[test]
    fn interface_kinds_and_addresses() {
        assert_eq!(iface_kind(true, Some(1), None), IfaceKind::Wifi);
        assert_eq!(iface_kind(false, Some(1), None), IfaceKind::Ethernet);
        assert_eq!(iface_kind(false, Some(1), Some("wwan")), IfaceKind::Wwan);
        assert_eq!(iface_kind(false, Some(772), None), IfaceKind::Other);
        let ifaces = vec![
            IfaceInfo { name: "lo".into(), physical: false, up_running: true, ipv4: vec!["127.0.0.1".into()], ..Default::default() },
            IfaceInfo { name: "wlp0s20f3".into(), physical: true, kind: IfaceKind::Wifi, up_running: true, ipv4: vec!["192.168.0.19".into()] },
            IfaceInfo { name: "enp59s0".into(), physical: true, kind: IfaceKind::Ethernet, up_running: false, ipv4: vec!["10.0.0.2".into()] },
        ];
        let a = addresses(&ifaces);
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].address.as_str(), a[0].kind), ("192.168.0.19", IfaceKind::Wifi));
        let counts = physical_counters(&parse_net_dev(NET_DEV), &ifaces);
        assert_eq!(counts.keys().collect::<Vec<_>>(), ["wlp0s20f3"]);
    }
}
```

Run: `cargo test -p ubikit-core monitor::network` → PASS.

- [ ] **Step 2: `disk.rs` testleri (önce)**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTINFO: &str = "\
33 2 8:18 / / rw,relatime shared:1 - ext4 /dev/sdb2 rw\n\
83 33 8:17 / /boot/efi rw,relatime shared:108 - vfat /dev/sdb1 rw,fmask=0077\n\
58 33 7:9 / /snap/firefox/8995 ro,nodev,relatime shared:31 - squashfs /dev/loop9 ro\n\
24 33 0:22 / /proc rw,nosuid shared:13 - proc proc rw\n\
40 33 0:35 / /run rw shared:5 - tmpfs tmpfs rw\n\
90 33 8:33 / /run/media/furkan/USB\\040STICK rw shared:200 - vfat /dev/sdc1 rw\n\
91 33 8:18 /home/furkan/bind /mnt/bind rw shared:1 - ext4 /dev/sdb2 rw\n";

    fn blocks() -> BTreeMap<String, BlockInfo> {
        let b = |name: &str, dev: &str, parent: Option<&str>| BlockInfo {
            name: name.into(),
            dev: dev.into(),
            parent: parent.map(str::to_string),
            ..Default::default()
        };
        let mut usb = b("sdc", "8:32", None);
        usb.removable = true;
        usb.usb = true;
        let mut stick = b("sdc1", "8:33", Some("sdc"));
        stick.label = Some("USB STICK".into());
        stick.uuid = Some("1234-ABCD".into());
        stick.fs_type = Some("vfat".into());
        let mut crypt = b("dm-0", "253:0", None);
        crypt.slaves = vec!["sda3".into()];
        crypt.dm_name = Some("luks-root".into());
        [
            b("sdb", "8:16", None),
            b("sdb1", "8:17", Some("sdb")),
            b("sdb2", "8:18", Some("sdb")),
            usb,
            stick,
            b("sda", "8:0", None),
            b("sda3", "8:3", Some("sda")),
            crypt,
            b("loop9", "7:9", None),
        ]
        .into_iter()
        .map(|x| (x.name.clone(), x))
        .collect()
    }

    fn stat(mount: &str) -> Option<FsStat> {
        match mount {
            "/" => Some(FsStat { blocks: 60984407, bfree: 21923288, bavail: 18807244, frsize: 4096 }),
            "/run/media/furkan/USB STICK" => Some(FsStat { blocks: 1000, bfree: 500, bavail: 500, frsize: 4096 }),
            _ => None,
        }
    }

    fn names() -> VolumeNames<'static> {
        VolumeNames { root: "System", home: "Home" }
    }

    #[test]
    fn mountinfo_fields_and_escapes() {
        let m = parse_mountinfo(MOUNTINFO);
        assert_eq!(m.len(), 7);
        assert_eq!((m[0].dev.as_str(), m[0].mount_point.as_str()), ("8:18", "/"));
        assert_eq!((m[0].fstype.as_str(), m[0].source.as_str()), ("ext4", "/dev/sdb2"));
        assert_eq!(m[5].mount_point, "/run/media/furkan/USB STICK");
        assert_eq!(unescape_octal("a\\134b\\011"), "a\\b\t");
    }

    #[test]
    fn only_root_and_removable_media_are_listed() {
        let c = candidate_mounts(&parse_mountinfo(MOUNTINFO));
        let points: Vec<_> = c.iter().map(|m| m.mount_point.as_str()).collect();
        // The bind mount of sdb2 collapses into "/"; boot, snaps, /proc, /run go.
        assert_eq!(points, ["/", "/run/media/furkan/USB STICK"]);
        assert!(hidden_mount("/boot/efi") && hidden_mount("/var/snap/x") && hidden_mount("/run/user/1000"));
        assert!(!hidden_mount("/run/media/u/x") && !hidden_mount("/home") && !hidden_mount("/bootleg"));
        assert!(allowed_fs("fuseblk", "/dev/sdd1") && !allowed_fs("fuseblk", "sshfs#host:"));
        assert!(!allowed_fs("squashfs", "/dev/loop9") && !allowed_fs("fuse.portal", "portal"));
    }

    #[test]
    fn volumes_are_named_measured_and_ordered() {
        let v = build_volumes(&parse_mountinfo(MOUNTINFO), &blocks(), &stat, &names());
        assert_eq!(v.len(), 2);
        let root = &v[0];
        assert_eq!((root.id.as_str(), root.name.as_str(), root.mount.as_str()), ("/dev/sdb2", "System", "/"));
        assert_eq!(root.fs.as_deref(), Some("EXT4"));
        assert!(root.internal && !root.ejectable);
        assert_eq!(root.total, 60984407 * 4096);
        assert_eq!(root.used, (60984407 - 21923288) * 4096);
        assert_eq!(root.available, 18807244 * 4096);
        assert_eq!(root.disks, ["sdb"]);
        let stick = &v[1];
        assert_eq!((stick.name.as_str(), stick.fs.as_deref()), ("USB STICK", Some("FAT")));
        assert!(!stick.internal && stick.ejectable);
        assert_eq!(stick.uuid.as_deref(), Some("1234-ABCD"));
    }

    #[test]
    fn mapper_devices_resolve_to_physical_disks() {
        let b = blocks();
        assert_eq!(physical_disks("dm-0", &b), ["sda"]);
        assert_eq!(physical_disks("sdb2", &b), ["sdb"]);
        assert!(physical_disks("loop9", &b).is_empty());
        let mut m = parse_mountinfo("50 33 253:0 / /data rw - ext4 /dev/mapper/luks-root rw\n");
        m[0].dev = "0:44".into(); // btrfs-style anonymous device: resolve by source
        let stat = |_: &str| Some(FsStat { blocks: 10, bfree: 5, bavail: 5, frsize: 4096 });
        let v = build_volumes(&m, &b, &stat, &names());
        assert_eq!(v[0].disks, ["sda"]);
        assert_eq!(v[0].name, "data");
    }

    #[test]
    fn file_system_labels() {
        assert_eq!(fs_label("ext4", None).as_deref(), Some("EXT4"));
        assert_eq!(fs_label("btrfs", None).as_deref(), Some("BTRFS"));
        assert_eq!(fs_label("vfat", None).as_deref(), Some("FAT"));
        assert_eq!(fs_label("ntfs3", None).as_deref(), Some("NTFS"));
        assert_eq!(fs_label("fuseblk", Some("ntfs")).as_deref(), Some("NTFS"));
        assert_eq!(fs_label("exfat", None).as_deref(), Some("exFAT"));
        assert_eq!(fs_label("iso9660", None).as_deref(), Some("ISO 9660"));
        assert_eq!(fs_label("bcachefs", None), None); // longer than six
        assert_eq!(fs_label("x", None), None);
        assert_eq!(fs_label("1234", None), None);
    }

    #[test]
    fn diskstats_rates_resets_and_gaps() {
        let text = "   8      16 sdb 100 0 2000 0 50 0 4000 0 0 0 0 0 0 0 0 0 0 0\n   \
8      18 sdb2 90 0 1800 0 40 0 3000 0 0 0 0 0 0 0 0 0 0 0\n";
        let d = parse_diskstats(text);
        assert_eq!(d["sdb"], DiskCounters { read: 2000 * 512, written: 4000 * 512 });
        let only = |r: u64, w: u64| BTreeMap::from([("sdb".to_string(), DiskCounters { read: r, written: w })]);
        let s = |x: u64| Duration::from_secs(x);
        let mut m = IoMeter::default();
        assert_eq!(m.update(&only(0, 0), s(0)), None);
        let r = m.update(&only(1000, 2000), s(1)).unwrap();
        assert_eq!(r["sdb"], DiskRate { read: 1000.0, write: 2000.0 });
        let r = m.update(&only(10, 10), s(2)).unwrap(); // reset → 0
        assert_eq!(r["sdb"], DiskRate { read: 0.0, write: 0.0 });
        assert_eq!(m.update(&only(5000, 5000), s(20)), None); // > 15 s
        assert_eq!(m.session["sdb"], DiskCounters { read: 1000, written: 2000 });
    }

    #[test]
    fn exclusion_matches_name_uuid_or_mount() {
        let v = build_volumes(&parse_mountinfo(MOUNTINFO), &blocks(), &stat, &names());
        let stick = &v[1];
        assert!(is_excluded(stick, &["usb stick".into()]));
        assert!(is_excluded(stick, &["1234-abcd".into()]));
        assert!(is_excluded(stick, &["/run/media/furkan/USB STICK".into()]));
        assert!(!is_excluded(stick, &["System".into()]));
    }

    #[test]
    fn smart_conversions() {
        assert_eq!(smart_temperature(318.15).map(|c| (c * 10.0).round() / 10.0), Some(45.0));
        assert_eq!(smart_temperature(40.0), Some(40.0));
        assert_eq!(smart_temperature(0.0), None);
        assert_eq!(nvme_data_units(3), 1_536_000);
        assert_eq!(health_from_used(7), 93);
        assert_eq!(health_from_used(150), 0);
        let base = SmartView { status: SmartStatus::Verified, temperature: Some(40.0), power_on_hours: Some(2785), ..Default::default() };
        let extra = SmartView { power_cycles: Some(900), temperature: Some(41.0), ..Default::default() };
        let m = merge_smart(Some(base), Some(extra)).unwrap();
        assert_eq!((m.status, m.temperature, m.power_cycles), (SmartStatus::Verified, Some(40.0), Some(900)));
        assert_eq!(merge_smart(None, None), None);
    }
}
```

Run: `cargo test -p ubikit-core monitor::disk` → derleme hatası.

- [ ] **Step 3: `disk.rs` uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Volumes, activity and SMART summaries (§4.11, R§2.3, R§8).

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

pub const DISK_MAX_GAP: Duration = Duration::from_secs(15);

const ALLOWED_FS: &[&str] = &[
    "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "vfat", "exfat", "ntfs", "ntfs3", "zfs",
    "bcachefs", "hfsplus", "iso9660", "udf",
];
const HIDDEN: &[&str] = &[
    "/boot", "/efi", "/snap", "/var/snap", "/var/lib/snapd", "/var/lib/docker", "/proc", "/sys",
    "/dev", "/tmp",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mount {
    pub id: u32,
    /// `major:minor`.
    pub dev: String,
    pub root: String,
    pub mount_point: String,
    pub fstype: String,
    pub source: String,
}

/// `\040` → space, `\134` → backslash (mountinfo escapes).
pub fn unescape_octal(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 4 <= bytes.len() {
            let oct = &bytes[i + 1..i + 4];
            if oct.iter().all(|b| (b'0'..=b'7').contains(b)) {
                let value = oct.iter().fold(0u32, |acc, b| acc * 8 + u32::from(b - b'0'));
                out.push(value as u8);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Optional fields vary in number, so fstype and source are found after the
/// ` - ` separator by position.
pub fn parse_mountinfo(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(' ').collect();
            let sep = f.iter().position(|x| *x == "-")?;
            if sep < 6 || f.len() < sep + 3 {
                return None;
            }
            Some(Mount {
                id: f[0].parse().ok()?,
                dev: f[2].to_string(),
                root: unescape_octal(f[3]),
                mount_point: unescape_octal(f[4]),
                fstype: f[sep + 1].to_string(),
                source: unescape_octal(f[sep + 2]),
            })
        })
        .collect()
}

pub fn allowed_fs(fstype: &str, source: &str) -> bool {
    ALLOWED_FS.contains(&fstype) || (fstype == "fuseblk" && source.starts_with("/dev/"))
}

pub fn hidden_mount(path: &str) -> bool {
    let under = |p: &str| path == p || path.strip_prefix(p).is_some_and(|rest| rest.starts_with('/'));
    if under("/run") {
        return !path.starts_with("/run/media/");
    }
    HIDDEN.iter().any(|p| under(p))
}

/// Allowed and visible, one mount per source (the shortest path wins; bind
/// mounts and btrfs subvolumes collapse), in mountinfo order.
pub fn candidate_mounts(mounts: &[Mount]) -> Vec<Mount> {
    let mut out: Vec<Mount> = Vec::new();
    for m in mounts.iter().filter(|m| allowed_fs(&m.fstype, &m.source) && !hidden_mount(&m.mount_point)) {
        match out.iter_mut().find(|o| o.source == m.source) {
            Some(o) if m.mount_point.len() < o.mount_point.len() => *o = m.clone(),
            Some(_) => {}
            None => out.push(m.clone()),
        }
    }
    out
}

/// R§8: known names map, other 2–6 letter/digit tokens with a letter are
/// upper-cased, everything else has no tag.
pub fn fs_label(fstype: &str, udev_type: Option<&str>) -> Option<String> {
    let t = if fstype == "fuseblk" { udev_type? } else { fstype };
    let known = match t {
        "ntfs" | "ntfs3" => "NTFS",
        "vfat" | "msdos" | "fat" => "FAT",
        "exfat" => "exFAT",
        "hfsplus" => "HFS+",
        "iso9660" => "ISO 9660",
        "apfs" => "APFS",
        _ => "",
    };
    if !known.is_empty() {
        return Some(known.to_string());
    }
    let ok = (2..=6).contains(&t.len())
        && t.chars().all(|c| c.is_ascii_alphanumeric())
        && t.chars().any(|c| c.is_ascii_alphabetic());
    ok.then(|| t.to_ascii_uppercase())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockInfo {
    /// `sdb2`, `dm-0`, `nvme0n1p2`.
    pub name: String,
    /// `major:minor`.
    pub dev: String,
    /// The whole disk of a partition.
    pub parent: Option<String>,
    /// `slaves/` entries (dm-crypt, LVM, md).
    pub slaves: Vec<String>,
    /// `/sys/block/<disk>/removable` of the whole disk.
    pub removable: bool,
    /// The sysfs path goes through USB.
    pub usb: bool,
    /// `dm/name` (`/dev/mapper/<name>`).
    pub dm_name: Option<String>,
    pub label: Option<String>,
    pub uuid: Option<String>,
    pub fs_type: Option<String>,
}

fn is_virtual(name: &str) -> bool {
    name.starts_with("loop") || name.starts_with("ram") || name.starts_with("zram")
}

fn walk(name: &str, blocks: &BTreeMap<String, BlockInfo>, out: &mut Vec<String>, depth: u32) {
    if depth > 8 || is_virtual(name) {
        return;
    }
    let Some(b) = blocks.get(name) else { return };
    if let Some(parent) = &b.parent {
        return walk(parent, blocks, out, depth + 1);
    }
    if !b.slaves.is_empty() {
        for s in &b.slaves {
            walk(s, blocks, out, depth + 1);
        }
        return;
    }
    if !out.iter().any(|o| o == name) {
        out.push(name.to_string());
    }
}

/// Whole physical disks behind a block device (partition → disk, mapper →
/// its slaves, recursively). loop, ram and zram never count.
pub fn physical_disks(name: &str, blocks: &BTreeMap<String, BlockInfo>) -> Vec<String> {
    let mut out = Vec::new();
    walk(name, blocks, &mut out, 0);
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FsStat {
    pub blocks: u64,
    pub bfree: u64,
    pub bavail: u64,
    pub frsize: u64,
}

/// Translated names for `/` and `/home`.
pub struct VolumeNames<'a> {
    pub root: &'a str,
    pub home: &'a str,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VolumeView {
    /// The source device (`/dev/sdb2`).
    pub id: String,
    pub name: String,
    pub mount: String,
    pub fs: Option<String>,
    pub internal: bool,
    pub ejectable: bool,
    pub total: u64,
    pub used: u64,
    pub available: u64,
    #[serde(skip)]
    pub disks: Vec<String>,
    #[serde(skip)]
    pub uuid: Option<String>,
}

fn block_of<'a>(m: &Mount, blocks: &'a BTreeMap<String, BlockInfo>) -> Option<&'a BlockInfo> {
    if let Some(b) = blocks.values().find(|b| b.dev == m.dev) {
        return Some(b);
    }
    if let Some(dm) = m.source.strip_prefix("/dev/mapper/") {
        return blocks.values().find(|b| b.dm_name.as_deref() == Some(dm));
    }
    blocks.get(m.source.strip_prefix("/dev/")?)
}

/// Compares names with digit runs as numbers ("Disk 2" < "Disk 10").
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut n: u64 = 0;
                    while let Some(d) = it.peek().and_then(|c| c.to_digit(10)) {
                        n = n.saturating_mul(10).saturating_add(u64::from(d));
                        it.next();
                    }
                    n
                };
                match take(&mut a).cmp(&take(&mut b)) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            (Some(x), Some(y)) => {
                match x.to_lowercase().cmp(y.to_lowercase()) {
                    Ordering::Equal => {
                        a.next();
                        b.next();
                    }
                    other => return other,
                }
            }
        }
    }
}

/// §4.11: allowed visible mounts with a non-zero size; label, else
/// "System"/"Home", else the last path component; internal first, `/`
/// first, then natural name order.
pub fn build_volumes(
    mounts: &[Mount],
    blocks: &BTreeMap<String, BlockInfo>,
    stat: &dyn Fn(&str) -> Option<FsStat>,
    names: &VolumeNames<'_>,
) -> Vec<VolumeView> {
    let mut out: Vec<VolumeView> = candidate_mounts(mounts)
        .into_iter()
        .filter_map(|m| {
            let s = stat(&m.mount_point)?;
            let total = s.blocks.saturating_mul(s.frsize);
            if total == 0 {
                return None;
            }
            let block = block_of(&m, blocks);
            let disks = block.map(|b| physical_disks(&b.name, blocks)).unwrap_or_default();
            let external = disks
                .iter()
                .filter_map(|d| blocks.get(d))
                .any(|d| d.removable || d.usb);
            let label = block.and_then(|b| b.label.clone()).filter(|l| !l.trim().is_empty());
            let name = label.unwrap_or_else(|| match m.mount_point.as_str() {
                "/" => names.root.to_string(),
                "/home" => names.home.to_string(),
                p => p.rsplit('/').find(|c| !c.is_empty()).unwrap_or(p).to_string(),
            });
            Some(VolumeView {
                id: m.source.clone(),
                name,
                mount: m.mount_point.clone(),
                fs: fs_label(&m.fstype, block.and_then(|b| b.fs_type.as_deref())),
                internal: !external,
                ejectable: external,
                total,
                used: s.blocks.saturating_sub(s.bfree).saturating_mul(s.frsize),
                available: s.bavail.saturating_mul(s.frsize),
                disks,
                uuid: block.and_then(|b| b.uuid.clone()),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.internal
            .cmp(&a.internal)
            .then_with(|| (b.mount == "/").cmp(&(a.mount == "/")))
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskCounters {
    pub read: u64,
    pub written: u64,
}

/// `/proc/diskstats`: name (3rd field), sectors read (6th) and written
/// (10th), × 512.
pub fn parse_diskstats(text: &str) -> BTreeMap<String, DiskCounters> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 10 {
                return None;
            }
            let read: u64 = f[5].parse().ok()?;
            let written: u64 = f[9].parse().ok()?;
            Some((f[2].to_string(), DiskCounters { read: read * 512, written: written * 512 }))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DiskRate {
    pub read: f64,
    pub write: f64,
}

/// Per-disk byte rates. First sample and gaps over 15 s give `None`; a
/// counter that went back counts 0; session totals only grow.
#[derive(Clone, Debug, Default)]
pub struct IoMeter {
    prev: Option<(BTreeMap<String, DiskCounters>, Mono)>,
    pub session: BTreeMap<String, DiskCounters>,
}

impl IoMeter {
    pub fn update(&mut self, disks: &BTreeMap<String, DiskCounters>, now: Mono) -> Option<BTreeMap<String, DiskRate>> {
        let (prev, at) = self.prev.replace((disks.clone(), now))?;
        let dt = now.saturating_sub(at);
        if dt.is_zero() || dt > DISK_MAX_GAP {
            return None;
        }
        let secs = dt.as_secs_f64();
        let mut out = BTreeMap::new();
        for (name, c) in disks {
            let p = prev.get(name).copied().unwrap_or(*c);
            let (r, w) = (c.read.saturating_sub(p.read), c.written.saturating_sub(p.written));
            let s = self.session.entry(name.clone()).or_default();
            s.read += r;
            s.written += w;
            out.insert(name.clone(), DiskRate { read: r as f64 / secs, write: w as f64 / secs });
        }
        Some(out)
    }
}

/// Eject All skips volumes matching by name, file-system UUID or mount path
/// (case-insensitive).
pub fn is_excluded(v: &VolumeView, list: &[String]) -> bool {
    list.iter().any(|e| {
        e.eq_ignore_ascii_case(&v.name)
            || e.eq_ignore_ascii_case(&v.mount)
            || v.uuid.as_deref().is_some_and(|u| e.eq_ignore_ascii_case(u))
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartStatus {
    Verified,
    Failing,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmartView {
    pub status: SmartStatus,
    pub temperature: Option<f64>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    /// 0–100 (NVMe: 100 − percentage_used).
    pub health: Option<u32>,
    pub total_read: Option<u64>,
    pub total_written: Option<u64>,
}

/// Kelvin above 150 is converted; anything outside 0–125 °C is dropped.
pub fn smart_temperature(v: f64) -> Option<f64> {
    let c = if v > 150.0 { v - 273.15 } else { v };
    (c.is_finite() && c > 0.0 && c < 125.0).then_some(c)
}

pub fn nvme_data_units(units: u64) -> u64 {
    units.saturating_mul(512_000)
}

pub fn health_from_used(percentage_used: u64) -> u32 {
    100u64.saturating_sub(percentage_used).min(100) as u32
}

/// UDisks values first; the helper's `smartctl` summary fills the gaps.
pub fn merge_smart(base: Option<SmartView>, extra: Option<SmartView>) -> Option<SmartView> {
    match (base, extra) {
        (None, None) => None,
        (Some(b), None) => Some(b),
        (None, Some(e)) => Some(e),
        (Some(b), Some(e)) => Some(SmartView {
            status: if b.status == SmartStatus::Unknown { e.status } else { b.status },
            temperature: b.temperature.or(e.temperature),
            power_on_hours: b.power_on_hours.or(e.power_on_hours),
            power_cycles: b.power_cycles.or(e.power_cycles),
            health: b.health.or(e.health),
            total_read: b.total_read.or(e.total_read),
            total_written: b.total_written.or(e.total_written),
        }),
    }
}
```

Run: `cargo test -p ubikit-core monitor::disk` → PASS.

- [ ] **Step 4: `power.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Battery, adapter, system power and peripheral batteries from UPower
//! (§4.12, D21, D22). Implausible readings of a broken gauge are hidden.

use serde::{Deserialize, Serialize};

pub const KIND_LINE_POWER: u32 = 1;
pub const KIND_BATTERY: u32 = 2;
const STATE_CHARGING: u32 = 1;
const STATE_DISCHARGING: u32 = 2;
const LEVEL_NONE: u32 = 1;
const PERIPHERAL_TYPES: &[u32] = &[5, 6, 10, 12, 13, 14, 17, 18, 19, 21, 22, 26, 27, 28];
const WEEK_SECS: i64 = 7 * 86_400;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpDevice {
    /// D-Bus object path.
    pub path: String,
    /// UPower `Type`.
    pub kind: u32,
    pub power_supply: bool,
    pub online: bool,
    pub state: u32,
    pub percentage: f64,
    pub battery_level: u32,
    /// W, always positive in UPower.
    pub energy_rate: f64,
    pub time_to_empty: i64,
    /// Energy-full / design, percent.
    pub capacity: f64,
    pub charge_cycles: i32,
    pub temperature: f64,
    pub model: String,
    pub native_path: String,
    pub is_present: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UcsiReading {
    pub name: String,
    pub online: bool,
    /// Volts and amperes (sysfs µV/µA ÷ 1e6).
    pub voltage_now: Option<f64>,
    pub current_now: Option<f64>,
    pub voltage_max: Option<f64>,
    pub current_max: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerView {
    pub devices: Vec<UpDevice>,
    /// UPower's DisplayDevice (combined battery).
    pub display: Option<UpDevice>,
    pub ucsi: Vec<UcsiReading>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryState {
    Charging,
    External,
    Battery,
    #[default]
    Unknown,
}

impl BatteryState {
    pub fn as_str(self) -> &'static str {
        match self {
            BatteryState::Charging => "charging",
            BatteryState::External => "external",
            BatteryState::Battery => "battery",
            BatteryState::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct BatteryView {
    pub present: bool,
    /// 0..1, from the rounded percentage.
    pub charge: Option<f64>,
    pub state: BatteryState,
    pub external_power: bool,
    /// + charging, − discharging; `None` under 0.5 W.
    pub flow_watts: Option<f64>,
    pub time_to_empty: Option<u64>,
    pub calculating: bool,
    pub health: Option<u32>,
    pub cycles: Option<u32>,
    pub temperature: Option<f64>,
}

pub fn health_is_plausible(capacity: f64) -> bool {
    capacity.is_finite() && (5.0..=150.0).contains(&capacity)
}

fn batteries(p: &PowerView) -> impl Iterator<Item = &UpDevice> {
    p.devices
        .iter()
        .filter(|d| d.kind == KIND_BATTERY && d.power_supply && d.is_present)
}

fn external(p: &PowerView) -> bool {
    p.devices.iter().any(|d| d.kind == KIND_LINE_POWER && d.online)
}

pub fn battery_view(p: &PowerView) -> BatteryView {
    let ext = external(p);
    let Some(first) = batteries(p).next() else {
        return BatteryView { external_power: ext, ..Default::default() };
    };
    let src = p.display.as_ref().filter(|d| d.kind == KIND_BATTERY).unwrap_or(first);
    let state = if src.state == STATE_CHARGING {
        BatteryState::Charging
    } else if ext {
        BatteryState::External
    } else if src.state == STATE_DISCHARGING {
        BatteryState::Battery
    } else {
        BatteryState::Unknown
    };
    let rate = src.energy_rate.abs();
    let flow_watts = if !rate.is_finite() || rate < 0.5 {
        None
    } else {
        match state {
            BatteryState::Charging => Some(rate),
            BatteryState::Battery => Some(-rate),
            _ => None,
        }
    };
    let (time_to_empty, calculating) = if state == BatteryState::Battery {
        if (60..WEEK_SECS).contains(&src.time_to_empty) {
            (Some(src.time_to_empty as u64), false)
        } else {
            (None, true)
        }
    } else {
        (None, false)
    };
    let pct = src.percentage;
    BatteryView {
        present: true,
        charge: (pct.is_finite() && (0.0..=100.0).contains(&pct)).then(|| pct.round() / 100.0),
        state,
        external_power: ext,
        flow_watts,
        time_to_empty,
        calculating,
        health: health_is_plausible(first.capacity).then(|| first.capacity.round().min(100.0) as u32),
        cycles: (first.charge_cycles > 0).then_some(first.charge_cycles as u32),
        temperature: (first.temperature.is_finite() && first.temperature > 0.0).then_some(first.temperature),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AdapterView {
    pub connected: bool,
    pub watts: Option<f64>,
    /// Power class of a USB-C PD source (`voltage_max × current_max`).
    pub max_watts: Option<f64>,
}

pub fn adapter_view(p: &PowerView) -> AdapterView {
    let connected = external(p);
    if !connected {
        return AdapterView::default();
    }
    let product = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) if a * b > 0.0 && (a * b).is_finite() => Some(a * b),
        _ => None,
    };
    let pd = p.ucsi.iter().find(|u| u.online);
    AdapterView {
        connected,
        watts: pd.and_then(|u| product(u.voltage_now, u.current_now)),
        max_watts: pd.and_then(|u| product(u.voltage_max, u.current_max)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerOrigin {
    Psys,
    Package,
    Battery,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PowerDomains {
    pub psys: Option<f64>,
    /// Sum of the `package-*` domains.
    pub package: Option<f64>,
}

#[derive(Deserialize)]
struct DomainsJson {
    domains: Vec<DomainJson>,
}

#[derive(Deserialize)]
struct DomainJson {
    name: String,
    watts: Option<f64>,
}

/// The helper's `ReadPower()` JSON; `watts` is `null` on the first call.
pub fn parse_power_domains(json: &str) -> Option<PowerDomains> {
    let parsed: DomainsJson = serde_json::from_str(json).ok()?;
    let mut out = PowerDomains::default();
    for d in parsed.domains {
        let Some(w) = d.watts.filter(|w| w.is_finite() && *w >= 0.0) else { continue };
        if d.name == "psys" {
            out.psys = Some(w);
        } else if d.name.starts_with("package-") {
            out.package = Some(out.package.unwrap_or(0.0) + w);
        }
    }
    Some(out)
}

/// psys → package → on battery the discharge flow → nothing. Never the
/// adapter input, never battery flow while plugged in (R§8).
pub fn system_watts(helper: Option<&PowerDomains>, battery: &BatteryView) -> (Option<f64>, Option<PowerOrigin>) {
    if let Some(w) = helper.and_then(|h| h.psys) {
        return (Some(w), Some(PowerOrigin::Psys));
    }
    if let Some(w) = helper.and_then(|h| h.package) {
        return (Some(w), Some(PowerOrigin::Package));
    }
    match (battery.state, battery.flow_watts) {
        (BatteryState::Battery, Some(f)) if f < 0.0 => (Some(-f), Some(PowerOrigin::Battery)),
        _ => (None, None),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeripheralKind {
    Keyboard,
    Mouse,
    Trackpad,
    Audio,
    Device,
}

impl PeripheralKind {
    fn from_upower(kind: u32) -> PeripheralKind {
        match kind {
            6 => PeripheralKind::Keyboard,
            5 => PeripheralKind::Mouse,
            10 | 13 | 14 => PeripheralKind::Trackpad,
            17 | 18 | 19 | 21 => PeripheralKind::Audio,
            _ => PeripheralKind::Device,
        }
    }

    /// Top bar label (not translated, like Vorssaint).
    pub fn short(self) -> &'static str {
        match self {
            PeripheralKind::Keyboard => "KBD",
            PeripheralKind::Mouse => "MOU",
            PeripheralKind::Trackpad => "TRK",
            PeripheralKind::Audio => "AUD",
            PeripheralKind::Device => "PER",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Peripheral {
    pub id: String,
    pub name: String,
    pub kind: PeripheralKind,
    pub percent: u32,
}

/// Numeric percentages only (coarse `BatteryLevel` devices are skipped,
/// D22); lowest first, then kind, then name.
pub fn peripherals(p: &PowerView) -> Vec<Peripheral> {
    let mut out: Vec<Peripheral> = Vec::new();
    for d in &p.devices {
        let pct = d.percentage;
        let name = d.model.trim();
        if d.power_supply
            || !PERIPHERAL_TYPES.contains(&d.kind)
            || d.battery_level != LEVEL_NONE
            || !pct.is_finite()
            || !(0.0..=100.0).contains(&pct)
            || name.is_empty()
        {
            continue;
        }
        let kind = PeripheralKind::from_upower(d.kind);
        let id = d.path.rsplit('/').next().unwrap_or(&d.path).to_string();
        if out.iter().any(|o| o.id == id || (o.name == name && o.kind == kind)) {
            continue;
        }
        out.push(Peripheral { id, name: name.to_string(), kind, percent: pct.round() as u32 });
    }
    out.sort_by(|a, b| a.percent.cmp(&b.percent).then(a.kind.cmp(&b.kind)).then_with(|| a.name.cmp(&b.name)));
    out
}

/// Battery glyph tier for `battery-level-<tier>[-charging]-symbolic`.
pub fn glyph_tier(percent: u32) -> u32 {
    match percent {
        85.. => 100,
        60..=84 => 70,
        35..=59 => 50,
        10..=34 => 20,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bat(state: u32, pct: f64, rate: f64) -> UpDevice {
        UpDevice {
            path: "/org/freedesktop/UPower/devices/battery_BAT0".into(),
            kind: KIND_BATTERY,
            power_supply: true,
            is_present: true,
            state,
            percentage: pct,
            energy_rate: rate,
            capacity: 2.71,
            charge_cycles: -1,
            native_path: "BAT0".into(),
            ..Default::default()
        }
    }

    fn ac(online: bool) -> UpDevice {
        UpDevice { kind: KIND_LINE_POWER, power_supply: true, online, ..Default::default() }
    }

    fn view(devices: Vec<UpDevice>) -> PowerView {
        PowerView { devices, ..Default::default() }
    }

    #[test]
    fn this_machine_hides_every_implausible_row() {
        let v = battery_view(&view(vec![ac(true), bat(1, 23.0, 0.0152)]));
        assert!(v.present);
        assert_eq!(v.charge, Some(0.23));
        assert_eq!(v.state, BatteryState::Charging);
        assert!(v.external_power);
        assert_eq!((v.flow_watts, v.health, v.cycles, v.temperature), (None, None, None, None));
        assert_eq!((v.time_to_empty, v.calculating), (None, false));
    }

    #[test]
    fn state_machine() {
        // Full and waiting on the charger: external, lightning, never "on battery".
        assert_eq!(battery_view(&view(vec![ac(true), bat(4, 100.0, 0.0)])).state, BatteryState::External);
        assert_eq!(battery_view(&view(vec![ac(true), bat(2, 80.0, 5.0)])).state, BatteryState::External);
        let on_battery = battery_view(&view(vec![ac(false), bat(2, 80.0, 9.5)]));
        assert_eq!(on_battery.state, BatteryState::Battery);
        assert_eq!(on_battery.flow_watts, Some(-9.5));
        assert!(!battery_view(&view(vec![ac(false)])).present);
    }

    #[test]
    fn time_left_limits() {
        let at = |tte: i64| {
            let mut b = bat(2, 50.0, 8.0);
            b.time_to_empty = tte;
            battery_view(&view(vec![b]))
        };
        assert_eq!((at(0).time_to_empty, at(0).calculating), (None, true));
        assert!(at(59).calculating);
        assert_eq!(at(11100).time_to_empty, Some(11100));
        assert!(at(7 * 86_400).calculating);
    }

    #[test]
    fn health_cycles_and_temperature() {
        let with = |capacity: f64| {
            let mut b = bat(2, 50.0, 8.0);
            b.capacity = capacity;
            b.charge_cycles = 312;
            b.temperature = 31.4;
            battery_view(&view(vec![b]))
        };
        assert_eq!(with(95.2).health, Some(95));
        assert_eq!(with(120.0).health, Some(100));
        assert_eq!(with(2.7).health, None);
        assert_eq!(with(95.0).cycles, Some(312));
        assert_eq!(with(95.0).temperature, Some(31.4));
    }

    #[test]
    fn system_power_priority() {
        let charging = battery_view(&view(vec![ac(true), bat(1, 50.0, 20.0)]));
        let both = PowerDomains { psys: Some(18.4), package: Some(7.9) };
        assert_eq!(system_watts(Some(&both), &charging), (Some(18.4), Some(PowerOrigin::Psys)));
        let pkg = PowerDomains { psys: None, package: Some(7.9) };
        assert_eq!(system_watts(Some(&pkg), &charging), (Some(7.9), Some(PowerOrigin::Package)));
        // Plugged in without the helper: nothing (no adapter mirroring).
        assert_eq!(system_watts(None, &charging), (None, None));
        let on_battery = battery_view(&view(vec![bat(2, 50.0, 9.5)]));
        assert_eq!(system_watts(None, &on_battery), (Some(9.5), Some(PowerOrigin::Battery)));
        let parsed = parse_power_domains(
            r#"{"domains":[{"name":"psys","watts":18.4},{"name":"package-0","watts":7.9}],"window_ms":2000}"#,
        );
        assert_eq!(parsed, Some(both));
        assert_eq!(
            parse_power_domains(r#"{"domains":[{"name":"psys","watts":null}],"window_ms":0}"#),
            Some(PowerDomains::default())
        );
    }

    #[test]
    fn adapter_reads_usb_c_pd_only() {
        let pd = UcsiReading {
            name: "ucsi-source-psy-USBC000:001".into(),
            online: true,
            voltage_now: Some(20.0),
            current_now: Some(1.5),
            voltage_max: Some(20.0),
            current_max: Some(3.25),
        };
        let mut p = view(vec![ac(true)]);
        p.ucsi = vec![pd.clone()];
        assert_eq!(adapter_view(&p), AdapterView { connected: true, watts: Some(30.0), max_watts: Some(65.0) });
        p.ucsi[0].online = false;
        assert_eq!(adapter_view(&p), AdapterView { connected: true, watts: None, max_watts: None });
        assert!(!adapter_view(&view(vec![ac(false)])).connected);
    }

    #[test]
    fn peripherals_filter_and_order() {
        let periph = |path: &str, kind: u32, level: u32, pct: f64, model: &str| UpDevice {
            path: format!("/org/freedesktop/UPower/devices/{path}"),
            kind,
            battery_level: level,
            percentage: pct,
            model: model.into(),
            is_present: true,
            ..Default::default()
        };
        let devices = vec![
            periph("keyboard_dev_X", 6, 1, 100.0, "Pebble K380s"),
            periph("mouse_hidpp_battery_0", 5, 8, 55.0, "MX Anywhere"), // coarse level
            periph("headset_dev_Y", 17, 1, 40.0, "Buds"),
            periph("mouse_dev_Z", 5, 1, 1e308, "Huge"),
            periph("mouse_dev_W", 5, 1, -3.0, "Negative"),
            periph("mouse_dev_V", 5, 1, f64::NAN, "Nan"),
            periph("keyboard_dev_X", 6, 1, 100.0, "Pebble K380s"),
            periph("pen_dev_P", 13, 1, 40.0, "Pen"),
        ];
        let out = peripherals(&view(devices));
        let got: Vec<_> = out.iter().map(|p| (p.name.as_str(), p.kind, p.percent)).collect();
        assert_eq!(
            got,
            [
                ("Pen", PeripheralKind::Trackpad, 40),
                ("Buds", PeripheralKind::Audio, 40),
                ("Pebble K380s", PeripheralKind::Keyboard, 100),
            ]
        );
        assert_eq!(out[2].id, "keyboard_dev_X");
        assert_eq!(PeripheralKind::Audio.short(), "AUD");
    }

    #[test]
    fn glyph_tiers() {
        assert_eq!([glyph_tier(85), glyph_tier(84), glyph_tier(35), glyph_tier(10), glyph_tier(9)], [100, 70, 50, 20, 0]);
    }
}
```

Run: `cargo test -p ubikit-core monitor::power` → PASS.

- [ ] **Step 5: `procs.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-process CPU and memory, grouped into apps by their systemd unit
//! (§4.14, D19, D20).

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Mono;

pub const MEMORY_CANDIDATES: usize = 30;
pub const APP_LIMIT: usize = 15;
pub const CPU_MIN_PERCENT: f64 = 0.01;
pub const GPU_MIN_PERCENT: f64 = 0.05;
pub const ENERGY_MIN: f64 = 2.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcSample {
    pub pid: u32,
    pub ppid: u32,
    pub uid: u32,
    pub comm: String,
    /// utime + stime, clock ticks.
    pub ticks: Option<u64>,
    /// The `0::` line of /proc/<pid>/cgroup.
    pub cgroup: Option<String>,
    /// Bytes.
    pub rss: Option<u64>,
    /// Bytes, own processes among the top memory candidates only.
    pub pss: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PidStat {
    pub comm: String,
    pub ppid: u32,
    pub ticks: u64,
}

/// comm sits between the first `(` and the *last* `)`; field N (1-based)
/// is `rest[N - 3]` after it.
pub fn parse_pid_stat(text: &str) -> Option<PidStat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_string();
    let rest: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    let field = |n: usize| rest.get(n - 3).and_then(|v| v.parse::<u64>().ok());
    Some(PidStat {
        comm,
        ppid: field(4)? as u32,
        ticks: field(14)? + field(15)?,
    })
}

pub fn parse_cgroup(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("0::")).map(str::to_string)
}

/// `statm` second field (resident pages) × page size.
pub fn parse_statm_rss(text: &str, page: u64) -> Option<u64> {
    text.split_whitespace().nth(1)?.parse::<u64>().ok().map(|p| p * page)
}

/// `Pss:` of smaps_rollup, kB → bytes.
pub fn parse_smaps_pss(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("Pss:"))?;
    line.split_whitespace().nth(1)?.parse::<u64>().ok().map(|k| k * 1024)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AppKey {
    App(String),
    Kernel,
    Exe(String),
}

impl AppKey {
    /// `app:<id>`, `kernel`, `exe:<comm>`.
    pub fn key(&self) -> String {
        match self {
            AppKey::App(id) => format!("app:{id}"),
            AppKey::Kernel => "kernel".into(),
            AppKey::Exe(comm) => format!("exe:{comm}"),
        }
    }

    pub fn app_id(&self) -> Option<&str> {
        match self {
            AppKey::App(id) => Some(id),
            _ => None,
        }
    }
}

fn unescape_unit(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("\\x") {
        out.push_str(&rest[..i]);
        let hex = rest.get(i + 2..i + 4);
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) => {
                out.push(b as char);
                rest = &rest[i + 4..];
            }
            None => {
                out.push_str("\\x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn is_uuid_tail(parts: &[&str]) -> bool {
    let lens = [8, 4, 4, 4, 12];
    parts.len() == 5
        && parts
            .iter()
            .zip(lens)
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// `app-[launcher-]<AppId>-<random>.scope`, `app-[launcher-]<AppId>@<random>.service`,
/// `app-[launcher-]<AppId>.slice`.
fn app_unit(component: &str) -> Option<String> {
    let body = component.strip_prefix("app-")?;
    let (body, drop_random) = if let Some(b) = body.strip_suffix(".scope") {
        (b, true)
    } else if let Some(b) = body.strip_suffix(".service") {
        (b.split('@').next().unwrap_or(b), false)
    } else {
        (body.strip_suffix(".slice")?, false)
    };
    let mut parts: Vec<&str> = body.split('-').collect();
    if drop_random && parts.len() > 1 {
        parts.pop();
    }
    let id = match parts.len() {
        0 => return None,
        1 => parts[0].to_string(),
        _ => parts[1..].join("-"),
    };
    let id = unescape_unit(&id);
    (!id.is_empty()).then_some(id)
}

/// `snap.<snap>.<app>[-<uuid>].scope|service` → `<snap>_<app>`.
fn snap_unit(component: &str) -> Option<String> {
    let body = component.strip_prefix("snap.")?;
    let body = body.strip_suffix(".scope").or_else(|| body.strip_suffix(".service"))?;
    let (snap, app) = body.split_once('.')?;
    let parts: Vec<&str> = app.split('-').collect();
    let app = if parts.len() > 5 && is_uuid_tail(&parts[parts.len() - 5..]) {
        parts[..parts.len() - 5].join("-")
    } else {
        app.to_string()
    };
    Some(format!("{}_{}", unescape_unit(snap), unescape_unit(&app)))
}

/// The deepest app unit of the cgroup path; kernel threads; else the
/// process name. Commands run in a terminal group under the terminal.
pub fn app_of(cgroup: Option<&str>, comm: &str, pid: u32, ppid: u32) -> AppKey {
    if let Some(path) = cgroup {
        for component in path.rsplit('/') {
            if let Some(id) = app_unit(component).or_else(|| snap_unit(component)) {
                return AppKey::App(id);
            }
        }
    }
    if pid == 2 || ppid == 2 {
        return AppKey::Kernel;
    }
    AppKey::Exe(comm.to_string())
}

/// CPU share of the whole machine per pid. The first sample, or one older
/// than max(30 s, 4 × interval), only sets a new baseline ("Measuring…").
#[derive(Clone, Debug, Default)]
pub struct ProcessMeter {
    prev: Option<(BTreeMap<u32, u64>, Mono)>,
}

impl ProcessMeter {
    pub fn update(
        &mut self,
        samples: &[ProcSample],
        now: Mono,
        clk_tck: u64,
        ncpu: usize,
        interval: u32,
    ) -> Option<BTreeMap<u32, f64>> {
        let cur: BTreeMap<u32, u64> = samples.iter().filter_map(|s| Some((s.pid, s.ticks?))).collect();
        let (prev, at) = self.prev.replace((cur.clone(), now))?;
        let dt = now.saturating_sub(at);
        let stale = Duration::from_secs(30).max(Duration::from_secs(4 * u64::from(interval)));
        if dt.is_zero() || dt > stale || clk_tck == 0 || ncpu == 0 {
            return None;
        }
        let denom = dt.as_secs_f64() * clk_tck as f64 * ncpu as f64;
        Some(
            cur.iter()
                .filter_map(|(pid, t)| {
                    let p = prev.get(pid)?;
                    let pct = t.saturating_sub(*p) as f64 / denom * 100.0;
                    (pct >= CPU_MIN_PERCENT).then_some((*pid, pct))
                })
                .collect(),
        )
    }

    pub fn reset(&mut self) {
        self.prev = None;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppGroup {
    pub key: AppKey,
    pub value: f64,
    /// comm of the group's largest process (fallback name).
    pub comm: String,
}

/// Sums per app; values under `min` are dropped after grouping.
pub fn group(values: &BTreeMap<u32, f64>, samples: &[ProcSample], min: f64) -> Vec<AppGroup> {
    let mut groups: BTreeMap<AppKey, (f64, f64, String)> = BTreeMap::new();
    for s in samples {
        let Some(v) = values.get(&s.pid) else { continue };
        let key = app_of(s.cgroup.as_deref(), &s.comm, s.pid, s.ppid);
        let slot = groups.entry(key).or_insert((0.0, f64::MIN, String::new()));
        slot.0 += v;
        if *v > slot.1 {
            slot.1 = *v;
            slot.2 = s.comm.clone();
        }
    }
    groups
        .into_iter()
        .filter(|(_, (v, _, _))| *v >= min)
        .map(|(key, (value, _, comm))| AppGroup { key, value, comm })
        .collect()
}

/// Sorted descending; when the sum exceeds `overall` every row is scaled
/// by `overall / sum` (never up); the first `limit` rows.
pub fn reconcile(mut groups: Vec<AppGroup>, overall: f64, limit: usize) -> Vec<AppGroup> {
    groups.sort_by(|a, b| b.value.total_cmp(&a.value).then_with(|| a.key.cmp(&b.key)));
    let sum: f64 = groups.iter().map(|g| g.value).sum();
    if sum > 0.0 && overall.is_finite() && sum > overall {
        let scale = (overall.max(0.0) / sum).min(1.0);
        for g in &mut groups {
            g.value *= scale;
        }
    }
    groups.truncate(limit);
    groups
}

/// Top 30 pids by RSS (the PSS candidates).
pub fn memory_candidates(samples: &[ProcSample]) -> Vec<u32> {
    let mut by_rss: Vec<(u64, u32)> = samples.iter().filter_map(|s| Some((s.rss?, s.pid))).collect();
    by_rss.sort_by(|a, b| b.cmp(a));
    by_rss.into_iter().take(MEMORY_CANDIDATES).map(|(_, pid)| pid).collect()
}

/// PSS where known, else RSS, per pid (bytes).
pub fn memory_values(samples: &[ProcSample]) -> BTreeMap<u32, f64> {
    samples
        .iter()
        .filter_map(|s| Some((s.pid, s.pss.or(s.rss)? as f64)))
        .filter(|(_, v)| *v > 0.0)
        .collect()
}

/// CPU share + GPU share per app, at least 2, capped at 100, top 15.
pub fn energy(cpu: &[AppGroup], gpu: &[AppGroup]) -> Vec<AppGroup> {
    let mut sum: BTreeMap<AppKey, AppGroup> = BTreeMap::new();
    for g in cpu.iter().chain(gpu) {
        sum.entry(g.key.clone())
            .and_modify(|s| s.value += g.value)
            .or_insert_with(|| g.clone());
    }
    let mut out: Vec<AppGroup> = sum
        .into_values()
        .filter(|g| g.value >= ENERGY_MIN)
        .map(|mut g| {
            g.value = g.value.min(100.0);
            g
        })
        .collect();
    out.sort_by(|a, b| b.value.total_cmp(&a.value).then_with(|| a.key.cmp(&b.key)));
    out.truncate(APP_LIMIT);
    out
}

/// One row of an `apps` list (§7.1).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AppItem {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    pub name: String,
    pub value: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(pid: u32, cgroup: &str, comm: &str, ticks: u64) -> ProcSample {
        ProcSample { pid, ppid: 1, uid: 1000, comm: comm.into(), ticks: Some(ticks), cgroup: Some(cgroup.into()), ..Default::default() }
    }

    const BASE: &str = "/user.slice/user-1000.slice/user@1000.service/app.slice/";

    #[test]
    fn stat_with_odd_comm() {
        let s = parse_pid_stat("123 (a) b (c)) S 77 123 123 0 -1 4194304 1 0 0 0 34133 30300 0 0 20 0 1 0 1 0 0").unwrap();
        assert_eq!((s.comm.as_str(), s.ppid, s.ticks), ("a) b (c)", 77, 34133 + 30300));
        assert!(parse_pid_stat("garbage").is_none());
        assert_eq!(parse_cgroup("0::/init.scope\n").as_deref(), Some("/init.scope"));
        assert_eq!(parse_statm_rss("1295299 51609 29235 2 0 100543 0", 4096), Some(51609 * 4096));
        assert_eq!(parse_smaps_pss("Rss:  1 kB\nPss:                 748 kB\n"), Some(748 * 1024));
    }

    #[test]
    fn apps_come_from_the_deepest_unit() {
        let k = |cg: &str| app_of(Some(&format!("{BASE}{cg}")), "x", 100, 1);
        assert_eq!(k("app-gnome-copyq-2904.scope"), AppKey::App("copyq".into()));
        assert_eq!(k("app-com.anthropic.Claude-3196.scope"), AppKey::App("com.anthropic.Claude".into()));
        assert_eq!(
            k("app-gnome-org.gnome.Evolution\\x2dalarm\\x2dnotify-2442.scope"),
            AppKey::App("org.gnome.Evolution-alarm-notify".into())
        );
        assert_eq!(
            k("app-org.gnome.Terminal.slice/vte-spawn-1b2c3d4e-0000-1111-2222-333344445555.scope"),
            AppKey::App("org.gnome.Terminal".into())
        );
        assert_eq!(k("app-gnome-org.gnome.Nautilus@a1b2.service"), AppKey::App("org.gnome.Nautilus".into()));
        assert_eq!(
            k("snap.firefox.firefox-1b2c3d4e-0000-1111-2222-333344445555.scope"),
            AppKey::App("firefox_firefox".into())
        );
        assert_eq!(
            k("snap.snapd-desktop-integration.snapd-desktop-integration.service"),
            AppKey::App("snapd-desktop-integration_snapd-desktop-integration".into())
        );
        let shell = "/user.slice/user-1000.slice/user@1000.service/session.slice/org.gnome.Shell@wayland.service";
        assert_eq!(app_of(Some(shell), "gnome-shell", 2210, 1), AppKey::Exe("gnome-shell".into()));
        assert_eq!(app_of(Some("/"), "kworker/0:1", 3, 2), AppKey::Kernel);
        assert_eq!(AppKey::App("a".into()).key(), "app:a");
        assert_eq!(AppKey::Kernel.key(), "kernel");
    }

    #[test]
    fn cpu_share_is_of_the_whole_machine() {
        let mut m = ProcessMeter::default();
        let s = |t: u64| Duration::from_secs(t);
        assert_eq!(m.update(&[sample(10, "/", "a", 0), sample(11, "/", "b", 0)], s(0), 100, 12, 2), None);
        let out = m.update(&[sample(10, "/", "a", 1200), sample(11, "/", "b", 0)], s(2), 100, 12, 2).unwrap();
        assert!((out[&10] - 50.0).abs() < 1e-9); // 1200 ticks / (2 s × 100 × 12) × 100
        assert!(!out.contains_key(&11)); // under 0.01 %
        assert_eq!(m.update(&[sample(10, "/", "a", 1300)], s(40), 100, 12, 2), None); // stale
    }

    #[test]
    fn grouping_and_scaling() {
        let samples = vec![
            sample(1, &format!("{BASE}app-org.gnome.Terminal.slice/vte-spawn-x.scope"), "yes", 0),
            sample(2, &format!("{BASE}app-org.gnome.Terminal.slice/vte-spawn-y.scope"), "yes", 0),
            sample(3, &format!("{BASE}app-gnome-copyq-1.scope"), "copyq", 0),
        ];
        let values = BTreeMap::from([(1, 40.0), (2, 38.0), (3, 0.001)]);
        let groups = group(&values, &samples, CPU_MIN_PERCENT);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].key, AppKey::App("org.gnome.Terminal".into()));
        assert_eq!(groups[0].comm, "yes");
        let scaled = reconcile(groups.clone(), 60.0, APP_LIMIT);
        assert!((scaled[0].value - 60.0).abs() < 1e-9);
        let same = reconcile(groups, 90.0, APP_LIMIT);
        assert!((same[0].value - 78.0).abs() < 1e-9); // never scaled up
    }

    #[test]
    fn memory_candidates_and_values() {
        let mut v: Vec<ProcSample> = (0..40)
            .map(|i| ProcSample { pid: i, rss: Some(u64::from(i) * 1000), ..Default::default() })
            .collect();
        v[39].pss = Some(10);
        let c = memory_candidates(&v);
        assert_eq!(c.len(), 30);
        assert_eq!(c[0], 39);
        let m = memory_values(&v);
        assert_eq!(m[&39], 10.0);
        assert_eq!(m[&38], 38000.0);
        assert!(!m.contains_key(&0));
    }

    #[test]
    fn energy_adds_cpu_and_gpu_and_filters() {
        let g = |id: &str, v: f64| AppGroup { key: AppKey::App(id.into()), value: v, comm: id.into() };
        let out = energy(&[g("a", 1.5), g("b", 95.0), g("c", 1.0)], &[g("a", 1.0), g("b", 20.0)]);
        let got: Vec<_> = out.iter().map(|x| (x.key.key(), x.value)).collect();
        assert_eq!(got, [("app:b".to_string(), 100.0), ("app:a".to_string(), 2.5)]);
    }
}
```

Run: `cargo test -p ubikit-core monitor::procs` → PASS.

- [ ] **Step 6: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikit-core --all-targets -- -D warnings
cargo test -p ubikit-core monitor::
git add crates/ubikit-core/src/monitor/network.rs crates/ubikit-core/src/monitor/disk.rs \
  crates/ubikit-core/src/monitor/power.rs crates/ubikit-core/src/monitor/procs.rs
git commit -m "feat(monitor): parse network, disk, power and process readings

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 6: HTTP/1.1 yanıt çözümleyici ve hız testi durum makinesi

Spec §4.10, D5, D6; Vorssaint `SpeedTestTests` karşılıkları. Taşıma (TLS soketi) Görev 9'da, yürütücü Görev 11'dedir; burada yalnızca saf kurallar. **Paralel grup A.**

**Files:**
- Modify: `crates/ubikit-core/src/monitor/http.rs`, `monitor/speedtest.rs`

**Interfaces:**
- Consumes: `monitor::round1` (Görev 1).
- Produces (`monitor::http`):
  ```rust
  pub const MAX_HEAD: usize = 16 * 1024;
  #[derive(Clone, Debug, PartialEq, thiserror::Error)]
  pub enum HttpError { Timeout, Connect(String), Tls(String), Io(String), Protocol(String), Status(u16), Cancelled }
  pub fn request(method: &str, path: &str, host: &str, user_agent: &str, body: Option<(&str /*content type*/, u64 /*length*/)>) -> String;
  pub enum Framing { Length(u64), Chunked, UntilClose }
  pub struct Head { pub status: u16, pub framing: Framing, pub close: bool }
  pub struct Progress { pub head: Option<Head>, pub body: u64, pub complete: bool }
  pub struct ResponseReader { .. }
  impl ResponseReader { pub fn new() -> Self; pub fn head(&self) -> Option<&Head>; pub fn body_bytes(&self) -> u64;
                        pub fn is_complete(&self) -> bool; pub fn feed(&mut self, &[u8]) -> Result<Progress, HttpError>;
                        pub fn eof(&mut self) -> Result<Progress, HttpError> }
  ```
- Produces (`monitor::speedtest`):
  ```rust
  pub const HOST: &str = "speed.cloudflare.com"; pub const PORT: u16 = 443;
  pub const LATENCY_PINGS: usize = 5; pub const DOWNLOAD_WINDOW: Duration /*5 s*/; pub const UPLOAD_WINDOW: Duration /*5 s*/;
  pub const REQUEST_TIMEOUT: Duration /*20 s*/; pub const DOWNLOAD_BYTES: u64 = 90_000_000;
  pub const UPLOAD_BYTES: u64 = 100_000_000; pub const UPLOAD_CHUNK: usize = 65_536; pub const UP_PATH: &str = "/__up";
  pub fn down_path(bytes: u64) -> String;
  pub enum Phase { Idle, Latency, Download, Upload, Done, Failed }   // as_str
  pub struct SpeedResult { pub latency_ms: Option<u32>, pub down_mbps: Option<f64>, pub up_mbps: Option<f64> }
  pub enum SpeedEvent { Latency(u32), Downloaded(f64), Uploaded(f64), Failed(String) }
  pub struct SpeedTestMachine { .. }
  impl SpeedTestMachine { pub fn start(&mut self) -> Option<u64>; pub fn running(&self) -> bool; pub fn phase(&self) -> Phase;
                          pub fn token(&self) -> u64; pub fn cancel(&mut self); pub fn report(&mut self, token: u64, SpeedEvent) -> bool;
                          pub fn result(&self) -> &SpeedResult; pub fn to_json(&self) -> serde_json::Value }
  pub fn mbps(bytes: u64, elapsed: Duration) -> Option<f64>;
  pub fn upload_sent(written: u64, unsent: u64) -> u64;
  ```

- [ ] **Step 1: `http.rs` testleri (önce)**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_carry_only_the_documented_headers() {
        assert_eq!(
            request("GET", "/__down?bytes=0", "speed.cloudflare.com", "Ubikit/0.1.0", None),
            "GET /__down?bytes=0 HTTP/1.1\r\nHost: speed.cloudflare.com\r\nUser-Agent: Ubikit/0.1.0\r\n\
Accept: */*\r\nConnection: keep-alive\r\n\r\n"
        );
        let up = request("POST", "/__up", "h", "U", Some(("application/octet-stream", 100)));
        assert!(up.ends_with("Content-Type: application/octet-stream\r\nContent-Length: 100\r\n\r\n"));
    }

    #[test]
    fn content_length_body_is_counted_without_headers() {
        let mut r = ResponseReader::new();
        let p = r.feed(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nX: y\r\n\r\n12345").unwrap();
        assert_eq!(p.head.as_ref().map(|h| (h.status, h.framing)), Some((200, Framing::Length(10))));
        assert_eq!((p.body, p.complete), (5, false));
        let p = r.feed(b"67890").unwrap();
        assert_eq!((p.head, p.body, p.complete), (None, 5, true));
        assert_eq!(r.body_bytes(), 10);
        assert!(r.is_complete());
    }

    #[test]
    fn empty_bodies_complete_at_the_head() {
        let mut r = ResponseReader::new();
        let p = r.feed(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
        assert!(p.complete && p.body == 0);
        let mut nc = ResponseReader::new();
        assert!(nc.feed(b"HTTP/1.1 204 No Content\r\n\r\n").unwrap().complete);
    }

    #[test]
    fn chunked_counts_only_data_and_survives_splits() {
        let wire = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4;ext=1\r\nWiki\r\n6\r\npedia \r\n0\r\nTrailer: x\r\n\r\n";
        // Byte by byte, the worst split.
        let mut r = ResponseReader::new();
        let mut body = 0;
        let mut complete = false;
        for b in wire.iter() {
            let p = r.feed(std::slice::from_ref(b)).unwrap();
            body += p.body;
            complete |= p.complete;
        }
        assert_eq!((body, complete), (10, true));
        assert_eq!(r.head().unwrap().framing, Framing::Chunked);
    }

    #[test]
    fn interim_responses_are_skipped() {
        let mut r = ResponseReader::new();
        let p = r
            .feed(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .unwrap();
        assert_eq!(p.head.unwrap().status, 200);
        assert!(p.complete);
    }

    #[test]
    fn until_close_ends_at_eof_and_early_eof_fails() {
        let mut r = ResponseReader::new();
        let p = r.feed(b"HTTP/1.0 200 OK\r\nConnection: close\r\n\r\nabc").unwrap();
        assert_eq!((p.body, p.complete), (3, false));
        assert!(p.head.unwrap().close);
        assert!(r.eof().unwrap().complete);
        let mut short = ResponseReader::new();
        short.feed(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc").unwrap();
        assert!(matches!(short.eof(), Err(HttpError::Protocol(_))));
    }

    #[test]
    fn error_statuses_are_reported_not_hidden() {
        let mut r = ResponseReader::new();
        let p = r.feed(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 4\r\n\r\nbusy").unwrap();
        assert_eq!(p.head.unwrap().status, 503);
    }

    #[test]
    fn garbage_and_huge_heads_are_errors() {
        let mut r = ResponseReader::new();
        assert!(matches!(r.feed(b"SSH-2.0-OpenSSH\r\n\r\n"), Err(HttpError::Protocol(_))));
        let mut big = ResponseReader::new();
        let mut head = b"HTTP/1.1 200 OK\r\n".to_vec();
        head.extend(std::iter::repeat_n(b'a', MAX_HEAD + 1));
        assert!(matches!(big.feed(&head), Err(HttpError::Protocol(_))));
        let mut bad_chunk = ResponseReader::new();
        assert!(bad_chunk
            .feed(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n")
            .is_err());
    }
}
```

Run: `cargo test -p ubikit-core monitor::http` → derleme hatası.

- [ ] **Step 2: `http.rs` uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The minimal HTTP/1.1 the speed test needs (§4.10): a request builder and
//! an incremental response reader that counts body bytes without keeping
//! them. Status line, ≤ 16 KiB of headers, 1xx skipped; framing by
//! Content-Length, chunked (only data bytes count) or connection close.

pub const MAX_HEAD: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum HttpError {
    #[error("timed out")]
    Timeout,
    #[error("cannot connect: {0}")]
    Connect(String),
    #[error("TLS: {0}")]
    Tls(String),
    #[error("I/O: {0}")]
    Io(String),
    #[error("malformed response: {0}")]
    Protocol(String),
    #[error("HTTP status {0}")]
    Status(u16),
    #[error("cancelled")]
    Cancelled,
}

/// Host, User-Agent, Accept and keep-alive only: no cookies, no identity.
pub fn request(method: &str, path: &str, host: &str, user_agent: &str, body: Option<(&str, u64)>) -> String {
    let mut r = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {user_agent}\r\nAccept: */*\r\nConnection: keep-alive\r\n"
    );
    if let Some((content_type, length)) = body {
        r.push_str(&format!("Content-Type: {content_type}\r\nContent-Length: {length}\r\n"));
    }
    r.push_str("\r\n");
    r
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    Length(u64),
    Chunked,
    UntilClose,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub status: u16,
    pub framing: Framing,
    /// `Connection: close` (or HTTP/1.0 without keep-alive).
    pub close: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// The final (non-1xx) head, on the feed that completed it.
    pub head: Option<Head>,
    /// Body bytes consumed by this call.
    pub body: u64,
    /// The response ended during this call.
    pub complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Head,
    Data(u64),
    UntilClose,
    ChunkSize,
    ChunkData(u64),
    ChunkEnd,
    Trailer,
    Done,
}

#[derive(Debug)]
pub struct ResponseReader {
    state: State,
    buf: Vec<u8>,
    head: Option<Head>,
    body: u64,
}

impl Default for ResponseReader {
    fn default() -> Self {
        Self::new()
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn protocol(what: &str) -> HttpError {
    HttpError::Protocol(what.to_string())
}

fn parse_head(bytes: &[u8]) -> Result<Head, HttpError> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") {
        return Err(protocol("not an HTTP/1.x status line"));
    }
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|s| (100..600).contains(s))
        .ok_or_else(|| protocol("bad status code"))?;
    let (mut length, mut chunked, mut close) = (None, false, version == "HTTP/1.0");
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => {
                length = Some(value.parse::<u64>().map_err(|_| protocol("bad Content-Length"))?)
            }
            "transfer-encoding" => chunked |= value.to_ascii_lowercase().contains("chunked"),
            "connection" => {
                let v = value.to_ascii_lowercase();
                close = v.contains("close") || (close && !v.contains("keep-alive"));
            }
            _ => {}
        }
    }
    let framing = if (100..200).contains(&status) || status == 204 || status == 304 {
        Framing::Length(0)
    } else if chunked {
        Framing::Chunked
    } else if let Some(n) = length {
        Framing::Length(n)
    } else {
        Framing::UntilClose
    };
    Ok(Head { status, framing, close })
}

impl ResponseReader {
    pub fn new() -> Self {
        ResponseReader { state: State::Head, buf: Vec::new(), head: None, body: 0 }
    }

    pub fn head(&self) -> Option<&Head> {
        self.head.as_ref()
    }

    pub fn body_bytes(&self) -> u64 {
        self.body
    }

    pub fn is_complete(&self) -> bool {
        self.state == State::Done
    }

    fn take_line(&mut self) -> Result<Option<String>, HttpError> {
        match find(&self.buf, b"\r\n") {
            Some(end) => {
                let line = String::from_utf8_lossy(&self.buf[..end]).into_owned();
                self.buf.drain(..end + 2);
                Ok(Some(line))
            }
            None if self.buf.len() > MAX_HEAD => Err(protocol("line too long")),
            None => Ok(None),
        }
    }

    fn consume(&mut self, left: u64, p: &mut Progress) -> u64 {
        let take = (self.buf.len() as u64).min(left);
        self.buf.drain(..take as usize);
        p.body += take;
        self.body += take;
        left - take
    }

    pub fn feed(&mut self, data: &[u8]) -> Result<Progress, HttpError> {
        self.buf.extend_from_slice(data);
        let mut p = Progress::default();
        loop {
            match self.state {
                State::Done => {
                    self.buf.clear();
                    return Ok(p);
                }
                State::Head => {
                    let Some(end) = find(&self.buf, b"\r\n\r\n") else {
                        if self.buf.len() > MAX_HEAD {
                            return Err(protocol("header too large"));
                        }
                        if self.buf.len() >= 8 && !self.buf.starts_with(b"HTTP/1.") {
                            return Err(protocol("not an HTTP/1.x response"));
                        }
                        return Ok(p);
                    };
                    if end > MAX_HEAD {
                        return Err(protocol("header too large"));
                    }
                    let head = parse_head(&self.buf[..end])?;
                    self.buf.drain(..end + 4);
                    if (100..200).contains(&head.status) {
                        continue;
                    }
                    self.state = match head.framing {
                        Framing::Length(0) => State::Done,
                        Framing::Length(n) => State::Data(n),
                        Framing::Chunked => State::ChunkSize,
                        Framing::UntilClose => State::UntilClose,
                    };
                    if self.state == State::Done {
                        p.complete = true;
                    }
                    self.head = Some(head.clone());
                    p.head = Some(head);
                }
                State::Data(left) => {
                    if self.buf.is_empty() {
                        return Ok(p);
                    }
                    let left = self.consume(left, &mut p);
                    if left == 0 {
                        self.state = State::Done;
                        p.complete = true;
                    } else {
                        self.state = State::Data(left);
                    }
                }
                State::UntilClose => {
                    self.consume(u64::MAX, &mut p);
                    return Ok(p);
                }
                State::ChunkSize => {
                    let Some(line) = self.take_line()? else { return Ok(p) };
                    let size = line.split(';').next().unwrap_or_default().trim();
                    let n = u64::from_str_radix(size, 16).map_err(|_| protocol("bad chunk size"))?;
                    self.state = if n == 0 { State::Trailer } else { State::ChunkData(n) };
                }
                State::ChunkData(left) => {
                    if self.buf.is_empty() {
                        return Ok(p);
                    }
                    let left = self.consume(left, &mut p);
                    self.state = if left == 0 { State::ChunkEnd } else { State::ChunkData(left) };
                }
                State::ChunkEnd => {
                    if self.buf.len() < 2 {
                        return Ok(p);
                    }
                    if &self.buf[..2] != b"\r\n" {
                        return Err(protocol("missing CRLF after chunk"));
                    }
                    self.buf.drain(..2);
                    self.state = State::ChunkSize;
                }
                State::Trailer => {
                    let Some(line) = self.take_line()? else { return Ok(p) };
                    if line.is_empty() {
                        self.state = State::Done;
                        p.complete = true;
                    }
                }
            }
        }
    }

    /// The peer closed the connection.
    pub fn eof(&mut self) -> Result<Progress, HttpError> {
        match self.state {
            State::UntilClose => {
                self.state = State::Done;
                Ok(Progress { head: None, body: 0, complete: true })
            }
            State::Done => Ok(Progress::default()),
            _ => Err(protocol("connection closed before the response ended")),
        }
    }
}
```

Run: `cargo test -p ubikit-core monitor::http` → PASS.

- [ ] **Step 3: `speedtest.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Speed test phases (§4.10, D5): latency → download → upload → done |
//! failed. Each run has a token; callbacks with an older token are ignored,
//! so a cancelled or timed-out step can never publish. Results are shown
//! only when the whole test finished.

use std::time::Duration;

use serde_json::{json, Value};

use super::num1;

pub const HOST: &str = "speed.cloudflare.com";
pub const PORT: u16 = 443;
pub const LATENCY_PINGS: usize = 5;
pub const DOWNLOAD_WINDOW: Duration = Duration::from_secs(5);
pub const UPLOAD_WINDOW: Duration = Duration::from_secs(5);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
pub const DOWNLOAD_BYTES: u64 = 90_000_000;
pub const UPLOAD_BYTES: u64 = 100_000_000;
pub const UPLOAD_CHUNK: usize = 64 * 1024;
pub const UP_PATH: &str = "/__up";

pub fn down_path(bytes: u64) -> String {
    format!("/__down?bytes={bytes}")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Latency,
    Download,
    Upload,
    Done,
    Failed,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Latency => "latency",
            Phase::Download => "download",
            Phase::Upload => "upload",
            Phase::Done => "done",
            Phase::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpeedResult {
    pub latency_ms: Option<u32>,
    pub down_mbps: Option<f64>,
    pub up_mbps: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpeedEvent {
    Latency(u32),
    Downloaded(f64),
    Uploaded(f64),
    /// Reason for the debug log; never shown.
    Failed(String),
}

#[derive(Clone, Debug, Default)]
pub struct SpeedTestMachine {
    phase: Phase,
    token: u64,
    partial: SpeedResult,
    result: SpeedResult,
}

impl SpeedTestMachine {
    /// Starts a run; `None` while one is running (the click is ignored).
    pub fn start(&mut self) -> Option<u64> {
        if self.running() {
            return None;
        }
        self.token += 1;
        self.phase = Phase::Latency;
        self.partial = SpeedResult::default();
        self.result = SpeedResult::default();
        Some(self.token)
    }

    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Latency | Phase::Download | Phase::Upload)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn token(&self) -> u64 {
        self.token
    }

    /// Back to idle with no result; late callbacks of the run are ignored.
    pub fn cancel(&mut self) {
        self.token += 1;
        self.phase = Phase::Idle;
        self.partial = SpeedResult::default();
        self.result = SpeedResult::default();
    }

    /// Applies a step's outcome; `false` when stale or out of order.
    pub fn report(&mut self, token: u64, ev: SpeedEvent) -> bool {
        if token != self.token || !self.running() {
            return false;
        }
        match (self.phase, ev) {
            (Phase::Latency, SpeedEvent::Latency(ms)) => {
                self.partial.latency_ms = Some(ms);
                self.phase = Phase::Download;
            }
            (Phase::Download, SpeedEvent::Downloaded(m)) => {
                self.partial.down_mbps = Some(m);
                self.phase = Phase::Upload;
            }
            (Phase::Upload, SpeedEvent::Uploaded(m)) => {
                self.partial.up_mbps = Some(m);
                self.result = std::mem::take(&mut self.partial);
                self.phase = Phase::Done;
            }
            (_, SpeedEvent::Failed(_)) => {
                self.partial = SpeedResult::default();
                self.result = SpeedResult::default();
                self.phase = Phase::Failed;
            }
            _ => return false,
        }
        true
    }

    pub fn result(&self) -> &SpeedResult {
        &self.result
    }

    /// `speed_test` object of the network state (§7.4).
    pub fn to_json(&self) -> Value {
        json!({
            "phase": self.phase.as_str(),
            "down_mbps": num1(self.result.down_mbps),
            "up_mbps": num1(self.result.up_mbps),
            "latency_ms": self.result.latency_ms,
            "endpoint": HOST,
        })
    }
}

pub fn mbps(bytes: u64, elapsed: Duration) -> Option<f64> {
    let secs = elapsed.as_secs_f64();
    (secs > 0.0).then(|| bytes as f64 * 8.0 / secs / 1e6)
}

/// Written bytes minus what still waits in the kernel send queue (D6).
pub fn upload_sent(written: u64, unsent: u64) -> u64 {
    written.saturating_sub(unsent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_run_reaches_done_and_shows_results() {
        let mut m = SpeedTestMachine::default();
        assert_eq!(m.to_json()["phase"], "idle");
        let t = m.start().unwrap();
        assert!(m.start().is_none());
        assert!(m.report(t, SpeedEvent::Latency(12)));
        // Partial results are never published.
        assert_eq!(m.to_json()["latency_ms"], Value::Null);
        assert!(m.report(t, SpeedEvent::Downloaded(93.43)));
        assert!(m.report(t, SpeedEvent::Uploaded(41.2)));
        let j = m.to_json();
        assert_eq!(
            j,
            json!({"phase": "done", "down_mbps": 93.4, "up_mbps": 41.2, "latency_ms": 12, "endpoint": "speed.cloudflare.com"})
        );
        assert!(m.start().is_some()); // "Test again"
    }

    #[test]
    fn a_failure_in_any_phase_fails_without_partial_results() {
        for steps in 0..3 {
            let mut m = SpeedTestMachine::default();
            let t = m.start().unwrap();
            let events = [SpeedEvent::Latency(10), SpeedEvent::Downloaded(50.0)];
            for e in events.iter().take(steps) {
                assert!(m.report(t, e.clone()));
            }
            assert!(m.report(t, SpeedEvent::Failed("HTTP status 503".into())));
            assert_eq!(m.phase(), Phase::Failed);
            assert_eq!(m.result(), &SpeedResult::default());
        }
    }

    #[test]
    fn stale_tokens_and_out_of_order_events_are_ignored() {
        let mut m = SpeedTestMachine::default();
        let t = m.start().unwrap();
        m.cancel();
        assert_eq!(m.phase(), Phase::Idle);
        assert!(!m.report(t, SpeedEvent::Latency(5)));
        let t2 = m.start().unwrap();
        assert_ne!(t, t2);
        assert!(!m.report(t2, SpeedEvent::Uploaded(1.0)));
        assert!(!m.report(t, SpeedEvent::Failed("late".into())));
        assert_eq!(m.phase(), Phase::Latency);
    }

    #[test]
    fn throughput_and_send_queue() {
        assert_eq!(mbps(12_500_000, Duration::from_secs(1)), Some(100.0));
        assert_eq!(mbps(1, Duration::ZERO), None);
        assert_eq!(upload_sent(10_000_000, 2_500_000), 7_500_000);
        assert_eq!(upload_sent(10, 20), 0);
        assert_eq!(down_path(DOWNLOAD_BYTES), "/__down?bytes=90000000");
    }
}
```

Run: `cargo test -p ubikit-core monitor::speedtest` → PASS.

- [ ] **Step 4: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikit-core --all-targets -- -D warnings
cargo test -p ubikit-core monitor::
git add crates/ubikit-core/src/monitor/http.rs crates/ubikit-core/src/monitor/speedtest.rs
git commit -m "feat(monitor): add the HTTP/1.1 reader and the speed test state machine

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 7: Servis sözleşmeleri — kaynak trait'leri, okuma tipleri, `FakeSystem`, kiralamalar

Spec §6.2, §6.3, §6.5, §7.9. Bu görev `ubikitd` içinde ölçüm katmanının sözleşmesini kurar: hub (Görev 8), gerçek kaynaklar (Görev 9) ve özellikler (Görev 10–11) yalnız buradaki adları kullanır. Ayrıca `audio/testing.rs` → `testing.rs` taşınır. Görev 3–6 bitmiş olmalı.

**Files:**
- Create: `crates/ubikitd/src/metrics/mod.rs`, `metrics/fake.rs`, `metrics/leases.rs`
- Create (iskelet, SPDX + `//!` satırı): `metrics/{hub,procfs,nvidia,upower,udisks,notify,http,helper,speed}.rs`
- Move: `crates/ubikitd/src/audio/testing.rs` → `crates/ubikitd/src/testing.rs` (`git mv`)
- Modify: `crates/ubikitd/src/audio/mod.rs` (`pub mod testing;` kaldır), `crates/ubikitd/src/main.rs` (`mod testing;`, `#[allow(dead_code)] mod metrics;`), `crates/ubikitd/src/app.rs` (`crate::audio::testing::` → `crate::testing::`)

**Interfaces:**
- Consumes: Görev 1–6'nın çekirdek tipleri (`ubikit_core::monitor::{…}`).
- Produces (`crate::metrics`):
  ```rust
  pub enum SourceError { NotFound, Denied, NotAuthorized, Unavailable(String), Failed(String) }
  pub enum GrantError { Missing, Denied, Cancelled, Failed(String) }
  pub trait Clock { fn now(&self) -> Mono; fn sleep(&self, d: Duration) -> LocalBoxFuture<'static, ()>; }
  pub struct MonotonicClock;                       // Instant tabanlı, sleep = glib::timeout_future
  pub struct ProcWant { pub cpu: bool, pub memory: bool }
  pub trait SystemSource { … aşağıdaki 28 yöntem … }
  #[async_trait(?Send)] pub trait PowerSource { connect, disconnect, connected, snapshot, set_listener }
  #[async_trait(?Send)] pub trait DiskService { smart(&str) -> Result<Option<SmartView>, SourceError>; eject(&str) -> Result<(), SourceError>; release() }
  #[async_trait(?Send)] pub trait PrivilegedSource { status, grant, revoke, read_power, read_disk_health }
  #[async_trait(?Send)] pub trait HttpConn { write_all, read, unsent, close }
  #[async_trait(?Send)] pub trait SpeedTransport { connect(&self, host, port) -> Result<Box<dyn HttpConn>, HttpError> }
  #[async_trait(?Send)] pub trait Notifier { notify(&self, title, body) -> Result<(), String> }
  pub trait Ticker { fn every(&self, Duration, Box<dyn Fn()>) -> TickHandle; fn once(&self, Duration, Box<dyn FnOnce()>) -> TickHandle; }
  pub struct TickHandle;  pub struct GlibTicker;  pub struct NullTicker;  #[cfg(test)] pub struct ManualTicker;   // periods, live_every, pending_once()
  pub trait Spawner { fn spawn(&self, LocalBoxFuture<'static, ()>); }  pub struct GlibSpawner;  #[cfg(test)] pub struct QueueSpawner;   // run()
  #[derive(Clone)] pub struct Sources { clock, system, power, disks, helper, speed, notifier, ticker, spawner }
  pub struct Readings { cpu: CpuReadings, gpu: GpuReadings, memory: MemoryReadings, network: NetworkReadings,
                        disk: DiskReadings, power: PowerReadings, usb: UsbReadings, access: AccessView }
  pub struct AppsReading { measuring: bool, items: Vec<AppItem> }   + to_json()
  ```
- Produces (`crate::metrics::fake`): `SYSTEM_OPS`, `FakeSnapshot`, `FakeUpower`, `FakeUdisks`, `FakeHelper`, `SpeedStep`, `FakeCall {op, detail}`, `FakeSystem` (`new(FakeSnapshot) -> Rc<Self>`, `from_json(&str) -> Rc<Self>`, `apply_op(&Value) -> Result<(), String>`, `set(&Value)`, `advance(Duration)`, `snapshot_json()`, `take_calls()`), `merge_patch(&mut Value, &Value)`, `Sources::fake(&Rc<FakeSystem>) -> Sources` (`NullTicker` + `GlibSpawner`; birim testleri `ticker`/`spawner` alanlarını `ManualTicker`/`QueueSpawner` ile değiştirir).
- Produces (`crate::metrics::leases`): `PutOutcome {New, Changed, Refreshed}`, `LeaseTable` (`put`, `remove`, `remove_family`, `expire`, `leases`, `next_expiry`, `has_ui`, `has_need`).

- [ ] **Step 1: Test nesnesini taşı**

```bash
git mv crates/ubikitd/src/audio/testing.rs crates/ubikitd/src/testing.rs
```

`testing.rs` başlık yorumu: `//! io.github.furkan.Ubikit1.Testing: drives the fake audio backend and the fake system sources from D-Bus tests. Registered only with UBIKIT_AUDIO_BACKEND=fake or UBIKIT_SYSTEM_SOURCE=fake.` `audio/mod.rs`'ten `pub mod testing;` satırını sil; `main.rs`'e `mod testing;` ekle; `app.rs`'te `crate::audio::testing::PATH` ve `crate::audio::testing::Testing` → `crate::testing::…`. 

Run: `cargo test -p ubikitd --bin ubikitd` → mevcut testler PASS.

- [ ] **Step 2: `metrics/mod.rs`**

`main.rs`'e (alfabetik):

```rust
// Task 13 wires the monitor features up.
#[allow(dead_code)]
mod metrics;
```

`crates/ubikitd/src/metrics/mod.rs`:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Where system readings come from (spec §6.3) and what the hub keeps of
//! them. Everything runs on the main thread; slow work is async and never
//! awaited by the runtime.

pub mod fake;
pub mod helper;
pub mod http;
pub mod hub;
pub mod leases;
pub mod notify;
pub mod nvidia;
pub mod procfs;
pub mod speed;
pub mod udisks;
pub mod upower;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use serde_json::{json, Value};
use ubikit_core::monitor::access::{access_for, Access, Capability, HelperStatus, Reason};
use ubikit_core::monitor::cpu::CoreGroup;
use ubikit_core::monitor::disk::{BlockInfo, FsStat, SmartView, VolumeView};
use ubikit_core::monitor::gpu::{DrmClientSample, GpuInfo, GpuView, NvidiaReading};
use ubikit_core::monitor::http::HttpError;
use ubikit_core::monitor::memory::{MemoryView, Pressure};
use ubikit_core::monitor::network::{Address, IfaceInfo};
use ubikit_core::monitor::power::{
    AdapterView, BatteryView, Peripheral, PowerDomains, PowerOrigin, PowerView, UcsiReading,
};
use ubikit_core::monitor::procs::{AppItem, ProcSample};
use ubikit_core::monitor::thermal::HwmonReading;
use ubikit_core::monitor::usb::{UsbDevice, UsbView};
use ubikit_core::monitor::Mono;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SourceError {
    #[error("not found")]
    NotFound,
    #[error("permission denied")]
    Denied,
    #[error("not authorized")]
    NotAuthorized,
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("{0}")]
    Failed(String),
}

impl From<std::io::Error> for SourceError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::NotFound => SourceError::NotFound,
            std::io::ErrorKind::PermissionDenied => SourceError::Denied,
            _ => SourceError::Failed(e.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum GrantError {
    #[error("the administrator helper is not installed")]
    Missing,
    #[error("authorization was denied")]
    Denied,
    #[error("authorization was cancelled")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}

/// CLOCK_MONOTONIC plus a sleep that the fake clock can skip.
pub trait Clock {
    fn now(&self) -> Mono;
    fn sleep(&self, d: Duration) -> LocalBoxFuture<'static, ()>;
}

pub struct MonotonicClock {
    origin: Instant,
}

impl MonotonicClock {
    pub fn new() -> Self {
        MonotonicClock {
            origin: Instant::now(),
        }
    }
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for MonotonicClock {
    fn now(&self) -> Mono {
        self.origin.elapsed()
    }

    fn sleep(&self, d: Duration) -> LocalBoxFuture<'static, ()> {
        Box::pin(glib::timeout_future(d))
    }
}

/// What a process scan must read besides pid, ppid, uid, comm and cgroup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcWant {
    /// utime + stime from `stat`.
    pub cpu: bool,
    /// RSS for all, PSS for the user's own top 30 by RSS.
    pub memory: bool,
}

/// Fast synchronous procfs/sysfs reads (spec §6.3). Text methods return the
/// raw file so the core parsers are the only parsers.
pub trait SystemSource {
    fn proc_stat(&self) -> Result<String, SourceError>;
    fn uptime(&self) -> Option<f64>;
    fn meminfo(&self) -> Result<String, SourceError>;
    fn psi_memory(&self) -> Option<String>;
    /// Sum of zram `compr_data_size`, bytes.
    fn zram_compressed(&self) -> Option<u64>;
    fn zswap_enabled(&self) -> bool;
    /// Hwmon readings; a runtime-suspended GPU is marked `asleep` unread.
    fn hwmons(&self) -> Vec<HwmonReading>;
    /// `(type, °C)` of /sys/class/thermal/thermal_zone*.
    fn thermal_zones(&self) -> Vec<(String, f64)>;
    /// `/sys/devices/cpu_core/cpus` and `cpu_atom/cpus`.
    fn cpu_topology(&self) -> (Option<String>, Option<String>);
    fn gpus(&self) -> Vec<GpuInfo>;
    fn nvidia(&self) -> Vec<NvidiaReading>;
    fn nvidia_available(&self) -> bool;
    /// Starts or stops the nvidia-smi stream (no-op without the tool).
    fn set_nvidia_active(&self, on: bool, interval_ms: u32);
    /// fdinfo of the user's own DRM clients.
    fn drm_clients(&self) -> Vec<DrmClientSample>;
    fn net_dev(&self) -> Result<String, SourceError>;
    fn interfaces(&self) -> Vec<IfaceInfo>;
    fn mountinfo(&self) -> Result<String, SourceError>;
    fn statvfs(&self, mount: &str) -> Result<FsStat, SourceError>;
    fn block_devices(&self) -> Vec<BlockInfo>;
    fn diskstats(&self) -> Result<String, SourceError>;
    fn processes(&self, want: ProcWant) -> Vec<ProcSample>;
    fn usb_devices(&self) -> Vec<UsbView>;
    fn ucsi_supplies(&self) -> Vec<UcsiReading>;
    /// A `psys` or `package-*` powercap zone exists (names are world-readable).
    fn rapl_present(&self) -> bool;
    fn smartctl_present(&self) -> bool;
    fn ncpu(&self) -> usize;
    fn clk_tck(&self) -> u64;
}

/// UPower (system bus), cached and kept current by its signals.
#[async_trait(?Send)]
pub trait PowerSource {
    async fn connect(&self) -> Result<(), SourceError>;
    fn disconnect(&self);
    fn connected(&self) -> bool;
    /// Devices and the display device; `ucsi` stays empty here.
    fn snapshot(&self) -> PowerView;
    /// Called after a device property changed or a device came or went.
    fn set_listener(&self, on_change: Box<dyn Fn()>);
}

/// UDisks2 (system bus).
#[async_trait(?Send)]
pub trait DiskService {
    /// SMART of a whole disk (`sdb`, `nvme0n1`); `Ok(None)` when it has none.
    async fn smart(&self, disk: &str) -> Result<Option<SmartView>, SourceError>;
    /// Unmounts every file system of the drive behind `device`
    /// (`/dev/sdc1`), then `Drive.Eject`, falling back to `PowerOff`.
    async fn eject(&self, device: &str) -> Result<(), SourceError>;
    /// Drops the system bus connection until the next call.
    fn release(&self);
}

/// The privileged helper (§9).
#[async_trait(?Send)]
pub trait PrivilegedSource {
    async fn status(&self) -> HelperStatus;
    /// Interactive polkit check, at most 120 s.
    async fn grant(&self, cap: Capability) -> Result<(), GrantError>;
    async fn revoke(&self, cap: Capability) -> Result<(), SourceError>;
    async fn read_power(&self) -> Result<PowerDomains, SourceError>;
    async fn read_disk_health(&self, disk: &str) -> Result<SmartView, SourceError>;
}

/// One TLS connection of the speed test.
#[async_trait(?Send)]
pub trait HttpConn {
    async fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError>;
    /// 0 = the peer closed the connection.
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError>;
    /// Bytes still in the kernel send queue (TIOCOUTQ).
    fn unsent(&self) -> u64;
    async fn close(&mut self);
}

#[async_trait(?Send)]
pub trait SpeedTransport {
    async fn connect(&self, host: &str, port: u16) -> Result<Box<dyn HttpConn>, HttpError>;
}

#[async_trait(?Send)]
pub trait Notifier {
    async fn notify(&self, title: &str, body: &str) -> Result<(), String>;
}

/// Cancels its timer when dropped.
pub struct TickHandle(Option<Box<dyn FnOnce()>>);

impl TickHandle {
    pub fn none() -> TickHandle {
        TickHandle(None)
    }

    pub fn new(cancel: impl FnOnce() + 'static) -> TickHandle {
        TickHandle(Some(Box::new(cancel)))
    }
}

impl Drop for TickHandle {
    fn drop(&mut self) {
        if let Some(cancel) = self.0.take() {
            cancel();
        }
    }
}

/// The hub's timers. `every` uses whole seconds (D27: the kernel batches
/// wake-ups of `timeout_add_seconds`).
pub trait Ticker {
    fn every(&self, period: Duration, f: Box<dyn Fn()>) -> TickHandle;
    fn once(&self, after: Duration, f: Box<dyn FnOnce()>) -> TickHandle;
}

pub struct GlibTicker;

impl Ticker for GlibTicker {
    fn every(&self, period: Duration, f: Box<dyn Fn()>) -> TickHandle {
        let secs = period.as_secs().clamp(1, u64::from(u32::MAX)) as u32;
        let id = glib::timeout_add_seconds_local(secs, move || {
            f();
            glib::ControlFlow::Continue
        });
        TickHandle::new(move || id.remove())
    }

    fn once(&self, after: Duration, f: Box<dyn FnOnce()>) -> TickHandle {
        let fired = Rc::new(std::cell::Cell::new(false));
        let mark = fired.clone();
        let id = glib::timeout_add_local_once(after, move || {
            mark.set(true);
            f();
        });
        TickHandle::new(move || {
            if !fired.get() {
                id.remove();
            }
        })
    }
}

/// Fake mode (D39): no timers at all; tests tick with `sys_tick`.
pub struct NullTicker;

impl Ticker for NullTicker {
    fn every(&self, _period: Duration, _f: Box<dyn Fn()>) -> TickHandle {
        TickHandle::none()
    }

    fn once(&self, _after: Duration, _f: Box<dyn FnOnce()>) -> TickHandle {
        TickHandle::none()
    }
}

#[cfg(test)]
type PendingOnce = Vec<(Duration, Box<dyn FnOnce()>)>;

/// Records timers so unit tests can inspect and fire them.
#[cfg(test)]
#[derive(Default)]
pub struct ManualTicker {
    pub periods: std::cell::RefCell<Vec<Duration>>,
    pub live_every: Rc<std::cell::Cell<usize>>,
    once: std::cell::RefCell<PendingOnce>,
}

#[cfg(test)]
impl ManualTicker {
    pub fn pending_once(&self) -> Vec<Duration> {
        self.once.borrow().iter().map(|(d, _)| *d).collect()
    }
}

#[cfg(test)]
impl Ticker for ManualTicker {
    fn every(&self, period: Duration, _f: Box<dyn Fn()>) -> TickHandle {
        self.periods.borrow_mut().push(period);
        self.live_every.set(self.live_every.get() + 1);
        let live = self.live_every.clone();
        TickHandle::new(move || live.set(live.get() - 1))
    }

    fn once(&self, after: Duration, f: Box<dyn FnOnce()>) -> TickHandle {
        self.once.borrow_mut().push((after, f));
        TickHandle::none()
    }
}

/// Runs async work (UPower connect, helper calls, SMART, speed test,
/// eject) without the runtime awaiting it (D26).
pub trait Spawner {
    fn spawn(&self, fut: LocalBoxFuture<'static, ()>);
}

pub struct GlibSpawner;

impl Spawner for GlibSpawner {
    fn spawn(&self, fut: LocalBoxFuture<'static, ()>) {
        glib::spawn_future_local(fut);
    }
}

/// Queues futures; unit tests run them with `run()` (fakes never pend).
#[cfg(test)]
#[derive(Default)]
pub struct QueueSpawner {
    queue: std::cell::RefCell<std::collections::VecDeque<LocalBoxFuture<'static, ()>>>,
}

#[cfg(test)]
impl QueueSpawner {
    /// Runs queued futures, including ones they queue, until none is left.
    pub fn run(&self) {
        loop {
            let next = self.queue.borrow_mut().pop_front();
            match next {
                Some(fut) => futures_executor::block_on(fut),
                None => break,
            }
        }
    }
}

#[cfg(test)]
impl Spawner for QueueSpawner {
    fn spawn(&self, fut: LocalBoxFuture<'static, ()>) {
        self.queue.borrow_mut().push_back(fut);
    }
}

/// Every source the hub and the features use.
#[derive(Clone)]
pub struct Sources {
    pub clock: Rc<dyn Clock>,
    pub system: Rc<dyn SystemSource>,
    pub power: Rc<dyn PowerSource>,
    pub disks: Rc<dyn DiskService>,
    pub helper: Rc<dyn PrivilegedSource>,
    pub speed: Rc<dyn SpeedTransport>,
    pub notifier: Rc<dyn Notifier>,
    pub ticker: Rc<dyn Ticker>,
    pub spawner: Rc<dyn Spawner>,
}

/// An `apps` list (§7.1): `measuring` until the first difference exists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppsReading {
    pub measuring: bool,
    pub items: Vec<AppItem>,
}

impl AppsReading {
    pub fn to_json(&self) -> Value {
        json!({ "measuring": self.measuring, "items": self.items })
    }
}

#[derive(Clone, Debug, Default)]
pub struct CpuReadings {
    pub usage: Option<f64>,
    /// When `usage` was really read (alerts ignore carried values).
    pub usage_at: Option<Mono>,
    pub temperature: Option<f64>,
    pub temperature_at: Option<Mono>,
    pub uptime: Option<f64>,
    pub groups: Vec<CoreGroup>,
    /// Ordered group by group (performance cores first on hybrid CPUs).
    pub cores: Option<Vec<Option<f64>>>,
    pub apps: Option<AppsReading>,
}

#[derive(Clone, Debug, Default)]
pub struct GpuReadings {
    /// Primary GPU, smoothed.
    pub usage: Option<f64>,
    /// Hottest awake GPU.
    pub temperature: Option<f64>,
    pub temperature_at: Option<Mono>,
    pub gpus: Vec<GpuView>,
    pub apps: Option<AppsReading>,
    /// PCI address of a GPU whose driver reports no usage (nouveau).
    pub no_usage_subject: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct MemoryReadings {
    pub view: Option<MemoryView>,
    pub pressure: Option<Pressure>,
    pub read_at: Option<Mono>,
    pub apps: Option<AppsReading>,
}

#[derive(Clone, Debug, Default)]
pub struct NetworkReadings {
    /// B/s; `None` = "Measuring…".
    pub down: Option<f64>,
    pub up: Option<f64>,
    pub session_down: u64,
    pub session_up: u64,
    pub addresses: Option<Vec<Address>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiskIo {
    pub read: Option<f64>,
    pub write: Option<f64>,
    pub session_read: u64,
    pub session_written: u64,
}

#[derive(Clone, Debug, Default)]
pub struct DiskReadings {
    pub volumes: Vec<VolumeView>,
    pub usage_at: Option<Mono>,
    /// Sum over the unique physical disks of the listed volumes.
    pub read: Option<f64>,
    pub write: Option<f64>,
    /// Physical disk → activity.
    pub per_disk: BTreeMap<String, DiskIo>,
    /// Physical disk → merged SMART summary.
    pub smart: BTreeMap<String, SmartView>,
    /// Disks whose SMART was asked at least once (absent = "unavailable").
    pub smart_checked: BTreeSet<String>,
}

impl DiskReadings {
    /// A volume's activity: the sum of its physical disks.
    pub fn volume_io(&self, v: &VolumeView) -> DiskIo {
        fn add(a: Option<f64>, b: Option<f64>) -> Option<f64> {
            match (a, b) {
                (None, None) => None,
                _ => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
            }
        }
        let mut io = DiskIo::default();
        for x in v.disks.iter().filter_map(|d| self.per_disk.get(d)) {
            io.read = add(io.read, x.read);
            io.write = add(io.write, x.write);
            io.session_read += x.session_read;
            io.session_written += x.session_written;
        }
        io
    }

    /// SMART of the volume's first physical disk.
    pub fn volume_smart(&self, v: &VolumeView) -> Option<&SmartView> {
        v.disks.first().and_then(|d| self.smart.get(d))
    }
}

#[derive(Clone, Debug, Default)]
pub struct PowerReadings {
    /// UPower answered.
    pub upower: bool,
    /// The last connection attempt failed (`"upower": "unavailable"`).
    pub upower_error: bool,
    pub battery: BatteryView,
    pub battery_temperature_at: Option<Mono>,
    pub adapter: AdapterView,
    pub system_watts: Option<f64>,
    pub system_source: Option<PowerOrigin>,
    pub system_at: Option<Mono>,
    /// The helper's last power domains (kept between its reads).
    pub domains: Option<PowerDomains>,
    pub peripherals: Option<Vec<Peripheral>>,
    pub energy_apps: Option<AppsReading>,
    pub read_at: Option<Mono>,
}

#[derive(Clone, Debug, Default)]
pub struct UsbReadings {
    pub devices: Option<Vec<UsbDevice>>,
}

/// Helper status, open dialogs and the helper-free pre-checks.
#[derive(Clone, Debug, Default)]
pub struct AccessView {
    pub helper: HelperStatus,
    pub pending: BTreeSet<Capability>,
    pub precheck: BTreeMap<Capability, Result<(), Reason>>,
}

impl AccessView {
    pub fn access(&self, cap: Capability) -> Access {
        let precheck = self.precheck.get(&cap).cloned().unwrap_or(Ok(()));
        access_for(cap, &self.helper, precheck, self.pending.contains(&cap))
    }

    pub fn granted(&self, cap: Capability) -> bool {
        self.helper
            .caps
            .get(&cap)
            .is_some_and(|c| c.supported && c.granted)
            && self.helper.state == ubikit_core::monitor::access::HelperState::Installed
    }
}

/// The last fresh or carried value of everything the hub reads.
#[derive(Clone, Debug, Default)]
pub struct Readings {
    pub cpu: CpuReadings,
    pub gpu: GpuReadings,
    pub memory: MemoryReadings,
    pub network: NetworkReadings,
    pub disk: DiskReadings,
    pub power: PowerReadings,
    pub usb: UsbReadings,
    pub access: AccessView,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ubikit_core::monitor::access::{CapStatus, HelperState};

    #[test]
    fn granted_needs_an_installed_helper_and_the_capability() {
        let mut a = AccessView::default();
        assert!(!a.granted(Capability::SystemPower));
        a.helper.state = HelperState::Installed;
        a.helper.caps.insert(
            Capability::SystemPower,
            CapStatus {
                supported: true,
                granted: true,
                reason: None,
            },
        );
        assert!(a.granted(Capability::SystemPower));
        a.pending.insert(Capability::SystemPower);
        assert_eq!(
            a.access(Capability::SystemPower).state,
            ubikit_core::monitor::access::AccessState::Pending
        );
    }

    #[test]
    fn volume_io_sums_its_disks() {
        let mut d = DiskReadings::default();
        d.per_disk.insert(
            "sda".into(),
            DiskIo {
                read: Some(10.0),
                write: Some(1.0),
                session_read: 5,
                session_written: 6,
            },
        );
        d.per_disk.insert(
            "sdb".into(),
            DiskIo {
                read: Some(2.0),
                write: None,
                session_read: 1,
                session_written: 1,
            },
        );
        let v = VolumeView {
            id: "/dev/md0".into(),
            name: "Data".into(),
            mount: "/data".into(),
            fs: None,
            internal: true,
            ejectable: false,
            total: 1,
            used: 0,
            available: 1,
            disks: vec!["sda".into(), "sdb".into()],
            uuid: None,
        };
        let io = d.volume_io(&v);
        assert_eq!(
            (io.read, io.write, io.session_read),
            (Some(12.0), Some(1.0), 6)
        );
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::tests` → PASS (iskelet modüller boş).

- [ ] **Step 3: `metrics/leases.rs` (test + uygulama)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Consumer leases (§6.5): who shows what, until when. A crashed client's
//! lease simply expires, so sampling can never stay on forever.

use std::collections::BTreeMap;

use ubikit_core::monitor::{Client, Family, Lease, Mono, Need, Needs};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutOutcome {
    /// No lease of this (family, client) existed.
    New,
    /// It existed with other needs.
    Changed,
    /// Same needs; only the expiry moved.
    Refreshed,
}

#[derive(Clone, Debug, Default)]
pub struct LeaseTable {
    entries: BTreeMap<(Family, Client), (Needs, Mono)>,
}

impl LeaseTable {
    pub fn put(&mut self, f: Family, c: Client, needs: Needs, now: Mono) -> PutOutcome {
        let expires = now + c.ttl();
        match self.entries.insert((f, c), (needs.clone(), expires)) {
            None => PutOutcome::New,
            Some((old, _)) if old == needs => PutOutcome::Refreshed,
            Some(_) => PutOutcome::Changed,
        }
    }

    pub fn remove(&mut self, f: Family, c: Client) -> bool {
        self.entries.remove(&(f, c)).is_some()
    }

    pub fn remove_family(&mut self, f: Family) -> bool {
        let before = self.entries.len();
        self.entries.retain(|(family, _), _| *family != f);
        before != self.entries.len()
    }

    /// Drops leases that expired at `now`; `true` when any did.
    pub fn expire(&mut self, now: Mono) -> bool {
        let before = self.entries.len();
        self.entries.retain(|_, (_, expires)| *expires > now);
        before != self.entries.len()
    }

    pub fn leases(&self) -> Vec<Lease> {
        self.entries
            .iter()
            .map(|((family, client), (needs, _))| Lease {
                family: *family,
                client: *client,
                needs: needs.clone(),
            })
            .collect()
    }

    pub fn next_expiry(&self) -> Option<Mono> {
        self.entries.values().map(|(_, e)| *e).min()
    }

    /// Any client shows this family (D8: otherwise the state is frozen).
    pub fn has_ui(&self, f: Family) -> bool {
        self.entries.keys().any(|(family, _)| *family == f)
    }

    pub fn has_need(&self, f: Family, need: Need) -> bool {
        self.entries
            .iter()
            .any(|((family, _), (needs, _))| *family == f && needs.contains(&need))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn s(x: u64) -> Mono {
        Duration::from_secs(x)
    }

    #[test]
    fn put_reports_what_changed() {
        let mut t = LeaseTable::default();
        let needs = Needs::from([Need::Usage]);
        assert_eq!(
            t.put(Family::Cpu, Client::Panel, needs.clone(), s(0)),
            PutOutcome::New
        );
        assert_eq!(
            t.put(Family::Cpu, Client::Panel, needs.clone(), s(5)),
            PutOutcome::Refreshed
        );
        assert_eq!(
            t.put(
                Family::Cpu,
                Client::Panel,
                Needs::from([Need::Usage, Need::Cores]),
                s(6)
            ),
            PutOutcome::Changed
        );
        assert!(t.has_need(Family::Cpu, Need::Cores));
        assert!(t.has_ui(Family::Cpu));
        assert!(!t.has_ui(Family::Gpu));
    }

    #[test]
    fn leases_expire_by_client_ttl() {
        let mut t = LeaseTable::default();
        t.put(Family::Cpu, Client::Panel, Needs::from([Need::Usage]), s(0));
        t.put(
            Family::Cpu,
            Client::Topbar,
            Needs::from([Need::Temperature]),
            s(0),
        );
        assert_eq!(t.next_expiry(), Some(s(15)));
        assert!(!t.expire(s(14)));
        assert!(t.expire(s(15)));
        assert_eq!(t.leases().len(), 1);
        assert!(
            t.has_need(Family::Cpu, Need::Temperature) && !t.has_need(Family::Cpu, Need::Usage)
        );
        assert!(t.expire(s(60)));
        assert!(t.leases().is_empty());
    }

    #[test]
    fn removal_by_client_or_family() {
        let mut t = LeaseTable::default();
        t.put(
            Family::Disk,
            Client::Panel,
            Needs::from([Need::Usage]),
            s(0),
        );
        t.put(
            Family::Disk,
            Client::Settings,
            Needs::from([Need::Usage]),
            s(0),
        );
        assert!(t.remove(Family::Disk, Client::Panel));
        assert!(!t.remove(Family::Disk, Client::Panel));
        assert!(t.remove_family(Family::Disk));
        assert!(!t.has_ui(Family::Disk));
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::leases` → PASS.

- [ ] **Step 4: `metrics/fake.rs` testleri (önce)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use futures_executor::block_on;
    use serde_json::json;

    #[test]
    fn merge_patch_follows_rfc_7386() {
        let mut v = json!({"a": {"b": 1, "c": 2}, "d": [1, 2]});
        merge_patch(&mut v, &json!({"a": {"b": null, "e": 3}, "d": [9]}));
        assert_eq!(v, json!({"a": {"c": 2, "e": 3}, "d": [9]}));
    }

    #[test]
    fn text_fields_feed_the_real_parsers() {
        let f = FakeSystem::new(FakeSnapshot::default());
        assert_eq!(f.proc_stat(), Err(SourceError::NotFound));
        f.apply_op(
            &json!({"op": "sys_set", "patch": {"proc_stat": "cpu 1 2 3 4 0 0 0 0\n", "ncpu": 4}}),
        )
        .unwrap();
        assert!(f.proc_stat().unwrap().starts_with("cpu 1"));
        assert_eq!(f.ncpu(), 4);
        assert_eq!(f.clk_tck(), 100);
        assert!(f
            .apply_op(&json!({"op": "sys_set", "patch": {"ncpu": "x"}}))
            .is_err());
        assert!(f.apply_op(&json!({"op": "nope"})).is_err());
    }

    #[test]
    fn the_clock_moves_only_when_told() {
        let f = FakeSystem::new(FakeSnapshot::default());
        assert_eq!(f.now(), Duration::ZERO);
        f.apply_op(&json!({"op": "sys_advance", "ms": 1500}))
            .unwrap();
        assert_eq!(f.now(), Duration::from_millis(1500));
        block_on(f.sleep(Duration::from_secs(2)));
        assert_eq!(f.now(), Duration::from_millis(3500));
    }

    #[test]
    fn upower_changes_call_the_listener() {
        let f = FakeSystem::new(FakeSnapshot::default());
        let hits = Rc::new(std::cell::Cell::new(0));
        let h = hits.clone();
        f.set_listener(Box::new(move || h.set(h.get() + 1)));
        f.apply_op(&json!({"op": "sys_set", "patch": {"meminfo": "MemTotal: 1 kB\n"}}))
            .unwrap();
        assert_eq!(hits.get(), 0);
        f.apply_op(&json!({"op": "sys_set", "patch": {"upower": {"available": true}}}))
            .unwrap();
        assert_eq!(hits.get(), 1);
        assert!(block_on(PowerSource::connect(&*f)).is_ok());
        assert_eq!(f.take_calls()[0].op, "upower_connect");
    }

    #[test]
    fn notifications_can_fail_on_demand() {
        let f = FakeSystem::new(FakeSnapshot::default());
        f.apply_op(&json!({"op": "notify_fail", "times": 1}))
            .unwrap();
        assert!(block_on(f.notify("T", "B")).is_err());
        assert!(block_on(f.notify("T2", "B2")).is_ok());
        let calls = f.take_calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].detail, json!({"title": "T2", "body": "B2"}));
    }

    #[test]
    fn the_helper_follows_its_script() {
        let f = FakeSystem::new(FakeSnapshot::default());
        assert_eq!(block_on(f.status()).state, HelperState::Missing);
        assert_eq!(
            block_on(f.grant(Capability::SystemPower)),
            Err(GrantError::Missing)
        );
        f.apply_op(&json!({"op": "helper", "state": {"installed": true,
            "caps": {"system_power": {"supported": true, "granted": false}}}, "grant_result": "denied"}))
            .unwrap();
        assert_eq!(
            block_on(f.grant(Capability::SystemPower)),
            Err(GrantError::Denied)
        );
        assert_eq!(block_on(f.read_power()), Err(SourceError::NotAuthorized));
        f.apply_op(&json!({"op": "helper", "grant_result": "ok"}))
            .unwrap();
        assert_eq!(block_on(f.grant(Capability::SystemPower)), Ok(()));
        f.apply_op(&json!({"op": "sys_set", "patch": {"helper_power": {"psys": 18.4}}}))
            .unwrap();
        assert_eq!(block_on(f.read_power()).unwrap().psys, Some(18.4));
        let s = block_on(f.status());
        assert_eq!(s.state, HelperState::Installed);
        assert!(s.caps[&Capability::SystemPower].granted);
        block_on(f.revoke(Capability::SystemPower)).unwrap();
        assert_eq!(block_on(f.read_power()), Err(SourceError::NotAuthorized));
    }

    #[test]
    fn eject_removes_the_mount_or_fails_as_told() {
        let f = FakeSystem::new(FakeSnapshot::default());
        f.apply_op(&json!({"op": "sys_set", "patch": {
            "mountinfo": "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n90 33 8:33 / /media/u/S rw - vfat /dev/sdc1 rw\n",
            "udisks": {"available": true, "eject_fail": {"/dev/sdd1": "Device is busy"}}}}))
            .unwrap();
        assert_eq!(block_on(f.eject("/dev/sdc1")), Ok(()));
        assert!(!f.mountinfo().unwrap().contains("/dev/sdc1"));
        assert_eq!(
            block_on(f.eject("/dev/sdd1")),
            Err(SourceError::Failed("Device is busy".into()))
        );
    }

    #[test]
    fn speed_script_serves_responses_and_moves_the_clock() {
        let f = FakeSystem::new(FakeSnapshot::default());
        f.apply_op(&json!({"op": "speed_script", "steps": [
            {"path": "/__down?bytes=0", "ms": 12},
            {"path": "/__down?bytes=90000000", "bytes": 1000, "ms": 100},
            {"path": "/__down?bytes=0", "error": "timeout"}
        ]}))
        .unwrap();
        block_on(async {
            let mut c = SpeedTransport::connect(&*f, "speed.cloudflare.com", 443)
                .await
                .unwrap();
            c.write_all(b"GET /__down?bytes=0 HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut buf = vec![0u8; 4096];
            let n = c.read(&mut buf).await.unwrap();
            assert!(String::from_utf8_lossy(&buf[..n])
                .starts_with("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n"));
            assert_eq!(f.now(), Duration::from_millis(12));
            c.write_all(b"GET /__down?bytes=90000000 HTTP/1.1\r\n\r\n")
                .await
                .unwrap();
            let mut total = 0;
            loop {
                let n = c.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                total += n;
            }
            assert_eq!(
                total,
                1000 + "HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n".len()
            );
            assert_eq!(f.now(), Duration::from_millis(112));
            c.write_all(b"GET /__down?bytes=0 HTTP/1.1\r\n\r\n")
                .await
                .unwrap();
            assert_eq!(c.read(&mut buf).await, Err(HttpError::Timeout));
        });
        let ops: Vec<_> = f.take_calls().into_iter().map(|c| c.op).collect();
        assert_eq!(ops, ["connect", "http", "http", "http"]);
    }
}
```

- [ ] **Step 5: `metrics/fake.rs` uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Every system source as one JSON-driven fake (spec §7.9, D39), with a
//! manual monotonic clock. Text fields hold real file formats so the real
//! parsers run in tests too. Selected with UBIKIT_SYSTEM_SOURCE=fake.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::{Rc, Weak};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ubikit_core::monitor::access::{
    CapStatus, Capability, HelperState, HelperStatus, HELPER_VERSION,
};
use ubikit_core::monitor::disk::{BlockInfo, FsStat, SmartView};
use ubikit_core::monitor::gpu::{DrmClientSample, GpuInfo, NvidiaReading};
use ubikit_core::monitor::http::HttpError;
use ubikit_core::monitor::network::IfaceInfo;
use ubikit_core::monitor::power::{PowerDomains, PowerView, UcsiReading, UpDevice};
use ubikit_core::monitor::procs::ProcSample;
use ubikit_core::monitor::thermal::HwmonReading;
use ubikit_core::monitor::usb::UsbView;
use ubikit_core::monitor::Mono;

use super::{
    Clock, DiskService, GlibSpawner, GrantError, HttpConn, Notifier, NullTicker, PowerSource,
    PrivilegedSource, ProcWant, SourceError, Sources, SpeedTransport, SystemSource,
};

/// Testing ops this fake handles; `sys_tick` is handled by the app (it
/// needs the hub).
pub const SYSTEM_OPS: &[&str] = &[
    "sys_set",
    "sys_advance",
    "speed_script",
    "notify_fail",
    "helper",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeUpower {
    pub available: bool,
    pub devices: Vec<UpDevice>,
    pub display: Option<UpDevice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeUdisks {
    pub available: bool,
    /// Whole disk → SMART.
    pub smart: BTreeMap<String, SmartView>,
    /// Device → error text Eject returns.
    pub eject_fail: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeHelper {
    pub installed: bool,
    pub version: u32,
    pub caps: BTreeMap<String, CapStatus>,
    /// `ok`, `denied` or `cancelled`.
    pub grant_result: String,
}

impl Default for FakeHelper {
    fn default() -> Self {
        FakeHelper {
            installed: false,
            version: HELPER_VERSION,
            caps: BTreeMap::new(),
            grant_result: "ok".into(),
        }
    }
}

/// Missing text = the file does not exist / cannot be read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FakeSnapshot {
    pub proc_stat: Option<String>,
    pub uptime: Option<f64>,
    pub meminfo: Option<String>,
    pub psi_memory: Option<String>,
    pub zram: Option<u64>,
    pub zswap_enabled: bool,
    pub hwmons: Vec<HwmonReading>,
    pub thermal_zones: Vec<(String, f64)>,
    pub cpu_core_list: Option<String>,
    pub cpu_atom_list: Option<String>,
    pub gpus: Vec<GpuInfo>,
    pub drm_clients: Vec<DrmClientSample>,
    pub nvidia: Vec<NvidiaReading>,
    pub nvidia_available: bool,
    pub net_dev: Option<String>,
    pub interfaces: Vec<IfaceInfo>,
    pub mountinfo: Option<String>,
    pub statvfs: BTreeMap<String, FsStat>,
    pub block_devices: Vec<BlockInfo>,
    pub diskstats: Option<String>,
    pub processes: Vec<ProcSample>,
    pub usb: Vec<UsbView>,
    pub ucsi: Vec<UcsiReading>,
    pub upower: FakeUpower,
    pub udisks: FakeUdisks,
    pub helper: FakeHelper,
    pub helper_power: Option<PowerDomains>,
    pub helper_smart: BTreeMap<String, SmartView>,
    pub rapl_present: bool,
    pub smartctl_present: bool,
    pub ncpu: usize,
    pub clk_tck: u64,
    pub uid: u32,
}

impl Default for FakeSnapshot {
    fn default() -> Self {
        FakeSnapshot {
            proc_stat: None,
            uptime: None,
            meminfo: None,
            psi_memory: None,
            zram: None,
            zswap_enabled: false,
            hwmons: Vec::new(),
            thermal_zones: Vec::new(),
            cpu_core_list: None,
            cpu_atom_list: None,
            gpus: Vec::new(),
            drm_clients: Vec::new(),
            nvidia: Vec::new(),
            nvidia_available: false,
            net_dev: None,
            interfaces: Vec::new(),
            mountinfo: None,
            statvfs: BTreeMap::new(),
            block_devices: Vec::new(),
            diskstats: None,
            processes: Vec::new(),
            usb: Vec::new(),
            ucsi: Vec::new(),
            upower: FakeUpower::default(),
            udisks: FakeUdisks::default(),
            helper: FakeHelper::default(),
            helper_power: None,
            helper_smart: BTreeMap::new(),
            rapl_present: false,
            smartctl_present: false,
            ncpu: 12,
            clk_tck: 100,
            uid: 1000,
        }
    }
}

/// One call the features or the hub made.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FakeCall {
    pub op: String,
    pub detail: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedStep {
    pub path: String,
    /// 0 = 200.
    pub status: u16,
    /// GET body length.
    pub bytes: u64,
    /// GET: time to the first byte when `bytes` is 0, else to deliver the
    /// whole body. POST: time to accept all `Content-Length` bytes.
    pub ms: u64,
    /// `timeout`, `tls`, `io`, `reset`: the response read fails.
    pub error: Option<String>,
}

/// RFC 7386 JSON merge patch.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = json!({});
    }
    let map = target.as_object_mut().expect("just made an object");
    for (k, v) in patch {
        if v.is_null() {
            map.remove(k);
        } else {
            merge_patch(map.entry(k.clone()).or_insert(Value::Null), v);
        }
    }
}

pub struct FakeSystem {
    me: Weak<FakeSystem>,
    snap: RefCell<FakeSnapshot>,
    now: Cell<Duration>,
    calls: RefCell<Vec<FakeCall>>,
    script: RefCell<VecDeque<SpeedStep>>,
    notify_fail: Cell<u32>,
    listener: RefCell<Option<Rc<dyn Fn()>>>,
    upower_connected: Cell<bool>,
}

impl FakeSystem {
    pub fn new(snap: FakeSnapshot) -> Rc<FakeSystem> {
        Rc::new_cyclic(|me| FakeSystem {
            me: me.clone(),
            snap: RefCell::new(snap),
            now: Cell::new(Duration::ZERO),
            calls: RefCell::new(Vec::new()),
            script: RefCell::new(VecDeque::new()),
            notify_fail: Cell::new(0),
            listener: RefCell::new(None),
            upower_connected: Cell::new(false),
        })
    }

    /// `UBIKIT_SYSTEM_FAKE_FIXTURE`; an invalid fixture logs and starts empty.
    pub fn from_json(text: &str) -> Rc<FakeSystem> {
        let snap = if text.trim().is_empty() {
            FakeSnapshot::default()
        } else {
            serde_json::from_str(text).unwrap_or_else(|e| {
                tracing::warn!("UBIKIT_SYSTEM_FAKE_FIXTURE is not a valid snapshot: {e}");
                FakeSnapshot::default()
            })
        };
        FakeSystem::new(snap)
    }

    fn call(&self, op: &str, detail: Value) {
        self.calls.borrow_mut().push(FakeCall {
            op: op.into(),
            detail,
        });
    }

    pub fn take_calls(&self) -> Vec<FakeCall> {
        std::mem::take(&mut *self.calls.borrow_mut())
    }

    pub fn snapshot_json(&self) -> Value {
        serde_json::to_value(&*self.snap.borrow()).expect("snapshot serializes")
    }

    pub fn advance(&self, d: Duration) {
        self.now.set(self.now.get() + d);
    }

    /// Applies a merge patch; the snapshot is unchanged when the result does
    /// not deserialize.
    pub fn set(&self, patch: &Value) -> Result<(), String> {
        let mut v = self.snapshot_json();
        merge_patch(&mut v, patch);
        let next: FakeSnapshot = serde_json::from_value(v).map_err(|e| format!("sys_set: {e}"))?;
        *self.snap.borrow_mut() = next;
        if patch.get("upower").is_some() {
            let listener = self.listener.borrow().clone();
            if let Some(l) = listener {
                l();
            }
        }
        Ok(())
    }

    pub fn apply_op(&self, op: &Value) -> Result<(), String> {
        let name = op["op"].as_str().ok_or("every op needs an \"op\" name")?;
        match name {
            "sys_set" => self.set(&op["patch"]),
            "sys_advance" => {
                let ms = op["ms"].as_u64().ok_or("sys_advance: missing \"ms\"")?;
                self.advance(Duration::from_millis(ms));
                Ok(())
            }
            "speed_script" => {
                let steps: Vec<SpeedStep> = serde_json::from_value(op["steps"].clone())
                    .map_err(|e| format!("speed_script: {e}"))?;
                self.script.borrow_mut().extend(steps);
                Ok(())
            }
            "notify_fail" => {
                let n = op["times"]
                    .as_u64()
                    .ok_or("notify_fail: missing \"times\"")?;
                self.notify_fail.set(n as u32);
                Ok(())
            }
            "helper" => {
                let mut patch = json!({});
                if let Some(state) = op.get("state") {
                    patch["helper"] = state.clone();
                }
                if let Some(result) = op.get("grant_result") {
                    patch["helper"]["grant_result"] = result.clone();
                }
                self.set(&patch)
            }
            other => Err(format!("unknown system op {other}")),
        }
    }

    fn text(&self, f: impl Fn(&FakeSnapshot) -> Option<String>) -> Result<String, SourceError> {
        f(&self.snap.borrow()).ok_or(SourceError::NotFound)
    }

    fn cap_granted(&self, cap: Capability) -> bool {
        let s = self.snap.borrow();
        s.helper.installed && s.helper.caps.get(cap.as_str()).is_some_and(|c| c.granted)
    }
}

impl Clock for FakeSystem {
    fn now(&self) -> Mono {
        self.now.get()
    }

    /// Advances the clock when polled, so a dropped sleep costs nothing.
    fn sleep(&self, d: Duration) -> LocalBoxFuture<'static, ()> {
        let me = self.me.clone();
        Box::pin(async move {
            if let Some(me) = me.upgrade() {
                me.advance(d);
            }
        })
    }
}

impl SystemSource for FakeSystem {
    fn proc_stat(&self) -> Result<String, SourceError> {
        self.text(|s| s.proc_stat.clone())
    }
    fn uptime(&self) -> Option<f64> {
        self.snap.borrow().uptime
    }
    fn meminfo(&self) -> Result<String, SourceError> {
        self.text(|s| s.meminfo.clone())
    }
    fn psi_memory(&self) -> Option<String> {
        self.snap.borrow().psi_memory.clone()
    }
    fn zram_compressed(&self) -> Option<u64> {
        self.snap.borrow().zram
    }
    fn zswap_enabled(&self) -> bool {
        self.snap.borrow().zswap_enabled
    }
    fn hwmons(&self) -> Vec<HwmonReading> {
        self.snap.borrow().hwmons.clone()
    }
    fn thermal_zones(&self) -> Vec<(String, f64)> {
        self.snap.borrow().thermal_zones.clone()
    }
    fn cpu_topology(&self) -> (Option<String>, Option<String>) {
        let s = self.snap.borrow();
        (s.cpu_core_list.clone(), s.cpu_atom_list.clone())
    }
    fn gpus(&self) -> Vec<GpuInfo> {
        self.snap.borrow().gpus.clone()
    }
    fn nvidia(&self) -> Vec<NvidiaReading> {
        self.snap.borrow().nvidia.clone()
    }
    fn nvidia_available(&self) -> bool {
        self.snap.borrow().nvidia_available
    }
    fn set_nvidia_active(&self, on: bool, interval_ms: u32) {
        self.call("nvidia", json!({"on": on, "interval_ms": interval_ms}));
    }
    fn drm_clients(&self) -> Vec<DrmClientSample> {
        self.snap.borrow().drm_clients.clone()
    }
    fn net_dev(&self) -> Result<String, SourceError> {
        self.text(|s| s.net_dev.clone())
    }
    fn interfaces(&self) -> Vec<IfaceInfo> {
        self.snap.borrow().interfaces.clone()
    }
    fn mountinfo(&self) -> Result<String, SourceError> {
        self.text(|s| s.mountinfo.clone())
    }
    fn statvfs(&self, mount: &str) -> Result<FsStat, SourceError> {
        self.snap
            .borrow()
            .statvfs
            .get(mount)
            .copied()
            .ok_or(SourceError::NotFound)
    }
    fn block_devices(&self) -> Vec<BlockInfo> {
        self.snap.borrow().block_devices.clone()
    }
    fn diskstats(&self) -> Result<String, SourceError> {
        self.text(|s| s.diskstats.clone())
    }
    fn processes(&self, _want: ProcWant) -> Vec<ProcSample> {
        self.snap.borrow().processes.clone()
    }
    fn usb_devices(&self) -> Vec<UsbView> {
        self.snap.borrow().usb.clone()
    }
    fn ucsi_supplies(&self) -> Vec<UcsiReading> {
        self.snap.borrow().ucsi.clone()
    }
    fn rapl_present(&self) -> bool {
        self.snap.borrow().rapl_present
    }
    fn smartctl_present(&self) -> bool {
        self.snap.borrow().smartctl_present
    }
    fn ncpu(&self) -> usize {
        self.snap.borrow().ncpu
    }
    fn clk_tck(&self) -> u64 {
        self.snap.borrow().clk_tck
    }
}

#[async_trait(?Send)]
impl PowerSource for FakeSystem {
    async fn connect(&self) -> Result<(), SourceError> {
        self.call("upower_connect", Value::Null);
        if !self.snap.borrow().upower.available {
            return Err(SourceError::Unavailable("UPower".into()));
        }
        self.upower_connected.set(true);
        Ok(())
    }

    fn disconnect(&self) {
        if self.upower_connected.replace(false) {
            self.call("upower_disconnect", Value::Null);
        }
    }

    fn connected(&self) -> bool {
        self.upower_connected.get()
    }

    fn snapshot(&self) -> PowerView {
        let s = self.snap.borrow();
        PowerView {
            devices: s.upower.devices.clone(),
            display: s.upower.display.clone(),
            ucsi: Vec::new(),
        }
    }

    fn set_listener(&self, on_change: Box<dyn Fn()>) {
        *self.listener.borrow_mut() = Some(Rc::from(on_change));
    }
}

#[async_trait(?Send)]
impl DiskService for FakeSystem {
    async fn smart(&self, disk: &str) -> Result<Option<SmartView>, SourceError> {
        self.call("smart", json!({"disk": disk}));
        let s = self.snap.borrow();
        if !s.udisks.available {
            return Err(SourceError::Unavailable("UDisks2".into()));
        }
        Ok(s.udisks.smart.get(disk).cloned())
    }

    async fn eject(&self, device: &str) -> Result<(), SourceError> {
        self.call("eject", json!({"device": device}));
        let mut s = self.snap.borrow_mut();
        if !s.udisks.available {
            return Err(SourceError::Unavailable("UDisks2".into()));
        }
        if let Some(msg) = s.udisks.eject_fail.get(device) {
            return Err(SourceError::Failed(msg.clone()));
        }
        if let Some(text) = &s.mountinfo {
            let kept: Vec<&str> = text
                .lines()
                .filter(|l| l.split(" - ").nth(1).and_then(|r| r.split(' ').nth(1)) != Some(device))
                .collect();
            s.mountinfo = Some(kept.iter().map(|l| format!("{l}\n")).collect());
        }
        Ok(())
    }

    fn release(&self) {
        self.call("udisks_release", Value::Null);
    }
}

#[async_trait(?Send)]
impl PrivilegedSource for FakeSystem {
    async fn status(&self) -> HelperStatus {
        let s = self.snap.borrow();
        if !s.helper.installed {
            return HelperStatus::default();
        }
        if s.helper.version != HELPER_VERSION {
            return HelperStatus {
                state: HelperState::Outdated,
                caps: BTreeMap::new(),
            };
        }
        let caps = s
            .helper
            .caps
            .iter()
            .filter_map(|(k, v)| Capability::parse(k).map(|c| (c, v.clone())))
            .collect();
        HelperStatus {
            state: HelperState::Installed,
            caps,
        }
    }

    async fn grant(&self, cap: Capability) -> Result<(), GrantError> {
        self.call("helper_grant", json!({"capability": cap.as_str()}));
        let mut s = self.snap.borrow_mut();
        if !s.helper.installed {
            return Err(GrantError::Missing);
        }
        match s.helper.grant_result.as_str() {
            "denied" => Err(GrantError::Denied),
            "cancelled" => Err(GrantError::Cancelled),
            _ => {
                s.helper
                    .caps
                    .entry(cap.as_str().to_string())
                    .or_insert(CapStatus {
                        supported: true,
                        granted: false,
                        reason: None,
                    })
                    .granted = true;
                Ok(())
            }
        }
    }

    async fn revoke(&self, cap: Capability) -> Result<(), SourceError> {
        self.call("helper_revoke", json!({"capability": cap.as_str()}));
        if let Some(c) = self.snap.borrow_mut().helper.caps.get_mut(cap.as_str()) {
            c.granted = false;
        }
        Ok(())
    }

    async fn read_power(&self) -> Result<PowerDomains, SourceError> {
        self.call("helper_read_power", Value::Null);
        if !self.cap_granted(Capability::SystemPower) {
            return Err(SourceError::NotAuthorized);
        }
        self.snap
            .borrow()
            .helper_power
            .clone()
            .ok_or(SourceError::Failed("no RAPL".into()))
    }

    async fn read_disk_health(&self, disk: &str) -> Result<SmartView, SourceError> {
        self.call("helper_read_disk_health", json!({"disk": disk}));
        if !self.cap_granted(Capability::DiskHealth) {
            return Err(SourceError::NotAuthorized);
        }
        self.snap
            .borrow()
            .helper_smart
            .get(disk)
            .cloned()
            .ok_or(SourceError::NotFound)
    }
}

#[async_trait(?Send)]
impl Notifier for FakeSystem {
    async fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        self.call("notify", json!({"title": title, "body": body}));
        let left = self.notify_fail.get();
        if left > 0 {
            self.notify_fail.set(left - 1);
            return Err("fake notification failure".into());
        }
        Ok(())
    }
}

/// A scripted response being delivered.
struct Response {
    head: Vec<u8>,
    head_sent: bool,
    first_byte_ms: u64,
    body_left: u64,
    body_total: u64,
    body_ms: u64,
    error: Option<HttpError>,
}

struct FakeConn {
    sys: Rc<FakeSystem>,
    response: Option<Response>,
    /// POST body still expected, and the step's timing.
    upload: Option<(u64, u64, u64)>,
}

fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

impl FakeConn {
    fn start_request(&mut self, head: &str) {
        let mut first = head.lines().next().unwrap_or_default().split(' ');
        let method = first.next().unwrap_or_default().to_string();
        let path = first.next().unwrap_or_default().to_string();
        self.sys
            .call("http", json!({"method": method, "path": path}));
        // An exhausted script fails the request, so a test can never spin.
        let step = self
            .sys
            .script
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| SpeedStep {
                error: Some("no scripted response".into()),
                ..Default::default()
            });
        let status = if step.status == 0 { 200 } else { step.status };
        let error = step.error.as_deref().map(|e| match e {
            "timeout" => HttpError::Timeout,
            "tls" => HttpError::Tls("fake".into()),
            other => HttpError::Io(other.to_string()),
        });
        if method == "POST" {
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            self.upload = Some((length, length, step.ms));
        }
        let body = if method == "POST" { 0 } else { step.bytes };
        self.response = Some(Response {
            head: format!(
                "HTTP/1.1 {status} {}\r\nContent-Length: {body}\r\n\r\n",
                status_text(status)
            )
            .into_bytes(),
            head_sent: false,
            first_byte_ms: if body == 0 && method != "POST" {
                step.ms
            } else {
                0
            },
            body_left: body,
            body_total: body,
            body_ms: step.ms,
            error,
        });
    }
}

#[async_trait(?Send)]
impl HttpConn for FakeConn {
    async fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        if let Some((left, total, ms)) = self.upload.as_mut() {
            let n = (data.len() as u64).min(*left);
            *left -= n;
            if *total > 0 {
                self.sys
                    .advance(Duration::from_nanos(*ms * 1_000_000 * n / *total));
            }
            if *left == 0 {
                self.upload = None;
            }
            return Ok(());
        }
        self.start_request(&String::from_utf8_lossy(data));
        Ok(())
    }

    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        let Some(r) = self.response.as_mut() else {
            return Ok(0);
        };
        if let Some(e) = r.error.take() {
            self.response = None;
            return Err(e);
        }
        if !r.head_sent {
            r.head_sent = true;
            self.sys.advance(Duration::from_millis(r.first_byte_ms));
            let n = r.head.len().min(buf.len());
            buf[..n].copy_from_slice(&r.head[..n]);
            return Ok(n);
        }
        if r.body_left == 0 {
            self.response = None;
            return Ok(0);
        }
        let n = (buf.len() as u64).min(r.body_left);
        buf[..n as usize].fill(0);
        r.body_left -= n;
        self.sys.advance(Duration::from_nanos(
            r.body_ms * 1_000_000 * n / r.body_total.max(1),
        ));
        Ok(n as usize)
    }

    fn unsent(&self) -> u64 {
        0
    }

    async fn close(&mut self) {
        self.response = None;
        self.upload = None;
    }
}

#[async_trait(?Send)]
impl SpeedTransport for FakeSystem {
    async fn connect(&self, host: &str, port: u16) -> Result<Box<dyn HttpConn>, HttpError> {
        self.call("connect", json!({"host": host, "port": port}));
        let sys = self.me.upgrade().ok_or(HttpError::Cancelled)?;
        Ok(Box::new(FakeConn {
            sys,
            response: None,
            upload: None,
        }))
    }
}

impl Sources {
    /// Every source backed by one fake, without timers.
    pub fn fake(f: &Rc<FakeSystem>) -> Sources {
        Sources {
            clock: f.clone(),
            system: f.clone(),
            power: f.clone(),
            disks: f.clone(),
            helper: f.clone(),
            speed: f.clone(),
            notifier: f.clone(),
            ticker: Rc::new(NullTicker),
            spawner: Rc::new(GlibSpawner),
        }
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::fake` → PASS.

- [ ] **Step 6: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikitd --all-targets -- -D warnings
cargo test -p ubikitd --bin ubikitd
git add crates/ubikitd/src/metrics crates/ubikitd/src/testing.rs crates/ubikitd/src/audio/mod.rs \
  crates/ubikitd/src/main.rs crates/ubikitd/src/app.rs
git commit -m "feat(daemon): add the monitor source contracts, the fake system and leases

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```
(`git mv` silinen `audio/testing.rs`'i zaten sahnelemiştir.)

---
### Task 8: `MetricsHub` ve özelliklerin ortak parçası (`monitor_common`)

Spec §4.1 (kurallar 1–11), §4.2, §4.3, §6.4, §6.6, §9.5 (erişim ön denetimi), D8, D25–D27. Bu görevin kodu plan yazılırken depo dışı bir kopyada derlendi ve testleri geçti (`clippy -D warnings` temiz). Görev 7 bitmiş olmalı; Görev 9 ve 12 ile paralel çalışabilir.

**Files:**
- Modify: `crates/ubikitd/src/metrics/hub.rs` (iskeleti doldur)
- Create: `crates/ubikitd/src/features/monitor_common.rs`
- Create (iskelet, SPDX + `//! Filled by a later task of the Phase 2 plan.`): `crates/ubikitd/src/features/{monitor_cpu,monitor_gpu,monitor_memory,connected_devices,monitor_network,monitor_disk,monitor_power,monitor_access}.rs`
- Modify: `crates/ubikitd/src/features/mod.rs` (modül bildirimleri), `crates/ubikitd/src/features/test_support.rs` (`MonitorHarness` + yardımcılar)

**Interfaces:**
- Consumes: Görev 7'nin `crate::metrics::{Sources, Readings, AppsReading, DiskIo, ProcWant, SourceError, TickHandle, ManualTicker, QueueSpawner, fake::*, leases::*}`, çekirdek modülleri (Görev 1–5), `crate::app::Msg`, `features::args::{invalid, str_arg}`.
- Produces (`crate::metrics::hub::MetricsHub`, hepsi `&self`):
  ```rust
  pub fn new(src: Sources, tx: async_channel::Sender<Msg>) -> Rc<MetricsHub>;
  pub fn sources(&self) -> &Sources;  pub fn now(&self) -> Mono;
  pub fn spawn(&self, fut: impl Future<Output = ()> + 'static);
  pub fn attach(&self, Family);  pub fn detach(&self, Family);
  pub fn watch(&self, Family, Client, Needs);  pub fn unwatch(&self, Family, Client);
  pub fn set_alert_needs(&self, Family, Needs);  pub fn set_prefs(&self, MonitorPrefs);  pub fn prefs(&self) -> MonitorPrefs;
  pub fn readings(&self) -> Ref<'_, Readings>;
  pub fn seq(&self, Family) -> u64;  pub fn point(&self, Family) -> Value;  pub fn history_json(&self, Family) -> Value;
  pub fn sampling(&self, Family) -> Sampling;  pub fn ui_active(&self, Family) -> bool;
  pub fn has_need(&self, Family, Need) -> bool;  pub fn is_running(&self, Family) -> bool;  pub fn plan(&self) -> SamplingPlan;
  pub fn access(&self, Capability) -> Access;  pub fn helper_state(&self) -> HelperState;
  pub fn set_access_pending(&self, Capability, bool);  pub fn refresh_access(&self);  pub fn set_helper_status(&self, HelperStatus);
  pub fn cooldown(&self) -> &RefCell<Cooldown>;  pub fn warn_rarely(&self, key: &str, text: &str);
  pub fn post(&self, feature: &'static str, action: &'static str, args: Value);   // özelliğin kendi görev sonuçları
  pub fn read_now(&self, Kind);                                                  // ör. çıkarmadan sonra disk kullanımı
  pub fn post(&self, feature: &'static str, action: &'static str, args: Value);   // özelliğin kendi görev sonuçları
  pub fn read_now(&self, Kind);                                                  // ör. çıkarmadan sonra disk kullanımı
  pub fn tick_now(&self);
  ```
  Hub, ailesi çalışan her özelliğe `Msg::Internal { feature: family.feature_id(), action: "_metrics", args: {"fresh": [kind…], "plan": bool} }` gönderir (taze tür yoksa ve plan değişmediyse göndermez).
- Produces (`crate::features::monitor_common`): `parse_client`, `parse_watch(Family, &Value) -> Result<(Client, Needs), InvokeError>`, `common_action(&MetricsHub, Family, &str, &Value) -> Option<Result<Option<Value>, InvokeError>>` (`watch`/`unwatch`/`history`; `Some(Ok(None))` = durumla yanıtla), `metrics_args(&Value) -> (Vec<Kind>, bool)`, `View` (`refresh(hub, f, compute)` — istemci yoksa dondurur; `update(hub, f, plan, compute)` — `plan: true` ise her zaman yeniden hesaplar; `force(compute)`, `clear()`, `state(hub, f) -> Map`), `history_fields(hub, f, &mut Map)`, `alert_needs(Family, &AlertPrefs) -> Needs`, `start(hub, f, ctx)`, `settings_changed(hub, f, ctx)`, `send_alert(&Rc<MetricsHub>, AlertKind, title, body) -> bool`, `radix() -> char`, `locale() -> Locale`.
- Produces (`crate::features::test_support`, yalnız test): `MonitorHarness { fake, hub, spawner, settings, writes, rx }` + `new(patch: Value)`, `ctx()`, `commit()`, `set(feature_or_"monitor", key, SettingValue)`, `advance(ms)`, `patch(Value)`, `drain() -> Vec<(&str, &str, Value)>`, `calls(op) -> Vec<Value>`; serbest fonksiyon `proc_stat(busy, idle) -> String`. Özellik testleri `_metrics` argümanını elle kurmaz: `hub.tick_now()` sonrası `drain()` ile gerçek iletileri alıp `invoke` eder.

**Uygulama notları (kodun gerekçeleri):**
- Boş plan varsayılan aralıkla başlatılır; böylece `attach` plan değişikliği sayılmaz ve tüketici yokken hiç ileti gitmez (§4.1 kural 10–11, kabul §16.3).
- `watch` aynı ihtiyaçlarla yenilenirse (`PutOutcome::Refreshed`) yalnız bitiş zamanlayıcısı kurulur, tik atılmaz (her 5 s'lik yenileme ek okuma yapmasın).
- Yeni `panel`/`detail` kiralaması 900 ms'lik `gpu_defer_until` kurar; bu süre içinde `gpu`/`procs_gpu` vadeli olsa da okunmaz; `ticker.once(GPU_DEFER)` sonraki tiki tetikler (sahte modda test saati ilerletip `sys_tick` atar).
- Okunan her tür `DueTracker::mark` ile işaretlenir (okuma başarısız olsa da); başarısız CPU/bellek okuması `Carry` ile taşınır, taşınan değer geçmişe itilmez.
- Uygulama adları `gio::AppInfo::all()` içinden `<id>.desktop` ile bulunur ve önbelleğe alınır (gio 0.22'de `DesktopAppInfo` ayrı `gio-unix` crate'indedir; yeni crate eklenmez).
- UPower bağlantısı plan ilk güç türünü istediğinde `spawn` ile açılır; başarısızlıkta 30 s sonra yeniden denenir; plan güç/SMART istemeyince 60 s sonra `release_connections` bağlantıları bırakır. `nvidia-smi` yalnız `gpu`/`gpu_temp` plandayken açıktır.
- Yardımcı `NotAuthorized` derse yetki yerelde düşürülür (`lose_grant`), plan yeniden hesaplanır ve ilgili özellik `plan: true` iletisi alır.

- [ ] **Step 1: Özellik modül iskeletleri ve `features/mod.rs`**

İskelet dosyalarını oluştur. `features/mod.rs`'te alfabetik yerlerine:

```rust
// Task 13 registers the monitor features.
#[allow(dead_code)]
pub mod connected_devices;
```
ve `pub mod mixer;` satırından sonra her biri `#[allow(dead_code)]` ile `monitor_access`, `monitor_common`, `monitor_cpu`, `monitor_disk`, `monitor_gpu`, `monitor_memory`, `monitor_network`, `monitor_power`.

- [ ] **Step 2: `test_support.rs`'e test tezgâhı**

`crates/ubikitd/src/features/test_support.rs` sonuna (mevcut içe aktarmalar yeterli: `Rc`, `RefCell`, `Duration`, `Value`, `MemoryBackend`, `FeatureCtx`, `SettingWrite`, `SettingValue`, `SettingsBackend`, `schema_id`, `Msg`):

```rust
// Used by the monitor feature tests of Tasks 10–11; Task 13 drops these allows.
#[allow(dead_code)]
/// A monitor test bench: the fake system, a hub on manual timers and a
/// queue spawner, and the settings a feature reads.
pub struct MonitorHarness {
    pub fake: Rc<crate::metrics::fake::FakeSystem>,
    pub hub: Rc<crate::metrics::hub::MetricsHub>,
    pub spawner: Rc<crate::metrics::QueueSpawner>,
    pub settings: MemoryBackend,
    pub writes: RefCell<Vec<SettingWrite>>,
    pub rx: async_channel::Receiver<Msg>,
}

#[allow(dead_code)]
impl MonitorHarness {
    /// `patch` is merged into an empty fake snapshot.
    pub fn new(patch: Value) -> MonitorHarness {
        use crate::metrics::fake::{FakeSnapshot, FakeSystem};
        let fake = FakeSystem::new(FakeSnapshot::default());
        fake.set(&patch).expect("valid fake patch");
        let ticker = Rc::new(crate::metrics::ManualTicker::default());
        let spawner = Rc::new(crate::metrics::QueueSpawner::default());
        let mut src = crate::metrics::Sources::fake(&fake);
        src.ticker = ticker.clone();
        src.spawner = spawner.clone();
        let (tx, rx) = async_channel::unbounded();
        let hub = crate::metrics::hub::MetricsHub::new(src, tx);
        MonitorHarness {
            fake,
            hub,
            spawner,
            settings: MemoryBackend::with_defaults(),
            writes: RefCell::new(Vec::new()),
            rx,
        }
    }

    pub fn ctx(&self) -> FeatureCtx<'_> {
        FeatureCtx {
            settings: &self.settings,
            writes: &self.writes,
        }
    }

    /// Applies staged writes like the runtime does after each call.
    pub fn commit(&mut self) {
        for w in self.writes.take() {
            self.settings
                .set(&w.schema, &w.key, w.value)
                .expect("valid write");
        }
    }

    /// Sets a key of a feature's schema (`monitor_cpu`) or of `monitor`.
    pub fn set(&mut self, schema_or_feature: &str, key: &str, value: SettingValue) {
        let schema = if schema_or_feature == "monitor" {
            ubikit_core::settings::MONITOR_SCHEMA.to_string()
        } else {
            schema_id(schema_or_feature)
        };
        self.settings
            .set(&schema, key, value)
            .expect("valid setting");
    }

    pub fn advance(&self, ms: u64) {
        self.fake.advance(Duration::from_millis(ms));
    }

    pub fn patch(&self, patch: Value) {
        self.fake.set(&patch).expect("valid fake patch");
    }

    /// `(feature, args)` of the internal messages sent so far.
    pub fn drain(&self) -> Vec<(&'static str, &'static str, Value)> {
        let mut out = Vec::new();
        while let Ok(Msg::Internal {
            feature,
            action,
            args,
        }) = self.rx.try_recv()
        {
            out.push((feature, action, args));
        }
        out
    }

    /// Details of the fake calls named `op`, taking every call.
    pub fn calls(&self, op: &str) -> Vec<Value> {
        self.fake
            .take_calls()
            .into_iter()
            .filter(|c| c.op == op)
            .map(|c| c.detail)
            .collect()
    }
}

#[allow(dead_code)]
/// A /proc/stat with one core and the given busy and idle ticks.
pub fn proc_stat(busy: u64, idle: u64) -> String {
    format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 {busy} 0 0 {idle} 0 0 0 0 0 0\n")
}
```

- [ ] **Step 3: Hub testleri (önce)**

`metrics/hub.rs` sonuna:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::fake::{FakeSnapshot, FakeSystem};
    use crate::metrics::{ManualTicker, QueueSpawner};
    use serde_json::json;

    struct T {
        fake: Rc<FakeSystem>,
        hub: Rc<MetricsHub>,
        ticker: Rc<ManualTicker>,
        spawner: Rc<QueueSpawner>,
        rx: async_channel::Receiver<Msg>,
    }

    fn setup(patch: Value) -> T {
        let fake = FakeSystem::new(FakeSnapshot::default());
        fake.set(&patch).unwrap();
        let ticker = Rc::new(ManualTicker::default());
        let spawner = Rc::new(QueueSpawner::default());
        let mut src = Sources::fake(&fake);
        src.ticker = ticker.clone();
        src.spawner = spawner.clone();
        let (tx, rx) = async_channel::unbounded();
        let hub = MetricsHub::new(src, tx);
        T {
            fake,
            hub,
            ticker,
            spawner,
            rx,
        }
    }

    impl T {
        /// `(feature, fresh kinds, plan)` of every `_metrics` sent so far.
        fn drain(&self) -> Vec<(&'static str, Vec<String>, bool)> {
            let mut out = Vec::new();
            while let Ok(Msg::Internal {
                feature,
                action,
                args,
            }) = self.rx.try_recv()
            {
                assert_eq!(action, "_metrics");
                let fresh = args["fresh"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|k| k.as_str().unwrap().to_string())
                    .collect();
                out.push((feature, fresh, args["plan"].as_bool().unwrap()));
            }
            out
        }

        fn advance(&self, ms: u64) {
            self.fake.advance(Duration::from_millis(ms));
        }
    }

    fn stat(busy: u64, idle: u64) -> String {
        format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 {busy} 0 0 {idle} 0 0 0 0 0 0\n")
    }

    fn needs(n: &[Need]) -> Needs {
        n.iter().copied().collect()
    }

    #[test]
    fn nothing_is_read_or_scheduled_without_consumers() {
        let t = setup(json!({}));
        for f in Family::ALL {
            t.hub.attach(f);
        }
        t.hub.tick_now();
        assert!(t.hub.plan().is_empty());
        assert_eq!(t.ticker.live_every.get(), 0);
        assert!(t.drain().is_empty());
        let ops: Vec<String> = t.fake.take_calls().into_iter().map(|c| c.op).collect();
        assert!(ops.is_empty(), "{ops:?}");
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Idle);
    }

    #[test]
    fn a_panel_lease_reads_at_once_then_on_its_stride() {
        let t = setup(json!({"proc_stat": stat(100, 100), "uptime": 5122.84}));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Usage]));
        assert_eq!(t.drain(), [("monitor_cpu", vec!["cpu".to_string()], true)]);
        assert_eq!(t.hub.readings().cpu.usage, None); // baseline
        assert_eq!(t.hub.readings().cpu.uptime, Some(5122.84));
        assert_eq!(*t.ticker.periods.borrow(), [Duration::from_secs(2)]);
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Foreground);
        // Nothing is due yet.
        t.hub.tick_now();
        assert!(t.drain().is_empty());
        t.fake.set(&json!({"proc_stat": stat(150, 150)})).unwrap();
        t.advance(2000);
        t.hub.tick_now();
        assert_eq!(t.drain(), [("monitor_cpu", vec!["cpu".to_string()], false)]);
        assert_eq!(t.hub.readings().cpu.usage, Some(0.5));
        assert_eq!(t.hub.seq(Family::Cpu), 1);
        assert_eq!(t.hub.point(Family::Cpu), json!({"cpu": 0.5}));
        let h = t.hub.history_json(Family::Cpu);
        assert_eq!(
            h,
            json!({"seq": 1, "interval": 2, "series": {"cpu": [0.5]}})
        );
    }

    #[test]
    fn leases_expire_and_sampling_stops() {
        let t = setup(json!({"proc_stat": stat(1, 1)}));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Topbar, needs(&[Need::Usage]));
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Background);
        assert!(!t.hub.plan().foreground);
        t.advance(61_000);
        t.hub.tick_now();
        assert!(t.hub.plan().is_empty());
        assert_eq!(t.ticker.live_every.get(), 0);
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Idle);
        assert!(!t.hub.ui_active(Family::Cpu));
    }

    #[test]
    fn unwatch_stops_at_once() {
        let t = setup(json!({"proc_stat": stat(1, 1)}));
        t.hub.attach(Family::Cpu);
        t.hub.watch(
            Family::Cpu,
            Client::Panel,
            needs(&[Need::Usage, Need::Cores]),
        );
        assert!(t.hub.readings().cpu.cores.is_some());
        t.hub.unwatch(Family::Cpu, Client::Panel);
        assert!(t.hub.plan().is_empty());
        assert!(t.hub.readings().cpu.cores.is_none());
    }

    #[test]
    fn the_gpu_waits_900_ms_after_the_panel_opens() {
        let t = setup(json!({
            "gpus": [{"pci": "0000:00:02.0", "card": "card1", "driver": "i915", "boot_vga": true}],
            "drm_clients": [{"pid": 10, "pdev": "0000:00:02.0", "client_id": 19, "engines": {"render": 0}}]
        }));
        t.hub.attach(Family::Gpu);
        t.hub
            .watch(Family::Gpu, Client::Panel, needs(&[Need::Usage]));
        assert_eq!(t.drain(), [("monitor_gpu", vec![], true)]);
        assert!(t.ticker.pending_once().contains(&GPU_DEFER));
        t.advance(900);
        t.hub.tick_now();
        assert_eq!(t.drain(), [("monitor_gpu", vec!["gpu".to_string()], false)]);
        let gpus = t.hub.readings().gpu.gpus.clone();
        assert_eq!(gpus.len(), 1);
        assert!(gpus[0].primary);
        assert_eq!(gpus[0].usage_source, Some(UsageSource::Fdinfo));
    }

    #[test]
    fn detach_forgets_leases_history_and_readings() {
        let t = setup(json!({"proc_stat": stat(100, 100)}));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Usage]));
        t.fake.set(&json!({"proc_stat": stat(200, 100)})).unwrap();
        t.advance(2000);
        t.hub.tick_now();
        assert_eq!(t.hub.seq(Family::Cpu), 1);
        t.hub.detach(Family::Cpu);
        assert!(!t.hub.ui_active(Family::Cpu));
        assert!(t.hub.plan().is_empty());
        assert_eq!(t.hub.readings().cpu.usage, None);
        assert_eq!(
            t.hub.history_json(Family::Cpu)["series"],
            json!({"cpu": []})
        );
    }

    #[test]
    fn alerts_alone_sample_in_the_background_without_a_ui() {
        let t = setup(json!({"proc_stat": stat(1, 1)}));
        t.hub.attach(Family::Cpu);
        t.hub.set_alert_needs(Family::Cpu, needs(&[Need::Usage]));
        assert_eq!(t.hub.sampling(Family::Cpu), Sampling::Background);
        assert!(!t.hub.ui_active(Family::Cpu));
        assert_eq!(*t.ticker.periods.borrow(), [Duration::from_secs(2)]);
        t.hub.set_alert_needs(Family::Cpu, Needs::new());
        assert!(t.hub.plan().is_empty());
    }

    #[test]
    fn an_interval_change_replans() {
        let t = setup(json!({"proc_stat": stat(1, 1)}));
        t.hub.attach(Family::Cpu);
        t.hub
            .watch(Family::Cpu, Client::Panel, needs(&[Need::Usage]));
        let mut p = t.hub.prefs();
        p.interval = 5;
        t.hub.set_prefs(p);
        assert_eq!(
            t.ticker.periods.borrow().last(),
            Some(&Duration::from_secs(5))
        );
    }

    #[test]
    fn upower_connects_on_demand_and_its_signals_read_at_once() {
        let battery = json!({"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2,
            "power_supply": true, "is_present": true, "state": 1, "percentage": 23.0});
        let t = setup(json!({"upower": {"available": true, "devices": [
            {"kind": 1, "power_supply": true, "online": true}, battery]}}));
        t.hub.attach(Family::Power);
        t.spawner.run(); // helper status
        t.hub
            .watch(Family::Power, Client::Panel, needs(&[Need::Battery]));
        assert!(!t.hub.readings().power.upower);
        t.spawner.run(); // UPower connect, then an immediate power read
        assert!(t.hub.readings().power.upower);
        assert_eq!(t.hub.readings().power.battery.charge, Some(0.23));
        t.drain();
        t.fake
            .set(&json!({"upower": {"devices": [{"kind": 1, "power_supply": true, "online": true},
                {"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2, "power_supply": true,
                 "is_present": true, "state": 1, "percentage": 24.0}]}}))
            .unwrap();
        assert_eq!(t.hub.readings().power.battery.charge, Some(0.24));
        assert_eq!(
            t.drain(),
            [("monitor_power", vec!["power".to_string()], false)]
        );
    }

    #[test]
    fn system_power_comes_from_the_helper_once_granted() {
        let t = setup(json!({
            "rapl_present": true,
            "helper": {"installed": true, "caps": {"system_power": {"supported": true, "granted": true}}},
            "helper_power": {"psys": 18.4},
            "upower": {"available": true, "devices": [{"kind": 1, "power_supply": true, "online": true}]}
        }));
        t.hub.attach(Family::Power);
        t.spawner.run();
        assert_eq!(
            t.hub.access(Capability::SystemPower).state,
            ubikit_core::monitor::access::AccessState::Granted
        );
        t.hub
            .watch(Family::Power, Client::Panel, needs(&[Need::Power]));
        assert!(t.hub.plan().has(Kind::SystemPower));
        t.spawner.run();
        assert_eq!(t.hub.readings().power.system_watts, Some(18.4));
        assert_eq!(
            t.hub.readings().power.system_source,
            Some(PowerOrigin::Psys)
        );
        // Revoked elsewhere: the next read is refused and the kind leaves the plan.
        t.fake.apply_op(&json!({"op": "helper", "state": {"caps": {"system_power": {"supported": true, "granted": false}}}})).unwrap();
        t.advance(2000);
        t.hub.tick_now();
        t.spawner.run();
        assert_eq!(
            t.hub.access(Capability::SystemPower).state,
            ubikit_core::monitor::access::AccessState::NeedsPermission
        );
        assert!(!t.hub.plan().has(Kind::SystemPower));
        assert_eq!(t.hub.readings().power.system_watts, None);
    }

    #[test]
    fn helper_free_prechecks_decide_availability() {
        let t = setup(json!({"rapl_present": false, "smartctl_present": true}));
        t.hub.attach(Family::Power);
        t.hub.attach(Family::Disk);
        t.spawner.run();
        use ubikit_core::monitor::access::AccessState;
        assert_eq!(
            t.hub.access(Capability::SystemPower).state,
            AccessState::Unavailable
        );
        assert_eq!(
            t.hub.access(Capability::DiskHealth).state,
            AccessState::NeedsPermission
        );
        t.hub.set_access_pending(Capability::DiskHealth, true);
        assert_eq!(
            t.hub.access(Capability::DiskHealth).state,
            AccessState::Pending
        );
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::hub` → derleme hatası (`MetricsHub` yok).

- [ ] **Step 4: Hub uygulaması**

`crates/ubikitd/src/metrics/hub.rs`'in tamamı (testlerden önce):

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The one sampler shared by the seven monitor features (spec §6.4, D25).
//! Leases and alert needs give a plan (§4.1); a GLib timer runs only while
//! the plan needs something; each tick reads the due kinds, applies the
//! carry and smoothing rules, pushes graph history and tells every feature
//! with fresh data through `_metrics`. Slow reads (UPower connect, helper,
//! SMART) are spawned and report back through the same message.

use std::cell::{Ref, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::monitor::access::{Access, Capability, HelperState, HelperStatus, Reason};
use ubikit_core::monitor::alerts::Cooldown;
use ubikit_core::monitor::cpu::{parse_proc_stat, topology_groups, CoreGroup, CoreMeter, CpuMeter};
use ubikit_core::monitor::disk::{
    build_volumes, merge_smart, parse_diskstats, parse_mountinfo, BlockInfo, DiskCounters, IoMeter,
    SmartView, VolumeNames,
};
use ubikit_core::monitor::gpu::{
    display_name, primary_gpu, usage_source, FdinfoMeter, GpuInfo, GpuView, UsageSource,
};
use ubikit_core::monitor::history::{HistorySet, Series};
use ubikit_core::monitor::memory::{
    memory_view, parse_meminfo, parse_psi, pressure_level, MemoryView,
};
use ubikit_core::monitor::network::{addresses, parse_net_dev, physical_counters, RateMeter};
use ubikit_core::monitor::plan::{DueTracker, PlanInput, SamplingPlan, GPU_DEFER};
use ubikit_core::monitor::power::{
    adapter_view, battery_view, health_is_plausible, peripherals, system_watts, PowerDomains,
    PowerOrigin, KIND_BATTERY,
};
use ubikit_core::monitor::prefs::MonitorPrefs;
use ubikit_core::monitor::procs::{
    energy, group, memory_values, reconcile, AppGroup, AppItem, AppKey, ProcessMeter, APP_LIMIT,
    CPU_MIN_PERCENT, GPU_MIN_PERCENT,
};
use ubikit_core::monitor::smooth::{
    Carry, GpuSmoother, TemperatureCache, CPU_CARRY_MISSES, MEMORY_CARRY,
};
use ubikit_core::monitor::thermal::{cpu_temperature, gpu_temperature};
use ubikit_core::monitor::usb::connected_devices;
use ubikit_core::monitor::{round1, Client, Family, Kind, Mono, Need, Needs, Sampling};

use super::leases::{LeaseTable, PutOutcome};
use super::{AppsReading, DiskIo, ProcWant, Readings, SourceError, Sources, TickHandle};
use crate::app::Msg;

/// UPower and UDisks connections stay this long after the plan stops
/// needing them, so open/close bursts do not reconnect.
pub const RELEASE_DELAY: Duration = Duration::from_secs(60);
pub const UPOWER_RETRY: Duration = Duration::from_secs(30);
const SLOW_TICK: Duration = Duration::from_millis(15);
const WARN_EVERY: Duration = Duration::from_secs(3600);

type Fresh = BTreeMap<Family, BTreeSet<Kind>>;
type Pushes = Vec<(Series, f64)>;

struct Meters {
    cpu: CpuMeter,
    cpu_carry: Carry<f64>,
    cores: CoreMeter,
    cpu_temp: TemperatureCache,
    gpu_temp: TemperatureCache,
    gpu: GpuSmoother,
    fdinfo: FdinfoMeter,
    /// Per-GPU raw usage and temperature of the last read.
    gpu_usage: BTreeMap<String, Option<f64>>,
    gpu_temps: BTreeMap<String, Option<f64>>,
    /// GPU app groups of this tick, for energy apps.
    gpu_groups: Vec<AppGroup>,
    memory: Carry<MemoryView>,
    net: RateMeter,
    io: IoMeter,
    procs: ProcessMeter,
    health_logged: bool,
}

impl Meters {
    fn new() -> Self {
        Meters {
            cpu: CpuMeter::default(),
            cpu_carry: Carry::new(CPU_CARRY_MISSES, None),
            cores: CoreMeter::default(),
            cpu_temp: TemperatureCache::new(true),
            gpu_temp: TemperatureCache::new(true),
            gpu: GpuSmoother::new(),
            fdinfo: FdinfoMeter::default(),
            gpu_usage: BTreeMap::new(),
            gpu_temps: BTreeMap::new(),
            gpu_groups: Vec::new(),
            memory: Carry::new(MEMORY_CARRY.0, Some(MEMORY_CARRY.1)),
            net: RateMeter::default(),
            io: IoMeter::default(),
            procs: ProcessMeter::default(),
            health_logged: false,
        }
    }

    fn reset(&mut self, f: Family) {
        let fresh = Meters::new();
        match f {
            Family::Cpu => {
                self.cpu = fresh.cpu;
                self.cpu_carry = fresh.cpu_carry;
                self.cores = fresh.cores;
                self.cpu_temp = fresh.cpu_temp;
                self.procs = fresh.procs;
            }
            Family::Gpu => {
                self.gpu = fresh.gpu;
                self.gpu_temp = fresh.gpu_temp;
                self.fdinfo = fresh.fdinfo;
                self.gpu_usage.clear();
                self.gpu_temps.clear();
                self.gpu_groups.clear();
            }
            Family::Memory => self.memory = fresh.memory,
            Family::Network => self.net = fresh.net,
            Family::Disk => self.io = fresh.io,
            Family::Power | Family::Usb => {}
        }
    }
}

struct HubState {
    running: BTreeSet<Family>,
    leases: LeaseTable,
    alerts: BTreeMap<Family, Needs>,
    prefs: MonitorPrefs,
    plan: SamplingPlan,
    due: DueTracker,
    history: HistorySet,
    meters: Meters,
    timer: Option<TickHandle>,
    expiry: Option<TickHandle>,
    defer: Option<TickHandle>,
    release: Option<TickHandle>,
    gpu_defer_until: Option<Mono>,
    nvidia_on: bool,
    upower_busy: bool,
    upower_retry_at: Option<Mono>,
    helper_busy: bool,
    smart_busy: bool,
}

impl HubState {
    fn new() -> Self {
        let prefs = MonitorPrefs::default();
        HubState {
            running: BTreeSet::new(),
            leases: LeaseTable::default(),
            alerts: BTreeMap::new(),
            // The empty plan of the default interval, so attaching a feature
            // is not a plan change.
            plan: SamplingPlan {
                interval: prefs.interval,
                ..Default::default()
            },
            prefs,
            due: DueTracker::default(),
            history: HistorySet::default(),
            meters: Meters::new(),
            timer: None,
            expiry: None,
            defer: None,
            release: None,
            gpu_defer_until: None,
            nvidia_on: false,
            upower_busy: false,
            upower_retry_at: None,
            helper_busy: false,
            smart_busy: false,
        }
    }
}

pub struct MetricsHub {
    me: Weak<MetricsHub>,
    src: Sources,
    tx: async_channel::Sender<Msg>,
    st: RefCell<HubState>,
    readings: RefCell<Readings>,
    cooldown: RefCell<Cooldown>,
    warned: RefCell<BTreeMap<String, Mono>>,
    names: RefCell<BTreeMap<String, Option<String>>>,
}

fn mark(fresh: &mut Fresh, f: Family, k: Kind) {
    fresh.entry(f).or_default().insert(k);
}

/// Core usage in group order (performance cores first on hybrid CPUs).
fn order_cores(groups: &[CoreGroup], usage: Option<Vec<Option<f64>>>) -> Vec<Option<f64>> {
    groups
        .iter()
        .flat_map(|g| g.cores.iter())
        .map(|i| usage.as_ref().and_then(|u| u.get(*i).copied().flatten()))
        .collect()
}

fn max_opt(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

fn apps(items: Option<Vec<AppItem>>) -> AppsReading {
    match items {
        None => AppsReading {
            measuring: true,
            items: Vec::new(),
        },
        Some(items) => AppsReading {
            measuring: false,
            items,
        },
    }
}

impl MetricsHub {
    pub fn new(src: Sources, tx: async_channel::Sender<Msg>) -> Rc<MetricsHub> {
        let hub = Rc::new_cyclic(|me| MetricsHub {
            me: me.clone(),
            src,
            tx,
            st: RefCell::new(HubState::new()),
            readings: RefCell::new(Readings::default()),
            cooldown: RefCell::new(Cooldown::default()),
            warned: RefCell::new(BTreeMap::new()),
            names: RefCell::new(BTreeMap::new()),
        });
        let weak = hub.me.clone();
        hub.src.power.set_listener(Box::new(move || {
            if let Some(hub) = weak.upgrade() {
                hub.power_changed();
            }
        }));
        hub
    }

    pub fn sources(&self) -> &Sources {
        &self.src
    }

    pub fn now(&self) -> Mono {
        self.src.clock.now()
    }

    pub fn spawn(&self, fut: impl Future<Output = ()> + 'static) {
        self.src.spawner.spawn(Box::pin(fut));
    }

    /// The feature started. Reads nothing: sampling starts with a lease or
    /// an alert.
    pub fn attach(&self, f: Family) {
        let inserted = self.st.borrow_mut().running.insert(f);
        if inserted && matches!(f, Family::Power | Family::Disk) {
            self.precheck();
            self.refresh_access();
        }
        self.tick_now();
    }

    /// The feature stopped: its leases, alert needs, history and readings go.
    pub fn detach(&self, f: Family) {
        {
            let mut st = self.st.borrow_mut();
            st.running.remove(&f);
            st.leases.remove_family(f);
            st.alerts.remove(&f);
            st.history.clear(f);
            st.meters.reset(f);
        }
        self.reset_readings(f);
        self.tick_now();
    }

    pub fn watch(&self, f: Family, c: Client, needs: Needs) {
        let now = self.now();
        let outcome = self.st.borrow_mut().leases.put(f, c, needs, now);
        if outcome == PutOutcome::New && matches!(c, Client::Panel | Client::Detail) {
            self.defer_gpu(now);
        }
        if outcome == PutOutcome::Refreshed {
            self.arm_expiry(now);
        } else {
            self.tick_now();
        }
    }

    pub fn unwatch(&self, f: Family, c: Client) {
        if self.st.borrow_mut().leases.remove(f, c) {
            self.tick_now();
        }
    }

    pub fn set_alert_needs(&self, f: Family, needs: Needs) {
        let changed = {
            let mut st = self.st.borrow_mut();
            if needs.is_empty() {
                st.alerts.remove(&f).is_some()
            } else {
                st.alerts.insert(f, needs.clone()) != Some(needs)
            }
        };
        if changed {
            self.tick_now();
        }
    }

    /// Ignored when equal (every feature passes the same preferences).
    pub fn set_prefs(&self, p: MonitorPrefs) {
        let changed = {
            let mut st = self.st.borrow_mut();
            let changed = st.prefs != p;
            st.prefs = p;
            changed
        };
        if changed {
            self.tick_now();
        }
    }

    pub fn prefs(&self) -> MonitorPrefs {
        self.st.borrow().prefs.clone()
    }

    pub fn readings(&self) -> Ref<'_, Readings> {
        self.readings.borrow()
    }

    pub fn seq(&self, f: Family) -> u64 {
        self.st.borrow().history.seq(f)
    }

    pub fn point(&self, f: Family) -> Value {
        self.st.borrow().history.point_json(f)
    }

    /// `history` action result (§7).
    pub fn history_json(&self, f: Family) -> Value {
        let st = self.st.borrow();
        json!({
            "seq": st.history.seq(f),
            "interval": st.prefs.interval,
            "series": st.history.series_json(f),
        })
    }

    pub fn sampling(&self, f: Family) -> Sampling {
        self.st.borrow().plan.sampling_of(f)
    }

    /// Some client shows this family; without one the state is frozen (D8).
    pub fn ui_active(&self, f: Family) -> bool {
        self.st.borrow().leases.has_ui(f)
    }

    pub fn has_need(&self, f: Family, need: Need) -> bool {
        self.st.borrow().leases.has_need(f, need)
    }

    #[cfg(test)]
    pub fn plan(&self) -> SamplingPlan {
        self.st.borrow().plan.clone()
    }

    pub fn access(&self, cap: Capability) -> Access {
        self.readings.borrow().access.access(cap)
    }

    pub fn helper_state(&self) -> HelperState {
        self.readings.borrow().access.helper.state
    }

    pub fn cooldown(&self) -> &RefCell<Cooldown> {
        &self.cooldown
    }

    /// Logs a source problem at most once an hour per key.
    pub fn warn_rarely(&self, key: &str, text: &str) {
        let now = self.now();
        let mut warned = self.warned.borrow_mut();
        let due = warned
            .get(key)
            .is_none_or(|at| now.saturating_sub(*at) >= WARN_EVERY);
        if due {
            warned.insert(key.to_string(), now);
            tracing::warn!("{text}");
        }
    }

    pub fn set_access_pending(&self, cap: Capability, pending: bool) {
        {
            let mut r = self.readings.borrow_mut();
            if pending {
                r.access.pending.insert(cap);
            } else {
                r.access.pending.remove(&cap);
            }
        }
        self.deliver_plan(&[cap.family()]);
    }

    /// Asks the helper for its status again (after a grant or an install).
    pub fn refresh_access(&self) {
        let helper = self.src.helper.clone();
        let weak = self.me.clone();
        self.spawn(async move {
            let status = helper.status().await;
            if let Some(hub) = weak.upgrade() {
                hub.set_helper_status(status);
            }
        });
    }

    pub fn set_helper_status(&self, status: HelperStatus) {
        self.readings.borrow_mut().access.helper = status;
        self.tick_now();
        self.deliver_plan(&[Family::Power, Family::Disk]);
    }

    /// The helper said NotAuthorized: the grant was removed elsewhere.
    fn lose_grant(&self, cap: Capability) {
        if let Some(c) = self.readings.borrow_mut().access.helper.caps.get_mut(&cap) {
            c.granted = false;
        }
        self.tick_now();
        self.deliver_plan(&[cap.family()]);
    }

    fn precheck(&self) {
        let sys = &self.src.system;
        let mut r = self.readings.borrow_mut();
        r.access.precheck.insert(
            Capability::SystemPower,
            if sys.rapl_present() {
                Ok(())
            } else {
                Err(Reason::Hardware)
            },
        );
        r.access.precheck.insert(
            Capability::DiskHealth,
            if sys.smartctl_present() {
                Ok(())
            } else {
                Err(Reason::MissingTool)
            },
        );
    }

    fn reset_readings(&self, f: Family) {
        let mut r = self.readings.borrow_mut();
        match f {
            Family::Cpu => r.cpu = Default::default(),
            Family::Gpu => r.gpu = Default::default(),
            Family::Memory => r.memory = Default::default(),
            Family::Network => r.network = Default::default(),
            Family::Disk => r.disk = Default::default(),
            Family::Power => r.power = Default::default(),
            Family::Usb => r.usb = Default::default(),
        }
    }

    fn defer_gpu(&self, now: Mono) {
        let weak = self.me.clone();
        let handle = self.src.ticker.once(
            GPU_DEFER,
            Box::new(move || {
                if let Some(hub) = weak.upgrade() {
                    hub.tick_now();
                }
            }),
        );
        let mut st = self.st.borrow_mut();
        st.gpu_defer_until = Some(now + GPU_DEFER);
        st.defer = Some(handle);
    }

    /// Sends an internal action to a feature (results of its own tasks).
    pub fn post(&self, feature: &'static str, action: &'static str, args: Value) {
        let _ = self.tx.try_send(Msg::Internal {
            feature,
            action,
            args,
        });
    }

    /// Reads one kind now if it is planned (after an eject, for example).
    pub fn read_now(&self, k: Kind) {
        self.st.borrow_mut().due.forget(k);
        self.tick_now();
    }

    /// A tick now: after a plan change, for `sys_tick`, and from timers.
    pub fn tick_now(&self) {
        self.tick(false);
    }

    fn on_timer(&self) {
        self.tick(true);
    }

    fn tick(&self, advance: bool) {
        let started = std::time::Instant::now();
        let now = self.now();
        if advance {
            let mut st = self.st.borrow_mut();
            let wake = st.plan.wake_ticks;
            st.due.advance(wake);
        }
        let plan_changed = self.replan(now);
        let (due, plan) = {
            let mut st = self.st.borrow_mut();
            let mut due = st.due.due(&st.plan, now);
            match st.gpu_defer_until {
                Some(until) if now < until => {
                    due.retain(|k| !matches!(k, Kind::Gpu | Kind::ProcsGpu))
                }
                Some(_) => st.gpu_defer_until = None,
                None => {}
            }
            for k in &due {
                let stride = st.plan.strides[k];
                st.due.mark(*k, stride, now);
            }
            (due, st.plan.clone())
        };
        let fresh = self.read(&due, &plan, now);
        let took = started.elapsed();
        if took > SLOW_TICK {
            tracing::debug!("slow monitor tick: {took:?} for {due:?}");
        }
        self.deliver(&fresh, plan_changed);
    }

    fn deliver(&self, fresh: &Fresh, plan_changed: bool) {
        let running = self.st.borrow().running.clone();
        for f in running {
            let kinds = fresh.get(&f);
            if kinds.is_none() && !plan_changed {
                continue;
            }
            let list: Vec<&str> = kinds.into_iter().flatten().map(|k| k.as_str()).collect();
            let _ = self.tx.try_send(Msg::Internal {
                feature: f.feature_id(),
                action: "_metrics",
                args: json!({ "fresh": list, "plan": plan_changed }),
            });
        }
    }

    /// Access or pending state changed: these features re-read their state.
    fn deliver_plan(&self, families: &[Family]) {
        let running = self.st.borrow().running.clone();
        for f in families.iter().filter(|f| running.contains(f)) {
            let _ = self.tx.try_send(Msg::Internal {
                feature: f.feature_id(),
                action: "_metrics",
                args: json!({ "fresh": [], "plan": true }),
            });
        }
    }

    fn replan(&self, now: Mono) -> bool {
        let granted = self
            .readings
            .borrow()
            .access
            .granted(Capability::SystemPower);
        let (changed, dropped) = {
            let mut st = self.st.borrow_mut();
            st.leases.expire(now);
            let leases = st.leases.leases();
            let plan = SamplingPlan::compute(&PlanInput {
                running: &st.running,
                leases: &leases,
                alerts: &st.alerts,
                interval: st.prefs.interval,
                power_granted: granted,
            });
            if plan == st.plan {
                (false, Vec::new())
            } else {
                let dropped: Vec<Kind> = st
                    .plan
                    .strides
                    .keys()
                    .filter(|k| !plan.has(**k))
                    .copied()
                    .collect();
                for k in &dropped {
                    st.due.forget(*k);
                }
                let period_changed = plan.period() != st.plan.period();
                st.plan = plan;
                if period_changed {
                    st.timer = st.plan.period().map(|p| {
                        let weak = self.me.clone();
                        self.src.ticker.every(
                            p,
                            Box::new(move || {
                                if let Some(hub) = weak.upgrade() {
                                    hub.on_timer();
                                }
                            }),
                        )
                    });
                }
                (true, dropped)
            }
        };
        if changed {
            self.clear_dropped(&dropped);
            self.manage_connections();
        }
        self.arm_expiry(now);
        changed
    }

    fn arm_expiry(&self, now: Mono) {
        let next = self.st.borrow().leases.next_expiry();
        let handle = next.map(|at| {
            let weak = self.me.clone();
            self.src.ticker.once(
                at.saturating_sub(now) + Duration::from_millis(10),
                Box::new(move || {
                    if let Some(hub) = weak.upgrade() {
                        hub.tick_now();
                    }
                }),
            )
        });
        self.st.borrow_mut().expiry = handle;
    }

    /// Values of kinds that left the plan disappear from the states.
    fn clear_dropped(&self, dropped: &[Kind]) {
        let mut r = self.readings.borrow_mut();
        let mut st = self.st.borrow_mut();
        for k in dropped {
            match k {
                Kind::Cores => {
                    r.cpu.cores = None;
                    st.meters.cores.reset();
                }
                Kind::ProcsCpu => {
                    r.cpu.apps = None;
                    r.power.energy_apps = None;
                    st.meters.procs.reset();
                }
                Kind::ProcsGpu => {
                    r.gpu.apps = None;
                    st.meters.gpu_groups.clear();
                }
                Kind::ProcsMem => r.memory.apps = None,
                Kind::Addresses => r.network.addresses = None,
                Kind::Peripherals => r.power.peripherals = None,
                Kind::Usb => r.usb.devices = None,
                Kind::Smart => {
                    r.disk.smart.clear();
                    r.disk.smart_checked.clear();
                }
                Kind::SystemPower => {
                    r.power.domains = None;
                    let (w, origin) = system_watts(None, &r.power.battery);
                    r.power.system_watts = w;
                    r.power.system_source = origin;
                }
                _ => {}
            }
        }
    }

    /// nvidia-smi runs only while GPU kinds are planned; UPower and UDisks
    /// are released 60 s after the plan stops needing them.
    fn manage_connections(&self) {
        let (gpu_on, interval, need_power, need_disks) = {
            let st = self.st.borrow();
            let p = &st.plan;
            (
                p.has(Kind::Gpu) || p.has(Kind::GpuTemp),
                p.interval,
                p.has(Kind::Power) || p.has(Kind::Peripherals) || p.has(Kind::SystemPower),
                p.has(Kind::Smart),
            )
        };
        let toggle_nvidia = {
            let mut st = self.st.borrow_mut();
            let toggle =
                st.nvidia_on != gpu_on && (st.nvidia_on || self.src.system.nvidia_available());
            if toggle {
                st.nvidia_on = gpu_on;
            }
            toggle
        };
        if toggle_nvidia {
            self.src.system.set_nvidia_active(gpu_on, interval * 1000);
        }
        let release = if need_power && need_disks {
            None
        } else {
            let weak = self.me.clone();
            Some(self.src.ticker.once(
                RELEASE_DELAY,
                Box::new(move || {
                    if let Some(hub) = weak.upgrade() {
                        hub.release_connections();
                    }
                }),
            ))
        };
        self.st.borrow_mut().release = release;
    }

    fn release_connections(&self) {
        let (power, disks) = {
            let st = self.st.borrow();
            let p = &st.plan;
            (
                p.has(Kind::Power) || p.has(Kind::Peripherals) || p.has(Kind::SystemPower),
                p.has(Kind::Smart),
            )
        };
        if !power && self.src.power.connected() {
            self.src.power.disconnect();
            self.readings.borrow_mut().power.upower = false;
        }
        if !disks {
            self.src.disks.release();
        }
    }

    fn read(&self, due: &[Kind], plan: &SamplingPlan, now: Mono) -> Fresh {
        let has = |k: Kind| due.contains(&k);
        let mut fresh = Fresh::new();
        let mut pushes = Pushes::new();
        {
            let mut st = self.st.borrow_mut();
            let mut r = self.readings.borrow_mut();
            let (st, r) = (&mut *st, &mut *r);
            self.read_cpu(st, r, &has, plan, now, &mut fresh, &mut pushes);
            self.read_gpu(st, r, &has, plan, now, &mut fresh, &mut pushes);
            self.read_memory(st, r, &has, now, &mut fresh, &mut pushes);
            self.read_processes(st, r, &has, plan, now, &mut fresh);
            self.read_network(st, r, &has, now, &mut fresh, &mut pushes);
            self.read_disks(st, r, &has, now, &mut fresh, &mut pushes);
            if has(Kind::Usb) {
                r.usb.devices = Some(connected_devices(&self.src.system.usb_devices()));
                mark(&mut fresh, Family::Usb, Kind::Usb);
            }
            if (has(Kind::Power) || has(Kind::Peripherals)) && self.src.power.connected() {
                let (battery, periph) = (has(Kind::Power), has(Kind::Peripherals));
                self.power_now(st, r, now, battery, periph, &mut pushes);
                if battery {
                    mark(&mut fresh, Family::Power, Kind::Power);
                }
                if periph {
                    mark(&mut fresh, Family::Power, Kind::Peripherals);
                }
            }
            st.history.push(&pushes);
        }
        let wants_power = has(Kind::Power) || has(Kind::Peripherals) || has(Kind::SystemPower);
        if wants_power && !self.src.power.connected() {
            self.connect_upower(now);
        }
        if has(Kind::SystemPower) {
            self.read_helper_power();
        }
        if has(Kind::Smart) {
            self.read_smart();
        }
        fresh
    }

    #[allow(clippy::too_many_arguments)]
    fn read_cpu(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        plan: &SamplingPlan,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
    ) {
        let sys = &self.src.system;
        if has(Kind::Cpu) || has(Kind::Cores) {
            let times = sys.proc_stat().ok().and_then(|t| parse_proc_stat(&t));
            if has(Kind::Cpu) {
                r.cpu.uptime = sys.uptime();
                match &times {
                    Some(t) => {
                        match st.meters.cpu.update(t.total, now) {
                            Some(u) => {
                                st.meters.cpu_carry.fresh(u, now);
                                r.cpu.usage = Some(u);
                                r.cpu.usage_at = Some(now);
                                pushes.push((Series::Cpu, u));
                            }
                            None => {
                                st.meters.cpu_carry.clear();
                                r.cpu.usage = None;
                                r.cpu.usage_at = None;
                            }
                        }
                        mark(fresh, Family::Cpu, Kind::Cpu);
                    }
                    None => {
                        r.cpu.usage = st.meters.cpu_carry.miss(now);
                        r.cpu.usage_at = st.meters.cpu_carry.read_at();
                    }
                }
            }
            if let (true, Some(t)) = (has(Kind::Cores), times) {
                let (core_list, atom_list) = sys.cpu_topology();
                let groups =
                    topology_groups(t.cores.len(), core_list.as_deref(), atom_list.as_deref());
                let usage = st.meters.cores.update(t.cores, now);
                r.cpu.cores = Some(order_cores(&groups, usage));
                r.cpu.groups = groups;
                mark(fresh, Family::Cpu, Kind::Cores);
            }
        }
        if has(Kind::CpuTemp) {
            let raw = cpu_temperature(&sys.hwmons(), &sys.thermal_zones());
            let stride = plan.strides.get(&Kind::CpuTemp).copied().unwrap_or(1) * plan.interval;
            let v = st.meters.cpu_temp.update(raw, now, stride);
            r.cpu.temperature = v.map(|x| x.0);
            r.cpu.temperature_at = v.map(|x| x.1);
            mark(fresh, Family::Cpu, Kind::CpuTemp);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn read_gpu(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        plan: &SamplingPlan,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
    ) {
        if !(has(Kind::Gpu) || has(Kind::GpuTemp) || has(Kind::ProcsGpu)) {
            return;
        }
        let sys = &self.src.system;
        let gpus: Vec<GpuInfo> = sys.gpus();
        let nv_ok = sys.nvidia_available();
        let nvidia = if gpus.iter().any(|g| g.driver == "nvidia") {
            sys.nvidia()
        } else {
            Vec::new()
        };
        let source = |g: &GpuInfo| usage_source(&g.driver, nv_ok);
        if has(Kind::Gpu) || has(Kind::ProcsGpu) {
            let fdinfo = if gpus.iter().any(|g| source(g) == Some(UsageSource::Fdinfo)) {
                let stale =
                    Duration::from_secs(30).max(Duration::from_secs(4 * u64::from(plan.interval)));
                st.meters.fdinfo.update(&sys.drm_clients(), now, stale)
            } else {
                None
            };
            for g in &gpus {
                let u = match source(g) {
                    Some(UsageSource::Amdgpu) => g.amd_busy.map(|b| (b / 100.0).clamp(0.0, 1.0)),
                    Some(UsageSource::NvidiaSmi) => {
                        nvidia.iter().find(|n| n.pci == g.pci).and_then(|n| n.usage)
                    }
                    Some(UsageSource::Fdinfo) => fdinfo
                        .as_ref()
                        .map(|u| u.per_gpu.get(&g.pci).copied().unwrap_or(0.0)),
                    None => None,
                };
                st.meters.gpu_usage.insert(g.pci.clone(), u);
            }
            if has(Kind::ProcsGpu) {
                let groups = fdinfo.as_ref().map(|u| {
                    let samples = sys.processes(ProcWant::default());
                    let overall = r.gpu.usage.map_or(f64::MAX, |g| g * 100.0);
                    reconcile(
                        group(&u.per_pid, &samples, GPU_MIN_PERCENT),
                        overall,
                        APP_LIMIT,
                    )
                });
                st.meters.gpu_groups = groups.clone().unwrap_or_default();
                r.gpu.apps = Some(apps(groups.as_deref().map(|g| self.items(g, false))));
                mark(fresh, Family::Gpu, Kind::ProcsGpu);
            }
        }
        let primary = primary_gpu(&gpus, |g| source(g).is_some());
        if has(Kind::Gpu) {
            let raw =
                primary.and_then(|i| st.meters.gpu_usage.get(&gpus[i].pci).copied().flatten());
            r.gpu.usage = st.meters.gpu.push(raw, now);
            if let (Some(_), Some(u)) = (raw, r.gpu.usage) {
                pushes.push((Series::Gpu, u));
            }
            mark(fresh, Family::Gpu, Kind::Gpu);
        }
        if has(Kind::GpuTemp) {
            let hwmons = sys.hwmons();
            let mut hottest = None;
            for g in &gpus {
                let t = if g.asleep {
                    None
                } else {
                    hwmons
                        .iter()
                        .filter(|h| h.device.as_deref() == Some(g.pci.as_str()))
                        .map(gpu_temperature)
                        .fold(None, max_opt)
                        .or_else(|| {
                            nvidia
                                .iter()
                                .find(|n| n.pci == g.pci)
                                .and_then(|n| n.temperature)
                        })
                };
                hottest = max_opt(hottest, t);
                st.meters.gpu_temps.insert(g.pci.clone(), t);
            }
            let stride = plan.strides.get(&Kind::GpuTemp).copied().unwrap_or(1) * plan.interval;
            let v = st.meters.gpu_temp.update(hottest, now, stride);
            r.gpu.temperature = v.map(|x| x.0);
            r.gpu.temperature_at = v.map(|x| x.1);
            mark(fresh, Family::Gpu, Kind::GpuTemp);
        }
        r.gpu.gpus = gpus
            .iter()
            .enumerate()
            .map(|(i, g)| GpuView {
                id: g.pci.clone(),
                name: display_name(g),
                driver: g.driver.clone(),
                primary: Some(i) == primary,
                usage: st.meters.gpu_usage.get(&g.pci).copied().flatten(),
                usage_source: source(g),
                temperature: st.meters.gpu_temps.get(&g.pci).copied().flatten(),
                asleep: g.asleep,
            })
            .collect();
        r.gpu.no_usage_subject = gpus
            .iter()
            .find(|g| source(g).is_none())
            .map(|g| g.pci.clone());
    }

    fn read_memory(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
    ) {
        if !has(Kind::Memory) {
            return;
        }
        let sys = &self.src.system;
        match sys.meminfo().ok().and_then(|t| parse_meminfo(&t)) {
            Some(m) => {
                let view = memory_view(&m, sys.zram_compressed(), sys.zswap_enabled());
                let psi = sys.psi_memory().and_then(|t| parse_psi(&t));
                if let Some(level) = pressure_level(psi.as_ref(), Some(&m)) {
                    r.memory.pressure = Some(level);
                }
                if view.total > 0 {
                    pushes.push((Series::Memory, view.used as f64 / view.total as f64));
                    pushes.push((Series::MemoryApp, view.app as f64 / view.total as f64));
                }
                st.meters.memory.fresh(view.clone(), now);
                r.memory.view = Some(view);
                r.memory.read_at = Some(now);
                mark(fresh, Family::Memory, Kind::Memory);
            }
            None => r.memory.view = st.meters.memory.miss(now),
        }
    }

    fn read_processes(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        plan: &SamplingPlan,
        now: Mono,
        fresh: &mut Fresh,
    ) {
        let sys = &self.src.system;
        if has(Kind::ProcsCpu) {
            let samples = sys.processes(ProcWant {
                cpu: true,
                memory: false,
            });
            let per_pid =
                st.meters
                    .procs
                    .update(&samples, now, sys.clk_tck(), sys.ncpu(), plan.interval);
            let groups: Option<Vec<AppGroup>> = per_pid.map(|v| {
                let overall = r.cpu.usage.map_or(f64::MAX, |u| u * 100.0);
                reconcile(group(&v, &samples, CPU_MIN_PERCENT), overall, APP_LIMIT)
            });
            r.cpu.apps = Some(apps(groups.as_deref().map(|g| self.items(g, false))));
            mark(fresh, Family::Cpu, Kind::ProcsCpu);
            if st.leases.has_need(Family::Power, Need::EnergyApps) {
                // CPU share + GPU share of the same tick (§4.14).
                let gpu: &[AppGroup] = if st.running.contains(&Family::Gpu) {
                    &st.meters.gpu_groups
                } else {
                    &[]
                };
                let energy_items = groups
                    .as_deref()
                    .map(|c| self.items(&energy(c, gpu), false));
                r.power.energy_apps = Some(apps(energy_items));
                mark(fresh, Family::Power, Kind::ProcsCpu);
            }
        }
        if has(Kind::ProcsMem) {
            let samples = sys.processes(ProcWant {
                cpu: false,
                memory: true,
            });
            let overall = r.memory.view.as_ref().map_or(f64::MAX, |m| m.used as f64);
            let groups = reconcile(
                group(&memory_values(&samples), &samples, 1.0),
                overall,
                APP_LIMIT,
            );
            r.memory.apps = Some(apps(Some(self.items(&groups, true))));
            mark(fresh, Family::Memory, Kind::ProcsMem);
        }
    }

    fn read_network(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
    ) {
        if !(has(Kind::Network) || has(Kind::Addresses)) {
            return;
        }
        let sys = &self.src.system;
        let ifaces = sys.interfaces();
        if has(Kind::Network) {
            let counters = sys
                .net_dev()
                .ok()
                .map(|t| physical_counters(&parse_net_dev(&t), &ifaces));
            let rates = st.meters.net.update(counters.as_ref(), now);
            r.network.down = rates.map(|x| x.0);
            r.network.up = rates.map(|x| x.1);
            r.network.session_down = st.meters.net.session_down;
            r.network.session_up = st.meters.net.session_up;
            if let Some((down, up)) = rates {
                pushes.push((Series::NetDown, down));
                pushes.push((Series::NetUp, up));
            }
            mark(fresh, Family::Network, Kind::Network);
        }
        if has(Kind::Addresses) {
            r.network.addresses = Some(addresses(&ifaces));
            mark(fresh, Family::Network, Kind::Addresses);
        }
    }

    fn read_disks(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        has: &dyn Fn(Kind) -> bool,
        now: Mono,
        fresh: &mut Fresh,
        pushes: &mut Pushes,
    ) {
        let sys = &self.src.system;
        let need_volumes = has(Kind::DiskUsage)
            || ((has(Kind::DiskIo) || has(Kind::Smart)) && r.disk.volumes.is_empty());
        if need_volumes {
            if let Ok(text) = sys.mountinfo() {
                let blocks: BTreeMap<String, BlockInfo> = sys
                    .block_devices()
                    .into_iter()
                    .map(|b| (b.name.clone(), b))
                    .collect();
                let (root, home) = (gettext("System"), gettext("Home"));
                let stat = |m: &str| sys.statvfs(m).ok();
                r.disk.volumes = build_volumes(
                    &parse_mountinfo(&text),
                    &blocks,
                    &stat,
                    &VolumeNames {
                        root: &root,
                        home: &home,
                    },
                );
                r.disk.usage_at = Some(now);
                mark(fresh, Family::Disk, Kind::DiskUsage);
            }
        }
        if has(Kind::DiskIo) {
            let disks: BTreeSet<String> = r
                .disk
                .volumes
                .iter()
                .flat_map(|v| v.disks.iter().cloned())
                .collect();
            if let Ok(text) = sys.diskstats() {
                let ours: BTreeMap<String, DiskCounters> = parse_diskstats(&text)
                    .into_iter()
                    .filter(|(n, _)| disks.contains(n))
                    .collect();
                let rates = st.meters.io.update(&ours, now);
                r.disk.per_disk = ours
                    .keys()
                    .map(|d| {
                        let rate = rates.as_ref().and_then(|m| m.get(d));
                        let s = st.meters.io.session.get(d).copied().unwrap_or_default();
                        let io = DiskIo {
                            read: rate.map(|x| x.read),
                            write: rate.map(|x| x.write),
                            session_read: s.read,
                            session_written: s.written,
                        };
                        (d.clone(), io)
                    })
                    .collect();
                r.disk.read = rates.as_ref().map(|m| m.values().map(|x| x.read).sum());
                r.disk.write = rates.as_ref().map(|m| m.values().map(|x| x.write).sum());
                if let (Some(read), Some(write)) = (r.disk.read, r.disk.write) {
                    pushes.push((Series::DiskRead, read));
                    pushes.push((Series::DiskWrite, write));
                }
                mark(fresh, Family::Disk, Kind::DiskIo);
            }
        }
    }

    /// Battery, adapter and peripherals from UPower's cache.
    fn power_now(
        &self,
        st: &mut HubState,
        r: &mut Readings,
        now: Mono,
        battery: bool,
        periph: bool,
        pushes: &mut Pushes,
    ) {
        let mut view = self.src.power.snapshot();
        view.ucsi = self.src.system.ucsi_supplies();
        r.power.upower = true;
        r.power.upower_error = false;
        if battery {
            let b = battery_view(&view);
            if b.present && !st.meters.health_logged {
                let first = view
                    .devices
                    .iter()
                    .find(|d| d.kind == KIND_BATTERY && d.power_supply);
                if let Some(d) = first.filter(|d| !health_is_plausible(d.capacity)) {
                    tracing::info!(
                        "battery health {:.1} % is implausible; hiding it",
                        d.capacity
                    );
                    st.meters.health_logged = true;
                }
            }
            if let Some(c) = b.charge {
                pushes.push((Series::Battery, c));
            }
            r.power.battery_temperature_at = b.temperature.map(|_| now);
            r.power.adapter = adapter_view(&view);
            r.power.battery = b;
            let (w, origin) = system_watts(r.power.domains.as_ref(), &r.power.battery);
            if origin == Some(PowerOrigin::Battery) {
                if let Some(w) = w {
                    pushes.push((Series::Power, w));
                }
                r.power.system_at = Some(now);
            }
            r.power.system_watts = w;
            r.power.system_source = origin;
            r.power.read_at = Some(now);
        }
        if periph {
            r.power.peripherals = Some(peripherals(&view));
        }
    }

    /// UPower sent a signal: read power kinds now (plug, unplug, estimate).
    fn power_changed(&self) {
        let (battery, periph) = {
            let st = self.st.borrow();
            (st.plan.has(Kind::Power), st.plan.has(Kind::Peripherals))
        };
        if !(battery || periph) || !self.src.power.connected() {
            return;
        }
        let now = self.now();
        let mut fresh = Fresh::new();
        {
            let mut st = self.st.borrow_mut();
            let mut r = self.readings.borrow_mut();
            let mut pushes = Pushes::new();
            self.power_now(&mut st, &mut r, now, battery, periph, &mut pushes);
            st.history.push(&pushes);
        }
        if battery {
            mark(&mut fresh, Family::Power, Kind::Power);
        }
        if periph {
            mark(&mut fresh, Family::Power, Kind::Peripherals);
        }
        self.deliver(&fresh, false);
    }

    fn connect_upower(&self, now: Mono) {
        {
            let mut st = self.st.borrow_mut();
            if st.upower_busy || st.upower_retry_at.is_some_and(|t| now < t) {
                return;
            }
            st.upower_busy = true;
        }
        let power = self.src.power.clone();
        let weak = self.me.clone();
        self.spawn(async move {
            let result = power.connect().await;
            if let Some(hub) = weak.upgrade() {
                hub.upower_connected(result);
            }
        });
    }

    fn upower_connected(&self, result: Result<(), SourceError>) {
        let now = self.now();
        {
            let mut st = self.st.borrow_mut();
            st.upower_busy = false;
            st.upower_retry_at = result.is_err().then_some(now + UPOWER_RETRY);
        }
        match result {
            Ok(()) => self.power_changed(),
            Err(e) => {
                self.warn_rarely("upower", &format!("UPower is not available: {e}"));
                let mut r = self.readings.borrow_mut();
                r.power.upower = false;
                r.power.upower_error = true;
                drop(r);
                let mut fresh = Fresh::new();
                mark(&mut fresh, Family::Power, Kind::Power);
                self.deliver(&fresh, false);
            }
        }
    }

    fn read_helper_power(&self) {
        if !self
            .readings
            .borrow()
            .access
            .granted(Capability::SystemPower)
        {
            return;
        }
        {
            let mut st = self.st.borrow_mut();
            if st.helper_busy {
                return;
            }
            st.helper_busy = true;
        }
        let helper = self.src.helper.clone();
        let weak = self.me.clone();
        self.spawn(async move {
            let result = helper.read_power().await;
            if let Some(hub) = weak.upgrade() {
                hub.helper_power(result);
            }
        });
    }

    fn helper_power(&self, result: Result<PowerDomains, SourceError>) {
        self.st.borrow_mut().helper_busy = false;
        match result {
            Ok(domains) => {
                let now = self.now();
                let w = {
                    let mut r = self.readings.borrow_mut();
                    let (w, origin) = system_watts(Some(&domains), &r.power.battery);
                    r.power.domains = Some(domains);
                    r.power.system_watts = w;
                    r.power.system_source = origin;
                    r.power.system_at = Some(now);
                    w
                };
                if let Some(w) = w {
                    self.st.borrow_mut().history.push(&[(Series::Power, w)]);
                }
                let mut fresh = Fresh::new();
                mark(&mut fresh, Family::Power, Kind::SystemPower);
                self.deliver(&fresh, false);
            }
            Err(SourceError::NotAuthorized) => self.lose_grant(Capability::SystemPower),
            Err(e) => self.warn_rarely("helper_power", &format!("cannot read system power: {e}")),
        }
    }

    fn read_smart(&self) {
        let (disks, granted) = {
            let mut st = self.st.borrow_mut();
            if st.smart_busy {
                return;
            }
            st.smart_busy = true;
            let r = self.readings.borrow();
            let disks: BTreeSet<String> = r
                .disk
                .volumes
                .iter()
                .flat_map(|v| v.disks.iter().cloned())
                .collect();
            (disks, r.access.granted(Capability::DiskHealth))
        };
        let (service, helper, weak) = (
            self.src.disks.clone(),
            self.src.helper.clone(),
            self.me.clone(),
        );
        self.spawn(async move {
            let mut out: BTreeMap<String, Option<SmartView>> = BTreeMap::new();
            let mut lost = false;
            for disk in disks {
                let base = service.smart(&disk).await.ok().flatten();
                let extra = if granted && !lost {
                    match helper.read_disk_health(&disk).await {
                        Ok(s) => Some(s),
                        Err(SourceError::NotAuthorized) => {
                            lost = true;
                            None
                        }
                        Err(_) => None,
                    }
                } else {
                    None
                };
                out.insert(disk, merge_smart(base, extra));
            }
            if let Some(hub) = weak.upgrade() {
                hub.smart_done(out, lost);
            }
        });
    }

    fn smart_done(&self, out: BTreeMap<String, Option<SmartView>>, lost: bool) {
        self.st.borrow_mut().smart_busy = false;
        {
            let mut r = self.readings.borrow_mut();
            r.disk.smart_checked = out.keys().cloned().collect();
            r.disk.smart = out.into_iter().filter_map(|(d, s)| Some((d, s?))).collect();
        }
        if lost {
            self.lose_grant(Capability::DiskHealth);
        }
        let mut fresh = Fresh::new();
        mark(&mut fresh, Family::Disk, Kind::Smart);
        self.deliver(&fresh, false);
    }

    /// App rows with display names; CPU/GPU values to 0.1, bytes whole.
    fn items(&self, groups: &[AppGroup], whole: bool) -> Vec<AppItem> {
        groups
            .iter()
            .map(|g| AppItem {
                key: g.key.key(),
                app_id: g.key.app_id().map(str::to_string),
                name: self.app_name(&g.key, &g.comm),
                value: if whole {
                    g.value.round()
                } else {
                    round1(g.value)
                },
            })
            .collect()
    }

    fn app_name(&self, key: &AppKey, comm: &str) -> String {
        match key {
            AppKey::Kernel => gettext("Kernel"),
            AppKey::Exe(c) => c.clone(),
            AppKey::App(id) => {
                let cached = self.names.borrow().get(id).cloned();
                let name = cached.unwrap_or_else(|| {
                    use gio::prelude::AppInfoExt;
                    // gio 0.22 keeps DesktopAppInfo in gio-unix; AppInfo::all()
                    // gives the same names without a new crate. Cached per id.
                    let desktop = format!("{id}.desktop");
                    let n = gio::AppInfo::all()
                        .into_iter()
                        .find(|a| a.id().as_deref() == Some(desktop.as_str()))
                        .map(|a| a.name().to_string());
                    self.names.borrow_mut().insert(id.clone(), n.clone());
                    n
                });
                name.unwrap_or_else(|| comm.to_string())
            }
        }
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::hub` → 11 test PASS.

- [ ] **Step 5: `monitor_common.rs` (uygulama + test)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! What the seven monitor features share (spec §6.5, §7, D8): the lease and
//! history actions, the common state fields, frozen views while only alerts
//! sample, alert sending with the repeat limit, and the number locale.

use std::rc::Rc;

use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{FeatureCtx, InvokeError};
use ubikit_core::monitor::alerts::AlertKind;
use ubikit_core::monitor::format::Locale;
use ubikit_core::monitor::prefs::{AlertPrefs, MonitorPrefs};
use ubikit_core::monitor::{parse_needs, Client, Family, Kind, Need, Needs};

use super::args::{invalid, str_arg};
use crate::metrics::hub::MetricsHub;

pub fn parse_client(args: &Value) -> Result<Client, InvokeError> {
    Client::parse(str_arg(args, "client")?).ok_or_else(|| invalid("client"))
}

/// `{"client": …, "needs": [...]}`; an unknown need is `InvalidArgs`.
pub fn parse_watch(f: Family, args: &Value) -> Result<(Client, Needs), InvokeError> {
    let client = parse_client(args)?;
    let items = args
        .get("needs")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("needs"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| invalid("needs"))
        })
        .collect::<Result<Vec<String>, InvokeError>>()?;
    let needs = parse_needs(f, &items).map_err(|_| invalid("needs"))?;
    Ok((client, needs))
}

/// `watch`, `unwatch` and `history`. `None` for any other action;
/// `Some(Ok(None))` means "answer with the state".
pub fn common_action(
    hub: &MetricsHub,
    f: Family,
    action: &str,
    args: &Value,
) -> Option<Result<Option<Value>, InvokeError>> {
    Some(match action {
        "watch" => parse_watch(f, args).map(|(client, needs)| {
            hub.watch(f, client, needs);
            None
        }),
        "unwatch" => parse_client(args).map(|client| {
            hub.unwatch(f, client);
            None
        }),
        "history" if f != Family::Usb => Ok(Some(hub.history_json(f))),
        _ => return None,
    })
}

/// `{"fresh": [...], "plan": bool}` of `_metrics`.
pub fn metrics_args(args: &Value) -> (Vec<Kind>, bool) {
    let fresh = args["fresh"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|k| k.as_str().and_then(Kind::parse))
                .collect()
        })
        .unwrap_or_default();
    (fresh, args["plan"].as_bool().unwrap_or(false))
}

/// The feature's last computed state. While no client shows the family it
/// is frozen (D8): alert-only sampling then produces no D-Bus signal and no
/// GNOME Shell wake-up. Only `sampling` is always live.
#[derive(Debug, Default)]
pub struct View {
    cached: Map<String, Value>,
}

impl View {
    pub fn refresh(
        &mut self,
        hub: &MetricsHub,
        f: Family,
        compute: impl FnOnce() -> Map<String, Value>,
    ) {
        if hub.ui_active(f) || self.cached.is_empty() {
            self.cached = compute();
        }
    }

    /// `_metrics`: a plan or access change always recomputes (rare, and
    /// clients must see it); fresh samples only while a client watches.
    pub fn update(
        &mut self,
        hub: &MetricsHub,
        f: Family,
        plan: bool,
        compute: impl FnOnce() -> Map<String, Value>,
    ) {
        if plan {
            self.force(compute);
        } else {
            self.refresh(hub, f, compute);
        }
    }

    /// Recomputes even without a client (watch/unwatch, settings, actions).
    pub fn force(&mut self, compute: impl FnOnce() -> Map<String, Value>) {
        self.cached = compute();
    }

    pub fn clear(&mut self) {
        self.cached = Map::new();
    }

    pub fn state(&self, hub: &MetricsHub, f: Family) -> Map<String, Value> {
        let mut m = self.cached.clone();
        m.insert("sampling".into(), json!(hub.sampling(f).as_str()));
        m
    }
}

/// `seq` and `point` of the families with graphs.
pub fn history_fields(hub: &MetricsHub, f: Family, m: &mut Map<String, Value>) {
    m.insert("seq".into(), json!(hub.seq(f)));
    m.insert("point".into(), hub.point(f));
}

/// Needs that the switched-on alerts of a family add to the plan (rule 8).
pub fn alert_needs(f: Family, a: &AlertPrefs) -> Needs {
    let mut n = Needs::new();
    match f {
        Family::Cpu => {
            if a.cpu_usage.is_some() {
                n.insert(Need::Usage);
            }
            if a.cpu_temperature.is_some() {
                n.insert(Need::Temperature);
            }
        }
        Family::Memory if a.memory_critical => {
            n.insert(Need::Usage);
        }
        Family::Disk if a.disk_free.is_some() => {
            n.insert(Need::Usage);
        }
        Family::Power if a.battery_low.is_some() || a.battery_temperature.is_some() => {
            n.insert(Need::Battery);
        }
        _ => {}
    }
    n
}

/// Common start: preferences, attach, alert needs.
pub fn start(hub: &MetricsHub, f: Family, ctx: &FeatureCtx<'_>) {
    hub.set_prefs(MonitorPrefs::read(ctx.settings));
    hub.attach(f);
    hub.set_alert_needs(f, alert_needs(f, &AlertPrefs::read(ctx.settings)));
}

/// Common settings change: preferences and alert needs.
pub fn settings_changed(hub: &MetricsHub, f: Family, ctx: &FeatureCtx<'_>) {
    hub.set_prefs(MonitorPrefs::read(ctx.settings));
    hub.set_alert_needs(f, alert_needs(f, &AlertPrefs::read(ctx.settings)));
}

/// Sends a GNOME notification unless the same kind fired within the repeat
/// limit. The limit is recorded when sending is tried (D28). `true` when a
/// notification was attempted.
pub fn send_alert(hub: &Rc<MetricsHub>, kind: AlertKind, title: String, body: String) -> bool {
    let minutes = hub.prefs().cooldown_minutes;
    if !hub
        .cooldown()
        .borrow_mut()
        .try_fire(kind, hub.now(), minutes)
    {
        return false;
    }
    let notifier = hub.sources().notifier.clone();
    let weak = Rc::downgrade(hub);
    hub.spawn(async move {
        if let Err(e) = notifier.notify(&title, &body).await {
            if let Some(hub) = weak.upgrade() {
                hub.warn_rarely(
                    &format!("notify:{}", kind.as_str()),
                    &format!("cannot show the {} alert: {e}", kind.as_str()),
                );
            }
        }
    });
    true
}

/// The region's decimal separator (LC_NUMERIC, set by `i18n::init`).
pub fn radix() -> char {
    // SAFETY: nl_langinfo returns a pointer to static storage that stays
    // valid until the next setlocale; it is copied at once and the daemon
    // never calls setlocale after start-up.
    let p = unsafe { libc::nl_langinfo(libc::RADIXCHAR) };
    if p.is_null() {
        return '.';
    }
    // SAFETY: non-null and NUL-terminated per nl_langinfo's contract.
    let text = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy();
    text.chars().next().unwrap_or('.')
}

/// Number formats with the translated patterns (§4.4).
pub fn locale() -> Locale {
    Locale {
        radix: radix(),
        // Translators: a percentage; Turkish puts the sign first ("%{}").
        percent: gettext("{}%"),
        // Translators: uptime of at least a day, e.g. "3d 4h".
        days_hours: gettext("{}d {}h"),
        // Translators: uptime of at least an hour, e.g. "5h 12min".
        hours_minutes: gettext("{}h {}min"),
        // Translators: uptime under an hour, e.g. "7min".
        minutes: gettext("{}min"),
        // Translators: battery time left, e.g. "3h 5m".
        remaining: gettext("{}h {}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;

    #[test]
    fn watch_arguments_are_checked() {
        let ok = parse_watch(
            Family::Cpu,
            &json!({"client": "panel", "needs": ["usage", "cores"]}),
        )
        .unwrap();
        assert_eq!(ok, (Client::Panel, Needs::from([Need::Usage, Need::Cores])));
        let bad = [
            json!({"needs": ["usage"]}),
            json!({"client": "island", "needs": []}),
            json!({"client": "panel"}),
            json!({"client": "panel", "needs": ["rates"]}),
            json!({"client": "panel", "needs": [1]}),
        ];
        for args in bad {
            assert!(
                matches!(
                    parse_watch(Family::Cpu, &args),
                    Err(InvokeError::InvalidArgs(_))
                ),
                "{args}"
            );
        }
    }

    #[test]
    fn common_actions_drive_the_hub() {
        let h = MonitorHarness::new(
            json!({"proc_stat": crate::features::test_support::proc_stat(1, 1)}),
        );
        h.hub.attach(Family::Cpu);
        let r = common_action(
            &h.hub,
            Family::Cpu,
            "watch",
            &json!({"client": "topbar", "needs": ["usage"]}),
        );
        assert_eq!(r, Some(Ok(None)));
        assert!(h.hub.ui_active(Family::Cpu));
        let r = common_action(&h.hub, Family::Cpu, "history", &json!({}))
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(r["interval"], 2);
        assert_eq!(
            common_action(&h.hub, Family::Cpu, "unwatch", &json!({"client": "topbar"})),
            Some(Ok(None))
        );
        assert!(!h.hub.ui_active(Family::Cpu));
        assert!(common_action(&h.hub, Family::Usb, "history", &json!({})).is_none());
        assert!(common_action(&h.hub, Family::Cpu, "speed_test", &json!({})).is_none());
    }

    #[test]
    fn views_freeze_without_a_client() {
        let h = MonitorHarness::new(json!({}));
        h.hub.attach(Family::Memory);
        let mut v = View::default();
        let one = || Map::from_iter([("x".to_string(), json!(1))]);
        let two = || Map::from_iter([("x".to_string(), json!(2))]);
        v.refresh(&h.hub, Family::Memory, one);
        v.refresh(&h.hub, Family::Memory, two);
        assert_eq!(v.state(&h.hub, Family::Memory)["x"], 1);
        assert_eq!(v.state(&h.hub, Family::Memory)["sampling"], "idle");
        h.hub
            .watch(Family::Memory, Client::Panel, Needs::from([Need::Usage]));
        v.refresh(&h.hub, Family::Memory, two);
        assert_eq!(v.state(&h.hub, Family::Memory)["x"], 2);
        assert_eq!(v.state(&h.hub, Family::Memory)["sampling"], "foreground");
    }

    #[test]
    fn alert_needs_follow_the_switches() {
        let mut a = AlertPrefs::default();
        assert!(alert_needs(Family::Cpu, &a).is_empty());
        a.cpu_temperature = Some(70);
        a.battery_temperature = Some(40);
        assert_eq!(
            alert_needs(Family::Cpu, &a),
            Needs::from([Need::Temperature])
        );
        assert_eq!(alert_needs(Family::Power, &a), Needs::from([Need::Battery]));
        assert!(alert_needs(Family::Gpu, &a).is_empty());
    }

    #[test]
    fn alerts_respect_the_repeat_limit_and_survive_failures() {
        let h = MonitorHarness::new(json!({}));
        h.fake
            .apply_op(&json!({"op": "notify_fail", "times": 1}))
            .unwrap();
        assert!(send_alert(
            &h.hub,
            AlertKind::Cpu,
            "High CPU".into(),
            "body".into()
        ));
        assert!(!send_alert(
            &h.hub,
            AlertKind::Cpu,
            "High CPU".into(),
            "again".into()
        ));
        assert!(send_alert(
            &h.hub,
            AlertKind::Disk,
            "Low disk space".into(),
            "d".into()
        ));
        h.spawner.run();
        assert_eq!(h.calls("notify").len(), 2);
        h.advance(15 * 60 * 1000);
        assert!(send_alert(
            &h.hub,
            AlertKind::Cpu,
            "High CPU".into(),
            "later".into()
        ));
    }

    #[test]
    fn locale_has_a_radix() {
        assert_eq!(locale().radix, '.'); // tests run in the C locale
        assert_eq!(locale().percent, "{}%");
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd monitor_common` → 6 test PASS.

- [ ] **Step 6: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikitd --all-targets -- -D warnings
cargo test -p ubikitd --bin ubikitd
git add crates/ubikitd/src/metrics/hub.rs crates/ubikitd/src/features/mod.rs \
  crates/ubikitd/src/features/test_support.rs crates/ubikitd/src/features/monitor_common.rs \
  crates/ubikitd/src/features/monitor_cpu.rs crates/ubikitd/src/features/monitor_gpu.rs \
  crates/ubikitd/src/features/monitor_memory.rs crates/ubikitd/src/features/connected_devices.rs \
  crates/ubikitd/src/features/monitor_network.rs crates/ubikitd/src/features/monitor_disk.rs \
  crates/ubikitd/src/features/monitor_power.rs crates/ubikitd/src/features/monitor_access.rs
git commit -m "feat(daemon): add the shared metrics hub and the common monitor feature parts

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 9: Gerçek kaynaklar — procfs/sysfs, nvidia-smi, UPower, UDisks2, bildirimler, TLS, yardımcı istemcisi

Spec §4.6–4.12, §6.3, §7.8, §9.2, §9.5, D4, D5, D6, D14. Bu görevdeki kod plan yazılırken depo dışı kopyada derlendi, birim testleri geçti ve `ProcSource::new("/")` bu makinede salt okunur çalıştırıldı (Sonuç: CPU 84 °C, iki GPU ve adları, `nouveau` hwmon'u `0000:01:00.0`, Wi-Fi 192.168.0.19, tek birim `/dev/sdb2` "System" EXT4 249 792 131 072 B, USB yalnız "USB Receiver · Logitech", RAPL var, smartctl yok; 366 süreçte stat taraması 8,9 ms, bellek+PSS taraması 85 ms — `procs_mem` 8 s'de bir olduğu için kabul edilebilir). Görev 7 bitmiş olmalı; Görev 8, 10, 11, 12 ile paralel çalışabilir (yalnız `metrics/` altındaki kendi dosyalarına dokunur).

**Files:**
- Modify (iskeletleri doldur): `crates/ubikitd/src/metrics/procfs.rs`, `metrics/nvidia.rs`, `metrics/upower.rs`, `metrics/udisks.rs`, `metrics/notify.rs`, `metrics/http.rs`, `metrics/helper.rs`

**Interfaces:**
- Consumes: Görev 7'nin trait'leri (`SystemSource`, `PowerSource`, `DiskService`, `PrivilegedSource`, `SpeedTransport`, `HttpConn`, `Notifier`), `SourceError`, `GrantError`, `ProcWant`; çekirdek çözümleyiciler (Görev 4–6, `access::parse_status`, `power::parse_power_domains`).
- Produces:
  - `metrics::procfs::ProcSource::new(root: impl Into<PathBuf>) -> ProcSource` (`impl SystemSource`). Kök `"/"` dışındaysa `getifaddrs` yerine `<root>/ubikit-test-ifaddrs` (`ad up adres` satırları) okunur; `smartctl_present` `<root>/usr/sbin/smartctl`'a bakar.
  - `metrics::nvidia::NvidiaSmi::new() -> Rc<NvidiaSmi>` (`available()`, `readings()`, `start(interval_ms)`, `stop()`), `backoff(attempt) -> Duration`.
  - `metrics::upower::UPowerSource::new() -> Rc<UPowerSource>` (`impl PowerSource`), `device_from(path, &HashMap<String, OwnedValue>) -> UpDevice`.
  - `metrics::udisks::UDisksService::default()` (`impl DiskService`), `smart_of(&HashMap<String, Props>) -> Option<SmartView>`.
  - `metrics::notify::FdoNotifier::default()` (`impl Notifier`), `APP_ID`.
  - `metrics::http::GioTransport` (`impl SpeedTransport`), `GioConn` (`impl HttpConn`).
  - `metrics::helper::HelperClient::default()` (`impl PrivilegedSource`), sabitler `BUS_NAME = "io.github.furkan.UbikitHelper1"`, `OBJECT_PATH = "/io/github/furkan/UbikitHelper"`, `INTERFACE`, `ERROR_PREFIX = "io.github.furkan.UbikitHelper1.Error."`, `GRANT_TIMEOUT = 120 s`. Yardımcının yanıt sözleşmesi (Görev 12 uygular): `GetStatus() -> s` (§9.2 JSON), `Grant(s)`, `Revoke(s)`, `ReadPower() -> s` (`{"domains":[{"name","watts"}],"window_ms"}`), `ReadDiskHealth(s) -> s` (`SmartView` JSON: `status`, `temperature`, `power_on_hours`, `power_cycles`, `health`, `total_read`, `total_written`).

**Uygulama notları:**
- `ProcSource`: hwmon'un `device` bağlantısı `fs::canonicalize` ile çözülür, yoldaki **son** PCI adresi alınır; PCI aygıtının `power/runtime_status` = `suspended` ise `temp*_input` dosyaları **açılmaz** (D14). DRM kartları yalnız `card[0-9]+` (bağlayıcılar `card1-eDP-1` atlanır), PCI adresine göre tekilleşir, `boot_vga` yoksa `false`. fdinfo fd listesi pid başına önbellekli, 10 s'de bir ve yeni pid görülünce yenilenir; yalnız kendi uid'imizin süreçleri. PSS yalnız kendi süreçlerimizden RSS'e göre ilk 30'da okunur. udev etiketi `ID_FS_LABEL_ENC` (`\xNN` çözülür), yoksa `ID_FS_LABEL`.
- `UPowerSource`: bağlanınca cihazlar `GetAll` ile okunur; her cihazın `PropertiesChanged`'i ve yöneticinin `DeviceAdded/Removed`'ı `abortable` görevlerle izlenir, her değişiklik dinleyiciyi çağırır; `disconnect` görevleri iptal eder.
- `UDisksService`: `Block.Device` NUL ile biter; sürücü nesne yolu (seri numarası içerir) yalnız bu modülde kalır. Çıkarma: sürücünün bağlı tüm dosya sistemleri `Unmount({})`, sonra `Eject({})` (Ejectable), olmazsa `PowerOff({})` (CanPowerOff); hata metni UDisks'in ilettiğidir.
- `GioConn::unsent`: `libc::TIOCOUTQ` (`SIOCOUTQ` ile aynı ioctl); `set_tls(true)` iken `conn.socket()` zaten TCP soketidir. `read` 64 KiB'lık tek tamponu `read_future`'a verip geri alır.
- `HelperClient::grant`: `MethodFlags::AllowInteractiveAuth` ile çağrılır; zbus'ta çağrı başına zaman aşımı olmadığından 120 s `select(call, glib::timeout_future)` ile sınırlanır (süre dolarsa `Cancelled`).

- [ ] **Step 1: `procfs.rs` testleri (önce)**

`ProcSource` testleri, test içinde geçici bir sysfs ağacı kurar (Plan kararı 3). `metrics/procfs.rs` sonuna:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A throwaway sysroot with files and relative symlinks.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Tree {
            let dir =
                std::env::temp_dir().join(format!("ubikit-sysroot-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Tree(dir)
        }

        fn file(&self, rel: &str, text: &str) -> &Self {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
            self
        }

        fn dir(&self, rel: &str) -> &Self {
            fs::create_dir_all(self.0.join(rel)).unwrap();
            self
        }

        /// `rel` → `target` (relative to the link's directory, like sysfs).
        fn link(&self, rel: &str, target: &str) -> &Self {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            symlink(target, p).unwrap();
            self
        }

        fn source(&self) -> ProcSource {
            ProcSource::new(&self.0)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn hwmon_by_name_and_sleeping_gpus_are_not_read() {
        let t = Tree::new("hwmon");
        t.file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/name",
            "coretemp\n",
        )
        .file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/temp1_input",
            "92000\n",
        )
        .file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/temp1_label",
            "Package id 0\n",
        )
        .file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/temp2_input",
            "91000\n",
        )
        .file(
            "sys/devices/platform/coretemp.0/hwmon/hwmon5/temp2_label",
            "Core 0\n",
        )
        .link(
            "sys/class/hwmon/hwmon5",
            "../../devices/platform/coretemp.0/hwmon/hwmon5",
        )
        .file(
            "sys/devices/pci0000:00/0000:00:01.0/0000:01:00.0/hwmon/hwmon7/name",
            "nouveau\n",
        )
        .file(
            "sys/devices/pci0000:00/0000:00:01.0/0000:01:00.0/hwmon/hwmon7/temp1_input",
            "68000\n",
        )
        .file(
            "sys/devices/pci0000:00/0000:00:01.0/0000:01:00.0/power/runtime_status",
            "suspended\n",
        )
        .link(
            "sys/devices/pci0000:00/0000:00:01.0/0000:01:00.0/hwmon/hwmon7/device",
            "../..",
        )
        .link(
            "sys/class/hwmon/hwmon7",
            "../../devices/pci0000:00/0000:00:01.0/0000:01:00.0/hwmon/hwmon7",
        );
        let h = t.source().hwmons();
        assert_eq!(h.len(), 2);
        let core = h.iter().find(|x| x.name == "coretemp").unwrap();
        assert_eq!(core.temps.len(), 2);
        assert_eq!(core.temps[1].label.as_deref(), Some("Core 0"));
        assert_eq!(core.temps[1].celsius, 91.0);
        let gpu = h.iter().find(|x| x.name == "nouveau").unwrap();
        assert_eq!(gpu.device.as_deref(), Some("0000:01:00.0"));
        assert!(gpu.asleep && gpu.temps.is_empty());
    }

    #[test]
    fn drm_cards_skip_connectors_and_read_udev_names() {
        let t = Tree::new("drm");
        let dev = "sys/devices/pci0000:00/0000:00:02.0";
        t.file(&format!("{dev}/boot_vga"), "1\n")
            .file(&format!("{dev}/power/runtime_status"), "active\n")
            .dir(&format!("{dev}/drivers_i915"))
            .link(&format!("{dev}/driver"), "drivers_i915")
            .dir(&format!("{dev}/drm/card1"))
            .link(&format!("{dev}/drm/card1/device"), "../..")
            .link(
                "sys/class/drm/card1",
                &format!("../../{}/drm/card1", dev.trim_start_matches("sys/")),
            )
            .dir("sys/class/drm/card1-eDP-1")
            .file(
                "run/udev/data/+pci:0000:00:02.0",
                "E:ID_MODEL_FROM_DATABASE=CoffeeLake-H GT2 [UHD Graphics 630]\n",
            );
        let g = t.source().gpus();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].pci, "0000:00:02.0");
        assert_eq!(g[0].driver, "drivers_i915");
        assert!(g[0].boot_vga && !g[0].asleep);
        assert_eq!(
            g[0].name.as_deref(),
            Some("CoffeeLake-H GT2 [UHD Graphics 630]")
        );
    }

    #[test]
    fn usb_devices_and_ucsi_supplies() {
        let t = Tree::new("usb");
        t.file("sys/bus/usb/devices/1-2/idVendor", "046d\n")
            .file("sys/bus/usb/devices/1-2/idProduct", "c52b\n")
            .file("sys/bus/usb/devices/1-2/bDeviceClass", "00\n")
            .file("sys/bus/usb/devices/1-2/product", "USB Receiver\n")
            .file("sys/bus/usb/devices/1-2/manufacturer", "Logitech\n")
            .file("sys/bus/usb/devices/1-2/removable", "removable\n")
            .file("sys/bus/usb/devices/1-2/port/connect_type", "hotplug\n")
            .file("sys/bus/usb/devices/1-2/busnum", "1\n")
            .file("sys/bus/usb/devices/1-2/devpath", "2\n")
            .file("sys/bus/usb/devices/1-2:1.0/bInterfaceClass", "03\n")
            .file(
                "sys/class/power_supply/ucsi-source-psy-USBC000:001/online",
                "0\n",
            )
            .file(
                "sys/class/power_supply/ucsi-source-psy-USBC000:001/voltage_now",
                "5000000\n",
            )
            .file(
                "sys/class/power_supply/ucsi-source-psy-USBC000:001/current_max",
                "0\n",
            );
        let s = t.source();
        let usb = s.usb_devices();
        assert_eq!(usb.len(), 1);
        assert_eq!(
            (usb[0].vendor, usb[0].product, usb[0].devpath.as_str()),
            (0x046d, 0xc52b, "2")
        );
        assert_eq!(usb[0].connect_type.as_deref(), Some("hotplug"));
        let ucsi = s.ucsi_supplies();
        assert_eq!(ucsi[0].voltage_now, Some(5.0));
        assert!(!ucsi[0].online);
    }

    #[test]
    fn block_devices_follow_partitions_mappers_and_udev() {
        let t = Tree::new("block");
        let disk = "sys/devices/pci0000:00/0000:00:17.0/ata2/host1/block/sdb";
        t.file(&format!("{disk}/dev"), "8:16\n")
            .file(&format!("{disk}/removable"), "0\n")
            .dir(&format!("{disk}/slaves"))
            .file(&format!("{disk}/sdb2/dev"), "8:18\n")
            .file(&format!("{disk}/sdb2/partition"), "2\n")
            .link(
                "sys/class/block/sdb",
                &format!("../../{}", disk.trim_start_matches("sys/")),
            )
            .link(
                "sys/class/block/sdb2",
                &format!("../../{}/sdb2", disk.trim_start_matches("sys/")),
            )
            .file("sys/devices/virtual/block/dm-0/dev", "253:0\n")
            .file("sys/devices/virtual/block/dm-0/dm/name", "luks-root\n")
            .dir("sys/devices/virtual/block/dm-0/slaves/sdb2")
            .link("sys/class/block/dm-0", "../../devices/virtual/block/dm-0")
            .file(
                "run/udev/data/b8:18",
                "E:ID_FS_UUID=1234\nE:ID_FS_TYPE=ext4\nE:ID_FS_LABEL_ENC=My\\x20Disk\n",
            );
        let b: BTreeMap<String, BlockInfo> = t
            .source()
            .block_devices()
            .into_iter()
            .map(|x| (x.name.clone(), x))
            .collect();
        assert_eq!(b["sdb2"].parent.as_deref(), Some("sdb"));
        assert_eq!(b["sdb2"].label.as_deref(), Some("My Disk"));
        assert_eq!(b["sdb2"].fs_type.as_deref(), Some("ext4"));
        assert_eq!(b["dm-0"].slaves, ["sdb2"]);
        assert_eq!(b["dm-0"].dm_name.as_deref(), Some("luks-root"));
        assert!(!b["sdb"].removable && !b["sdb"].usb);
    }

    #[test]
    fn processes_parse_stat_cgroup_and_memory() {
        let t = Tree::new("procs");
        t.file("proc/4242/stat", "4242 (yes) R 4100 4242 4100 0 -1 0 0 0 0 0 1200 34 0 0 20 0 1 0 1 0 0\n")
            .file("proc/4242/cgroup", "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-org.gnome.Terminal.slice/vte-spawn-a.scope\n")
            .file("proc/4242/statm", "100 50 0 0 0 0 0\n")
            .file("proc/4242/smaps_rollup", "Rss: 200 kB\nPss:   150 kB\n")
            .file("proc/self/mountinfo", "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n");
        let s = t.source();
        let p = s.processes(ProcWant {
            cpu: true,
            memory: true,
        });
        assert_eq!(p.len(), 1);
        assert_eq!(
            (p[0].pid, p[0].ppid, p[0].comm.as_str(), p[0].ticks),
            (4242, 4100, "yes", Some(1234))
        );
        assert!(p[0]
            .cgroup
            .as_deref()
            .unwrap()
            .ends_with("vte-spawn-a.scope"));
        assert_eq!(p[0].rss, Some(50 * s.page));
        // Our own file, so PSS is read.
        assert_eq!(p[0].pss, Some(150 * 1024));
        assert!(s.mountinfo().unwrap().contains("/dev/sdb2"));
        assert_eq!(s.statvfs("/").map(|v| v.frsize > 0), Ok(true));
        assert_eq!(s.diskstats(), Err(SourceError::NotFound));
    }

    #[test]
    fn interfaces_prechecks_and_counters() {
        let t = Tree::new("net");
        t.file("sys/class/net/wlp0s20f3/type", "1\n")
            .file(
                "sys/class/net/wlp0s20f3/uevent",
                "DEVTYPE=wlan\nINTERFACE=wlp0s20f3\n",
            )
            .dir("sys/class/net/wlp0s20f3/wireless")
            .dir("sys/class/net/wlp0s20f3/device")
            .file("sys/class/net/lo/type", "772\n")
            .file(
                "ubikit-test-ifaddrs",
                "wlp0s20f3 1 192.168.0.19\nlo 1 127.0.0.1\n",
            )
            .file("sys/class/powercap/intel-rapl:1/name", "psys\n")
            .file(
                "proc/pressure/memory",
                "some avg10=0.00 avg60=0.00 avg300=0.02 total=1\n",
            )
            .file("sys/module/zswap/parameters/enabled", "N\n");
        let s = t.source();
        let i = s.interfaces();
        let wifi = i.iter().find(|x| x.name == "wlp0s20f3").unwrap();
        assert!(wifi.physical && wifi.up_running);
        assert_eq!(wifi.kind, ubikit_core::monitor::network::IfaceKind::Wifi);
        assert_eq!(wifi.ipv4, ["192.168.0.19"]);
        assert!(!i.iter().find(|x| x.name == "lo").unwrap().physical);
        assert!(s.rapl_present());
        assert!(!s.smartctl_present());
        assert!(!s.zswap_enabled());
        assert_eq!(s.zram_compressed(), None);
        assert!(s.psi_memory().is_some());
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::procfs` → derleme hatası.

- [ ] **Step 2: `procfs.rs` uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The real `SystemSource`: /proc, /sys and /run/udev read under a root
//! directory ("/" in the daemon, a temporary tree in tests). Hwmon numbers
//! change between boots, so sensors are found by name; a runtime-suspended
//! GPU's hwmon files are never opened (D14).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use ubikit_core::monitor::cpu::parse_uptime;
use ubikit_core::monitor::disk::{BlockInfo, FsStat};
use ubikit_core::monitor::gpu::{parse_fdinfo, DrmClientSample, GpuInfo, NvidiaReading};
use ubikit_core::monitor::network::{iface_kind, IfaceInfo};
use ubikit_core::monitor::power::UcsiReading;
use ubikit_core::monitor::procs::{
    memory_candidates, parse_cgroup, parse_pid_stat, parse_smaps_pss, parse_statm_rss, ProcSample,
};
use ubikit_core::monitor::thermal::{HwmonReading, TempInput};
use ubikit_core::monitor::usb::UsbView;

use super::nvidia::NvidiaSmi;
use super::{ProcWant, SourceError, SystemSource};

const FD_CACHE: Duration = Duration::from_secs(10);

/// Own processes' DRM fds (pid → fd numbers), rescanned every 10 s and
/// whenever a new pid appears.
#[derive(Default)]
struct FdCache {
    at: Option<Instant>,
    fds: BTreeMap<u32, Vec<String>>,
}

pub struct ProcSource {
    root: PathBuf,
    uid: u32,
    clk_tck: u64,
    page: u64,
    ncpu: usize,
    fds: RefCell<FdCache>,
    nvidia: Rc<NvidiaSmi>,
}

fn sysconf(name: libc::c_int, fallback: u64) -> u64 {
    // SAFETY: sysconf only reads system configuration.
    let v = unsafe { libc::sysconf(name) };
    if v > 0 {
        v as u64
    } else {
        fallback
    }
}

fn trimmed(text: String) -> String {
    text.trim().to_string()
}

/// `0000:01:00.0`-shaped path component.
fn is_pci_address(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 12
        && b[4] == b':'
        && b[7] == b':'
        && b[10] == b'.'
        && s.chars()
            .enumerate()
            .all(|(i, c)| [4, 7, 10].contains(&i) || c.is_ascii_hexdigit())
}

impl ProcSource {
    pub fn new(root: impl Into<PathBuf>) -> ProcSource {
        let root = root.into();
        // SAFETY: getuid cannot fail.
        let uid = unsafe { libc::getuid() };
        ProcSource {
            root,
            uid,
            clk_tck: sysconf(libc::_SC_CLK_TCK, 100),
            page: sysconf(libc::_SC_PAGESIZE, 4096),
            ncpu: sysconf(libc::_SC_NPROCESSORS_ONLN, 1) as usize,
            fds: RefCell::new(FdCache::default()),
            nvidia: NvidiaSmi::new(),
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel.trim_start_matches('/'))
    }

    fn read(&self, rel: &str) -> Result<String, SourceError> {
        Ok(fs::read_to_string(self.path(rel))?)
    }

    fn read_in(dir: &Path, name: &str) -> Option<String> {
        fs::read_to_string(dir.join(name)).ok().map(trimmed)
    }

    fn entries(&self, rel: &str) -> Vec<(String, PathBuf)> {
        let Ok(dir) = fs::read_dir(self.path(rel)) else {
            return Vec::new();
        };
        let mut out: Vec<(String, PathBuf)> = dir
            .filter_map(Result::ok)
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .collect();
        out.sort();
        out
    }

    /// The PCI address a sysfs `device` link points to, if any.
    fn pci_of(link: &Path) -> Option<String> {
        let target = fs::canonicalize(link).ok()?;
        target
            .components()
            .rev()
            .filter_map(|c| c.as_os_str().to_str())
            .find(|c| is_pci_address(c))
            .map(str::to_string)
    }

    fn udev_value(&self, file: &str, key: &str) -> Option<String> {
        let text = fs::read_to_string(self.path(&format!("run/udev/data/{file}"))).ok()?;
        let prefix = format!("E:{key}=");
        text.lines()
            .find_map(|l| l.strip_prefix(prefix.as_str()))
            .map(str::to_string)
    }

    fn pids(&self) -> Vec<(u32, PathBuf)> {
        self.entries("proc")
            .into_iter()
            .filter_map(|(name, path)| Some((name.parse::<u32>().ok()?, path)))
            .collect()
    }

    fn own(&self, proc_dir: &Path) -> bool {
        fs::metadata(proc_dir)
            .map(|m| m.uid() == self.uid)
            .unwrap_or(false)
    }

    fn dri_fds(&self, proc_dir: &Path) -> Vec<String> {
        let Ok(dir) = fs::read_dir(proc_dir.join("fd")) else {
            return Vec::new();
        };
        dir.filter_map(Result::ok)
            .filter(|e| {
                fs::read_link(e.path()).is_ok_and(|t| {
                    let t = t.to_string_lossy();
                    t.starts_with("/dev/dri/card") || t.starts_with("/dev/dri/renderD")
                })
            })
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// `ifaddrs`: IPv4 addresses and IFF_UP|IFF_RUNNING per interface. Under
    /// a test root the file `ubikit-test-ifaddrs` ("name up addr" lines)
    /// stands in for getifaddrs.
    fn ipv4(&self) -> BTreeMap<String, (bool, Vec<String>)> {
        let mut out: BTreeMap<String, (bool, Vec<String>)> = BTreeMap::new();
        if self.root != Path::new("/") {
            let text = fs::read_to_string(self.path("ubikit-test-ifaddrs")).unwrap_or_default();
            for line in text.lines() {
                let f: Vec<&str> = line.split_whitespace().collect();
                if let [name, up, addr] = f[..] {
                    let e = out.entry(name.to_string()).or_default();
                    e.0 = up == "1";
                    e.1.push(addr.to_string());
                }
            }
            return out;
        }
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs fills `list`; it is freed below with freeifaddrs.
        if unsafe { libc::getifaddrs(&mut list) } != 0 {
            return out;
        }
        let mut cur = list;
        while !cur.is_null() {
            // SAFETY: `cur` walks the list getifaddrs returned.
            let ifa = unsafe { &*cur };
            cur = ifa.ifa_next;
            if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
                continue;
            }
            // SAFETY: non-null name, NUL-terminated.
            let name = unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) }
                .to_string_lossy()
                .into_owned();
            let flags = ifa.ifa_flags;
            let up = flags & (libc::IFF_UP | libc::IFF_RUNNING) as u32
                == (libc::IFF_UP | libc::IFF_RUNNING) as u32;
            let e = out.entry(name).or_default();
            e.0 |= up;
            // SAFETY: ifa_addr is non-null; sa_family tells the real type.
            if i32::from(unsafe { (*ifa.ifa_addr).sa_family }) == libc::AF_INET {
                // SAFETY: AF_INET addresses are sockaddr_in.
                let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                e.1.push(ip.to_string());
            }
        }
        // SAFETY: frees the list from getifaddrs exactly once.
        unsafe { libc::freeifaddrs(list) };
        out
    }
}

impl SystemSource for ProcSource {
    fn proc_stat(&self) -> Result<String, SourceError> {
        self.read("proc/stat")
    }

    fn uptime(&self) -> Option<f64> {
        parse_uptime(&self.read("proc/uptime").ok()?)
    }

    fn meminfo(&self) -> Result<String, SourceError> {
        self.read("proc/meminfo")
    }

    fn psi_memory(&self) -> Option<String> {
        self.read("proc/pressure/memory").ok()
    }

    fn zram_compressed(&self) -> Option<u64> {
        let sizes: Vec<u64> = self
            .entries("sys/block")
            .into_iter()
            .filter(|(name, _)| name.starts_with("zram"))
            .filter_map(|(_, p)| {
                Self::read_in(&p, "mm_stat")?
                    .split_whitespace()
                    .nth(1)?
                    .parse()
                    .ok()
            })
            .collect();
        (!sizes.is_empty()).then(|| sizes.iter().sum())
    }

    fn zswap_enabled(&self) -> bool {
        self.read("sys/module/zswap/parameters/enabled")
            .is_ok_and(|v| v.trim() == "Y")
    }

    fn hwmons(&self) -> Vec<HwmonReading> {
        self.entries("sys/class/hwmon")
            .into_iter()
            .filter_map(|(_, dir)| {
                let name = Self::read_in(&dir, "name")?;
                let device = Self::pci_of(&dir.join("device"));
                let asleep = device.is_some()
                    && Self::read_in(&dir.join("device/power"), "runtime_status").as_deref()
                        == Some("suspended");
                let mut temps = Vec::new();
                if !asleep {
                    let mut inputs: Vec<String> = fs::read_dir(&dir)
                        .ok()?
                        .filter_map(Result::ok)
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .filter(|n| n.starts_with("temp") && n.ends_with("_input"))
                        .collect();
                    inputs.sort();
                    for input in inputs {
                        let Some(milli) =
                            Self::read_in(&dir, &input).and_then(|v| v.parse::<f64>().ok())
                        else {
                            continue;
                        };
                        let label = Self::read_in(&dir, &input.replace("_input", "_label"));
                        temps.push(TempInput {
                            label,
                            celsius: milli / 1000.0,
                        });
                    }
                }
                Some(HwmonReading {
                    name,
                    device,
                    temps,
                    asleep,
                })
            })
            .collect()
    }

    fn thermal_zones(&self) -> Vec<(String, f64)> {
        self.entries("sys/class/thermal")
            .into_iter()
            .filter(|(name, _)| name.starts_with("thermal_zone"))
            .filter_map(|(_, dir)| {
                let ty = Self::read_in(&dir, "type")?;
                let milli: f64 = Self::read_in(&dir, "temp")?.parse().ok()?;
                Some((ty, milli / 1000.0))
            })
            .collect()
    }

    fn cpu_topology(&self) -> (Option<String>, Option<String>) {
        (
            self.read("sys/devices/cpu_core/cpus").ok().map(trimmed),
            self.read("sys/devices/cpu_atom/cpus").ok().map(trimmed),
        )
    }

    fn gpus(&self) -> Vec<GpuInfo> {
        let mut seen = BTreeSet::new();
        self.entries("sys/class/drm")
            .into_iter()
            .filter(|(name, _)| {
                name.strip_prefix("card")
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            })
            .filter_map(|(card, dir)| {
                let dev = dir.join("device");
                let pci = Self::pci_of(&dev)?;
                if !seen.insert(pci.clone()) {
                    return None;
                }
                let driver = fs::read_link(dev.join("driver"))
                    .ok()
                    .and_then(|t| t.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .unwrap_or_default();
                Some(GpuInfo {
                    name: self.udev_value(&format!("+pci:{pci}"), "ID_MODEL_FROM_DATABASE"),
                    boot_vga: Self::read_in(&dev, "boot_vga").as_deref() == Some("1"),
                    asleep: Self::read_in(&dev.join("power"), "runtime_status").as_deref()
                        == Some("suspended"),
                    amd_busy: Self::read_in(&dev, "gpu_busy_percent").and_then(|v| v.parse().ok()),
                    pci,
                    card,
                    driver,
                })
            })
            .collect()
    }

    fn nvidia(&self) -> Vec<NvidiaReading> {
        self.nvidia.readings()
    }

    fn nvidia_available(&self) -> bool {
        self.nvidia.available()
    }

    fn set_nvidia_active(&self, on: bool, interval_ms: u32) {
        if on {
            self.nvidia.start(interval_ms);
        } else {
            self.nvidia.stop();
        }
    }

    fn drm_clients(&self) -> Vec<DrmClientSample> {
        let pids: Vec<(u32, PathBuf)> = self
            .pids()
            .into_iter()
            .filter(|(_, p)| self.own(p))
            .collect();
        {
            let mut cache = self.fds.borrow_mut();
            let stale = cache.at.is_none_or(|t| t.elapsed() >= FD_CACHE)
                || pids.iter().any(|(pid, _)| !cache.fds.contains_key(pid));
            if stale {
                cache.fds = pids
                    .iter()
                    .map(|(pid, p)| (*pid, self.dri_fds(p)))
                    .collect();
                cache.at = Some(Instant::now());
            }
        }
        let cache = self.fds.borrow();
        let mut out = Vec::new();
        for (pid, dir) in &pids {
            for fd in cache.fds.get(pid).into_iter().flatten() {
                if let Some(text) = Self::read_in(&dir.join("fdinfo"), fd) {
                    out.extend(parse_fdinfo(*pid, &text));
                }
            }
        }
        out
    }

    fn net_dev(&self) -> Result<String, SourceError> {
        self.read("proc/net/dev")
    }

    fn interfaces(&self) -> Vec<IfaceInfo> {
        let addrs = self.ipv4();
        self.entries("sys/class/net")
            .into_iter()
            .map(|(name, dir)| {
                let devtype = Self::read_in(&dir, "uevent").and_then(|u| {
                    u.lines()
                        .find_map(|l| l.strip_prefix("DEVTYPE="))
                        .map(str::to_string)
                });
                let arphrd = Self::read_in(&dir, "type").and_then(|t| t.parse().ok());
                let (up_running, ipv4) = addrs.get(&name).cloned().unwrap_or_default();
                IfaceInfo {
                    physical: dir.join("device").exists(),
                    kind: iface_kind(dir.join("wireless").exists(), arphrd, devtype.as_deref()),
                    up_running,
                    ipv4,
                    name,
                }
            })
            .collect()
    }

    fn mountinfo(&self) -> Result<String, SourceError> {
        self.read("proc/self/mountinfo")
    }

    fn statvfs(&self, mount: &str) -> Result<FsStat, SourceError> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(self.path(mount).as_os_str().as_bytes())
            .map_err(|_| SourceError::NotFound)?;
        // SAFETY: zeroed statvfs is a valid out-parameter; the path is a
        // NUL-terminated C string.
        let mut sv: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: see above.
        if unsafe { libc::statvfs(path.as_ptr(), &mut sv) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(FsStat {
            blocks: sv.f_blocks,
            bfree: sv.f_bfree,
            bavail: sv.f_bavail,
            frsize: sv.f_frsize,
        })
    }

    fn block_devices(&self) -> Vec<BlockInfo> {
        self.entries("sys/class/block")
            .into_iter()
            .filter_map(|(name, link)| {
                let dir = fs::canonicalize(&link).ok()?;
                let dev = Self::read_in(&dir, "dev")?;
                let parent = dir
                    .join("partition")
                    .exists()
                    .then(|| {
                        dir.parent()?
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                    })
                    .flatten();
                let disk_dir = if parent.is_some() {
                    dir.parent()?.to_path_buf()
                } else {
                    dir.clone()
                };
                let mut slaves: Vec<String> = fs::read_dir(dir.join("slaves"))
                    .map(|d| {
                        d.filter_map(Result::ok)
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                slaves.sort();
                let udev = format!("b{dev}");
                let label = self
                    .udev_value(&udev, "ID_FS_LABEL_ENC")
                    .map(|l| unescape_udev(&l))
                    .or_else(|| self.udev_value(&udev, "ID_FS_LABEL"));
                Some(BlockInfo {
                    removable: Self::read_in(&disk_dir, "removable").as_deref() == Some("1"),
                    usb: dir.to_string_lossy().contains("/usb"),
                    dm_name: Self::read_in(&dir.join("dm"), "name"),
                    uuid: self.udev_value(&udev, "ID_FS_UUID"),
                    fs_type: self.udev_value(&udev, "ID_FS_TYPE"),
                    label,
                    parent,
                    slaves,
                    dev,
                    name,
                })
            })
            .collect()
    }

    fn diskstats(&self) -> Result<String, SourceError> {
        self.read("proc/diskstats")
    }

    fn processes(&self, want: ProcWant) -> Vec<ProcSample> {
        let mut out: Vec<ProcSample> = self
            .pids()
            .into_iter()
            .filter_map(|(pid, dir)| {
                let stat = parse_pid_stat(&Self::read_in(&dir, "stat")?)?;
                let uid = fs::metadata(&dir).ok()?.uid();
                Some(ProcSample {
                    pid,
                    ppid: stat.ppid,
                    uid,
                    comm: stat.comm,
                    ticks: want.cpu.then_some(stat.ticks),
                    cgroup: Self::read_in(&dir, "cgroup").and_then(|t| parse_cgroup(&t)),
                    rss: if want.memory {
                        Self::read_in(&dir, "statm").and_then(|t| parse_statm_rss(&t, self.page))
                    } else {
                        None
                    },
                    pss: None,
                })
            })
            .collect();
        if want.memory {
            let own: Vec<ProcSample> = out.iter().filter(|s| s.uid == self.uid).cloned().collect();
            for pid in memory_candidates(&own) {
                let pss = Self::read_in(&self.path(&format!("proc/{pid}")), "smaps_rollup")
                    .and_then(|t| parse_smaps_pss(&t));
                if let Some(s) = out.iter_mut().find(|s| s.pid == pid) {
                    s.pss = pss;
                }
            }
        }
        out
    }

    fn usb_devices(&self) -> Vec<UsbView> {
        let hex16 = |v: Option<String>| {
            v.and_then(|v| u16::from_str_radix(&v, 16).ok())
                .unwrap_or(0)
        };
        self.entries("sys/bus/usb/devices")
            .into_iter()
            .filter(|(name, _)| !name.contains(':'))
            .map(|(sysname, dir)| UsbView {
                vendor: hex16(Self::read_in(&dir, "idVendor")),
                product: hex16(Self::read_in(&dir, "idProduct")),
                class: Self::read_in(&dir, "bDeviceClass")
                    .and_then(|v| u8::from_str_radix(&v, 16).ok())
                    .unwrap_or(0),
                serial: Self::read_in(&dir, "serial"),
                name: Self::read_in(&dir, "product"),
                manufacturer: Self::read_in(&dir, "manufacturer"),
                removable: Self::read_in(&dir, "removable"),
                connect_type: Self::read_in(&dir.join("port"), "connect_type"),
                busnum: Self::read_in(&dir, "busnum")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
                devpath: Self::read_in(&dir, "devpath").unwrap_or_default(),
                sysname,
            })
            .collect()
    }

    fn ucsi_supplies(&self) -> Vec<UcsiReading> {
        let micro = |dir: &Path, f: &str| {
            Self::read_in(dir, f)
                .and_then(|v| v.parse::<f64>().ok())
                .map(|v| v / 1e6)
        };
        self.entries("sys/class/power_supply")
            .into_iter()
            .filter(|(name, _)| name.starts_with("ucsi-source-psy-"))
            .map(|(name, dir)| UcsiReading {
                online: Self::read_in(&dir, "online").as_deref() == Some("1"),
                voltage_now: micro(&dir, "voltage_now"),
                current_now: micro(&dir, "current_now"),
                voltage_max: micro(&dir, "voltage_max"),
                current_max: micro(&dir, "current_max"),
                name,
            })
            .collect()
    }

    fn rapl_present(&self) -> bool {
        self.entries("sys/class/powercap").iter().any(|(_, dir)| {
            Self::read_in(dir, "name").is_some_and(|n| n == "psys" || n.starts_with("package-"))
        })
    }

    fn smartctl_present(&self) -> bool {
        self.path("usr/sbin/smartctl").exists()
    }

    fn ncpu(&self) -> usize {
        self.ncpu
    }

    fn clk_tck(&self) -> u64 {
        self.clk_tck
    }
}

/// udev `_ENC` values escape bytes as `\xNN`.
fn unescape_udev(s: &str) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 4 <= b.len() && b[i + 1] == b'x' {
            if let Ok(v) = u8::from_str_radix(&s[i + 2..i + 4], 16) {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
```

Ayrıca bu makinede elle çalıştırılan salt okunur duman testi (kabul çalıştırmasında kullanılır), aynı dosyanın sonuna:

```rust
#[cfg(test)]
mod live_smoke {
    //! `cargo test -p ubikitd --release live_sources -- --ignored --nocapture`
    //! prints what the real sources read on this machine (read-only).
    use super::*;
    use ubikit_core::monitor::disk::{build_volumes, parse_mountinfo, VolumeNames};
    use ubikit_core::monitor::thermal::cpu_temperature;
    use ubikit_core::monitor::usb::connected_devices;

    #[test]
    #[ignore]
    fn live_sources() {
        let s = ProcSource::new("/");
        println!("cpu temp {:?}", cpu_temperature(&s.hwmons(), &s.thermal_zones()));
        for h in s.hwmons() { println!("hwmon {} {:?} asleep={} n={}", h.name, h.device, h.asleep, h.temps.len()); }
        for g in s.gpus() { println!("gpu {:?}", g); }
        println!("drm clients {}", s.drm_clients().len());
        for i in s.interfaces() { println!("if {} phys={} kind={:?} up={} {:?}", i.name, i.physical, i.kind, i.up_running, i.ipv4); }
        let blocks: BTreeMap<String, BlockInfo> = s.block_devices().into_iter().map(|b| (b.name.clone(), b)).collect();
        let stat = |m: &str| s.statvfs(m).ok();
        for v in build_volumes(&parse_mountinfo(&s.mountinfo().unwrap()), &blocks, &stat, &VolumeNames{root:"System",home:"Home"}) { println!("vol {} {} {} {:?} int={} total={} avail={} disks={:?}", v.id, v.name, v.mount, v.fs, v.internal, v.total, v.available, v.disks); }
        println!("usb {:?}", connected_devices(&s.usb_devices()));
        println!("ucsi {:?}", s.ucsi_supplies());
        println!("rapl {} smartctl {}", s.rapl_present(), s.smartctl_present());
        let t = std::time::Instant::now(); let p = s.processes(ProcWant{cpu:true, memory:false}); println!("procs {} in {:?}", p.len(), t.elapsed());
        let t = std::time::Instant::now(); let p = s.processes(ProcWant{cpu:false, memory:true}); println!("procs mem {} pss {} in {:?}", p.len(), p.iter().filter(|x| x.pss.is_some()).count(), t.elapsed());
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::procfs` → 6 test PASS; `cargo test -p ubikitd --release --bin ubikitd live_sources -- --ignored --nocapture` → yukarıdaki değerlere benzer çıktı (CPU sıcaklığı ve boş alan anlık değişir).

- [ ] **Step 3: `nvidia.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The proprietary NVIDIA driver's usage and temperature come from one
//! long-running `nvidia-smi … -lms N` stream (§4.7). It runs only while the
//! plan needs GPU kinds, and restarts with a 1, 2, 4 … 60 s back-off.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gio::prelude::*;
use ubikit_core::monitor::gpu::{parse_nvidia_csv, NvidiaReading};

pub const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// 1, 2, 4 … 60 s.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.min(6)).min(MAX_BACKOFF)
}

pub struct NvidiaSmi {
    me: Weak<NvidiaSmi>,
    program: Option<std::path::PathBuf>,
    /// Bumped on every start/stop; a stale reader stops itself.
    generation: Cell<u64>,
    interval_ms: Cell<u32>,
    child: RefCell<Option<gio::Subprocess>>,
    readings: RefCell<BTreeMap<String, NvidiaReading>>,
    attempts: Cell<u32>,
}

impl NvidiaSmi {
    pub fn new() -> Rc<NvidiaSmi> {
        Rc::new_cyclic(|me| NvidiaSmi {
            me: me.clone(),
            program: glib::find_program_in_path("nvidia-smi"),
            generation: Cell::new(0),
            interval_ms: Cell::new(0),
            child: RefCell::new(None),
            readings: RefCell::new(BTreeMap::new()),
            attempts: Cell::new(0),
        })
    }

    pub fn available(&self) -> bool {
        self.program.is_some()
    }

    pub fn readings(&self) -> Vec<NvidiaReading> {
        self.readings.borrow().values().cloned().collect()
    }

    pub fn start(&self, interval_ms: u32) {
        if self.program.is_none() {
            return;
        }
        if self.child.borrow().is_some() && self.interval_ms.get() == interval_ms {
            return;
        }
        self.stop();
        self.interval_ms.set(interval_ms);
        self.spawn_child(self.generation.get());
    }

    pub fn stop(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(child) = self.child.borrow_mut().take() {
            child.force_exit();
        }
        self.readings.borrow_mut().clear();
        self.attempts.set(0);
    }

    fn spawn_child(&self, generation: u64) {
        let Some(program) = &self.program else { return };
        let interval = self.interval_ms.get().max(100).to_string();
        let argv = [
            program.as_os_str(),
            OsStr::new("--query-gpu=pci.bus_id,utilization.gpu,temperature.gpu"),
            OsStr::new("--format=csv,noheader,nounits"),
            OsStr::new("-lms"),
            OsStr::new(&interval),
        ];
        let child = match gio::Subprocess::newv(
            &argv,
            gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
        ) {
            Ok(c) => c,
            Err(e) => {
                tracing::debug!("cannot start nvidia-smi: {e}");
                self.retry(generation);
                return;
            }
        };
        let stdout = child.stdout_pipe().expect("STDOUT_PIPE was requested");
        *self.child.borrow_mut() = Some(child);
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            let lines = gio::DataInputStream::new(&stdout);
            while let Ok(Some(line)) = lines.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let Some(me) = weak.upgrade() else { return };
                if me.generation.get() != generation {
                    return;
                }
                if let Some(r) = parse_nvidia_csv(&line) {
                    me.attempts.set(0);
                    me.readings.borrow_mut().insert(r.pci.clone(), r);
                }
            }
            if let Some(me) = weak.upgrade() {
                if me.generation.get() == generation {
                    me.child.borrow_mut().take();
                    me.readings.borrow_mut().clear();
                    me.retry(generation);
                }
            }
        });
    }

    fn retry(&self, generation: u64) {
        let attempt = self.attempts.get();
        self.attempts.set(attempt + 1);
        let weak = self.me.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(backoff(attempt)).await;
            if let Some(me) = weak.upgrade() {
                if me.generation.get() == generation && me.child.borrow().is_none() {
                    me.spawn_child(generation);
                }
            }
        });
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_off_doubles_up_to_a_minute() {
        let secs: Vec<u64> = (0..8).map(|a| backoff(a).as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 32, 60, 60]);
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::nvidia` → PASS.

- [ ] **Step 4: `upower.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! UPower on the system bus (§4.12): devices are read once on connect and
//! kept current by their PropertiesChanged and the manager's DeviceAdded /
//! DeviceRemoved signals. Every change calls the hub's listener, which reads
//! power at once when the plan needs it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};

use async_trait::async_trait;
use futures_util::future::{abortable, AbortHandle};
use futures_util::StreamExt;
use ubikit_core::monitor::power::{PowerView, UpDevice};
use zbus::names::InterfaceName;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::{PowerSource, SourceError};

const DEVICE_IFACE: &str = "org.freedesktop.UPower.Device";

#[zbus::proxy(
    interface = "org.freedesktop.UPower",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower"
)]
trait UPower {
    fn enumerate_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    fn get_display_device(&self) -> zbus::Result<OwnedObjectPath>;
    #[zbus(signal)]
    fn device_added(&self, device: OwnedObjectPath) -> zbus::Result<()>;
    #[zbus(signal)]
    fn device_removed(&self, device: OwnedObjectPath) -> zbus::Result<()>;
}

fn err(e: impl std::fmt::Display) -> SourceError {
    SourceError::Unavailable(e.to_string())
}

/// UPower `Device` properties → the core's plain copy.
pub fn device_from(path: &str, props: &HashMap<String, OwnedValue>) -> UpDevice {
    fn get<T: TryFrom<OwnedValue>>(props: &HashMap<String, OwnedValue>, key: &str) -> Option<T> {
        props
            .get(key)
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| T::try_from(v).ok())
    }
    UpDevice {
        path: path.to_string(),
        kind: get(props, "Type").unwrap_or(0),
        power_supply: get(props, "PowerSupply").unwrap_or(false),
        online: get(props, "Online").unwrap_or(false),
        state: get(props, "State").unwrap_or(0),
        percentage: get(props, "Percentage").unwrap_or(f64::NAN),
        battery_level: get(props, "BatteryLevel").unwrap_or(0),
        energy_rate: get(props, "EnergyRate").unwrap_or(0.0),
        time_to_empty: get(props, "TimeToEmpty").unwrap_or(0),
        capacity: get(props, "Capacity").unwrap_or(0.0),
        charge_cycles: get(props, "ChargeCycles").unwrap_or(-1),
        temperature: get(props, "Temperature").unwrap_or(0.0),
        model: get(props, "Model").unwrap_or_default(),
        native_path: get(props, "NativePath").unwrap_or_default(),
        is_present: get(props, "IsPresent").unwrap_or(false),
    }
}

#[derive(Default)]
struct Cache {
    devices: BTreeMap<String, UpDevice>,
    display: Option<UpDevice>,
    display_path: String,
}

pub struct UPowerSource {
    me: Weak<UPowerSource>,
    conn: RefCell<Option<zbus::Connection>>,
    cache: RefCell<Cache>,
    tasks: RefCell<Vec<AbortHandle>>,
    listener: RefCell<Option<Rc<dyn Fn()>>>,
    connected: Cell<bool>,
}

impl UPowerSource {
    pub fn new() -> Rc<UPowerSource> {
        Rc::new_cyclic(|me| UPowerSource {
            me: me.clone(),
            conn: RefCell::new(None),
            cache: RefCell::new(Cache::default()),
            tasks: RefCell::new(Vec::new()),
            listener: RefCell::new(None),
            connected: Cell::new(false),
        })
    }

    fn notify(&self) {
        let listener = self.listener.borrow().clone();
        if let Some(l) = listener {
            l();
        }
    }

    async fn read_device(conn: &zbus::Connection, path: &str) -> Result<UpDevice, SourceError> {
        let props = zbus::fdo::PropertiesProxy::builder(conn)
            .destination("org.freedesktop.UPower")
            .map_err(err)?
            .path(path)
            .map_err(err)?
            .build()
            .await
            .map_err(err)?;
        let all = props
            .get_all(InterfaceName::from_static_str_unchecked(DEVICE_IFACE))
            .await
            .map_err(err)?;
        Ok(device_from(path, &all))
    }

    /// Follows one device's PropertiesChanged; re-reads it on each change.
    fn follow(&self, conn: &zbus::Connection, path: String) {
        let (conn, weak) = (conn.clone(), self.me.clone());
        let (task, handle) = abortable(async move {
            let Ok(builder) =
                zbus::fdo::PropertiesProxy::builder(&conn).destination("org.freedesktop.UPower")
            else {
                return;
            };
            let Ok(builder) = builder.path(path.as_str()) else {
                return;
            };
            let Ok(props) = builder.build().await else {
                return;
            };
            let Ok(mut changes) = props.receive_properties_changed().await else {
                return;
            };
            while changes.next().await.is_some() {
                let Ok(device) = UPowerSource::read_device(&conn, &path).await else {
                    continue;
                };
                let Some(me) = weak.upgrade() else { return };
                {
                    let mut cache = me.cache.borrow_mut();
                    if cache.display_path == path {
                        cache.display = Some(device);
                    } else {
                        cache.devices.insert(path.clone(), device);
                    }
                }
                me.notify();
            }
        });
        self.tasks.borrow_mut().push(handle);
        glib::spawn_future_local(async move {
            let _ = task.await;
        });
    }

    fn follow_manager(&self, conn: &zbus::Connection) {
        let (conn, weak) = (conn.clone(), self.me.clone());
        let (task, handle) = abortable(async move {
            let Ok(manager) = UPowerProxy::new(&conn).await else {
                return;
            };
            let (Ok(added), Ok(removed)) = (
                manager.receive_device_added().await,
                manager.receive_device_removed().await,
            ) else {
                return;
            };
            let added = added
                .filter_map(|s| async move { s.args().ok().map(|a| (true, a.device.to_string())) });
            let removed = removed.filter_map(|s| async move {
                s.args().ok().map(|a| (false, a.device.to_string()))
            });
            let events = futures_util::stream::select(added.boxed_local(), removed.boxed_local());
            futures_util::pin_mut!(events);
            while let Some((is_added, path)) = events.next().await {
                let Some(me) = weak.upgrade() else { return };
                if is_added {
                    if let Ok(device) = UPowerSource::read_device(&conn, &path).await {
                        me.cache.borrow_mut().devices.insert(path.clone(), device);
                        me.follow(&conn, path);
                    }
                } else {
                    me.cache.borrow_mut().devices.remove(&path);
                }
                me.notify();
            }
        });
        self.tasks.borrow_mut().push(handle);
        glib::spawn_future_local(async move {
            let _ = task.await;
        });
    }
}

#[async_trait(?Send)]
impl PowerSource for UPowerSource {
    async fn connect(&self) -> Result<(), SourceError> {
        if self.connected.get() {
            return Ok(());
        }
        let conn = zbus::Connection::system().await.map_err(err)?;
        let manager = UPowerProxy::new(&conn).await.map_err(err)?;
        let paths = manager.enumerate_devices().await.map_err(err)?;
        let display_path = manager.get_display_device().await.map_err(err)?.to_string();
        let mut cache = Cache {
            display_path: display_path.clone(),
            ..Default::default()
        };
        for p in &paths {
            if let Ok(d) = UPowerSource::read_device(&conn, p.as_str()).await {
                cache.devices.insert(p.to_string(), d);
            }
        }
        cache.display = UPowerSource::read_device(&conn, &display_path).await.ok();
        *self.cache.borrow_mut() = cache;
        for p in paths.iter().map(|p| p.to_string()).chain([display_path]) {
            self.follow(&conn, p);
        }
        self.follow_manager(&conn);
        *self.conn.borrow_mut() = Some(conn);
        self.connected.set(true);
        Ok(())
    }

    fn disconnect(&self) {
        for h in self.tasks.borrow_mut().drain(..) {
            h.abort();
        }
        self.conn.borrow_mut().take();
        *self.cache.borrow_mut() = Cache::default();
        self.connected.set(false);
    }

    fn connected(&self) -> bool {
        self.connected.get()
    }

    fn snapshot(&self) -> PowerView {
        let cache = self.cache.borrow();
        PowerView {
            devices: cache.devices.values().cloned().collect(),
            display: cache.display.clone(),
            ucsi: Vec::new(),
        }
    }

    fn set_listener(&self, on_change: Box<dyn Fn()>) {
        *self.listener.borrow_mut() = Some(Rc::from(on_change));
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value;

    #[test]
    fn properties_map_to_a_device() {
        let mut p: HashMap<String, OwnedValue> = HashMap::new();
        let mut put = |k: &str, v: Value<'static>| {
            p.insert(k.to_string(), OwnedValue::try_from(v).unwrap());
        };
        put("Type", Value::U32(2));
        put("PowerSupply", Value::Bool(true));
        put("State", Value::U32(1));
        put("Percentage", Value::F64(23.0));
        put("TimeToEmpty", Value::I64(0));
        put("ChargeCycles", Value::I32(-1));
        put("Model", Value::from("DELL"));
        put("IsPresent", Value::Bool(true));
        let d = device_from("/org/freedesktop/UPower/devices/battery_BAT0", &p);
        assert_eq!(
            (d.kind, d.state, d.percentage, d.charge_cycles),
            (2, 1, 23.0, -1)
        );
        assert!(d.power_supply && d.is_present && !d.online);
        assert_eq!(d.model, "DELL");
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::upower` → PASS.

- [ ] **Step 5: `udisks.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! UDisks2 on the system bus (§4.11): unprivileged SMART status and
//! ejecting external drives. Drive object paths contain serial numbers;
//! they never leave this module.

use std::cell::RefCell;
use std::collections::HashMap;

use async_trait::async_trait;
use ubikit_core::monitor::disk::{smart_temperature, SmartStatus, SmartView};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{DiskService, SourceError};

const SERVICE: &str = "org.freedesktop.UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";

type Props = HashMap<String, OwnedValue>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;

fn err(e: impl std::fmt::Display) -> SourceError {
    SourceError::Unavailable(e.to_string())
}

fn get<T: TryFrom<OwnedValue>>(props: &Props, key: &str) -> Option<T> {
    props
        .get(key)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| T::try_from(v).ok())
}

/// `Block.Device` is a NUL-terminated byte string.
fn device_path(block: &Props) -> Option<String> {
    let bytes: Vec<u8> = get(block, "Device")?;
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// SMART summary of a drive object's interfaces, `None` without SMART.
pub fn smart_of(ifaces: &HashMap<String, Props>) -> Option<SmartView> {
    if let Some(ata) = ifaces.get(ATA) {
        if !get::<bool>(ata, "SmartSupported").unwrap_or(false) {
            return None;
        }
        let failing = get::<bool>(ata, "SmartFailing").unwrap_or(false);
        return Some(SmartView {
            status: if failing {
                SmartStatus::Failing
            } else {
                SmartStatus::Verified
            },
            temperature: get::<f64>(ata, "SmartTemperature").and_then(smart_temperature),
            power_on_hours: get::<u64>(ata, "SmartPowerOnSeconds")
                .filter(|s| *s > 0)
                .map(|s| s / 3600),
            ..Default::default()
        });
    }
    let nvme = ifaces.get(NVME)?;
    let warnings: Vec<String> = get(nvme, "SmartCriticalWarning").unwrap_or_default();
    Some(SmartView {
        status: if warnings.is_empty() {
            SmartStatus::Verified
        } else {
            SmartStatus::Failing
        },
        temperature: get::<u16>(nvme, "SmartTemperature")
            .and_then(|k| smart_temperature(f64::from(k))),
        power_on_hours: get::<u64>(nvme, "SmartPowerOnHours").filter(|h| *h > 0),
        ..Default::default()
    })
}

#[derive(Default)]
pub struct UDisksService {
    conn: RefCell<Option<zbus::Connection>>,
}

impl UDisksService {
    async fn connection(&self) -> Result<zbus::Connection, SourceError> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let c = zbus::Connection::system().await.map_err(err)?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }

    async fn objects(&self) -> Result<(zbus::Connection, Objects), SourceError> {
        let conn = self.connection().await?;
        let om = zbus::fdo::ObjectManagerProxy::builder(&conn)
            .destination(SERVICE)
            .map_err(err)?
            .path("/org/freedesktop/UDisks2")
            .map_err(err)?
            .build()
            .await
            .map_err(err)?;
        let raw = om.get_managed_objects().await.map_err(err)?;
        let objects = raw
            .into_iter()
            .map(|(path, ifaces)| {
                (
                    path,
                    ifaces
                        .into_iter()
                        .map(|(name, props)| (name.to_string(), props))
                        .collect(),
                )
            })
            .collect();
        Ok((conn, objects))
    }

    /// The drive object behind a block device path (`/dev/sdb`).
    fn drive_of(objects: &Objects, device: &str) -> Option<OwnedObjectPath> {
        objects.values().find_map(|ifaces| {
            let block = ifaces.get(BLOCK)?;
            (device_path(block).as_deref() == Some(device))
                .then(|| get::<OwnedObjectPath>(block, "Drive"))?
        })
    }

    async fn call(
        conn: &zbus::Connection,
        path: &OwnedObjectPath,
        iface: &str,
        method: &str,
    ) -> Result<(), SourceError> {
        let proxy = zbus::Proxy::new(conn, SERVICE, path.as_str(), iface)
            .await
            .map_err(err)?;
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        proxy
            .call::<_, _, ()>(method, &(options,))
            .await
            .map_err(|e| match e {
                zbus::Error::MethodError(_, Some(text), _) => SourceError::Failed(text),
                other => SourceError::Failed(other.to_string()),
            })
    }
}

#[async_trait(?Send)]
impl DiskService for UDisksService {
    async fn smart(&self, disk: &str) -> Result<Option<SmartView>, SourceError> {
        let (_, objects) = self.objects().await?;
        let Some(drive) = Self::drive_of(&objects, &format!("/dev/{disk}")) else {
            return Ok(None);
        };
        Ok(objects.get(&drive).and_then(smart_of))
    }

    async fn eject(&self, device: &str) -> Result<(), SourceError> {
        let (conn, objects) = self.objects().await?;
        let drive = Self::drive_of(&objects, device).ok_or(SourceError::NotFound)?;
        for (path, ifaces) in &objects {
            let (Some(block), Some(fs)) = (ifaces.get(BLOCK), ifaces.get(FILESYSTEM)) else {
                continue;
            };
            let mounted = get::<Vec<Vec<u8>>>(fs, "MountPoints").is_some_and(|m| !m.is_empty());
            if mounted && get::<OwnedObjectPath>(block, "Drive").as_ref() == Some(&drive) {
                Self::call(&conn, path, FILESYSTEM, "Unmount").await?;
            }
        }
        let props = objects.get(&drive).and_then(|i| i.get(DRIVE));
        let ejectable = props
            .and_then(|p| get::<bool>(p, "Ejectable"))
            .unwrap_or(false);
        let can_power_off = props
            .and_then(|p| get::<bool>(p, "CanPowerOff"))
            .unwrap_or(false);
        if ejectable && Self::call(&conn, &drive, DRIVE, "Eject").await.is_ok() {
            return Ok(());
        }
        if can_power_off {
            return Self::call(&conn, &drive, DRIVE, "PowerOff").await;
        }
        // Unmounted is already safe to remove when the drive cannot eject.
        Ok(())
    }

    fn release(&self) {
        self.conn.borrow_mut().take();
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: Vec<(&str, Value<'static>)>) -> Props {
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_string(), OwnedValue::try_from(v).unwrap()))
            .collect()
    }

    #[test]
    fn ata_smart_is_converted_from_kelvin_and_seconds() {
        let ifaces = HashMap::from([(
            ATA.to_string(),
            props(vec![
                ("SmartSupported", Value::Bool(true)),
                ("SmartFailing", Value::Bool(false)),
                ("SmartTemperature", Value::F64(318.15)),
                ("SmartPowerOnSeconds", Value::U64(2785 * 3600 + 59)),
            ]),
        )]);
        let s = smart_of(&ifaces).unwrap();
        assert_eq!(s.status, SmartStatus::Verified);
        assert_eq!(s.temperature.map(|t| t.round()), Some(45.0));
        assert_eq!(s.power_on_hours, Some(2785));
        let unsupported = HashMap::from([(
            ATA.to_string(),
            props(vec![("SmartSupported", Value::Bool(false))]),
        )]);
        assert_eq!(smart_of(&unsupported), None);
        assert_eq!(smart_of(&HashMap::new()), None);
    }

    #[test]
    fn nvme_warnings_mean_failing() {
        let ifaces = HashMap::from([(
            NVME.to_string(),
            props(vec![
                (
                    "SmartCriticalWarning",
                    Value::from(vec!["temperature".to_string()]),
                ),
                ("SmartTemperature", Value::U16(320)),
                ("SmartPowerOnHours", Value::U64(100)),
            ]),
        )]);
        let s = smart_of(&ifaces).unwrap();
        assert_eq!(s.status, SmartStatus::Failing);
        assert_eq!(s.power_on_hours, Some(100));
    }

    #[test]
    fn block_device_bytes_drop_the_nul() {
        let block = props(vec![("Device", Value::from(b"/dev/sdb2\0".to_vec()))]);
        assert_eq!(device_path(&block).as_deref(), Some("/dev/sdb2"));
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::udisks` → 3 test PASS.

- [ ] **Step 6: `notify.rs`, `http.rs`, `helper.rs`**

`metrics/notify.rs`:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Alerts as GNOME notifications (§7.8, D4): sent by the service so they
//! work with the extension off; the desktop-entry hint ties them to the
//! app's notification switch in GNOME Settings.

use std::cell::RefCell;
use std::collections::HashMap;

use async_trait::async_trait;
use zbus::zvariant::Value;

use super::Notifier;

pub const APP_ID: &str = "io.github.furkan.Ubikit";

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;
}

#[derive(Default)]
pub struct FdoNotifier {
    conn: RefCell<Option<zbus::Connection>>,
}

impl FdoNotifier {
    async fn connection(&self) -> zbus::Result<zbus::Connection> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let c = zbus::Connection::session().await?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }
}

#[async_trait(?Send)]
impl Notifier for FdoNotifier {
    async fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        let send = async {
            let conn = self.connection().await?;
            let proxy = NotificationsProxy::new(&conn).await?;
            let hints = HashMap::from([
                ("desktop-entry", Value::from(APP_ID)),
                ("urgency", Value::from(1u8)),
            ]);
            proxy
                .notify("Ubikit", 0, APP_ID, title, body, &[], hints, -1)
                .await
        };
        send.await.map(|_| ()).map_err(|e| {
            self.conn.borrow_mut().take();
            e.to_string()
        })
    }
}
```

`metrics/http.rs`:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The speed test's TLS transport (§4.10, D5, D6): GIO's SocketClient with
//! TLS (glib-networking, system CAs) on the main loop. No new crate, no
//! thread. `unsent()` reads the kernel send queue so upload throughput is
//! not inflated by socket buffers.

use std::os::fd::AsRawFd;

use async_trait::async_trait;
use gio::prelude::*;
use ubikit_core::monitor::http::HttpError;
use ubikit_core::monitor::speedtest::REQUEST_TIMEOUT;

use super::{HttpConn, SpeedTransport};

const READ_CHUNK: usize = 64 * 1024;

fn http_error(e: &glib::Error) -> HttpError {
    if e.matches(gio::IOErrorEnum::TimedOut) {
        HttpError::Timeout
    } else if e.matches(gio::IOErrorEnum::Cancelled) {
        HttpError::Cancelled
    } else if e.domain() == gio::TlsError::domain() {
        HttpError::Tls(e.message().to_string())
    } else {
        HttpError::Io(e.message().to_string())
    }
}

pub struct GioTransport;

pub struct GioConn {
    conn: gio::SocketConnection,
    buf: Vec<u8>,
}

#[async_trait(?Send)]
impl SpeedTransport for GioTransport {
    async fn connect(&self, host: &str, port: u16) -> Result<Box<dyn HttpConn>, HttpError> {
        let client = gio::SocketClient::new();
        client.set_tls(true);
        client.set_timeout(REQUEST_TIMEOUT.as_secs() as u32);
        let conn =
            client
                .connect_to_host_future(host, port)
                .await
                .map_err(|e| match http_error(&e) {
                    HttpError::Io(m) => HttpError::Connect(m),
                    other => other,
                })?;
        Ok(Box::new(GioConn {
            conn,
            buf: vec![0; READ_CHUNK],
        }))
    }
}

#[async_trait(?Send)]
impl HttpConn for GioConn {
    async fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        let out = self.conn.output_stream();
        let (_, _, partial) = out
            .write_all_future(data.to_vec(), glib::Priority::DEFAULT)
            .await
            .map_err(|(_, e)| http_error(&e))?;
        match partial {
            Some(e) => Err(http_error(&e)),
            None => Ok(()),
        }
    }

    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        let mut tmp = std::mem::take(&mut self.buf);
        tmp.resize(buf.len().clamp(1, READ_CHUNK), 0);
        let (tmp, n) = self
            .conn
            .input_stream()
            .read_future(tmp, glib::Priority::DEFAULT)
            .await
            .map_err(|(_, e)| http_error(&e))?;
        buf[..n].copy_from_slice(&tmp[..n]);
        self.buf = tmp;
        Ok(n)
    }

    /// TIOCOUTQ (= SIOCOUTQ): bytes still in the TCP send queue. With
    /// `set_tls(true)` the connection's socket is the TCP socket itself.
    fn unsent(&self) -> u64 {
        let fd = self.conn.socket().as_raw_fd();
        let mut queued: libc::c_int = 0;
        // SAFETY: TIOCOUTQ writes one int for a valid socket descriptor.
        let rc = unsafe { libc::ioctl(fd, libc::TIOCOUTQ, &mut queued) };
        if rc == 0 && queued > 0 {
            queued as u64
        } else {
            0
        }
    }

    async fn close(&mut self) {
        let _ = self.conn.close_future(glib::Priority::DEFAULT).await;
    }
}
```

`metrics/helper.rs`:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Client of the privileged helper (§9) on the system bus. "Missing" means
//! the bus name is neither owned nor activatable; any other failure to talk
//! to it is "unreachable". Grant asks polkit interactively (≤ 120 s).

use std::cell::RefCell;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::{select, Either};
use ubikit_core::monitor::access::{parse_status, Capability, HelperState, HelperStatus};
use ubikit_core::monitor::disk::SmartView;
use ubikit_core::monitor::power::{parse_power_domains, PowerDomains};

use super::{GrantError, PrivilegedSource, SourceError};

pub const BUS_NAME: &str = "io.github.furkan.UbikitHelper1";
pub const OBJECT_PATH: &str = "/io/github/furkan/UbikitHelper";
pub const INTERFACE: &str = "io.github.furkan.UbikitHelper1";
pub const ERROR_PREFIX: &str = "io.github.furkan.UbikitHelper1.Error.";
pub const GRANT_TIMEOUT: Duration = Duration::from_secs(120);

/// The helper's error name without the prefix (`NotAuthorized`).
fn error_kind(e: &zbus::Error) -> Option<String> {
    match e {
        zbus::Error::MethodError(name, _, _) => {
            Some(name.as_str().trim_start_matches(ERROR_PREFIX).to_string())
        }
        _ => None,
    }
}

fn source_error(e: zbus::Error) -> SourceError {
    match error_kind(&e).as_deref() {
        Some("NotAuthorized") => SourceError::NotAuthorized,
        Some("InvalidArgs") | Some("Unsupported") => SourceError::NotFound,
        _ => SourceError::Unavailable(e.to_string()),
    }
}

#[derive(Default)]
pub struct HelperClient {
    conn: RefCell<Option<zbus::Connection>>,
}

impl HelperClient {
    async fn connection(&self) -> zbus::Result<zbus::Connection> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let c = zbus::Connection::system().await?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }

    async fn proxy(&self) -> zbus::Result<zbus::Proxy<'static>> {
        let conn = self.connection().await?;
        zbus::Proxy::new(&conn, BUS_NAME, OBJECT_PATH, INTERFACE).await
    }

    async fn present(&self) -> zbus::Result<bool> {
        let conn = self.connection().await?;
        let dbus = zbus::fdo::DBusProxy::new(&conn).await?;
        let name = zbus::names::BusName::try_from(BUS_NAME)?;
        if dbus.name_has_owner(name).await? {
            return Ok(true);
        }
        let activatable = dbus.list_activatable_names().await?;
        Ok(activatable.iter().any(|n| n.as_str() == BUS_NAME))
    }

    async fn call_json(
        &self,
        method: &str,
        body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
    ) -> Result<String, SourceError> {
        let proxy = self
            .proxy()
            .await
            .map_err(|e| SourceError::Unavailable(e.to_string()))?;
        proxy
            .call::<_, _, String>(method, body)
            .await
            .map_err(source_error)
    }
}

#[async_trait(?Send)]
impl PrivilegedSource for HelperClient {
    async fn status(&self) -> HelperStatus {
        match self.present().await {
            Ok(false) => return HelperStatus::default(),
            Err(_) => {
                return HelperStatus {
                    state: HelperState::Unreachable,
                    ..Default::default()
                }
            }
            Ok(true) => {}
        }
        match self.call_json("GetStatus", &()).await {
            Ok(json) => parse_status(&json),
            Err(_) => HelperStatus {
                state: HelperState::Unreachable,
                ..Default::default()
            },
        }
    }

    async fn grant(&self, cap: Capability) -> Result<(), GrantError> {
        let proxy = self
            .proxy()
            .await
            .map_err(|e| GrantError::Failed(e.to_string()))?;
        let flags = zbus::proxy::MethodFlags::AllowInteractiveAuth.into();
        let body = (cap.as_str(),);
        let call = proxy.call_with_flags::<_, _, ()>("Grant", flags, &body);
        let timeout = glib::timeout_future(GRANT_TIMEOUT);
        futures_util::pin_mut!(call);
        match select(call, timeout).await {
            Either::Left((Ok(_), _)) => Ok(()),
            Either::Left((Err(e), _)) => Err(match error_kind(&e).as_deref() {
                Some("NotAuthorized") => GrantError::Denied,
                Some("Cancelled") => GrantError::Cancelled,
                Some("org.freedesktop.DBus.Error.ServiceUnknown") => GrantError::Missing,
                _ => GrantError::Failed(e.to_string()),
            }),
            Either::Right(_) => Err(GrantError::Cancelled),
        }
    }

    async fn revoke(&self, cap: Capability) -> Result<(), SourceError> {
        let proxy = self
            .proxy()
            .await
            .map_err(|e| SourceError::Unavailable(e.to_string()))?;
        proxy
            .call::<_, _, ()>("Revoke", &(cap.as_str(),))
            .await
            .map_err(source_error)
    }

    async fn read_power(&self) -> Result<PowerDomains, SourceError> {
        let json = self.call_json("ReadPower", &()).await?;
        parse_power_domains(&json).ok_or_else(|| SourceError::Failed("bad ReadPower reply".into()))
    }

    async fn read_disk_health(&self, disk: &str) -> Result<SmartView, SourceError> {
        let json = self.call_json("ReadDiskHealth", &(disk,)).await?;
        serde_json::from_str(&json).map_err(|e| SourceError::Failed(e.to_string()))
    }
}
```

Bu üç modül gerçek oturum/sistem bus'ına ve ağa bağlandığı için birim testi yoktur; D-Bus entegrasyon testleri sahte kaynakları kullanır (Görev 13), gerçek davranış kabul çalıştırmasında doğrulanır (Görev 19, madde 10, 13, 19).

- [ ] **Step 7: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikitd --all-targets -- -D warnings
cargo test -p ubikitd --bin ubikitd metrics::
git add crates/ubikitd/src/metrics/procfs.rs crates/ubikitd/src/metrics/nvidia.rs \
  crates/ubikitd/src/metrics/upower.rs crates/ubikitd/src/metrics/udisks.rs \
  crates/ubikitd/src/metrics/notify.rs crates/ubikitd/src/metrics/http.rs crates/ubikitd/src/metrics/helper.rs
git commit -m "feat(daemon): read the real system sources for the monitor

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 10: Özellikler A — CPU, GPU, Bellek, Bağlı Aygıtlar (+ uyarıları)

Spec §3.2–3.4, §3.8, §3.11 (Yüksek CPU, CPU sıcak, Kritik bellek), §7.1–7.3, §7.7, D8. Kod plan yazılırken depo dışı kopyada derlendi; testler geçti. Görev 8 (ve biçimlendirme için Görev 2) bitmiş olmalı; Görev 9, 11, 12 ile paralel çalışabilir — yalnız kendi dört dosyasına dokunur.

**Files:**
- Modify (iskeletleri doldur): `crates/ubikitd/src/features/monitor_cpu.rs`, `features/monitor_gpu.rs`, `features/monitor_memory.rs`, `features/connected_devices.rs`

**Interfaces:**
- Consumes: `MetricsHub` (Görev 8: `readings`, `has_need`, `prefs`, `history_json` vb.), `monitor_common::{start, settings_changed, common_action, metrics_args, View, history_fields, send_alert, locale}`, `crate::i18n::fill`, `crate::metrics::AppsReading`, `test_support::{MonitorHarness, proc_stat}`.
- Produces: `features::monitor_cpu::{ID = "monitor_cpu", MonitorCpu::new(Rc<MetricsHub>)}`, `features::monitor_gpu::{ID, MonitorGpu::new}`, `features::monitor_memory::{ID, MonitorMemory::new}`, `features::connected_devices::{ID, ConnectedDevices::new}` — hepsi `impl Feature`. Durum alanları spec §7.1–7.3, §7.7 ile aynıdır; `cores` yalnız `cores`, `apps` yalnız `apps` ihtiyacı varken bulunur.
- Kullanıcı metinleri (gettext msgid'leri, Görev 19 çevirir): `"CPU"`, `"Performance"`, `"Efficiency"`, `"High CPU"`, `"CPU stayed above {} for a few seconds."`, `"Hot CPU"`, `"CPU reached {}."`, `"Critical memory"`, `"Memory pressure reached the critical level."`.

**Ortak desen (dört özellik de aynı):** `start` → `common::start` (tercihler + `attach` + uyarı ihtiyaçları) ve görünümü hesapla; `stop` → `hub.detach`; `_metrics` → uyarıları değerlendir, `View::refresh` (istemci yoksa dondurulmuş görünüm, D8); `watch`/`unwatch`/`history` → `common::common_action`, ardından `View::force` ve durumu döndür; bilinmeyen eylem → `UnknownAction`. Uyarılar yalnız ilgili tür o tikte **taze** ise değerlendirilir; sürekli kapı (`SustainedGate`) gerçek okuma zamanını kullanır, böylece taşınan değer uyarıya yaşlanamaz.

- [ ] **Step 1: `monitor_cpu.rs` testleri (önce)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{proc_stat, MonitorHarness};
    use futures_executor::block_on;
    use ubikit_core::settings::{
        SettingValue, ALERT_TEMPERATURE, ALERT_TEMPERATURE_THRESHOLD, ALERT_USAGE,
        ALERT_USAGE_THRESHOLD, MON_TEMPERATURE_UNIT,
    };

    fn started(h: &MonitorHarness) -> MonitorCpu {
        let mut f = MonitorCpu::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        f
    }

    fn metrics_now(h: &MonitorHarness, f: &mut MonitorCpu) {
        h.hub.tick_now();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    #[test]
    fn a_panel_watch_shows_usage_after_two_samples() {
        let h = MonitorHarness::new(json!({"proc_stat": proc_stat(100, 100), "uptime": 273600.4}));
        let mut f = started(&h);
        let s = block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage", "uptime"]}),
        ))
        .unwrap();
        assert_eq!(s["sampling"], "foreground");
        assert_eq!(s["usage"], Value::Null);
        assert_eq!(s["uptime"], 273600);
        h.patch(json!({"proc_stat": proc_stat(150, 150)}));
        h.advance(2000);
        metrics_now(&h, &mut f);
        let s = f.state();
        assert_eq!(s["usage"], 0.5);
        assert_eq!(s["seq"], 1);
        assert_eq!(s["point"], json!({"cpu": 0.5}));
        assert!(s.get("cores").is_none() && s.get("apps").is_none());
        let hist = block_on(f.invoke(&h.ctx(), "history", json!({}))).unwrap();
        assert_eq!(hist["series"]["cpu"], json!([0.5]));
    }

    #[test]
    fn cores_and_apps_follow_the_needs() {
        let h = MonitorHarness::new(json!({
            "proc_stat": proc_stat(100, 100),
            "processes": [{"pid": 10, "ppid": 1, "comm": "yes", "ticks": 0,
                           "cgroup": "/user.slice/app.slice/app-ubikit.test.Burner.slice/vte-spawn-x.scope"}]
        }));
        let mut f = started(&h);
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage", "cores", "apps"]}),
        ))
        .unwrap();
        let s = f.state();
        assert_eq!(
            s["cores"]["groups"],
            json!([{"name": "CPU", "kind": "cpu", "count": 1}])
        );
        assert_eq!(s["cores"]["usage"], json!([null]));
        assert_eq!(s["apps"], json!({"measuring": true, "items": []}));
        h.patch(json!({"proc_stat": proc_stat(150, 150),
            "processes": [{"pid": 10, "ppid": 1, "comm": "yes", "ticks": 1200,
                           "cgroup": "/user.slice/app.slice/app-ubikit.test.Burner.slice/vte-spawn-x.scope"}]}));
        h.advance(2000);
        metrics_now(&h, &mut f);
        let s = f.state();
        assert_eq!(s["cores"]["usage"], json!([0.5]));
        let item = &s["apps"]["items"][0];
        assert_eq!(item["key"], "app:ubikit.test.Burner");
        assert_eq!(item["app_id"], "ubikit.test.Burner");
        assert_eq!(item["name"], "yes");
        // 1200 ticks / (2 s × 100 × 12 CPUs) = 50 %, capped by the 50 % machine usage.
        assert_eq!(item["value"], 50.0);
        assert!(matches!(
            block_on(f.invoke(
                &h.ctx(),
                "watch",
                json!({"client": "panel", "needs": ["rates"]})
            )),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert_eq!(
            block_on(f.invoke(&h.ctx(), "speed_test", json!({}))),
            Err(InvokeError::UnknownAction("speed_test".into()))
        );
    }

    #[test]
    fn high_cpu_alerts_after_twelve_seconds_without_touching_the_state() {
        let mut h = MonitorHarness::new(json!({"proc_stat": proc_stat(0, 0)}));
        h.set(ID, ALERT_USAGE, SettingValue::Bool(true));
        h.set(ID, ALERT_USAGE_THRESHOLD, SettingValue::U32(50));
        let mut f = started(&h);
        assert_eq!(
            h.hub.sampling(F),
            ubikit_core::monitor::Sampling::Background
        );
        metrics_now(&h, &mut f); // the plan change of start-up is published once
        let frozen = f.state();
        let mut busy = 0;
        for _ in 0..5 {
            busy += 396; // 99 % of 4 s × 100 ticks
            h.patch(json!({"proc_stat": proc_stat(busy, busy / 99)}));
            h.advance(4000);
            metrics_now(&h, &mut f);
        }
        h.spawner.run();
        let notes = h.calls("notify");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(
            notes[0],
            json!({"title": "High CPU", "body": "CPU stayed above 50% for a few seconds."})
        );
        // Alert-only sampling never changes the published state (D8).
        assert_eq!(f.state(), frozen);
    }

    #[test]
    fn hot_cpu_uses_the_chosen_unit() {
        let mut h = MonitorHarness::new(json!({
            "hwmons": [{"name": "coretemp", "temps": [{"label": "Core 0", "celsius": 95.0}]}]
        }));
        h.set(ID, ALERT_TEMPERATURE, SettingValue::Bool(true));
        h.set(ID, ALERT_TEMPERATURE_THRESHOLD, SettingValue::U32(90));
        h.set(
            "monitor",
            MON_TEMPERATURE_UNIT,
            SettingValue::Str("fahrenheit".into()),
        );
        let mut f = started(&h);
        for _ in 0..2 {
            metrics_now(&h, &mut f);
            h.advance(16_000); // background stride of temperatures is 15 s
        }
        h.spawner.run();
        assert_eq!(h.calls("notify")[0]["body"], "CPU reached 203 °F.");
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd features::monitor_cpu` → derleme hatası.

- [ ] **Step 2: `monitor_cpu.rs` uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! CPU monitor (spec §3.2, §7.1): usage, temperature, uptime, per-core
//! usage and apps, plus the High CPU and Hot CPU alerts (§3.11).

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::alerts::{AlertKind, SustainedGate};
use ubikit_core::monitor::cpu::GroupKind;
use ubikit_core::monitor::format;
use ubikit_core::monitor::prefs::AlertPrefs;
use ubikit_core::monitor::{int, num1, num3, Family, Kind, Need};

use super::monitor_common::{self as common, View};
use crate::i18n::fill;
use crate::metrics::hub::MetricsHub;

pub const ID: &str = "monitor_cpu";
const F: Family = Family::Cpu;

pub struct MonitorCpu {
    hub: Rc<MetricsHub>,
    view: View,
    alerts: AlertPrefs,
    usage_gate: SustainedGate,
    temp_gate: SustainedGate,
}

fn group_name(kind: GroupKind) -> String {
    match kind {
        GroupKind::Cpu => gettext("CPU"),
        GroupKind::Performance => gettext("Performance"),
        GroupKind::Efficiency => gettext("Efficiency"),
    }
}

impl MonitorCpu {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorCpu {
            hub,
            view: View::default(),
            alerts: AlertPrefs::default(),
            usage_gate: SustainedGate::default(),
            temp_gate: SustainedGate::default(),
        }
    }

    fn compute(hub: &MetricsHub) -> Map<String, Value> {
        let r = hub.readings();
        let mut m = Map::new();
        m.insert("usage".into(), num3(r.cpu.usage));
        m.insert("temperature".into(), num1(r.cpu.temperature));
        m.insert("uptime".into(), int(r.cpu.uptime));
        if hub.has_need(F, Need::Cores) {
            if let Some(cores) = &r.cpu.cores {
                let groups: Vec<Value> = r
                    .cpu
                    .groups
                    .iter()
                    .map(|g| json!({"name": group_name(g.kind), "kind": g.kind, "count": g.count}))
                    .collect();
                let usage: Vec<Value> = cores.iter().map(|u| num3(*u)).collect();
                m.insert("cores".into(), json!({"groups": groups, "usage": usage}));
            }
        }
        if hub.has_need(F, Need::Apps) {
            let apps = r.cpu.apps.clone().unwrap_or(crate::metrics::AppsReading {
                measuring: true,
                items: Vec::new(),
            });
            m.insert("apps".into(), apps.to_json());
        }
        drop(r);
        common::history_fields(hub, F, &mut m);
        m
    }

    fn check_alerts(&mut self, fresh: &[Kind]) {
        let (usage, usage_at, temp, temp_at) = {
            let r = self.hub.readings();
            (
                r.cpu.usage,
                r.cpu.usage_at,
                r.cpu.temperature,
                r.cpu.temperature_at,
            )
        };
        match self.alerts.cpu_usage {
            Some(limit) if fresh.contains(&Kind::Cpu) => {
                if self.usage_gate.should_alert(
                    usage.map(|u| u * 100.0),
                    f64::from(limit),
                    usage_at,
                ) {
                    let text = format::percent(f64::from(limit) / 100.0, &common::locale());
                    common::send_alert(
                        &self.hub,
                        AlertKind::Cpu,
                        gettext("High CPU"),
                        fill(&gettext("CPU stayed above {} for a few seconds."), &[&text]),
                    );
                }
            }
            Some(_) => {}
            None => self.usage_gate.reset(),
        }
        match self.alerts.cpu_temperature {
            Some(limit) if fresh.contains(&Kind::CpuTemp) => {
                if self.temp_gate.should_alert(temp, f64::from(limit), temp_at) {
                    let unit = self.hub.prefs().temperature_unit;
                    let text = format::temperature(temp.unwrap_or_default(), unit);
                    common::send_alert(
                        &self.hub,
                        AlertKind::CpuTemperature,
                        gettext("Hot CPU"),
                        fill(&gettext("CPU reached {}."), &[&text]),
                    );
                }
            }
            Some(_) => {}
            None => self.temp_gate.reset(),
        }
    }

    fn read_prefs(&mut self, ctx: &FeatureCtx<'_>) {
        self.alerts = AlertPrefs::read(ctx.settings);
    }
}

#[async_trait(?Send)]
impl Feature for MonitorCpu {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.read_prefs(ctx);
        common::start(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
        self.usage_gate.reset();
        self.temp_gate.reset();
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let hub = self.hub.clone();
        if action == "_metrics" {
            let (fresh, plan) = common::metrics_args(&args);
            self.check_alerts(&fresh);
            self.view.update(&hub, F, plan, || Self::compute(&hub));
            return Ok(Value::Null);
        }
        match common::common_action(&hub, F, action, &args) {
            Some(result) => {
                let special = result?;
                self.view.force(|| Self::compute(&hub));
                Ok(special.unwrap_or_else(|| Value::Object(self.state())))
            }
            None => Err(InvokeError::UnknownAction(action.into())),
        }
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read_prefs(ctx);
        common::settings_changed(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
    }

    fn state(&self) -> Map<String, Value> {
        self.view.state(&self.hub, F)
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd features::monitor_cpu` → 4 test PASS (12 s kapısı: 4 s aralıklı %99 okumalarda bildirim 16. saniyede tek kez; uyarı-yalnız modda `state()` değişmez).

- [ ] **Step 3: `monitor_gpu.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU monitor (spec §3.3, §7.2): primary GPU usage, hottest awake GPU,
//! every GPU in `gpus`, apps, and the honest note for drivers without usage.

use std::rc::Rc;

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::access::{Access, Reason};
use ubikit_core::monitor::{num1, num3, Family, Need};

use super::monitor_common::{self as common, View};
use crate::metrics::hub::MetricsHub;
use crate::metrics::AppsReading;

pub const ID: &str = "monitor_gpu";
const F: Family = Family::Gpu;

pub struct MonitorGpu {
    hub: Rc<MetricsHub>,
    view: View,
}

impl MonitorGpu {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorGpu {
            hub,
            view: View::default(),
        }
    }

    fn compute(hub: &MetricsHub) -> Map<String, Value> {
        let r = hub.readings();
        let mut m = Map::new();
        m.insert("usage".into(), num3(r.gpu.usage));
        m.insert("temperature".into(), num1(r.gpu.temperature));
        let gpus: Vec<Value> = r
            .gpu
            .gpus
            .iter()
            .map(|g| {
                json!({
                    "id": g.id, "name": g.name, "driver": g.driver, "primary": g.primary,
                    "usage": num3(g.usage), "usage_source": g.usage_source,
                    "temperature": num1(g.temperature), "asleep": g.asleep,
                })
            })
            .collect();
        m.insert("gpus".into(), Value::Array(gpus));
        if let Some(subject) = &r.gpu.no_usage_subject {
            let mut a = Access::unavailable(Reason::Driver);
            a.subject = Some(subject.clone());
            m.insert("access".into(), json!({ "gpu_usage": a.to_json() }));
        }
        if hub.has_need(F, Need::Apps) {
            let apps = r.gpu.apps.clone().unwrap_or(AppsReading {
                measuring: true,
                items: Vec::new(),
            });
            m.insert("apps".into(), apps.to_json());
        }
        drop(r);
        common::history_fields(hub, F, &mut m);
        m
    }
}

#[async_trait(?Send)]
impl Feature for MonitorGpu {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        common::start(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let hub = self.hub.clone();
        if action == "_metrics" {
            let (_, plan) = common::metrics_args(&args);
            self.view.update(&hub, F, plan, || Self::compute(&hub));
            return Ok(Value::Null);
        }
        match common::common_action(&hub, F, action, &args) {
            Some(result) => {
                let special = result?;
                self.view.force(|| Self::compute(&hub));
                Ok(special.unwrap_or_else(|| Value::Object(self.state())))
            }
            None => Err(InvokeError::UnknownAction(action.into())),
        }
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        common::settings_changed(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
    }

    fn state(&self) -> Map<String, Value> {
        self.view.state(&self.hub, F)
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;
    use futures_executor::block_on;

    fn dell() -> Value {
        json!({
            "gpus": [
                {"pci": "0000:00:02.0", "card": "card1", "driver": "i915", "boot_vga": true,
                 "name": "CoffeeLake-H GT2 [UHD Graphics 630]"},
                {"pci": "0000:01:00.0", "card": "card2", "driver": "nouveau",
                 "name": "GP107M [GeForce GTX 1050 Ti Mobile]"}
            ],
            "hwmons": [{"name": "nouveau", "device": "0000:01:00.0", "temps": [{"celsius": 69.0}]}],
            "drm_clients": [{"pid": 2210, "pdev": "0000:00:02.0", "client_id": 19, "engines": {"render": 0}}]
        })
    }

    #[test]
    fn both_gpus_are_listed_with_the_nouveau_note() {
        let h = MonitorHarness::new(dell());
        let mut f = MonitorGpu::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "detail", "needs": ["usage", "temperature"]}),
        ))
        .unwrap();
        h.patch(
            json!({"drm_clients": [{"pid": 2210, "pdev": "0000:00:02.0", "client_id": 19,
            "engines": {"render": 40_000_000}}]}),
        );
        h.advance(1000);
        h.hub.tick_now();
        block_on(f.invoke(
            &h.ctx(),
            "_metrics",
            json!({"fresh": ["gpu"], "plan": false}),
        ))
        .unwrap();
        let s = f.state();
        assert_eq!(s["temperature"], 69.0);
        let gpus = s["gpus"].as_array().unwrap();
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0]["usage_source"], "fdinfo");
        assert_eq!(gpus[0]["primary"], true);
        assert_eq!(gpus[0]["temperature"], Value::Null);
        assert_eq!(gpus[1]["usage"], Value::Null);
        assert_eq!(gpus[1]["usage_source"], Value::Null);
        assert_eq!(gpus[1]["temperature"], 69.0);
        assert_eq!(
            s["access"]["gpu_usage"],
            json!({"state": "unavailable", "reason": "driver", "subject": "0000:01:00.0"})
        );
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd features::monitor_gpu` → PASS.

- [ ] **Step 4: `monitor_memory.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory monitor (spec §3.4, §7.3): used/app/cached/compressed/swap, PSI
//! pressure, apps by memory, and the Critical memory alert.

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::alerts::AlertKind;
use ubikit_core::monitor::memory::Pressure;
use ubikit_core::monitor::prefs::AlertPrefs;
use ubikit_core::monitor::{Family, Kind, Need};

use super::monitor_common::{self as common, View};
use crate::metrics::hub::MetricsHub;
use crate::metrics::AppsReading;

pub const ID: &str = "monitor_memory";
const F: Family = Family::Memory;

pub struct MonitorMemory {
    hub: Rc<MetricsHub>,
    view: View,
    alerts: AlertPrefs,
}

impl MonitorMemory {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorMemory {
            hub,
            view: View::default(),
            alerts: AlertPrefs::default(),
        }
    }

    fn compute(hub: &MetricsHub) -> Map<String, Value> {
        let r = hub.readings();
        let mut m = Map::new();
        let v = r.memory.view.as_ref();
        m.insert("total".into(), v.map(|v| v.total).into());
        m.insert("used".into(), v.map(|v| v.used).into());
        m.insert("app".into(), v.map(|v| v.app).into());
        m.insert("cached".into(), v.map(|v| v.cached).into());
        m.insert("compressed".into(), v.and_then(|v| v.compressed).into());
        m.insert("swap_used".into(), v.and_then(|v| v.swap_used).into());
        m.insert("swap_total".into(), v.and_then(|v| v.swap_total).into());
        m.insert(
            "pressure".into(),
            r.memory.pressure.map(|p| p.as_str()).into(),
        );
        if hub.has_need(F, Need::Apps) {
            let apps = r.memory.apps.clone().unwrap_or(AppsReading {
                measuring: true,
                items: Vec::new(),
            });
            m.insert("apps".into(), apps.to_json());
        }
        drop(r);
        common::history_fields(hub, F, &mut m);
        m
    }

    /// One critical reading is enough (D18); the repeat limit spaces them.
    fn check_alert(&self, fresh: &[Kind]) {
        if !self.alerts.memory_critical || !fresh.contains(&Kind::Memory) {
            return;
        }
        if self.hub.readings().memory.pressure == Some(Pressure::Critical) {
            common::send_alert(
                &self.hub,
                AlertKind::Memory,
                gettext("Critical memory"),
                gettext("Memory pressure reached the critical level."),
            );
        }
    }
}

#[async_trait(?Send)]
impl Feature for MonitorMemory {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.alerts = AlertPrefs::read(ctx.settings);
        common::start(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let hub = self.hub.clone();
        if action == "_metrics" {
            let (fresh, plan) = common::metrics_args(&args);
            self.check_alert(&fresh);
            self.view.update(&hub, F, plan, || Self::compute(&hub));
            return Ok(Value::Null);
        }
        match common::common_action(&hub, F, action, &args) {
            Some(result) => {
                let special = result?;
                self.view.force(|| Self::compute(&hub));
                Ok(special.unwrap_or_else(|| Value::Object(self.state())))
            }
            None => Err(InvokeError::UnknownAction(action.into())),
        }
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.alerts = AlertPrefs::read(ctx.settings);
        common::settings_changed(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
    }

    fn state(&self) -> Map<String, Value> {
        self.view.state(&self.hub, F)
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;
    use futures_executor::block_on;
    use serde_json::json;
    use ubikit_core::settings::{SettingValue, ALERT_CRITICAL_PRESSURE};

    const MEMINFO: &str = "MemTotal: 16213997 kB\nMemFree: 1048576 kB\nMemAvailable: 7326281 kB\n\
Buffers: 400000 kB\nCached: 4000000 kB\nAnonPages: 6017580 kB\nShmem: 600000 kB\n\
SReclaimable: 118306 kB\nSwapTotal: 4194300 kB\nSwapFree: 2411700 kB\nZswap: 0 kB\n";

    fn psi(some: f64) -> String {
        format!("some avg10={some:.2} avg60=0.00 avg300=0.00 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=1\n")
    }

    fn deliver(h: &MonitorHarness, f: &mut MonitorMemory) {
        h.hub.tick_now();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    #[test]
    fn figures_match_proc_meminfo() {
        let h = MonitorHarness::new(json!({"meminfo": MEMINFO, "psi_memory": psi(0.0)}));
        let mut f = MonitorMemory::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage"]}),
        ))
        .unwrap();
        deliver(&h, &mut f);
        let s = f.state();
        assert_eq!(s["total"], 16213997u64 * 1024);
        assert_eq!(s["used"], (16213997u64 - 7326281) * 1024);
        assert_eq!(s["cached"], (4000000u64 + 400000 + 118306 - 600000) * 1024);
        assert_eq!(s["compressed"], Value::Null);
        assert_eq!(s["swap_used"], (4194300u64 - 2411700) * 1024);
        assert_eq!(s["pressure"], "normal");
        assert_eq!(s["point"]["memory"], 0.548);
    }

    #[test]
    fn critical_pressure_alerts_once_per_repeat_window() {
        let mut h = MonitorHarness::new(json!({"meminfo": MEMINFO, "psi_memory": psi(45.0)}));
        h.set(ID, ALERT_CRITICAL_PRESSURE, SettingValue::Bool(true));
        let mut f = MonitorMemory::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        deliver(&h, &mut f);
        h.advance(2000);
        deliver(&h, &mut f);
        h.spawner.run();
        let notes = h.calls("notify");
        assert_eq!(
            notes,
            [
                json!({"title": "Critical memory", "body": "Memory pressure reached the critical level."})
            ]
        );
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd features::monitor_memory` → 2 test PASS.

- [ ] **Step 5: `connected_devices.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Connected Devices (spec §3.8, §7.7): external USB peripherals.

use std::rc::Rc;

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::Family;

use super::monitor_common::{self as common, View};
use crate::metrics::hub::MetricsHub;

pub const ID: &str = "connected_devices";
const F: Family = Family::Usb;

pub struct ConnectedDevices {
    hub: Rc<MetricsHub>,
    view: View,
}

impl ConnectedDevices {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        ConnectedDevices {
            hub,
            view: View::default(),
        }
    }

    fn compute(hub: &MetricsHub) -> Map<String, Value> {
        let r = hub.readings();
        let mut m = Map::new();
        match &r.usb.devices {
            Some(list) => {
                m.insert("count".into(), json!(list.len()));
                m.insert("devices".into(), json!(list));
            }
            None => {
                m.insert("count".into(), Value::Null);
                m.insert("devices".into(), json!([]));
            }
        }
        m
    }
}

#[async_trait(?Send)]
impl Feature for ConnectedDevices {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        common::start(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let hub = self.hub.clone();
        if action == "_metrics" {
            let (_, plan) = common::metrics_args(&args);
            self.view.update(&hub, F, plan, || Self::compute(&hub));
            return Ok(Value::Null);
        }
        match common::common_action(&hub, F, action, &args) {
            Some(result) => {
                let special = result?;
                self.view.force(|| Self::compute(&hub));
                Ok(special.unwrap_or_else(|| Value::Object(self.state())))
            }
            None => Err(InvokeError::UnknownAction(action.into())),
        }
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        common::settings_changed(&self.hub, F, ctx);
        let hub = self.hub.clone();
        self.view.force(|| Self::compute(&hub));
    }

    fn state(&self) -> Map<String, Value> {
        self.view.state(&self.hub, F)
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;
    use futures_executor::block_on;

    #[test]
    fn counts_the_external_devices_and_has_no_history() {
        let h = MonitorHarness::new(json!({"usb": [
            {"sysname": "1-2", "vendor": 1133, "product": 50475, "name": "USB Receiver", "manufacturer": "Logitech",
             "removable": "removable", "connect_type": "hotplug", "busnum": 1, "devpath": "2"},
            {"sysname": "1-5", "vendor": 3141, "product": 26392, "name": "Integrated_Webcam_HD",
             "removable": "fixed", "connect_type": "hardwired", "busnum": 1, "devpath": "5"}
        ]}));
        let mut f = ConnectedDevices::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        assert_eq!(f.state()["count"], Value::Null);
        let s = block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["devices"]}),
        ))
        .unwrap();
        assert_eq!(s["count"], 1);
        assert_eq!(
            s["devices"],
            json!([{"id": "046d:c52b@1-2", "name": "USB Receiver", "vendor": "Logitech"}])
        );
        assert!(s.get("seq").is_none());
        assert_eq!(
            block_on(f.invoke(&h.ctx(), "history", json!({}))),
            Err(InvokeError::UnknownAction("history".into()))
        );
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd features::connected_devices` → PASS.

- [ ] **Step 6: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikitd --all-targets -- -D warnings
cargo test -p ubikitd --bin ubikitd features::
git add crates/ubikitd/src/features/monitor_cpu.rs crates/ubikitd/src/features/monitor_gpu.rs \
  crates/ubikitd/src/features/monitor_memory.rs crates/ubikitd/src/features/connected_devices.rs
git commit -m "feat(daemon): add the CPU, GPU, memory and connected devices monitors

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 11: Özellikler B — Ağ + hız testi, Disk + çıkarma, Güç + erişim (+ uyarıları)

Spec §3.5–3.7, §3.11 (Düşük disk alanı, Düşük pil, Pil sıcak), §4.10, §4.11 (çıkarma), §7.4–7.6, §9.5, D5, D6, D28. Kod plan yazılırken depo dışı kopyada derlendi; testler geçti. Görev 6 ve 8 bitmiş olmalı; Görev 9, 10, 12 ile paralel çalışabilir.

**Files:**
- Modify (iskeletleri doldur): `crates/ubikitd/src/metrics/speed.rs`, `crates/ubikitd/src/features/monitor_network.rs`, `features/monitor_access.rs`, `features/monitor_disk.rs`, `features/monitor_power.rs`

**Interfaces:**
- Consumes: `MetricsHub` (`post`, `read_now`, `access`, `helper_state`, `set_access_pending`, `refresh_access`, `sources()`, `spawn`), `monitor_common`, `metrics::{Clock, HttpConn, SpeedTransport, GrantError}`, çekirdek `http`/`speedtest`/`alerts`/`disk`/`power`, `features::args::{invalid, str_arg, token_arg}`.
- Produces:
  - `metrics::speed::{run(&dyn SpeedTransport, &dyn Clock, &dyn Fn(SpeedEvent)), user_agent() -> String}` (`User-Agent: Ubikit/<sürüm>`).
  - `features::monitor_network::{ID = "monitor_network", MonitorNetwork::new}` — eylemler `speed_test`, `cancel_speed_test`, `set_speed_unit {"unit"}` (+ ortak), iç `_speed {"token", "latency"|"down"|"up"|"failed"}`.
  - `features::monitor_disk::{ID = "monitor_disk", MonitorDisk::new}` — `eject {"id"}`, `eject_all`, `grant_access`/`revoke_access`/`refresh_access {"capability": "disk_health"}`, iç `_eject {"id", "ok", "message", "done"}`, `_access`.
  - `features::monitor_power::{ID = "monitor_power", MonitorPower::new}` — erişim eylemleri `{"capability": "system_power"}`, iç `_access`.
  - `features::monitor_access::{handle, on_result, entry, Messages}`. Ret/iptal sonrası metin, ilgili `access` girdisinin içinde `"message"` alanıdır (`{"state": "needs_permission", "reason": null, "message": "Access was not granted."}`), çünkü durumun üst düzey `message` alanı runtime'ındır (Plan kararı ek: settings bu alanı satırın altına yazar).
- Kullanıcı metinleri (msgid): `"Low disk space"`, `"{} has less than {} free."`, `"Low battery"`, `"Battery is at {}."`, `"Hot battery"`, `"Battery reached {}."`, `"The administrator helper is not installed"`, `"The administrator helper is not responding"`, `"Access was not granted."`.

**Uygulama notları:**
- Hız testi yürütücüsü saat soyutlamasını kullanır: her I/O `select(io, clock.sleep(kalan))` ile sınırlıdır ve **önce I/O yoklanır**, böylece sahte saatte hazır sonuç hep kazanır. İndirme penceresi 5 s, istek başına zaman aşımı 20 s; yalnız 2xx gövde baytları sayılır; herhangi bir hata testi `failed` yapar ve kısmi sonuç yayınlanmaz (durum makinesi sonucu yalnız `done`'da gösterir). Görev `abortable` ile başlatılır; `cancel_speed_test` ve `stop` onu iptal eder, geç gelen `_speed` eski belirteçle yok sayılır.
- Çıkarma görevi birimleri sırayla çıkarır ve her biri için `_eject` gönderir; son ileti `done: true` taşır; ardından `hub.read_now(Kind::DiskUsage)` birim listesini hemen yeniler. Çıkarılabilir olmayan kimlik `InvalidArgs`; "Tümünü çıkar" hariç tutulanları (`eject-excluded`, büyük/küçük harf duyarsız ad/UUID/bağlama yolu) atlar.
- `grant_access`: yardımcı `missing`/`outdated` → `Failed("The administrator helper is not installed")`, `unreachable` → `Failed("… not responding")`; aksi `pending` + görev → `_access`; `ok` → `refresh_access` (yetki gelince plan `system_power`'ı ekler ve ilk ölçüm hemen başlar).

- [ ] **Step 1: Hız testi yürütücüsü (`metrics/speed.rs`) — test önce**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::fake::{FakeSnapshot, FakeSystem};
    use futures_executor::block_on;
    use serde_json::json;
    use std::cell::RefCell;

    fn pings(ms: u64) -> Vec<serde_json::Value> {
        (0..5)
            .map(|i| json!({"path": "/__down?bytes=0", "ms": ms + i}))
            .collect()
    }

    fn run_script(steps: Vec<serde_json::Value>) -> (Vec<SpeedEvent>, Vec<String>) {
        let f = FakeSystem::new(FakeSnapshot::default());
        f.apply_op(&json!({"op": "speed_script", "steps": steps}))
            .unwrap();
        let events = RefCell::new(Vec::new());
        block_on(run(&*f, &*f, &|e| events.borrow_mut().push(e)));
        let paths = f
            .take_calls()
            .into_iter()
            .filter(|c| c.op == "http")
            .map(|c| c.detail["path"].as_str().unwrap().to_string())
            .collect();
        (events.into_inner(), paths)
    }

    #[test]
    fn a_full_test_measures_all_three_phases() {
        let mut steps = pings(12);
        // 90 MB delivered over 6 s: the 5 s window cuts it at 75 MB.
        steps.push(json!({"path": "/__down?bytes=90000000", "bytes": 90_000_000, "ms": 6000}));
        // 100 MB accepted over 10 s: 5 s sends about half.
        steps.push(json!({"path": "/__up", "ms": 10_000}));
        let (events, paths) = run_script(steps);
        assert_eq!(events[0], SpeedEvent::Latency(12));
        let SpeedEvent::Downloaded(down) = events[1] else {
            panic!("{events:?}")
        };
        assert!((down - 120.0).abs() < 1.0, "{down}");
        let SpeedEvent::Uploaded(up) = events[2] else {
            panic!("{events:?}")
        };
        assert!((up - 80.0).abs() < 1.0, "{up}");
        assert_eq!(paths.len(), 7);
        assert_eq!(paths[6], "/__up");
    }

    #[test]
    fn an_error_status_in_any_phase_fails_the_test() {
        let mut latency = pings(10);
        latency[2] = json!({"path": "/__down?bytes=0", "status": 503});
        let (events, _) = run_script(latency);
        assert!(matches!(events.last(), Some(SpeedEvent::Failed(m)) if m.contains("503")));
        assert_eq!(events.len(), 1);

        let mut down = pings(10);
        down.push(
            json!({"path": "/__down?bytes=90000000", "status": 503, "bytes": 1000, "ms": 10}),
        );
        let (events, _) = run_script(down);
        assert_eq!(events[0], SpeedEvent::Latency(10));
        assert!(matches!(events[1], SpeedEvent::Failed(_)));

        let mut up = pings(10);
        up.push(json!({"path": "/__down?bytes=90000000", "bytes": 90_000_000, "ms": 6000}));
        up.push(json!({"path": "/__up", "status": 503, "ms": 100}));
        let (events, _) = run_script(up);
        assert!(matches!(events[2], SpeedEvent::Failed(_)));
    }

    #[test]
    fn timeouts_fail_and_partial_results_stay_unpublished() {
        let mut steps = pings(10);
        steps[0] = json!({"path": "/__down?bytes=0", "error": "timeout"});
        let (events, _) = run_script(steps);
        assert_eq!(events, [SpeedEvent::Failed("timed out".into())]);
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::speed` → derleme hatası.

- [ ] **Step 2: `metrics/speed.rs` uygulaması**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs one speed test (§4.10, D5, D6): five latency pings on one TLS
//! connection, then 5 s of back-to-back 90 MB downloads on it, then one
//! 100 MB upload on a new connection cut at 5 s. Only response *bodies* of
//! 2xx answers count; any error fails the whole test. Timeboxes use the
//! injected clock, so the fake clock makes tests deterministic.

use std::future::Future;
use std::time::Duration;

use futures_util::future::{select, Either};
use ubikit_core::monitor::http::{request, HttpError, ResponseReader};
use ubikit_core::monitor::speedtest::{
    down_path, mbps, upload_sent, SpeedEvent, DOWNLOAD_BYTES, DOWNLOAD_WINDOW, HOST, LATENCY_PINGS,
    PORT, REQUEST_TIMEOUT, UPLOAD_BYTES, UPLOAD_CHUNK, UPLOAD_WINDOW, UP_PATH,
};

use super::{Clock, HttpConn, SpeedTransport};

const READ_BUF: usize = 64 * 1024;

pub fn user_agent() -> String {
    format!("Ubikit/{}", env!("CARGO_PKG_VERSION"))
}

/// `Ok(None)` when `limit` ran out first. The I/O future is polled first,
/// so a ready result always wins over an elapsed timer.
async fn within<T>(
    clock: &dyn Clock,
    limit: Duration,
    fut: impl Future<Output = Result<T, HttpError>>,
) -> Result<Option<T>, HttpError> {
    futures_util::pin_mut!(fut);
    match select(fut, clock.sleep(limit)).await {
        Either::Left((result, _)) => result.map(Some),
        Either::Right(_) => Ok(None),
    }
}

async fn timed<T>(
    clock: &dyn Clock,
    fut: impl Future<Output = Result<T, HttpError>>,
) -> Result<T, HttpError> {
    within(clock, REQUEST_TIMEOUT, fut)
        .await?
        .ok_or(HttpError::Timeout)
}

fn check_status(reader: &ResponseReader) -> Result<(), HttpError> {
    match reader.head() {
        Some(h) if !(200..300).contains(&h.status) => Err(HttpError::Status(h.status)),
        _ => Ok(()),
    }
}

/// Reads one whole response; returns the time to its first byte.
async fn read_response(
    clock: &dyn Clock,
    conn: &mut dyn HttpConn,
    sent_at: Duration,
) -> Result<Duration, HttpError> {
    let mut reader = ResponseReader::new();
    let mut buf = vec![0u8; READ_BUF];
    let mut first = None;
    loop {
        let n = timed(clock, conn.read(&mut buf)).await?;
        first.get_or_insert_with(|| clock.now().saturating_sub(sent_at));
        if n == 0 {
            reader.eof()?;
        } else {
            reader.feed(&buf[..n])?;
        }
        check_status(&reader)?;
        if reader.is_complete() {
            return Ok(first.unwrap_or_default());
        }
    }
}

async fn latency(clock: &dyn Clock, conn: &mut dyn HttpConn, ua: &str) -> Result<u32, HttpError> {
    let mut best = Duration::MAX;
    for _ in 0..LATENCY_PINGS {
        let sent_at = clock.now();
        timed(
            clock,
            conn.write_all(request("GET", &down_path(0), HOST, ua, None).as_bytes()),
        )
        .await?;
        best = best.min(read_response(clock, conn, sent_at).await?);
    }
    Ok(best.as_millis().min(u128::from(u32::MAX)) as u32)
}

/// Back-to-back downloads until the window closes; body bytes of 2xx only.
async fn download(clock: &dyn Clock, conn: &mut dyn HttpConn, ua: &str) -> Result<f64, HttpError> {
    let start = clock.now();
    let mut body: u64 = 0;
    let mut buf = vec![0u8; READ_BUF];
    let left =
        |clock: &dyn Clock| DOWNLOAD_WINDOW.saturating_sub(clock.now().saturating_sub(start));
    'window: while !left(clock).is_zero() {
        timed(
            clock,
            conn.write_all(request("GET", &down_path(DOWNLOAD_BYTES), HOST, ua, None).as_bytes()),
        )
        .await?;
        let mut reader = ResponseReader::new();
        loop {
            let remaining = left(clock);
            if remaining.is_zero() {
                break 'window;
            }
            let Some(n) =
                within(clock, remaining.min(REQUEST_TIMEOUT), conn.read(&mut buf)).await?
            else {
                break 'window;
            };
            let p = if n == 0 {
                reader.eof()?
            } else {
                reader.feed(&buf[..n])?
            };
            check_status(&reader)?;
            body += p.body;
            if p.complete {
                break;
            }
        }
    }
    let elapsed = clock.now().saturating_sub(start).min(DOWNLOAD_WINDOW);
    mbps(body, elapsed).ok_or(HttpError::Protocol("no time elapsed".into()))
}

/// One POST of zeros from a single 64 KiB buffer, cut at 5 s; bytes still
/// in the kernel send queue are not counted (D6).
async fn upload(clock: &dyn Clock, conn: &mut dyn HttpConn, ua: &str) -> Result<f64, HttpError> {
    let head = request(
        "POST",
        UP_PATH,
        HOST,
        ua,
        Some(("application/octet-stream", UPLOAD_BYTES)),
    );
    timed(clock, conn.write_all(head.as_bytes())).await?;
    let start = clock.now();
    let chunk = vec![0u8; UPLOAD_CHUNK];
    let mut written: u64 = 0;
    while written < UPLOAD_BYTES {
        let remaining = UPLOAD_WINDOW.saturating_sub(clock.now().saturating_sub(start));
        if remaining.is_zero() {
            break;
        }
        let n = (UPLOAD_BYTES - written).min(UPLOAD_CHUNK as u64) as usize;
        if within(
            clock,
            remaining.min(REQUEST_TIMEOUT),
            conn.write_all(&chunk[..n]),
        )
        .await?
        .is_none()
        {
            break;
        }
        written += n as u64;
    }
    let sent = upload_sent(written, conn.unsent());
    let elapsed = clock.now().saturating_sub(start).min(UPLOAD_WINDOW);
    if written == UPLOAD_BYTES {
        read_response(clock, conn, clock.now()).await?;
    }
    mbps(sent, elapsed).ok_or(HttpError::Protocol("no time elapsed".into()))
}

/// Runs the phases and reports each result; stops at the first failure.
pub async fn run(transport: &dyn SpeedTransport, clock: &dyn Clock, report: &dyn Fn(SpeedEvent)) {
    let ua = user_agent();
    let result: Result<(), HttpError> = async {
        let mut conn = timed(clock, transport.connect(HOST, PORT)).await?;
        report(SpeedEvent::Latency(
            latency(clock, conn.as_mut(), &ua).await?,
        ));
        let down = download(clock, conn.as_mut(), &ua).await;
        conn.close().await;
        report(SpeedEvent::Downloaded(down?));
        let mut conn = timed(clock, transport.connect(HOST, PORT)).await?;
        let up = upload(clock, conn.as_mut(), &ua).await;
        conn.close().await;
        report(SpeedEvent::Uploaded(up?));
        Ok(())
    }
    .await;
    if let Err(e) = result {
        tracing::debug!("speed test failed: {e}");
        report(SpeedEvent::Failed(e.to_string()));
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd metrics::speed` → 3 test PASS (12 ms gecikme; 6 s'de teslim edilen 90 MB'lık gövde 5 s'de kesilir → ≈120 Mbps; 10 s'de kabul edilen 100 MB'lık yükleme 5 s'de kesilir → ≈80 Mbps).

- [ ] **Step 3: `monitor_network.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Network monitor (spec §3.5, §7.4): live rates, session totals, local
//! IPv4 and the speed test, which is the only network connection Ubikit
//! ever opens, and only on the user's click (§4.10).

use std::rc::Rc;

use async_trait::async_trait;
use futures_util::future::{abortable, AbortHandle};
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::access::{Access, Reason};
use ubikit_core::monitor::speedtest::{SpeedEvent, SpeedTestMachine};
use ubikit_core::monitor::{int, Family, Need};
use ubikit_core::settings::{SettingValue, MONITOR_SCHEMA, MON_SPEED_UNIT};

use super::args::{invalid, str_arg, token_arg};
use super::monitor_common::{self as common, View};
use crate::metrics::hub::MetricsHub;
use crate::metrics::speed;

pub const ID: &str = "monitor_network";
const F: Family = Family::Network;

pub struct MonitorNetwork {
    hub: Rc<MetricsHub>,
    view: View,
    test: SpeedTestMachine,
    task: Option<AbortHandle>,
}

fn event_json(token: u64, e: &SpeedEvent) -> Value {
    match e {
        SpeedEvent::Latency(ms) => json!({"token": token, "latency": ms}),
        SpeedEvent::Downloaded(m) => json!({"token": token, "down": m}),
        SpeedEvent::Uploaded(m) => json!({"token": token, "up": m}),
        SpeedEvent::Failed(why) => json!({"token": token, "failed": why}),
    }
}

fn event_of(args: &Value) -> Option<SpeedEvent> {
    if let Some(ms) = args["latency"].as_u64() {
        return Some(SpeedEvent::Latency(ms as u32));
    }
    if let Some(m) = args["down"].as_f64() {
        return Some(SpeedEvent::Downloaded(m));
    }
    if let Some(m) = args["up"].as_f64() {
        return Some(SpeedEvent::Uploaded(m));
    }
    args["failed"]
        .as_str()
        .map(|w| SpeedEvent::Failed(w.to_string()))
}

impl MonitorNetwork {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorNetwork {
            hub,
            view: View::default(),
            test: SpeedTestMachine::default(),
            task: None,
        }
    }

    fn compute(&self) -> Map<String, Value> {
        let hub = &self.hub;
        let r = hub.readings();
        let mut m = Map::new();
        m.insert("down".into(), int(r.network.down));
        m.insert("up".into(), int(r.network.up));
        m.insert(
            "session".into(),
            json!({"down": r.network.session_down, "up": r.network.session_up}),
        );
        if hub.has_need(F, Need::Addresses) {
            m.insert(
                "addresses".into(),
                json!(r.network.addresses.clone().unwrap_or_default()),
            );
        }
        m.insert("speed_test".into(), self.test.to_json());
        m.insert(
            "access".into(),
            json!({ "network_apps": Access::unavailable(Reason::NotSupported).to_json() }),
        );
        drop(r);
        common::history_fields(hub, F, &mut m);
        m
    }

    fn refresh(&mut self, force: bool) {
        let fresh = self.compute();
        if force {
            self.view.force(|| fresh);
        } else {
            let hub = self.hub.clone();
            self.view.refresh(&hub, F, || fresh);
        }
    }

    fn start_test(&mut self) {
        let Some(token) = self.test.start() else {
            return;
        };
        let hub = self.hub.clone();
        let (task, handle) = abortable(async move {
            let src = hub.sources().clone();
            let post = |e: SpeedEvent| hub.post(ID, "_speed", event_json(token, &e));
            speed::run(&*src.speed, &*src.clock, &post).await;
        });
        self.task = Some(handle);
        self.hub.spawn(async move {
            let _ = task.await;
        });
    }

    fn cancel_test(&mut self) {
        if let Some(h) = self.task.take() {
            h.abort();
        }
        self.test.cancel();
    }
}

#[async_trait(?Send)]
impl Feature for MonitorNetwork {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        common::start(&self.hub, F, ctx);
        self.refresh(true);
        Ok(())
    }

    async fn stop(&mut self) {
        self.cancel_test();
        self.hub.detach(F);
        self.view.clear();
    }

    async fn invoke(
        &mut self,
        ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "_metrics" => {
                let (_, plan) = common::metrics_args(&args);
                self.refresh(plan);
                return Ok(Value::Null);
            }
            "_speed" => {
                if let (Some(token), Some(event)) = (token_arg(&args), event_of(&args)) {
                    let finished = matches!(event, SpeedEvent::Uploaded(_) | SpeedEvent::Failed(_));
                    if self.test.report(token, event) && finished {
                        self.task = None;
                    }
                }
                self.refresh(true);
                return Ok(Value::Null);
            }
            "speed_test" => self.start_test(),
            "cancel_speed_test" => self.cancel_test(),
            "set_speed_unit" => {
                let unit = str_arg(&args, "unit")?;
                if unit != "bytes" && unit != "bits" {
                    return Err(invalid("unit"));
                }
                ctx.set(
                    MONITOR_SCHEMA,
                    MON_SPEED_UNIT,
                    SettingValue::Str(unit.to_string()),
                );
            }
            _ => {
                let hub = self.hub.clone();
                match common::common_action(&hub, F, action, &args) {
                    Some(result) => {
                        if let Some(special) = result? {
                            return Ok(special);
                        }
                    }
                    None => return Err(InvokeError::UnknownAction(action.into())),
                }
            }
        }
        self.refresh(true);
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        common::settings_changed(&self.hub, F, ctx);
        self.refresh(true);
    }

    fn state(&self) -> Map<String, Value> {
        self.view.state(&self.hub, F)
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;
    use futures_executor::block_on;
    use ubikit_core::settings::SettingsBackend;

    const NET_DEV: &str = "Inter-|   Receive |  Transmit\n face |bytes packets|bytes packets\n\
wlp0s20f3: 1000 0 0 0 0 0 0 0 500 0 0 0 0 0 0 0\n";

    fn net_dev(rx: u64, tx: u64) -> String {
        NET_DEV
            .replace("1000", &rx.to_string())
            .replace(" 500 ", &format!(" {tx} "))
    }

    fn deliver(h: &MonitorHarness, f: &mut MonitorNetwork) {
        h.spawner.run();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    fn harness() -> MonitorHarness {
        MonitorHarness::new(json!({
            "net_dev": net_dev(1000, 500),
            "interfaces": [{"name": "wlp0s20f3", "physical": true, "kind": "wifi", "up_running": true, "ipv4": ["192.168.0.19"]}]
        }))
    }

    #[test]
    fn rates_totals_and_addresses() {
        let h = harness();
        let mut f = MonitorNetwork::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        let s = block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["rates", "addresses"]}),
        ))
        .unwrap();
        assert_eq!(s["down"], Value::Null);
        assert_eq!(
            s["addresses"],
            json!([{"address": "192.168.0.19", "interface": "wlp0s20f3", "kind": "wifi"}])
        );
        assert_eq!(
            s["access"]["network_apps"],
            json!({"state": "unavailable", "reason": "not_supported"})
        );
        h.patch(json!({"net_dev": net_dev(5000, 1500)}));
        h.advance(2000);
        h.hub.tick_now();
        deliver(&h, &mut f);
        let s = f.state();
        assert_eq!(
            (s["down"].clone(), s["up"].clone()),
            (json!(2000), json!(500))
        );
        assert_eq!(s["session"], json!({"down": 4000, "up": 1000}));
        assert_eq!(s["point"], json!({"net_down": 2000.0, "net_up": 500.0}));
    }

    #[test]
    fn the_speed_test_runs_only_on_request() {
        let h = harness();
        let mut f = MonitorNetwork::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        assert!(h.calls("connect").is_empty());
        let steps: Vec<Value> = (0..5)
            .map(|_| json!({"path": "/__down?bytes=0", "ms": 12}))
            .chain([
                json!({"path": "/__down?bytes=90000000", "bytes": 90_000_000, "ms": 6000}),
                json!({"path": "/__up", "ms": 10_000}),
            ])
            .collect();
        h.fake
            .apply_op(&json!({"op": "speed_script", "steps": steps}))
            .unwrap();
        let s = block_on(f.invoke(&h.ctx(), "speed_test", json!({}))).unwrap();
        assert_eq!(s["speed_test"]["phase"], "latency");
        // A second click while running is ignored.
        block_on(f.invoke(&h.ctx(), "speed_test", json!({}))).unwrap();
        deliver(&h, &mut f);
        let t = &f.state()["speed_test"];
        assert_eq!(t["phase"], "done");
        assert_eq!(t["latency_ms"], 12);
        // The window ends inside a 64 KiB read, so allow a little overshoot.
        assert!(
            (t["down_mbps"].as_f64().unwrap() - 120.0).abs() < 1.0,
            "{t}"
        );
        assert!((t["up_mbps"].as_f64().unwrap() - 80.0).abs() < 1.0, "{t}");
        assert_eq!(t["endpoint"], "speed.cloudflare.com");
    }

    #[test]
    fn cancel_and_failure_publish_no_result() {
        let h = harness();
        let mut f = MonitorNetwork::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        h.fake.apply_op(&json!({"op": "speed_script", "steps": [{"path": "/__down?bytes=0", "status": 503}]})).unwrap();
        block_on(f.invoke(&h.ctx(), "speed_test", json!({}))).unwrap();
        deliver(&h, &mut f);
        assert_eq!(f.state()["speed_test"]["phase"], "failed");
        assert_eq!(f.state()["speed_test"]["down_mbps"], Value::Null);
        block_on(f.invoke(&h.ctx(), "speed_test", json!({}))).unwrap();
        let s = block_on(f.invoke(&h.ctx(), "cancel_speed_test", json!({}))).unwrap();
        assert_eq!(s["speed_test"]["phase"], "idle");
        deliver(&h, &mut f); // the aborted task posts nothing
        assert_eq!(f.state()["speed_test"]["phase"], "idle");
    }

    #[test]
    fn the_unit_button_writes_the_shared_setting() {
        let mut h = harness();
        let mut f = MonitorNetwork::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(&h.ctx(), "set_speed_unit", json!({"unit": "bits"}))).unwrap();
        h.commit();
        assert_eq!(
            h.settings.get(MONITOR_SCHEMA, MON_SPEED_UNIT),
            Some(SettingValue::Str("bits".into()))
        );
        assert!(matches!(
            block_on(f.invoke(&h.ctx(), "set_speed_unit", json!({"unit": "nibbles"}))),
            Err(InvokeError::InvalidArgs(_))
        ));
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd features::monitor_network` → 4 test PASS.

- [ ] **Step 4: `monitor_access.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! `grant_access`, `revoke_access` and `refresh_access` of the disk and
//! power monitors (spec §9.5). Granting opens GNOME's polkit dialog through
//! the helper and never blocks the runtime: the answer comes back as
//! `_access`.

use std::collections::BTreeMap;
use std::rc::Rc;

use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::feature::InvokeError;
use ubikit_core::monitor::access::{Capability, HelperState};

use super::args::{invalid, str_arg};
use crate::metrics::hub::MetricsHub;
use crate::metrics::GrantError;

/// Per-capability "Access was not granted." texts shown under the row.
pub type Messages = BTreeMap<Capability, String>;

fn capability(args: &Value, expected: Capability) -> Result<Capability, InvokeError> {
    match Capability::parse(str_arg(args, "capability")?) {
        Some(c) if c == expected => Ok(c),
        _ => Err(invalid("capability")),
    }
}

/// Handles the three access actions; `None` for anything else.
pub fn handle(
    hub: &Rc<MetricsHub>,
    feature: &'static str,
    expected: Capability,
    action: &str,
    args: &Value,
    messages: &mut Messages,
) -> Option<Result<(), InvokeError>> {
    Some(match action {
        "grant_access" => {
            capability(args, expected).and_then(|cap| grant(hub, feature, cap, messages))
        }
        "revoke_access" => capability(args, expected).map(|cap| {
            messages.remove(&cap);
            let (helper, weak) = (hub.sources().helper.clone(), Rc::downgrade(hub));
            hub.spawn(async move {
                if let Err(e) = helper.revoke(cap).await {
                    tracing::warn!("cannot remove access to {}: {e}", cap.as_str());
                }
                if let Some(hub) = weak.upgrade() {
                    hub.refresh_access();
                }
            });
        }),
        "refresh_access" => {
            if args.get("capability").is_some() {
                if let Err(e) = capability(args, expected) {
                    return Some(Err(e));
                }
            }
            hub.refresh_access();
            Ok(())
        }
        _ => return None,
    })
}

fn grant(
    hub: &Rc<MetricsHub>,
    feature: &'static str,
    cap: Capability,
    messages: &mut Messages,
) -> Result<(), InvokeError> {
    match hub.helper_state() {
        HelperState::Missing | HelperState::Outdated => {
            return Err(InvokeError::Failed(gettext(
                "The administrator helper is not installed",
            )))
        }
        HelperState::Unreachable => {
            return Err(InvokeError::Failed(gettext(
                "The administrator helper is not responding",
            )))
        }
        HelperState::Installed => {}
    }
    messages.remove(&cap);
    hub.set_access_pending(cap, true);
    let (helper, weak) = (hub.sources().helper.clone(), Rc::downgrade(hub));
    hub.spawn(async move {
        let result = match helper.grant(cap).await {
            Ok(()) => "ok",
            Err(GrantError::Denied) => "denied",
            Err(GrantError::Cancelled) => "cancelled",
            Err(GrantError::Missing) => "missing",
            Err(GrantError::Failed(e)) => {
                tracing::warn!("granting {} failed: {e}", cap.as_str());
                "failed"
            }
        };
        if let Some(hub) = weak.upgrade() {
            hub.post(
                feature,
                "_access",
                json!({"capability": cap.as_str(), "result": result}),
            );
        }
    });
    Ok(())
}

/// `_access`: the dialog closed. Success refreshes the helper status, which
/// starts the measurement at once (plan rule 6).
pub fn on_result(hub: &MetricsHub, args: &Value, messages: &mut Messages) {
    let Some(cap) = args["capability"].as_str().and_then(Capability::parse) else {
        return;
    };
    hub.set_access_pending(cap, false);
    match args["result"].as_str() {
        Some("ok") => {
            messages.remove(&cap);
            hub.refresh_access();
        }
        _ => {
            messages.insert(cap, gettext("Access was not granted."));
        }
    }
}

/// One `access` entry with the optional message.
pub fn entry(hub: &MetricsHub, cap: Capability, messages: &Messages) -> Value {
    let mut v = hub.access(cap).to_json();
    if let Some(m) = messages.get(&cap) {
        v["message"] = json!(m);
    }
    v
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;
    use ubikit_core::monitor::access::AccessState;
    use ubikit_core::monitor::Family;

    #[test]
    fn grant_needs_the_helper() {
        let h = MonitorHarness::new(json!({"rapl_present": true}));
        h.hub.attach(Family::Power);
        h.spawner.run();
        let mut m = Messages::new();
        let r = handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "grant_access",
            &json!({"capability": "system_power"}),
            &mut m,
        );
        assert_eq!(
            r,
            Some(Err(InvokeError::Failed(
                "The administrator helper is not installed".into()
            )))
        );
        let wrong = handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "grant_access",
            &json!({"capability": "disk_health"}),
            &mut m,
        );
        assert!(matches!(wrong, Some(Err(InvokeError::InvalidArgs(_)))));
        assert!(handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "eject",
            &json!({}),
            &mut m
        )
        .is_none());
    }

    #[test]
    fn pending_then_granted_or_back_with_a_message() {
        let h = MonitorHarness::new(json!({
            "rapl_present": true,
            "helper": {"installed": true, "caps": {"system_power": {"supported": true, "granted": false}},
                       "grant_result": "denied"}
        }));
        h.hub.attach(Family::Power);
        h.spawner.run();
        let mut m = Messages::new();
        let args = json!({"capability": "system_power"});
        assert_eq!(
            handle(
                &h.hub,
                "monitor_power",
                Capability::SystemPower,
                "grant_access",
                &args,
                &mut m
            ),
            Some(Ok(()))
        );
        assert_eq!(
            h.hub.access(Capability::SystemPower).state,
            AccessState::Pending
        );
        h.spawner.run();
        let posted: Vec<Value> = h
            .drain()
            .into_iter()
            .filter(|(_, a, _)| *a == "_access")
            .map(|(_, _, v)| v)
            .collect();
        assert_eq!(
            posted,
            [json!({"capability": "system_power", "result": "denied"})]
        );
        on_result(&h.hub, &posted[0], &mut m);
        let e = entry(&h.hub, Capability::SystemPower, &m);
        assert_eq!(
            e,
            json!({"state": "needs_permission", "reason": null, "message": "Access was not granted."})
        );

        h.fake
            .apply_op(&json!({"op": "helper", "grant_result": "ok"}))
            .unwrap();
        handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "grant_access",
            &args,
            &mut m,
        );
        h.spawner.run();
        let posted: Vec<Value> = h
            .drain()
            .into_iter()
            .filter(|(_, a, _)| *a == "_access")
            .map(|(_, _, v)| v)
            .collect();
        on_result(&h.hub, &posted[0], &mut m);
        h.spawner.run();
        assert_eq!(
            entry(&h.hub, Capability::SystemPower, &m),
            json!({"state": "granted", "reason": null})
        );

        handle(
            &h.hub,
            "monitor_power",
            Capability::SystemPower,
            "revoke_access",
            &args,
            &mut m,
        );
        h.spawner.run();
        assert_eq!(
            h.hub.access(Capability::SystemPower).state,
            AccessState::NeedsPermission
        );
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd features::monitor_access` → 2 test PASS.

- [ ] **Step 5: `monitor_disk.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Disk monitor (spec §3.6, §7.5): volumes, activity, SMART, eject, the
//! Low disk space alert and disk-health access.

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::access::Capability;
use ubikit_core::monitor::alerts::{low_disk, AlertKind};
use ubikit_core::monitor::disk::{is_excluded, SmartView};
use ubikit_core::monitor::format;
use ubikit_core::monitor::prefs::{clean_excluded, AlertPrefs};
use ubikit_core::monitor::{int, num1, Family, Kind, Need};
use ubikit_core::settings::{get_str_list, DISK_EJECT_EXCLUDED};

use super::args::{invalid, str_arg};
use super::monitor_access::{self as access, Messages};
use super::monitor_common::{self as common, View};
use crate::i18n::fill;
use crate::metrics::hub::MetricsHub;

pub const ID: &str = "monitor_disk";
const F: Family = Family::Disk;
const CAP: Capability = Capability::DiskHealth;

#[derive(Clone, Debug, Default, PartialEq)]
struct EjectOutcome {
    id: String,
    ok: bool,
    message: Option<String>,
}

pub struct MonitorDisk {
    hub: Rc<MetricsHub>,
    view: View,
    alerts: AlertPrefs,
    excluded: Vec<String>,
    busy: bool,
    last: Option<EjectOutcome>,
    messages: Messages,
}

fn smart_json(s: &SmartView) -> Value {
    json!({
        "status": s.status, "temperature": num1(s.temperature), "power_on_hours": s.power_on_hours,
        "power_cycles": s.power_cycles, "health": s.health, "total_read": s.total_read,
        "total_written": s.total_written,
    })
}

impl MonitorDisk {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorDisk {
            hub,
            view: View::default(),
            alerts: AlertPrefs::default(),
            excluded: Vec::new(),
            busy: false,
            last: None,
            messages: Messages::new(),
        }
    }

    fn compute(&self) -> Map<String, Value> {
        let hub = &self.hub;
        let (activity, smart) = (
            hub.has_need(F, Need::Activity),
            hub.has_need(F, Need::Smart),
        );
        let r = hub.readings();
        let volumes: Vec<Value> = r
            .disk
            .volumes
            .iter()
            .map(|v| {
                let mut o = json!({
                    "id": v.id, "name": v.name, "mount": v.mount, "fs": v.fs, "internal": v.internal,
                    "ejectable": v.ejectable, "excluded": is_excluded(v, &self.excluded),
                    "total": v.total, "used": v.used, "available": v.available,
                });
                if activity {
                    let io = r.disk.volume_io(v);
                    o["read"] = int(io.read);
                    o["write"] = int(io.write);
                    o["session_read"] = json!(io.session_read);
                    o["session_written"] = json!(io.session_written);
                }
                if smart {
                    o["smart"] = r.disk.volume_smart(v).map_or(Value::Null, smart_json);
                }
                o
            })
            .collect();
        let mut m = Map::new();
        m.insert("read".into(), int(r.disk.read));
        m.insert("write".into(), int(r.disk.write));
        m.insert("volumes".into(), Value::Array(volumes));
        let last = self.last.as_ref().map(|l| {
            json!({"id": l.id, "outcome": if l.ok { "ejected" } else { "failed" }, "message": l.message})
        });
        m.insert("eject".into(), json!({"busy": self.busy, "last": last}));
        drop(r);
        m.insert(
            "access".into(),
            json!({ "disk_health": access::entry(hub, CAP, &self.messages) }),
        );
        m.insert("helper".into(), json!(hub.helper_state().as_str()));
        common::history_fields(hub, F, &mut m);
        m
    }

    fn refresh(&mut self, force: bool) {
        let fresh = self.compute();
        if force {
            self.view.force(|| fresh);
        } else {
            let hub = self.hub.clone();
            self.view.refresh(&hub, F, || fresh);
        }
    }

    fn read_prefs(&mut self, ctx: &FeatureCtx<'_>) {
        self.alerts = AlertPrefs::read(ctx.settings);
        let stored =
            get_str_list(ctx.settings, &schema_id(ID), DISK_EJECT_EXCLUDED).unwrap_or_default();
        self.excluded = clean_excluded(&stored);
    }

    fn check_alert(&self, fresh: &[Kind]) {
        let Some(limit) = self.alerts.disk_free else {
            return;
        };
        if !fresh.contains(&Kind::DiskUsage) {
            return;
        }
        let volumes: Vec<(String, u64, u64)> = self
            .hub
            .readings()
            .disk
            .volumes
            .iter()
            .map(|v| (v.name.clone(), v.total, v.available))
            .collect();
        if let Some(name) = low_disk(&volumes, limit) {
            let percent = format::percent(f64::from(limit) / 100.0, &common::locale());
            common::send_alert(
                &self.hub,
                AlertKind::Disk,
                gettext("Low disk space"),
                fill(&gettext("{} has less than {} free."), &[name, &percent]),
            );
        }
    }

    /// Ejects the given volumes one after another, reporting each.
    fn eject(&mut self, ids: Vec<String>) {
        self.busy = true;
        let (disks, hub) = (self.hub.sources().disks.clone(), self.hub.clone());
        self.hub.spawn(async move {
            let count = ids.len();
            for (i, id) in ids.into_iter().enumerate() {
                let result = disks.eject(&id).await;
                let message = result.as_ref().err().map(|e| e.to_string());
                hub.post(ID, "_eject", json!({"id": id, "ok": result.is_ok(), "message": message, "done": i + 1 == count}));
            }
        });
    }
}

#[async_trait(?Send)]
impl Feature for MonitorDisk {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.read_prefs(ctx);
        common::start(&self.hub, F, ctx);
        self.refresh(true);
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
        self.busy = false;
        self.last = None;
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let hub = self.hub.clone();
        match action {
            "_metrics" => {
                let (fresh, plan) = common::metrics_args(&args);
                self.check_alert(&fresh);
                self.refresh(plan);
                return Ok(Value::Null);
            }
            "_eject" => {
                self.last = Some(EjectOutcome {
                    id: args["id"].as_str().unwrap_or_default().to_string(),
                    ok: args["ok"].as_bool().unwrap_or(false),
                    message: args["message"].as_str().map(str::to_string),
                });
                if args["done"].as_bool().unwrap_or(true) {
                    self.busy = false;
                }
                hub.read_now(Kind::DiskUsage);
                self.refresh(true);
                return Ok(Value::Null);
            }
            "_access" => {
                access::on_result(&hub, &args, &mut self.messages);
                self.refresh(true);
                return Ok(Value::Null);
            }
            "eject" => {
                let id = str_arg(&args, "id")?.to_string();
                let ejectable = hub
                    .readings()
                    .disk
                    .volumes
                    .iter()
                    .any(|v| v.id == id && v.ejectable);
                if !ejectable {
                    return Err(invalid("id"));
                }
                if !self.busy {
                    self.eject(vec![id]);
                }
            }
            "eject_all" => {
                let ids: Vec<String> = hub
                    .readings()
                    .disk
                    .volumes
                    .iter()
                    .filter(|v| v.ejectable && !is_excluded(v, &self.excluded))
                    .map(|v| v.id.clone())
                    .collect();
                if !ids.is_empty() && !self.busy {
                    self.eject(ids);
                }
            }
            _ => {
                if let Some(result) =
                    access::handle(&hub, ID, CAP, action, &args, &mut self.messages)
                {
                    result?;
                } else {
                    match common::common_action(&hub, F, action, &args) {
                        Some(result) => {
                            if let Some(special) = result? {
                                return Ok(special);
                            }
                        }
                        None => return Err(InvokeError::UnknownAction(action.into())),
                    }
                }
            }
        }
        self.refresh(true);
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.read_prefs(ctx);
        common::settings_changed(&self.hub, F, ctx);
        self.refresh(true);
    }

    fn state(&self) -> Map<String, Value> {
        self.view.state(&self.hub, F)
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;
    use futures_executor::block_on;
    use ubikit_core::settings::{SettingValue, ALERT_FREE_PERCENT, ALERT_LOW_SPACE};

    const MOUNTS: &str = "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n90 33 8:33 / /media/u/STICK rw - vfat /dev/sdc1 rw\n";

    fn harness() -> MonitorHarness {
        MonitorHarness::new(json!({
            "mountinfo": MOUNTS,
            "statvfs": {
                "/": {"blocks": 60984407, "bfree": 21923288, "bavail": 1000000, "frsize": 4096},
                "/media/u/STICK": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096}
            },
            "block_devices": [
                {"name": "sdb", "dev": "8:16"}, {"name": "sdb2", "dev": "8:18", "parent": "sdb"},
                {"name": "sdc", "dev": "8:32", "removable": true, "usb": true},
                {"name": "sdc1", "dev": "8:33", "parent": "sdc", "label": "STICK", "uuid": "AB-12"}
            ],
            "diskstats": "8 16 sdb 0 0 0 0 0 0 0 0 0 0 0\n8 32 sdc 0 0 0 0 0 0 0 0 0 0 0\n",
            "udisks": {"available": true, "smart": {"sdb": {"status": "verified", "temperature": 40.0, "power_on_hours": 2785}}}
        }))
    }

    fn deliver(h: &MonitorHarness, f: &mut MonitorDisk) {
        h.spawner.run();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    #[test]
    fn volumes_activity_and_smart() {
        let h = harness();
        let mut f = MonitorDisk::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage", "activity", "smart"]}),
        ))
        .unwrap();
        deliver(&h, &mut f);
        let s = f.state();
        let v = s["volumes"].as_array().unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(
            (
                v[0]["name"].clone(),
                v[0]["fs"].clone(),
                v[0]["internal"].clone()
            ),
            (json!("System"), json!("EXT4"), json!(true))
        );
        assert_eq!(v[0]["smart"]["status"], "verified");
        assert_eq!(v[0]["smart"]["power_on_hours"], 2785);
        assert_eq!(v[1]["ejectable"], true);
        assert_eq!(v[1]["smart"], Value::Null);
        assert_eq!(v[0]["read"], Value::Null); // first diskstats sample is a baseline
        assert_eq!(
            s["access"]["disk_health"],
            json!({"state": "unavailable", "reason": "missing_tool"})
        );
        assert_eq!(s["helper"], "missing");
    }

    #[test]
    fn eject_checks_the_volume_and_reports() {
        let h = harness();
        h.patch(json!({"udisks": {"eject_fail": {}}}));
        let mut f = MonitorDisk::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage"]}),
        ))
        .unwrap();
        assert!(matches!(
            block_on(f.invoke(&h.ctx(), "eject", json!({"id": "/dev/sdb2"}))),
            Err(InvokeError::InvalidArgs(_))
        ));
        let s = block_on(f.invoke(&h.ctx(), "eject", json!({"id": "/dev/sdc1"}))).unwrap();
        assert_eq!(s["eject"]["busy"], true);
        deliver(&h, &mut f);
        let s = f.state();
        assert_eq!(
            s["eject"],
            json!({"busy": false, "last": {"id": "/dev/sdc1", "outcome": "ejected", "message": null}})
        );
        assert_eq!(s["volumes"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn eject_all_skips_excluded_drives() {
        let mut h = harness();
        h.set(
            ID,
            DISK_EJECT_EXCLUDED,
            SettingValue::StrList(vec!["  stick ".into()]),
        );
        let mut f = MonitorDisk::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["usage"]}),
        ))
        .unwrap();
        assert_eq!(f.state()["volumes"][1]["excluded"], true);
        let s = block_on(f.invoke(&h.ctx(), "eject_all", json!({}))).unwrap();
        assert_eq!(s["eject"]["busy"], false);
        assert!(h.calls("eject").is_empty());
    }

    #[test]
    fn low_disk_space_names_the_first_large_volume() {
        let mut h = harness();
        h.set(ID, ALERT_LOW_SPACE, SettingValue::Bool(true));
        h.set(ID, ALERT_FREE_PERCENT, SettingValue::U32(10));
        let mut f = MonitorDisk::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        deliver(&h, &mut f);
        h.spawner.run();
        let notes = h.calls("notify");
        assert_eq!(
            notes,
            [json!({"title": "Low disk space", "body": "System has less than 10% free."})]
        );
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd features::monitor_disk` → 4 test PASS.

- [ ] **Step 6: `monitor_power.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Power monitor (spec §3.7, §7.6): battery, adapter, system power,
//! peripheral batteries, energy apps, the two battery alerts and
//! system-power access.

use std::rc::Rc;

use async_trait::async_trait;
use gettextrs::gettext;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};
use ubikit_core::monitor::access::{Access, Capability, Reason};
use ubikit_core::monitor::alerts::{low_battery, AlertKind, SustainedGate};
use ubikit_core::monitor::format;
use ubikit_core::monitor::power::{BatteryState, BatteryView};
use ubikit_core::monitor::prefs::AlertPrefs;
use ubikit_core::monitor::{num1, num3, Family, Kind, Need};

use super::monitor_access::{self as access, Messages};
use super::monitor_common::{self as common, View};
use crate::i18n::fill;
use crate::metrics::hub::MetricsHub;
use crate::metrics::AppsReading;

pub const ID: &str = "monitor_power";
const F: Family = Family::Power;
const CAP: Capability = Capability::SystemPower;

pub struct MonitorPower {
    hub: Rc<MetricsHub>,
    view: View,
    alerts: AlertPrefs,
    temp_gate: SustainedGate,
    messages: Messages,
}

fn battery_json(b: &BatteryView) -> Value {
    if !b.present {
        return json!({"present": false});
    }
    json!({
        "present": true, "charge": num3(b.charge), "state": b.state.as_str(),
        "external_power": b.external_power, "flow_watts": num1(b.flow_watts),
        "time_to_empty": b.time_to_empty, "calculating": b.calculating, "health": b.health,
        "cycles": b.cycles, "temperature": num1(b.temperature),
    })
}

impl MonitorPower {
    pub fn new(hub: Rc<MetricsHub>) -> Self {
        MonitorPower {
            hub,
            view: View::default(),
            alerts: AlertPrefs::default(),
            temp_gate: SustainedGate::default(),
            messages: Messages::new(),
        }
    }

    fn compute(&self) -> Map<String, Value> {
        let hub = &self.hub;
        let r = hub.readings();
        let p = &r.power;
        let mut m = Map::new();
        m.insert("battery".into(), battery_json(&p.battery));
        m.insert("system_watts".into(), num1(p.system_watts));
        m.insert("system_source".into(), json!(p.system_source));
        m.insert(
            "adapter".into(),
            json!({"connected": p.adapter.connected, "watts": num1(p.adapter.watts), "max_watts": num1(p.adapter.max_watts)}),
        );
        if hub.has_need(F, Need::Peripherals) {
            m.insert(
                "peripherals".into(),
                json!(p.peripherals.clone().unwrap_or_default()),
            );
        }
        if hub.has_need(F, Need::EnergyApps) {
            let apps = p.energy_apps.clone().unwrap_or(AppsReading {
                measuring: true,
                items: Vec::new(),
            });
            m.insert("energy_apps".into(), apps.to_json());
        }
        m.insert(
            "upower".into(),
            json!(if p.upower_error {
                "unavailable"
            } else {
                "connected"
            }),
        );
        drop(r);
        m.insert(
            "access".into(),
            json!({
                "system_power": access::entry(hub, CAP, &self.messages),
                "energy_impact": Access::unavailable(Reason::NotSupported).to_json(),
            }),
        );
        m.insert("helper".into(), json!(hub.helper_state().as_str()));
        common::history_fields(hub, F, &mut m);
        m
    }

    fn refresh(&mut self, force: bool) {
        let fresh = self.compute();
        if force {
            self.view.force(|| fresh);
        } else {
            let hub = self.hub.clone();
            self.view.refresh(&hub, F, || fresh);
        }
    }

    fn check_alerts(&mut self, fresh: &[Kind]) {
        if !fresh.contains(&Kind::Power) {
            return;
        }
        let (battery, temp_at) = {
            let r = self.hub.readings();
            (r.power.battery.clone(), r.power.battery_temperature_at)
        };
        if let Some(limit) = self.alerts.battery_low {
            if low_battery(
                battery.present,
                battery.state == BatteryState::Charging,
                battery.charge,
                limit,
            ) {
                let percent =
                    format::percent(battery.charge.unwrap_or_default(), &common::locale());
                common::send_alert(
                    &self.hub,
                    AlertKind::Battery,
                    gettext("Low battery"),
                    fill(&gettext("Battery is at {}."), &[&percent]),
                );
            }
        }
        match self.alerts.battery_temperature {
            Some(limit) => {
                if self
                    .temp_gate
                    .should_alert(battery.temperature, f64::from(limit), temp_at)
                {
                    let unit = self.hub.prefs().temperature_unit;
                    let text = format::temperature(battery.temperature.unwrap_or_default(), unit);
                    common::send_alert(
                        &self.hub,
                        AlertKind::BatteryTemperature,
                        gettext("Hot battery"),
                        fill(&gettext("Battery reached {}."), &[&text]),
                    );
                }
            }
            None => self.temp_gate.reset(),
        }
    }
}

#[async_trait(?Send)]
impl Feature for MonitorPower {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.alerts = AlertPrefs::read(ctx.settings);
        common::start(&self.hub, F, ctx);
        self.refresh(true);
        Ok(())
    }

    async fn stop(&mut self) {
        self.hub.detach(F);
        self.view.clear();
        self.temp_gate.reset();
    }

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let hub = self.hub.clone();
        match action {
            "_metrics" => {
                let (fresh, plan) = common::metrics_args(&args);
                self.check_alerts(&fresh);
                self.refresh(plan);
                return Ok(Value::Null);
            }
            "_access" => {
                access::on_result(&hub, &args, &mut self.messages);
                self.refresh(true);
                return Ok(Value::Null);
            }
            _ => {
                if let Some(result) =
                    access::handle(&hub, ID, CAP, action, &args, &mut self.messages)
                {
                    result?;
                } else {
                    match common::common_action(&hub, F, action, &args) {
                        Some(result) => {
                            if let Some(special) = result? {
                                return Ok(special);
                            }
                        }
                        None => return Err(InvokeError::UnknownAction(action.into())),
                    }
                }
            }
        }
        self.refresh(true);
        Ok(Value::Object(self.state()))
    }

    async fn settings_changed(&mut self, ctx: &FeatureCtx<'_>) {
        self.alerts = AlertPrefs::read(ctx.settings);
        common::settings_changed(&self.hub, F, ctx);
        self.refresh(true);
    }

    fn state(&self) -> Map<String, Value> {
        self.view.state(&self.hub, F)
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::MonitorHarness;
    use futures_executor::block_on;
    use ubikit_core::settings::{
        SettingValue, ALERT_BATTERY_PERCENT, ALERT_BATTERY_TEMPERATURE, ALERT_LOW_BATTERY,
    };

    fn battery(state: u32, pct: f64, temp: f64) -> Value {
        json!({"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2, "power_supply": true,
               "is_present": true, "state": state, "percentage": pct, "energy_rate": 0.0152,
               "capacity": 2.71, "charge_cycles": -1, "temperature": temp})
    }

    fn ac(online: bool) -> Value {
        json!({"kind": 1, "power_supply": true, "online": online})
    }

    fn deliver(h: &MonitorHarness, f: &mut MonitorPower) {
        h.spawner.run();
        for (feature, action, args) in h.drain() {
            if feature == ID {
                block_on(f.invoke(&h.ctx(), action, args)).unwrap();
            }
        }
    }

    #[test]
    fn this_machine_on_the_charger() {
        let h = MonitorHarness::new(json!({
            "rapl_present": true,
            "upower": {"available": true, "devices": [ac(true), battery(1, 23.0, 0.0),
                {"path": "/org/freedesktop/UPower/devices/keyboard_dev_X", "kind": 6, "battery_level": 1,
                 "percentage": 100.0, "model": "Pebble K380s", "is_present": true},
                {"path": "/org/freedesktop/UPower/devices/mouse_hidpp_battery_0", "kind": 5, "battery_level": 8,
                 "percentage": 55.0, "model": "MX", "is_present": true}]}
        }));
        let mut f = MonitorPower::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["battery", "power", "peripherals"]}),
        ))
        .unwrap();
        deliver(&h, &mut f);
        let s = f.state();
        assert_eq!(
            s["battery"],
            json!({"present": true, "charge": 0.23, "state": "charging", "external_power": true, "flow_watts": null,
                   "time_to_empty": null, "calculating": false, "health": null, "cycles": null, "temperature": null})
        );
        assert_eq!(s["system_watts"], Value::Null);
        assert_eq!(s["adapter"]["connected"], true);
        assert_eq!(
            s["peripherals"],
            json!([{"id": "keyboard_dev_X", "name": "Pebble K380s", "kind": "keyboard", "percent": 100}])
        );
        assert_eq!(s["upower"], "connected");
        assert_eq!(
            s["access"]["system_power"],
            json!({"state": "needs_permission", "reason": null})
        );
        assert_eq!(
            s["access"]["energy_impact"],
            json!({"state": "unavailable", "reason": "not_supported"})
        );
        assert_eq!(s["point"], json!({"battery": 0.23}));
    }

    #[test]
    fn low_and_hot_battery_alerts() {
        let mut h = MonitorHarness::new(
            json!({"upower": {"available": true, "devices": [ac(false), battery(2, 14.0, 45.0)]}}),
        );
        h.set(ID, ALERT_LOW_BATTERY, SettingValue::Bool(true));
        h.set(ID, ALERT_BATTERY_PERCENT, SettingValue::U32(15));
        h.set(ID, ALERT_BATTERY_TEMPERATURE, SettingValue::Bool(true));
        let mut f = MonitorPower::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        for _ in 0..3 {
            deliver(&h, &mut f);
            h.advance(16_000);
            h.hub.tick_now();
        }
        deliver(&h, &mut f);
        let titles: Vec<String> = h
            .calls("notify")
            .iter()
            .map(|n| n["title"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(titles, ["Low battery", "Hot battery"]);
    }

    #[test]
    fn no_upower_means_unavailable() {
        let h = MonitorHarness::new(json!({"upower": {"available": false}}));
        let mut f = MonitorPower::new(h.hub.clone());
        block_on(f.start(&h.ctx())).unwrap();
        block_on(f.invoke(
            &h.ctx(),
            "watch",
            json!({"client": "panel", "needs": ["battery"]}),
        ))
        .unwrap();
        deliver(&h, &mut f);
        assert_eq!(f.state()["upower"], "unavailable");
        assert_eq!(f.state()["battery"], json!({"present": false}));
    }
}
```

Run: `cargo test -p ubikitd --bin ubikitd features::monitor_power` → 3 test PASS.

- [ ] **Step 7: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikitd --all-targets -- -D warnings
cargo test -p ubikitd --bin ubikitd
git add crates/ubikitd/src/metrics/speed.rs crates/ubikitd/src/features/monitor_network.rs \
  crates/ubikitd/src/features/monitor_access.rs crates/ubikitd/src/features/monitor_disk.rs \
  crates/ubikitd/src/features/monitor_power.rs
git commit -m "feat(daemon): add the network, disk and power monitors with the speed test and access

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 12: Yönetici yardımcısı — `ubikit-privileged-helper`, polkit, systemd, paketleme

Spec §9 (tamamı), §15, D30, D32, D34, D35. Yeni crate `crates/ubikit-helper` (ikili `ubikit-privileged-helper`, `#![forbid(unsafe_code)]`, bağımlılık yalnız zbus/serde/serde_json). Kod plan yazılırken depo dışı kopyada derlendi; birim testleri ve özel bus'taki entegrasyon testi (sahte polkit, fikstür `/sys`, sahte `smartctl`) geçti; çizilen birim `systemd-analyze security --offline=true` ile **1,3 OK** aldı. **Paralel grup A**: Görev 1'den sonra her şeyle paralel çalışabilir (yalnız aşağıdaki dosyalara dokunur); Görev 13 bunun bitmesini bekler (Makefile).

**Files:**
- Create: `crates/ubikit-helper/Cargo.toml`, `crates/ubikit-helper/src/{main,config,grants,rapl,smart,polkit,service,install}.rs`, `crates/ubikit-helper/tests/helper_bus.rs`
- Create: `data/helper/io.github.furkan.UbikitHelper1.service.in`, `data/helper/ubikit-helper.service.in`, `data/helper/io.github.furkan.UbikitHelper1.conf`, `data/helper/io.github.furkan.Ubikit.policy`
- Create: `packaging/debian/postinst`, `packaging/debian/postrm`
- Modify: kök `Cargo.toml` (`members` += `"crates/ubikit-helper"` — crate dosyaları yazıldıktan **sonra**, tek düzenlemede), `Cargo.lock` (cargo), `Makefile` (`install-helper`, `uninstall-helper`, yardımcı testi), `packaging/install.sh`, `packaging/uninstall.sh`, `packaging/deb-assets.sh`, `crates/ubikitd/Cargo.toml` (yalnız `[package.metadata.deb]`)

**Interfaces:**
- Consumes: hiçbir Ubikit crate'i (bağımsız ikili). D-Bus sözleşmesi Görev 9'daki `HelperClient` ile aynıdır.
- Produces (system bus): ad `io.github.furkan.UbikitHelper1`, nesne `/io/github/furkan/UbikitHelper`, arayüz `io.github.furkan.UbikitHelper1`:
  `GetStatus() → s` (`{"version":1,"caps":{"system_power":{"supported","granted","reason"},"disk_health":{…}}}`, yalnız çağıranın uid'si), `Grant(s)` (polkit, etkileşimli bayrak iletiden), `Revoke(s)`, `ReadPower() → s` (`{"domains":[{"name":"psys","watts":18.4}],"window_ms":1000}`), `ReadDiskHealth(s) → s` (`{"status","temperature","power_on_hours","power_cycles","health","total_read","total_written"}`), özellik `Version u = 1`; hatalar `io.github.furkan.UbikitHelper1.Error.{NotAuthorized, Unsupported, InvalidArgs, Failed, Cancelled}`.
- Produces (komut satırı): `--self-install [--dry-run] [--grant system_power|disk_health]`, `--self-uninstall [--dry-run]`; `--dry-run` çıktısı (ayarlar uygulaması Görev 18'de bunu gösterir), satır satır: `/usr/local/libexec/ubikit/ubikit-privileged-helper`, `/usr/local/share/dbus-1/system-services/io.github.furkan.UbikitHelper1.service`, `/etc/dbus-1/system.d/io.github.furkan.UbikitHelper1.conf`, `/usr/local/lib/systemd/system/ubikit-helper.service`, `/usr/share/polkit-1/actions/io.github.furkan.Ubikit.policy`, `/var/lib/ubikit-helper/grants.json`. Çıkış kodları: 0 başarı, 1 hata, 2 bilinmeyen argüman/yetenek.
- Polkit eylemleri: `io.github.furkan.Ubikit.grant-power-readings`, `io.github.furkan.Ubikit.grant-disk-health` (`auth_admin_keep`).
- Test ortamı (yalnız debug derleme): `UBIKIT_HELPER_BUS`, `UBIKIT_HELPER_ROOT`, `UBIKIT_HELPER_STATE`, `UBIKIT_HELPER_SMARTCTL`, `UBIKIT_HELPER_IDLE_MS`, `UBIKIT_HELPER_INSTALL_ROOT`.

**Güvenlik notları (gözden geçiren için):** çağıranın uid'si `GetConnectionUnixUser` ile alınır, istemciden gelen hiçbir kimlik kabul edilmez; yetki dosyası root'un 0600 dosyasıdır ve atomik yazılır; `ReadPower` ham `energy_uj` döndürmez, uid başına ≥ 1 s ortalama ve 0,1 W yuvarlama (D32); `ReadDiskHealth` yalnız `^(sd[a-z]+|nvme\d+n\d+|vd[a-z]+|hd[a-z]+)$` ve var olan `/sys/block/<ad>` kabul eder, `smartctl`'ı kabuksuz sabit argümanlarla 10 s sınırla çalıştırır, seri/model döndürmez; `--self-install` yalnız root olarak (`/proc/self` sahibi 0) çalışır, kendi kopyasını `/usr/local`'a yazar ve yetkiyi `PKEXEC_UID`'e verir. smartctl en çok 10 s eşzamanlı çalışır (zbus yürütücüsünü bloklar; tek istemci ve 5 dk önbellek nedeniyle kabul edildi).

- [ ] **Step 1: Crate iskeleti ve veri dosyaları**

`crates/ubikit-helper/Cargo.toml`:

```toml
[package]
name = "ubikit-helper"
description = "Ubikit's optional, read-only administrator helper"
version.workspace = true
edition.workspace = true
license.workspace = true
rust-version.workspace = true

[[bin]]
name = "ubikit-privileged-helper"
path = "src/main.rs"

[dependencies]
serde.workspace = true
serde_json.workspace = true
zbus.workspace = true
```

`data/helper/io.github.furkan.UbikitHelper1.service.in`:

```ini
# SPDX-License-Identifier: GPL-3.0-or-later
[D-BUS Service]
Name=io.github.furkan.UbikitHelper1
Exec=@LIBEXECDIR@/ubikit-privileged-helper
User=root
SystemdService=ubikit-helper.service
```

`data/helper/ubikit-helper.service.in` (sondaki altı satır plan sondasında puanı 2,7 → 1,3 indirdi; `@privileged` ioctl içermez, SG_IO/NVMe geçişi çalışır):

```ini
# SPDX-License-Identifier: GPL-3.0-or-later
# Ubikit's read-only administrator helper. D-Bus activated, exits after 60 s
# idle. `systemd-analyze security` scores it 1.3.
[Unit]
Description=Ubikit privileged helper (read-only measurements)

[Service]
Type=dbus
BusName=io.github.furkan.UbikitHelper1
ExecStart=@LIBEXECDIR@/ubikit-privileged-helper
NoNewPrivileges=yes
CapabilityBoundingSet=CAP_SYS_RAWIO CAP_SYS_ADMIN
ProtectSystem=strict
StateDirectory=ubikit-helper
StateDirectoryMode=0700
ProtectHome=yes
PrivateTmp=yes
PrivateNetwork=yes
IPAddressDeny=any
RestrictAddressFamilies=AF_UNIX
ProtectKernelModules=yes
ProtectKernelTunables=yes
ProtectControlGroups=yes
ProtectClock=yes
ProtectHostname=yes
ProtectKernelLogs=yes
ProtectProc=invisible
LockPersonality=yes
MemoryDenyWriteExecute=yes
RestrictRealtime=yes
RestrictSUIDSGID=yes
RestrictNamespaces=yes
UMask=0077
SystemCallArchitectures=native
SystemCallFilter=@system-service
SystemCallFilter=~@privileged @resources
SystemCallErrorNumber=EPERM
DevicePolicy=closed
DeviceAllow=block-sd r
DeviceAllow=block-blkext r
DeviceAllow=char-nvme r
```

`data/helper/io.github.furkan.UbikitHelper1.conf`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <!-- Only root may own the name. -->
  <policy user="root">
    <allow own="io.github.furkan.UbikitHelper1"/>
  </policy>
  <!-- Anyone may call; every method checks the caller itself. -->
  <policy context="default">
    <allow send_destination="io.github.furkan.UbikitHelper1"
           send_interface="io.github.furkan.UbikitHelper1"/>
    <allow send_destination="io.github.furkan.UbikitHelper1"
           send_interface="org.freedesktop.DBus.Properties"/>
    <allow send_destination="io.github.furkan.UbikitHelper1"
           send_interface="org.freedesktop.DBus.Introspectable"/>
    <allow send_destination="io.github.furkan.UbikitHelper1"
           send_interface="org.freedesktop.DBus.Peer"/>
  </policy>
</busconfig>
```

`data/helper/io.github.furkan.Ubikit.policy` (Türkçe iletiler dosyada, `po/` dışında — spec §11):

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!DOCTYPE policyconfig PUBLIC "-//freedesktop//DTD PolicyKit Policy Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/PolicyKit/1/policyconfig.dtd">
<policyconfig>
  <vendor>Ubikit</vendor>
  <vendor_url>https://github.com/furkan/ubikit</vendor_url>
  <icon_name>io.github.furkan.Ubikit</icon_name>

  <action id="io.github.furkan.Ubikit.grant-power-readings">
    <description>Let Ubikit read system power consumption</description>
    <description xml:lang="tr">Ubikit'in sistem güç tüketimini okumasına izin ver</description>
    <message>Authentication is required to let Ubikit read the system's power consumption</message>
    <message xml:lang="tr">Ubikit'in sistem güç tüketimini okumasına izin vermek için kimlik doğrulaması gerekiyor</message>
    <defaults>
      <allow_any>no</allow_any>
      <allow_inactive>no</allow_inactive>
      <allow_active>auth_admin_keep</allow_active>
    </defaults>
  </action>

  <action id="io.github.furkan.Ubikit.grant-disk-health">
    <description>Let Ubikit read disk health data</description>
    <description xml:lang="tr">Ubikit'in disk sağlık verilerini okumasına izin ver</description>
    <message>Authentication is required to let Ubikit read disk health data</message>
    <message xml:lang="tr">Ubikit'in disk sağlık verilerini okumasına izin vermek için kimlik doğrulaması gerekiyor</message>
    <defaults>
      <allow_any>no</allow_any>
      <allow_inactive>no</allow_inactive>
      <allow_active>auth_admin_keep</allow_active>
    </defaults>
  </action>
</policyconfig>
```

- [ ] **Step 2: `config.rs`, `grants.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Paths and the bus the helper uses. Test overrides come from the
//! environment only in debug builds: a release binary running as root never
//! takes a path from its environment (Plan decision 7).

use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// A bus address instead of the system bus (tests).
    pub bus: Option<String>,
    /// Prefix for /sys reads (tests use a fixture tree).
    pub root: PathBuf,
    /// Where grants.json lives.
    pub state_dir: PathBuf,
    pub smartctl: PathBuf,
    /// Exit after this long without calls (D-Bus activation restarts it).
    pub idle_exit: Duration,
    /// Self-install target prefix (tests); "/" for real installs.
    pub install_root: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            bus: None,
            root: PathBuf::from("/"),
            state_dir: PathBuf::from("/var/lib/ubikit-helper"),
            smartctl: PathBuf::from("/usr/sbin/smartctl"),
            idle_exit: Duration::from_secs(60),
            install_root: PathBuf::from("/"),
        }
    }
}

impl Config {
    pub fn from_env() -> Config {
        let mut c = Config::default();
        if cfg!(debug_assertions) {
            let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
            c.bus = var("UBIKIT_HELPER_BUS");
            if let Some(v) = var("UBIKIT_HELPER_ROOT") {
                c.root = v.into();
            }
            if let Some(v) = var("UBIKIT_HELPER_STATE") {
                c.state_dir = v.into();
            }
            if let Some(v) = var("UBIKIT_HELPER_SMARTCTL") {
                c.smartctl = v.into();
            }
            if let Some(ms) = var("UBIKIT_HELPER_IDLE_MS").and_then(|v| v.parse().ok()) {
                c.idle_exit = Duration::from_millis(ms);
            }
            if let Some(v) = var("UBIKIT_HELPER_INSTALL_ROOT") {
                c.install_root = v.into();
            }
        }
        c
    }

    /// `root` joined with an absolute system path.
    pub fn sys(&self, path: &str) -> PathBuf {
        self.root.join(path.trim_start_matches('/'))
    }
}
```

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Persistent per-uid grants (§9.2): `{"version":1,"grants":{"1000":["system_power"]}}`
//! in a root-owned 0600 file, written atomically.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "grants.json";

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct GrantsFile {
    version: u32,
    grants: BTreeMap<String, Vec<String>>,
}

pub struct Grants {
    dir: PathBuf,
}

impl Grants {
    pub fn new(dir: impl Into<PathBuf>) -> Grants {
        Grants { dir: dir.into() }
    }

    fn load(&self) -> GrantsFile {
        fs::read_to_string(self.dir.join(FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(GrantsFile {
                version: 1,
                grants: BTreeMap::new(),
            })
    }

    pub fn has(&self, uid: u32, cap: &str) -> bool {
        self.load()
            .grants
            .get(&uid.to_string())
            .is_some_and(|c| c.iter().any(|x| x == cap))
    }

    /// Adds or removes one capability of one uid.
    pub fn set(&self, uid: u32, cap: &str, on: bool) -> std::io::Result<()> {
        let mut f = self.load();
        f.version = 1;
        let caps = f.grants.entry(uid.to_string()).or_default();
        caps.retain(|c| c != cap);
        if on {
            caps.push(cap.to_string());
            caps.sort();
        }
        f.grants.retain(|_, c| !c.is_empty());
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!(".{FILE}.tmp"));
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(
            serde_json::to_string(&f)
                .expect("grants serialize")
                .as_bytes(),
        )?;
        file.sync_all()?;
        fs::rename(&tmp, self.dir.join(FILE))
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn grants_are_per_uid_atomic_and_private() {
        let dir = std::env::temp_dir().join(format!("ubikit-grants-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let g = Grants::new(&dir);
        assert!(!g.has(1000, "system_power"));
        g.set(1000, "system_power", true).unwrap();
        g.set(1001, "disk_health", true).unwrap();
        assert!(g.has(1000, "system_power"));
        assert!(!g.has(1001, "system_power"));
        let text = fs::read_to_string(dir.join(FILE)).unwrap();
        assert_eq!(
            text,
            r#"{"version":1,"grants":{"1000":["system_power"],"1001":["disk_health"]}}"#
        );
        assert_eq!(
            fs::metadata(dir.join(FILE)).unwrap().permissions().mode() & 0o777,
            0o600
        );
        g.set(1000, "system_power", false).unwrap();
        assert!(!g.has(1000, "system_power"));
        assert!(!fs::read_to_string(dir.join(FILE)).unwrap().contains("1000"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
```

- [ ] **Step 3: `rapl.rs` (PLATYPUS azaltımı)**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! RAPL power without the side channel (§9.3, D32): raw `energy_uj` never
//! leaves this process. Each caller gets the average over at least one
//! second, rounded to 0.1 W; earlier calls get the cached result.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

pub const MIN_WINDOW: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq)]
pub struct Domain {
    /// `psys` or `package-N`.
    pub name: String,
    pub energy: PathBuf,
    pub max_range: u64,
}

/// Top-level `intel-rapl:N` zones named `psys` or `package-*`; subzones
/// (`intel-rapl:0:0`) and the `intel-rapl-mmio` copies are skipped.
pub fn discover(powercap: &Path) -> Vec<Domain> {
    let Ok(dir) = fs::read_dir(powercap) else {
        return Vec::new();
    };
    let mut out: Vec<Domain> = dir
        .filter_map(Result::ok)
        .filter_map(|e| {
            let zone = e.file_name().to_string_lossy().into_owned();
            let index = zone.strip_prefix("intel-rapl:")?;
            if index.contains(':') {
                return None;
            }
            let path = e.path();
            let name = fs::read_to_string(path.join("name"))
                .ok()?
                .trim()
                .to_string();
            if name != "psys" && !name.starts_with("package-") {
                return None;
            }
            let max_range = fs::read_to_string(path.join("max_energy_range_uj"))
                .ok()?
                .trim()
                .parse()
                .ok()?;
            Some(Domain {
                name,
                energy: path.join("energy_uj"),
                max_range,
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[derive(Clone, Debug)]
struct Sample {
    at: Duration,
    energy: BTreeMap<String, u64>,
    result: Vec<(String, Option<f64>)>,
}

/// One baseline per caller uid.
#[derive(Debug, Default)]
pub struct PowerMeter {
    last: BTreeMap<u32, Sample>,
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

impl PowerMeter {
    /// `now` is monotonic; `read` returns a domain's energy counter (µJ).
    pub fn read(
        &mut self,
        uid: u32,
        domains: &[Domain],
        now: Duration,
        read: &dyn Fn(&Path) -> Option<u64>,
    ) -> Vec<(String, Option<f64>)> {
        if let Some(last) = self.last.get(&uid) {
            if now.saturating_sub(last.at) < MIN_WINDOW {
                return last.result.clone();
            }
        }
        let energy: BTreeMap<String, u64> = domains
            .iter()
            .filter_map(|d| Some((d.name.clone(), read(&d.energy)?)))
            .collect();
        let prev = self.last.get(&uid);
        let result = domains
            .iter()
            .map(|d| {
                let watts = (|| {
                    let p = prev?;
                    let (before, after) = (*p.energy.get(&d.name)?, *energy.get(&d.name)?);
                    let delta = if after >= before {
                        after - before
                    } else {
                        after + d.max_range.saturating_sub(before)
                    };
                    let secs = now.saturating_sub(p.at).as_secs_f64();
                    (secs > 0.0).then(|| round1(delta as f64 / 1e6 / secs))
                })();
                (d.name.clone(), watts)
            })
            .collect::<Vec<_>>();
        self.last.insert(
            uid,
            Sample {
                at: now,
                energy,
                result: result.clone(),
            },
        );
        result
    }
}

/// `ReadPower()` reply.
pub fn reply(result: &[(String, Option<f64>)]) -> Value {
    let domains: Vec<Value> = result
        .iter()
        .map(|(n, w)| json!({"name": n, "watts": w}))
        .collect();
    json!({"domains": domains, "window_ms": MIN_WINDOW.as_millis() as u64})
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn domains() -> Vec<Domain> {
        vec![Domain {
            name: "psys".into(),
            energy: "/x".into(),
            max_range: 1_000_000_000,
        }]
    }

    #[test]
    fn averages_over_a_second_and_never_returns_raw_counters() {
        let mut m = PowerMeter::default();
        let counter = Cell::new(5_000_000u64);
        let read = |_: &Path| Some(counter.get());
        let s = Duration::from_millis;
        assert_eq!(
            m.read(1000, &domains(), s(0), &read),
            [("psys".to_string(), None)]
        );
        counter.set(5_000_000 + 18_440_000); // 18.44 J
                                             // Too early: the cached (empty) result, no new sample.
        assert_eq!(
            m.read(1000, &domains(), s(500), &read),
            [("psys".to_string(), None)]
        );
        assert_eq!(
            m.read(1000, &domains(), s(1000), &read),
            [("psys".to_string(), Some(18.4))]
        );
        // Another uid has its own baseline.
        assert_eq!(
            m.read(1001, &domains(), s(1000), &read),
            [("psys".to_string(), None)]
        );
        assert_eq!(
            m.read(1000, &domains(), s(1500), &read),
            [("psys".to_string(), Some(18.4))]
        );
        let text = reply(&m.read(1000, &domains(), s(1600), &read)).to_string();
        assert!(!text.contains("23440000") && !text.contains("energy"));
    }

    #[test]
    fn counter_wraps_use_the_range() {
        let mut m = PowerMeter::default();
        let counter = Cell::new(999_000_000u64);
        let read = |_: &Path| Some(counter.get());
        m.read(1, &domains(), Duration::ZERO, &read);
        counter.set(9_000_000); // wrapped: 1 J + 9 J in 2 s
        assert_eq!(
            m.read(1, &domains(), Duration::from_secs(2), &read)[0].1,
            Some(5.0)
        );
    }

    #[test]
    fn discovery_keeps_top_level_package_and_psys() {
        let root = std::env::temp_dir().join(format!("ubikit-rapl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (zone, name) in [
            ("intel-rapl:0", "package-0"),
            ("intel-rapl:0:0", "core"),
            ("intel-rapl:1", "psys"),
            ("intel-rapl-mmio:0", "package-0"),
        ] {
            fs::create_dir_all(root.join(zone)).unwrap();
            fs::write(root.join(zone).join("name"), format!("{name}\n")).unwrap();
            fs::write(
                root.join(zone).join("max_energy_range_uj"),
                "262143328850\n",
            )
            .unwrap();
        }
        let d = discover(&root);
        assert_eq!(
            d.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
            ["package-0", "psys"]
        );
        assert_eq!(d[0].max_range, 262143328850);
        fs::remove_dir_all(&root).unwrap();
    }
}
```

- [ ] **Step 4: `smart.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Disk health through smartctl (§9.3): fixed arguments, no shell, a 10 s
//! limit, a 5-minute cache per disk, and only the summary fields leave the
//! helper (never the serial number or the model).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const CACHE: Duration = Duration::from_secs(300);

/// `sd[a-z]+`, `nvme[0-9]+n[0-9]+`, `vd[a-z]+` or `hd[a-z]+`.
pub fn valid_disk(name: &str) -> bool {
    let letters = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase());
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = name.strip_prefix("nvme") {
        return rest
            .split_once('n')
            .is_some_and(|(c, n)| digits(c) && digits(n));
    }
    ["sd", "vd", "hd"]
        .iter()
        .any(|p| name.strip_prefix(p).is_some_and(letters))
}

/// The SMART summary ubikitd shows (same field names as its `SmartView`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Summary {
    pub status: &'static str,
    pub temperature: Option<f64>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    pub health: Option<u32>,
    pub total_read: Option<u64>,
    pub total_written: Option<u64>,
}

fn u(v: &Value) -> Option<u64> {
    v.as_u64()
}

/// Summarises `smartctl --json=c -i -H -A`; NVMe data units are 512 000 B,
/// ATA totals only when the attribute counts LBAs of a known size.
pub fn summarize(j: &Value) -> Summary {
    let status = match j["smart_status"]["passed"].as_bool() {
        Some(true) => "verified",
        Some(false) => "failing",
        None => "unknown",
    };
    let temperature = j["temperature"]["current"]
        .as_f64()
        .filter(|c| *c > 0.0 && *c < 125.0);
    let mut s = Summary {
        status,
        temperature,
        power_on_hours: u(&j["power_on_time"]["hours"]),
        power_cycles: u(&j["power_cycle_count"]),
        ..Default::default()
    };
    let nvme = &j["nvme_smart_health_information_log"];
    if nvme.is_object() {
        s.health = u(&nvme["percentage_used"]).map(|p| 100u64.saturating_sub(p).min(100) as u32);
        s.total_read = u(&nvme["data_units_read"]).map(|n| n.saturating_mul(512_000));
        s.total_written = u(&nvme["data_units_written"]).map(|n| n.saturating_mul(512_000));
        s.power_cycles = s.power_cycles.or_else(|| u(&nvme["power_cycles"]));
        s.power_on_hours = s.power_on_hours.or_else(|| u(&nvme["power_on_hours"]));
    } else if let Some(table) = j["ata_smart_attributes"]["table"].as_array() {
        let block = u(&j["logical_block_size"]).unwrap_or(0);
        let raw = |name: &str| {
            table
                .iter()
                .find(|a| a["name"] == name)
                .and_then(|a| u(&a["raw"]["value"]))
        };
        if block > 0 {
            s.total_read = raw("Total_LBAs_Read").map(|n| n.saturating_mul(block));
            s.total_written = raw("Total_LBAs_Written").map(|n| n.saturating_mul(block));
        }
    }
    s
}

/// Runs smartctl with fixed arguments and a time limit.
pub fn run(smartctl: &Path, disk: &str) -> Result<Value, String> {
    let mut child = Command::new(smartctl)
        .args(["--json=c", "-i", "-H", "-A"])
        .arg(format!("/dev/{disk}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(_) => break,
            None if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("smartctl timed out".into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let mut out = String::new();
    child
        .stdout
        .take()
        .ok_or("no output")?
        .read_to_string(&mut out)
        .map_err(|e| e.to_string())?;
    // smartctl sets status bits for warnings; valid JSON is what matters.
    serde_json::from_str(&out).map_err(|e| e.to_string())
}

#[derive(Debug, Default)]
pub struct SmartCache {
    entries: BTreeMap<String, (Instant, Summary)>,
}

impl SmartCache {
    pub fn get(&mut self, smartctl: &Path, disk: &str) -> Result<Summary, String> {
        if let Some((at, s)) = self.entries.get(disk) {
            if at.elapsed() < CACHE {
                return Ok(s.clone());
            }
        }
        let s = summarize(&run(smartctl, disk)?);
        self.entries
            .insert(disk.to_string(), (Instant::now(), s.clone()));
        Ok(s)
    }
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_plain_disk_names_pass() {
        for ok in ["sda", "sdab", "nvme0n1", "nvme12n3", "vda", "hdc"] {
            assert!(valid_disk(ok), "{ok}");
        }
        for bad in [
            "../sda",
            "sda1",
            "sd",
            "nvme0",
            "nvme0n1p2",
            "SDA",
            "loop0",
            "sda/../x",
            "",
        ] {
            assert!(!valid_disk(bad), "{bad}");
        }
    }

    #[test]
    fn nvme_summary_and_no_identity() {
        let j = json!({
            "model_name": "SECRET MODEL", "serial_number": "SERIAL123",
            "smart_status": {"passed": true}, "temperature": {"current": 41},
            "power_on_time": {"hours": 2785}, "power_cycle_count": 912,
            "nvme_smart_health_information_log": {"percentage_used": 7, "data_units_read": 3, "data_units_written": 2}
        });
        let s = summarize(&j);
        assert_eq!(
            s,
            Summary {
                status: "verified",
                temperature: Some(41.0),
                power_on_hours: Some(2785),
                power_cycles: Some(912),
                health: Some(93),
                total_read: Some(1_536_000),
                total_written: Some(1_024_000)
            }
        );
        let text = serde_json::to_string(&s).unwrap();
        assert!(!text.contains("SERIAL") && !text.contains("SECRET"));
    }

    #[test]
    fn ata_totals_need_a_block_size() {
        let j = json!({
            "smart_status": {"passed": false}, "logical_block_size": 512,
            "ata_smart_attributes": {"table": [{"name": "Total_LBAs_Written", "raw": {"value": 10}}]}
        });
        let s = summarize(&j);
        assert_eq!(
            (s.status, s.total_written, s.total_read, s.health),
            ("failing", Some(5120), None, None)
        );
        let no_size = json!({"ata_smart_attributes": {"table": [{"name": "Total_LBAs_Written", "raw": {"value": 10}}]}});
        assert_eq!(summarize(&no_size).total_written, None);
    }
}
```

- [ ] **Step 5: `polkit.rs`, `service.rs`, `install.rs`, `main.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Asks polkit whether the caller may grant a capability (§9.2). The
//! subject is the caller's bus name; GNOME shows its standard dialog.

use std::collections::HashMap;

use zbus::zvariant::Value;

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
pub trait Authority {
    fn check_authorization(
        &self,
        subject: &(&str, HashMap<&str, Value<'_>>),
        action_id: &str,
        details: HashMap<&str, &str>,
        flags: u32,
        cancellation_id: &str,
    ) -> zbus::Result<(bool, bool, HashMap<String, String>)>;
}

pub const ALLOW_USER_INTERACTION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Denied,
    Cancelled,
}

pub fn action_for(capability: &str) -> Option<&'static str> {
    match capability {
        "system_power" => Some("io.github.furkan.Ubikit.grant-power-readings"),
        "disk_health" => Some("io.github.furkan.Ubikit.grant-disk-health"),
        _ => None,
    }
}

pub async fn check(
    conn: &zbus::Connection,
    sender: &str,
    action: &str,
    interactive: bool,
) -> zbus::Result<Decision> {
    let authority = AuthorityProxy::new(conn).await?;
    let subject = (
        "system-bus-name",
        HashMap::from([("name", Value::from(sender))]),
    );
    let flags = if interactive {
        ALLOW_USER_INTERACTION
    } else {
        0
    };
    let (authorized, _challenge, details) = authority
        .check_authorization(&subject, action, HashMap::new(), flags, "")
        .await?;
    Ok(if authorized {
        Decision::Allowed
    } else if details.get("polkit.dismissed").map(String::as_str) == Some("true") {
        Decision::Cancelled
    } else {
        Decision::Denied
    })
}
```

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! `io.github.furkan.UbikitHelper1` (§9.2). Every method acts for the
//! calling uid only; reads need that uid's grant; Grant asks polkit.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use zbus::message::Header;
use zbus::names::BusName;

use crate::config::Config;
use crate::grants::Grants;
use crate::polkit::{self, Decision};
use crate::rapl::{self, PowerMeter};
use crate::smart::{self, SmartCache};

pub const BUS_NAME: &str = "io.github.furkan.UbikitHelper1";
pub const OBJECT_PATH: &str = "/io/github/furkan/UbikitHelper";
pub const VERSION: u32 = 1;
pub const CAPABILITIES: [&str; 2] = ["system_power", "disk_health"];

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "io.github.furkan.UbikitHelper1.Error")]
pub enum HelperError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NotAuthorized(String),
    Unsupported(String),
    InvalidArgs(String),
    Failed(String),
    Cancelled(String),
}

impl From<zbus::fdo::Error> for HelperError {
    fn from(e: zbus::fdo::Error) -> Self {
        HelperError::ZBus(e.into())
    }
}

/// Calls in flight and the time of the last one, for the idle exit.
#[derive(Debug)]
pub struct Activity {
    pub busy: AtomicUsize,
    pub last: Mutex<Instant>,
}

impl Default for Activity {
    fn default() -> Self {
        Activity {
            busy: AtomicUsize::new(0),
            last: Mutex::new(Instant::now()),
        }
    }
}

struct Busy<'a>(&'a Activity);

impl<'a> Busy<'a> {
    fn new(a: &'a Activity) -> Self {
        a.busy.fetch_add(1, Ordering::SeqCst);
        Busy(a)
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        *self.0.last.lock().expect("activity lock") = Instant::now();
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct Helper {
    cfg: Config,
    grants: Grants,
    power: Mutex<PowerMeter>,
    smart: Mutex<SmartCache>,
    started: Instant,
    pub activity: Arc<Activity>,
}

impl Helper {
    pub fn new(cfg: Config) -> Helper {
        Helper {
            grants: Grants::new(cfg.state_dir.clone()),
            cfg,
            power: Mutex::new(PowerMeter::default()),
            smart: Mutex::new(SmartCache::default()),
            started: Instant::now(),
            activity: Arc::new(Activity::default()),
        }
    }

    async fn caller(
        hdr: &Header<'_>,
        conn: &zbus::Connection,
    ) -> Result<(String, u32), HelperError> {
        let sender = hdr
            .sender()
            .ok_or_else(|| HelperError::Failed("no sender".into()))?
            .to_owned();
        let dbus = zbus::fdo::DBusProxy::new(conn).await?;
        let uid = dbus
            .get_connection_unix_user(BusName::Unique(sender.clone()))
            .await?;
        Ok((sender.to_string(), uid))
    }

    fn domains(&self) -> Vec<rapl::Domain> {
        rapl::discover(&self.cfg.sys("/sys/class/powercap"))
    }

    /// `None` when supported, else the reason.
    fn unsupported(&self, cap: &str) -> Option<&'static str> {
        match cap {
            "system_power" if self.domains().is_empty() => Some("hardware"),
            "disk_health" if !self.cfg.smartctl.exists() => Some("missing_tool"),
            _ => None,
        }
    }

    fn check_cap(cap: &str) -> Result<(), HelperError> {
        if CAPABILITIES.contains(&cap) {
            Ok(())
        } else {
            Err(HelperError::InvalidArgs(format!(
                "unknown capability {cap}"
            )))
        }
    }

    fn require(&self, uid: u32, cap: &str) -> Result<(), HelperError> {
        if self.grants.has(uid, cap) {
            Ok(())
        } else {
            Err(HelperError::NotAuthorized(format!("{cap} is not granted")))
        }
    }
}

#[zbus::interface(name = "io.github.furkan.UbikitHelper1")]
impl Helper {
    async fn get_status(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<String, HelperError> {
        let _busy = Busy::new(&self.activity);
        let (_, uid) = Self::caller(&hdr, conn).await?;
        let caps: serde_json::Map<String, serde_json::Value> = CAPABILITIES
            .iter()
            .map(|cap| {
                let reason = self.unsupported(cap);
                let v = json!({"supported": reason.is_none(), "granted": self.grants.has(uid, cap), "reason": reason});
                (cap.to_string(), v)
            })
            .collect();
        Ok(json!({"version": VERSION, "caps": caps}).to_string())
    }

    async fn grant(
        &self,
        capability: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<(), HelperError> {
        let _busy = Busy::new(&self.activity);
        Self::check_cap(&capability)?;
        if let Some(reason) = self.unsupported(&capability) {
            return Err(HelperError::Unsupported(reason.into()));
        }
        let (sender, uid) = Self::caller(&hdr, conn).await?;
        let interactive = hdr
            .primary()
            .flags()
            .contains(zbus::message::Flags::AllowInteractiveAuth);
        let action = polkit::action_for(&capability).expect("checked above");
        match polkit::check(conn, &sender, action, interactive).await? {
            Decision::Allowed => self
                .grants
                .set(uid, &capability, true)
                .map_err(|e| HelperError::Failed(e.to_string())),
            Decision::Denied => Err(HelperError::NotAuthorized("authorization denied".into())),
            Decision::Cancelled => Err(HelperError::Cancelled("authorization dismissed".into())),
        }
    }

    /// Removing one's own grant needs no authentication.
    async fn revoke(
        &self,
        capability: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<(), HelperError> {
        let _busy = Busy::new(&self.activity);
        Self::check_cap(&capability)?;
        let (_, uid) = Self::caller(&hdr, conn).await?;
        self.grants
            .set(uid, &capability, false)
            .map_err(|e| HelperError::Failed(e.to_string()))
    }

    async fn read_power(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<String, HelperError> {
        let _busy = Busy::new(&self.activity);
        let (_, uid) = Self::caller(&hdr, conn).await?;
        self.require(uid, "system_power")?;
        let domains = self.domains();
        let now = self.started.elapsed();
        let read =
            |p: &std::path::Path| std::fs::read_to_string(p).ok()?.trim().parse::<u64>().ok();
        let result = self
            .power
            .lock()
            .expect("power lock")
            .read(uid, &domains, now, &read);
        Ok(rapl::reply(&result).to_string())
    }

    async fn read_disk_health(
        &self,
        disk: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<String, HelperError> {
        let _busy = Busy::new(&self.activity);
        if !smart::valid_disk(&disk) || !self.cfg.sys(&format!("/sys/block/{disk}")).exists() {
            return Err(HelperError::InvalidArgs(format!("not a disk: {disk}")));
        }
        let (_, uid) = Self::caller(&hdr, conn).await?;
        self.require(uid, "disk_health")?;
        if !self.cfg.smartctl.exists() {
            return Err(HelperError::Unsupported("missing_tool".into()));
        }
        let summary = self
            .smart
            .lock()
            .expect("smart lock")
            .get(&self.cfg.smartctl, &disk)
            .map_err(HelperError::Failed)?;
        Ok(serde_json::to_string(&summary).expect("summary serializes"))
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        VERSION
    }
}

/// Exits after `idle` without calls (none in flight).
pub fn idle_loop(activity: &Activity, idle: Duration) {
    loop {
        std::thread::sleep(Duration::from_millis(500).min(idle));
        let quiet = activity.last.lock().expect("activity lock").elapsed() >= idle;
        if quiet && activity.busy.load(Ordering::SeqCst) == 0 {
            return;
        }
    }
}
```

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! `--self-install [--dry-run] [--grant CAP]` and `--self-uninstall
//! [--dry-run]` (§9.6, D35). Run through pkexec from the settings app (or
//! sudo from `make install-helper`): copies this binary to /usr/local and
//! writes the embedded D-Bus, systemd and polkit files.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::Config;
use crate::grants::Grants;

pub const LIBEXEC: &str = "/usr/local/libexec/ubikit";
const DBUS_SERVICE: &str =
    include_str!("../../../data/helper/io.github.furkan.UbikitHelper1.service.in");
const DBUS_CONF: &str = include_str!("../../../data/helper/io.github.furkan.UbikitHelper1.conf");
const UNIT: &str = include_str!("../../../data/helper/ubikit-helper.service.in");
const POLICY: &str = include_str!("../../../data/helper/io.github.furkan.Ubikit.policy");

pub enum Content {
    /// This binary.
    SelfBinary,
    Text(String),
}

pub struct InstallFile {
    pub path: &'static str,
    pub content: Content,
    pub mode: u32,
}

/// What a /usr/local install writes (polkit only reads /usr/share).
pub fn plan() -> Vec<InstallFile> {
    let render = |t: &str| Content::Text(t.replace("@LIBEXECDIR@", LIBEXEC));
    vec![
        InstallFile {
            path: "/usr/local/libexec/ubikit/ubikit-privileged-helper",
            content: Content::SelfBinary,
            mode: 0o755,
        },
        InstallFile {
            path: "/usr/local/share/dbus-1/system-services/io.github.furkan.UbikitHelper1.service",
            content: render(DBUS_SERVICE),
            mode: 0o644,
        },
        InstallFile {
            path: "/etc/dbus-1/system.d/io.github.furkan.UbikitHelper1.conf",
            content: render(DBUS_CONF),
            mode: 0o644,
        },
        InstallFile {
            path: "/usr/local/lib/systemd/system/ubikit-helper.service",
            content: render(UNIT),
            mode: 0o644,
        },
        InstallFile {
            path: "/usr/share/polkit-1/actions/io.github.furkan.Ubikit.policy",
            content: render(POLICY),
            mode: 0o644,
        },
    ]
}

pub const GRANTS_PATH: &str = "/var/lib/ubikit-helper/grants.json";

fn target(root: &Path, path: &str) -> PathBuf {
    root.join(path.trim_start_matches('/'))
}

fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    fs::create_dir_all(path.parent().expect("absolute path"))?;
    let tmp = path.with_extension("ubikit-tmp");
    let mut f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode)
        .open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(&tmp, path)
}

fn is_root() -> bool {
    fs::metadata("/proc/self")
        .map(|m| m.uid() == 0)
        .unwrap_or(false)
}

/// systemctl daemon-reload and the bus's ReloadConfig; skipped for test roots.
fn reload(root: &Path) {
    if root != Path::new("/") {
        return;
    }
    let _ = Command::new("systemctl").arg("daemon-reload").status();
    let reloaded = zbus::blocking::Connection::system().and_then(|c| {
        let proxy = zbus::blocking::fdo::DBusProxy::new(&c)?;
        proxy.reload_config().map_err(zbus::Error::from)
    });
    if let Err(e) = reloaded {
        eprintln!("cannot reload the D-Bus configuration: {e}");
    }
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// Returns the process exit code.
pub fn self_install(args: &[String], cfg: &Config) -> u8 {
    if args.iter().any(|a| a == "--dry-run") {
        for f in plan() {
            println!("{}", f.path);
        }
        println!("{GRANTS_PATH}");
        return 0;
    }
    let root = &cfg.install_root;
    if root == Path::new("/") && !is_root() {
        eprintln!("--self-install must run as root (pkexec or sudo)");
        return 1;
    }
    let grant = flag_value(args, "--grant");
    if let Some(cap) = grant {
        if !crate::service::CAPABILITIES.contains(&cap) {
            eprintln!("unknown capability {cap}");
            return 2;
        }
    }
    let me = match std::env::current_exe().and_then(fs::read) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("cannot read this program: {e}");
            return 1;
        }
    };
    for f in plan() {
        let bytes = match &f.content {
            Content::SelfBinary => me.clone(),
            Content::Text(t) => t.clone().into_bytes(),
        };
        if let Err(e) = write_atomic(&target(root, f.path), &bytes, f.mode) {
            eprintln!("cannot write {}: {e}", f.path);
            return 1;
        }
    }
    if let Some(cap) = grant {
        let uid = std::env::var("PKEXEC_UID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok());
        match uid {
            Some(uid) => {
                let dir = target(root, GRANTS_PATH)
                    .parent()
                    .expect("has a parent")
                    .to_path_buf();
                if let Err(e) = Grants::new(dir).set(uid, cap, true) {
                    eprintln!("cannot record the grant: {e}");
                    return 1;
                }
            }
            None => eprintln!("PKEXEC_UID is not set; installed without a grant"),
        }
    }
    reload(root);
    0
}

pub fn self_uninstall(args: &[String], cfg: &Config) -> u8 {
    if args.iter().any(|a| a == "--dry-run") {
        for f in plan() {
            println!("{}", f.path);
        }
        println!("{GRANTS_PATH}");
        return 0;
    }
    let root = &cfg.install_root;
    if root == Path::new("/") && !is_root() {
        eprintln!("--self-uninstall must run as root (pkexec or sudo)");
        return 1;
    }
    if root == Path::new("/") {
        let _ = Command::new("systemctl")
            .args(["stop", "ubikit-helper.service"])
            .status();
    }
    for f in plan() {
        let _ = fs::remove_file(target(root, f.path));
    }
    let _ = fs::remove_dir(target(root, LIBEXEC));
    let _ = fs::remove_dir_all(target(root, "/var/lib/ubikit-helper"));
    reload(root);
    0
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_renders_paths_and_keeps_policy_in_usr_share() {
        let p = plan();
        assert_eq!(p.len(), 5);
        assert!(p
            .iter()
            .any(|f| f.path == "/usr/share/polkit-1/actions/io.github.furkan.Ubikit.policy"));
        for f in &p {
            if let Content::Text(t) = &f.content {
                assert!(!t.contains("@LIBEXECDIR@"), "{}", f.path);
            }
        }
        let Content::Text(unit) = &p[3].content else {
            panic!()
        };
        assert!(unit.contains("ExecStart=/usr/local/libexec/ubikit/ubikit-privileged-helper"));
    }

    #[test]
    fn install_and_uninstall_into_a_test_root() {
        let root = std::env::temp_dir().join(format!("ubikit-install-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let cfg = Config {
            install_root: root.clone(),
            ..Config::default()
        };
        std::env::set_var("PKEXEC_UID", "1000");
        assert_eq!(
            self_install(&["--grant".into(), "system_power".into()], &cfg),
            0
        );
        for f in plan() {
            assert!(target(&root, f.path).exists(), "{}", f.path);
        }
        let grants = fs::read_to_string(target(&root, GRANTS_PATH)).unwrap();
        assert_eq!(
            grants,
            r#"{"version":1,"grants":{"1000":["system_power"]}}"#
        );
        assert_eq!(
            self_install(&["--grant".into(), "everything".into()], &cfg),
            2
        );
        assert_eq!(self_uninstall(&[], &cfg), 0);
        for f in plan() {
            assert!(!target(&root, f.path).exists(), "{}", f.path);
        }
        assert!(!target(&root, GRANTS_PATH).exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
```

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! ubikit-privileged-helper: Ubikit's optional, read-only administrator
//! helper (spec §9). Started by D-Bus activation as root; serves
//! io.github.furkan.UbikitHelper1 and exits after 60 s idle.
#![forbid(unsafe_code)]

mod config;
mod grants;
mod install;
mod polkit;
mod rapl;
mod service;
mod smart;

use std::process::ExitCode;

fn serve(cfg: config::Config) -> Result<(), zbus::Error> {
    let helper = service::Helper::new(cfg.clone());
    let activity = helper.activity.clone();
    let builder = match &cfg.bus {
        Some(address) => zbus::blocking::connection::Builder::address(address.as_str())?,
        None => zbus::blocking::connection::Builder::system()?,
    };
    let _conn = builder
        .name(service::BUS_NAME)?
        .serve_at(service::OBJECT_PATH, helper)?
        .build()?;
    service::idle_loop(&activity, cfg.idle_exit);
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = config::Config::from_env();
    let code = match args.first().map(String::as_str) {
        None => match serve(cfg) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("ubikit-privileged-helper: {e}");
                1
            }
        },
        Some("--self-install") => install::self_install(&args[1..], &cfg),
        Some("--self-uninstall") => install::self_uninstall(&args[1..], &cfg),
        Some(other) => {
            eprintln!("unknown argument {other}; use --self-install or --self-uninstall");
            2
        }
    };
    ExitCode::from(code)
}
```

Kök `Cargo.toml`: `members = ["crates/ubikit-core", "crates/ubikitd", "crates/ubikit-settings", "crates/ubikit-helper"]`.

Run: `cargo test -p ubikit-helper` → 9 birim testi PASS (+ `helper_bus` testleri özel bus yoksa "skipped" yazıp geçer).

- [ ] **Step 6: Özel bus entegrasyon testi**

`crates/ubikit-helper/tests/helper_bus.rs`:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! The helper on a private bus with a fake polkit, a fixture /sys and a fake
//! smartctl. Run with `make test` (dbus-run-session); a plain `cargo test`
//! skips these so it never touches a real bus.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use zbus::zvariant::OwnedValue;

const BUS: &str = "io.github.furkan.UbikitHelper1";
const PATH: &str = "/io/github/furkan/UbikitHelper";
const ERR: &str = "io.github.furkan.UbikitHelper1.Error";

static SERIAL: Mutex<()> = Mutex::new(());

/// What the fake polkit answers: (authorized, details).
#[derive(Clone, Default)]
struct Answer(Arc<Mutex<(bool, HashMap<String, String>)>>);

struct FakeAuthority(Answer);

#[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
impl FakeAuthority {
    fn check_authorization(
        &self,
        _subject: (String, HashMap<String, OwnedValue>),
        _action_id: String,
        _details: HashMap<String, String>,
        _flags: u32,
        _cancellation_id: String,
    ) -> (bool, bool, HashMap<String, String>) {
        let (ok, details) = self.0 .0.lock().unwrap().clone();
        (ok, false, details)
    }
}

struct Helper(Child);

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn bus() -> Option<String> {
    let test = std::env::var("UBIKIT_TEST_BUS")
        .ok()
        .filter(|v| !v.is_empty())?;
    (std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref() == Some(test.as_str()))
        .then_some(test)
}

fn tree(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ubikit-helper-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let rapl = dir.join("root/sys/class/powercap/intel-rapl:1");
    fs::create_dir_all(&rapl).unwrap();
    fs::write(rapl.join("name"), "psys\n").unwrap();
    fs::write(rapl.join("max_energy_range_uj"), "262143328850\n").unwrap();
    fs::write(rapl.join("energy_uj"), "5000000\n").unwrap();
    fs::create_dir_all(dir.join("root/sys/block/sda")).unwrap();
    let smartctl = dir.join("smartctl");
    fs::write(
        &smartctl,
        "#!/bin/sh\necho '{\"serial_number\":\"SERIAL123\",\"model_name\":\"MODEL\",\"smart_status\":{\"passed\":true},\"power_cycle_count\":912,\"nvme_smart_health_information_log\":{\"percentage_used\":7,\"data_units_read\":3,\"data_units_written\":2}}'\n",
    )
    .unwrap();
    fs::set_permissions(&smartctl, fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

fn start(address: &str, dir: &Path) -> (Helper, zbus::blocking::Connection) {
    let child = Command::new(env!("CARGO_BIN_EXE_ubikit-privileged-helper"))
        .env("UBIKIT_HELPER_BUS", address)
        .env("UBIKIT_HELPER_ROOT", dir.join("root"))
        .env("UBIKIT_HELPER_STATE", dir.join("state"))
        .env("UBIKIT_HELPER_SMARTCTL", dir.join("smartctl"))
        .spawn()
        .unwrap();
    let helper = Helper(child);
    let conn = zbus::blocking::connection::Builder::address(address)
        .unwrap()
        .build()
        .unwrap();
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dbus.name_has_owner(BUS.try_into().unwrap()).unwrap() {
        assert!(Instant::now() < deadline, "helper did not appear");
        std::thread::sleep(Duration::from_millis(50));
    }
    (helper, conn)
}

fn call(
    conn: &zbus::blocking::Connection,
    method: &str,
    body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
) -> Result<String, String> {
    let proxy = zbus::blocking::Proxy::new(conn, BUS, PATH, BUS).unwrap();
    proxy
        .call::<_, _, String>(method, body)
        .map_err(|e| match e {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            other => panic!("unexpected {other:?}"),
        })
}

fn call_unit(conn: &zbus::blocking::Connection, method: &str, cap: &str) -> Result<(), String> {
    let proxy = zbus::blocking::Proxy::new(conn, BUS, PATH, BUS).unwrap();
    proxy
        .call::<_, _, ()>(method, &(cap,))
        .map_err(|e| match e {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            other => panic!("unexpected {other:?}"),
        })
}

#[test]
fn grants_reads_and_revokes_for_the_calling_user() {
    let Some(address) = bus() else {
        eprintln!("skipped: run through `make test`");
        return;
    };
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let answer = Answer::default();
    let _polkit = zbus::blocking::connection::Builder::address(address.as_str())
        .unwrap()
        .name("org.freedesktop.PolicyKit1")
        .unwrap()
        .serve_at(
            "/org/freedesktop/PolicyKit1/Authority",
            FakeAuthority(answer.clone()),
        )
        .unwrap()
        .build()
        .unwrap();
    let dir = tree("grants");
    let (_helper, conn) = start(&address, &dir);

    let status: Value = serde_json::from_str(&call(&conn, "GetStatus", &()).unwrap()).unwrap();
    assert_eq!(status["version"], 1);
    assert_eq!(
        status["caps"]["system_power"],
        json!({"supported": true, "granted": false, "reason": null})
    );
    assert_eq!(status["caps"]["disk_health"]["supported"], true);
    assert_eq!(
        call(&conn, "ReadPower", &()),
        Err(format!("{ERR}.NotAuthorized"))
    );

    *answer.0.lock().unwrap() = (false, HashMap::new());
    assert_eq!(
        call_unit(&conn, "Grant", "system_power"),
        Err(format!("{ERR}.NotAuthorized"))
    );
    *answer.0.lock().unwrap() = (
        false,
        HashMap::from([("polkit.dismissed".to_string(), "true".to_string())]),
    );
    assert_eq!(
        call_unit(&conn, "Grant", "system_power"),
        Err(format!("{ERR}.Cancelled"))
    );
    *answer.0.lock().unwrap() = (true, HashMap::new());
    assert_eq!(call_unit(&conn, "Grant", "system_power"), Ok(()));
    assert_eq!(
        call_unit(&conn, "Grant", "everything"),
        Err(format!("{ERR}.InvalidArgs"))
    );

    let grants = fs::read_to_string(dir.join("state/grants.json")).unwrap();
    assert!(grants.contains("system_power"));
    assert_eq!(
        fs::metadata(dir.join("state/grants.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    // First call: a baseline. Within a second: the same answer. Later: watts.
    let first: Value = serde_json::from_str(&call(&conn, "ReadPower", &()).unwrap()).unwrap();
    assert_eq!(first["domains"], json!([{"name": "psys", "watts": null}]));
    fs::write(
        dir.join("root/sys/class/powercap/intel-rapl:1/energy_uj"),
        "23440000\n",
    )
    .unwrap();
    assert_eq!(call(&conn, "ReadPower", &()).unwrap(), first.to_string());
    std::thread::sleep(Duration::from_millis(1100));
    let later: Value = serde_json::from_str(&call(&conn, "ReadPower", &()).unwrap()).unwrap();
    let watts = later["domains"][0]["watts"].as_f64().unwrap();
    assert!(watts > 0.0 && (watts * 10.0).fract() == 0.0, "{watts}");
    assert!(!later.to_string().contains("23440000"));

    assert_eq!(
        call(&conn, "ReadDiskHealth", &("../sda",)),
        Err(format!("{ERR}.InvalidArgs"))
    );
    assert_eq!(
        call(&conn, "ReadDiskHealth", &("sdz",)),
        Err(format!("{ERR}.InvalidArgs"))
    );
    assert_eq!(
        call(&conn, "ReadDiskHealth", &("sda",)),
        Err(format!("{ERR}.NotAuthorized"))
    );
    call_unit(&conn, "Grant", "disk_health").unwrap();
    let smart = call(&conn, "ReadDiskHealth", &("sda",)).unwrap();
    let v: Value = serde_json::from_str(&smart).unwrap();
    assert_eq!(
        (
            v["status"].clone(),
            v["health"].clone(),
            v["power_cycles"].clone()
        ),
        (json!("verified"), json!(93), json!(912))
    );
    assert!(!smart.contains("SERIAL") && !smart.contains("MODEL"));

    call_unit(&conn, "Revoke", "system_power").unwrap();
    assert_eq!(
        call(&conn, "ReadPower", &()),
        Err(format!("{ERR}.NotAuthorized"))
    );
    let proxy = zbus::blocking::Proxy::new(&conn, BUS, PATH, BUS).unwrap();
    assert_eq!(proxy.get_property::<u32>("Version").unwrap(), 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unsupported_capabilities_are_reported_and_refused() {
    let Some(address) = bus() else { return };
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tree("unsupported");
    fs::remove_file(dir.join("smartctl")).unwrap();
    fs::remove_dir_all(dir.join("root/sys/class/powercap")).unwrap();
    let (_helper, conn) = start(&address, &dir);
    let status: Value = serde_json::from_str(&call(&conn, "GetStatus", &()).unwrap()).unwrap();
    assert_eq!(
        status["caps"]["system_power"],
        json!({"supported": false, "granted": false, "reason": "hardware"})
    );
    assert_eq!(status["caps"]["disk_health"]["reason"], "missing_tool");
    assert_eq!(
        call_unit(&conn, "Grant", "disk_health"),
        Err(format!("{ERR}.Unsupported"))
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn dry_run_lists_every_file() {
    let out = Command::new(env!("CARGO_BIN_EXE_ubikit-privileged-helper"))
        .args(["--self-install", "--dry-run"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        [
            "/usr/local/libexec/ubikit/ubikit-privileged-helper",
            "/usr/local/share/dbus-1/system-services/io.github.furkan.UbikitHelper1.service",
            "/etc/dbus-1/system.d/io.github.furkan.UbikitHelper1.conf",
            "/usr/local/lib/systemd/system/ubikit-helper.service",
            "/usr/share/polkit-1/actions/io.github.furkan.Ubikit.policy",
            "/var/lib/ubikit-helper/grants.json",
        ]
    );
}
```

`Makefile` `test` hedefine (mevcut `dbus_api` satırından sonra) ve yeni hedefler (`.PHONY`'ye de ekle):

```make
	dbus-run-session -- sh -c 'UBIKIT_TEST_BUS="$$DBUS_SESSION_BUS_ADDRESS" cargo test -p ubikit-helper --test helper_bus -- --test-threads=1'

# Installs the administrator helper system-wide (/usr/local) without a grant.
install-helper: build
	sudo ./target/release/ubikit-privileged-helper --self-install

uninstall-helper:
	sudo /usr/local/libexec/ubikit/ubikit-privileged-helper --self-uninstall
```

Run: `dbus-run-session -- sh -c 'UBIKIT_TEST_BUS="$DBUS_SESSION_BUS_ADDRESS" cargo test -p ubikit-helper --test helper_bus -- --test-threads=1'` → 3 test PASS.

- [ ] **Step 7: Paketleme**

`packaging/install.sh` — ikili kontrol döngüsü `for bin in ubikitd ubikit-settings ubikit-privileged-helper` olur; `ubikitd`/`ubikit-settings` kopyalandıktan sonra:

```bash
# The administrator helper is copied, not installed: the settings app installs
# it system-wide with pkexec on the first "Grant access" (spec §9.6).
install -Dm755 "$ROOT/target/release/ubikit-privileged-helper" "$PREFIX/libexec/ubikit/ubikit-privileged-helper"
```

`packaging/uninstall.sh` — etkinleştirme dosyaları silinmeden önce:

```bash
HELPER=/usr/local/libexec/ubikit/ubikit-privileged-helper
if [[ -x "$HELPER" ]]; then
    echo "Removing Ubikit's administrator helper from /usr/local (this asks for your password)…"
    pkexec "$HELPER" --self-uninstall \
        || echo "The administrator helper was not removed; run 'make uninstall-helper' later." >&2
fi
rm -rf "$PREFIX/libexec/ubikit"
```
(`--purge` zaten `dconf reset -f /io/github/furkan/Ubikit/` yapar; ortak `monitor` şeması bu yolun altındadır.)

`packaging/deb-assets.sh` sonuna:

```bash
mkdir -p "$OUT/helper"
for f in io.github.furkan.UbikitHelper1.service ubikit-helper.service; do
    sed "s|@LIBEXECDIR@|/usr/libexec/ubikit|g" "$ROOT/data/helper/$f.in" > "$OUT/helper/$f"
done
```

`crates/ubikitd/Cargo.toml` `[package.metadata.deb]`: `depends = "$auto, gnome-shell (>= 46), pipewire-bin, glib-networking"`, ekle `recommends = "upower, udisks2, polkitd | policykit-1"`, `suggests = "smartmontools"`, `maintainer-scripts = "../../packaging/debian/"`, `extended-description` sonuna " and the system monitor." ve `assets` listesine:

```toml
    ["target/release/ubikit-privileged-helper", "usr/libexec/ubikit/", "755"],
    ["../../target/deb/helper/io.github.furkan.UbikitHelper1.service", "usr/share/dbus-1/system-services/", "644"],
    ["../../data/helper/io.github.furkan.UbikitHelper1.conf", "usr/share/dbus-1/system.d/", "644"],
    ["../../target/deb/helper/ubikit-helper.service", "usr/lib/systemd/system/", "644"],
    ["../../data/helper/io.github.furkan.Ubikit.policy", "usr/share/polkit-1/actions/", "644"],
```

`packaging/debian/postinst` (0755):

```sh
#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
set -e
if [ "$1" = configure ]; then
    systemctl daemon-reload >/dev/null 2>&1 || true
    dbus-send --system --type=method_call --dest=org.freedesktop.DBus / \
        org.freedesktop.DBus.ReloadConfig >/dev/null 2>&1 || true
fi
#DEBHELPER#
```

`packaging/debian/postrm` (0755):

```sh
#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
set -e
if [ "$1" = purge ]; then
    rm -rf /var/lib/ubikit-helper
fi
systemctl daemon-reload >/dev/null 2>&1 || true
#DEBHELPER#
```

Run: `make build && bash -n packaging/install.sh packaging/uninstall.sh packaging/deb-assets.sh` → hata yok; `./target/release/ubikit-privileged-helper --self-install --dry-run` → altı satır; `sed 's|@LIBEXECDIR@|/usr/local/libexec/ubikit|' data/helper/ubikit-helper.service.in > /tmp/claude-1000/ubikit-helper.service && systemd-analyze security --offline=true /tmp/claude-1000/ubikit-helper.service | tail -1` → `Overall exposure level … 1.3 OK`.

- [ ] **Step 8: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikit-helper --all-targets -- -D warnings
cargo test -p ubikit-helper
git add Cargo.toml Cargo.lock crates/ubikit-helper data/helper packaging/debian \
  packaging/install.sh packaging/uninstall.sh packaging/deb-assets.sh crates/ubikitd/Cargo.toml Makefile
git commit -m "feat(helper): add the read-only privileged helper with polkit grants and packaging

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 13: Servis bağlama — izleyicilerin kaydı, `Testing` sistem işlemleri, D-Bus entegrasyon testleri

Spec §6.3 (kaynak seçimi), §7.9, §14.3 (10 senaryo), D39. Bu görevin değişiklikleri plan yazılırken depo dışı kopyada uygulandı: `cargo clippy --workspace --all-targets -D warnings` temiz, `ubikitd` birim testleri (170) ve **mevcut 17 + yeni 9 D-Bus testi** özel bus'ta geçti. Görev 9, 10, 11, 12 bitmiş olmalı.

**Files:**
- Modify: `crates/ubikitd/src/features/mod.rs` (izleyici kaydı, kaynak seçimi, `Built`), `crates/ubikitd/src/app.rs` (`Testing` sistem işlemleri), `crates/ubikitd/src/main.rs` (`metrics`'teki `allow` kalkar), `crates/ubikitd/src/features/test_support.rs` (Görev 8'in `allow(dead_code)`'ları kalkar)
- Create: `crates/ubikitd/tests/support/mod.rs` (ortak düzen `dbus_api.rs`'ten taşınır), `crates/ubikitd/tests/dbus_monitor.rs`
- Modify: `crates/ubikitd/tests/dbus_api.rs` (ortak düzeni `support`'tan alır), `Makefile` (`dbus_monitor`)

**Interfaces:**
- Consumes: Görev 7–12'nin hepsi.
- Produces: `features::Built { features, fake, system_fake: Option<Rc<FakeSystem>>, monitor: Rc<MetricsHub> }`; ortam değişkenleri `UBIKIT_SYSTEM_SOURCE=fake` + `UBIKIT_SYSTEM_FAKE_FIXTURE=<FakeSnapshot JSON>` (D39); `Testing.Apply` işlemleri sırayla uygulanır: ses işlemleri ses sahtesine, `sys_set`/`sys_advance`/`speed_script`/`notify_fail`/`helper` sistem sahtesine, `sys_tick` hub'a; sistem işlemi varsa yanıt sistem anlık görüntüsüdür; ilgili sahte yoksa `InvalidArgs`. `Testing.Calls()` ses çağrılarını (`{op,id,value}`) ve ardından sistem çağrılarını (`{op,detail}`) döndürür. Test düzeni: `support::start_opts(state_dir, fake_audio: bool, system: Option<&str>)`.

- [ ] **Step 1: `features/mod.rs` — kayıt ve kaynak seçimi**

Dosyanın son hâli (Görev 8'in `allow(dead_code)` satırları kalkar; ses kısmı aynen):

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Every daemon-side feature this build ships.

pub mod args;
pub mod audio_priority;
pub mod connected_devices;
pub mod gnome;
pub mod keep_awake;
pub mod mic_mute;
pub mod mixer;
pub mod monitor_access;
pub mod monitor_common;
pub mod monitor_cpu;
pub mod monitor_disk;
pub mod monitor_gpu;
pub mod monitor_memory;
pub mod monitor_network;
pub mod monitor_power;
pub mod output_switcher;
pub mod state_file;
#[cfg(test)]
pub mod test_support;
pub mod timer;

use std::rc::Rc;

use ubikit_core::feature::Feature;

use crate::app::Msg;
use crate::audio::fake::FakeBackend;
use crate::audio::hub::AudioHub;
use crate::audio::pulse::PulseBackend;
use crate::audio::AudioBackend;
use crate::metrics::fake::FakeSystem;
use crate::metrics::helper::HelperClient;
use crate::metrics::http::GioTransport;
use crate::metrics::hub::MetricsHub;
use crate::metrics::notify::FdoNotifier;
use crate::metrics::procfs::ProcSource;
use crate::metrics::udisks::UDisksService;
use crate::metrics::upower::UPowerSource;
use crate::metrics::{GlibSpawner, GlibTicker, MonotonicClock, Sources};
use state_file::JsonStateFile;
use timer::{GlibScheduler, GlibTimer};

pub struct Built {
    pub features: Vec<Box<dyn Feature>>,
    /// Set when `UBIKIT_AUDIO_BACKEND=fake`: the D-Bus Testing object drives it.
    pub fake: Option<Rc<FakeBackend>>,
    /// Set when `UBIKIT_SYSTEM_SOURCE=fake` (D39): Testing drives it, no timers.
    pub system_fake: Option<Rc<FakeSystem>>,
    pub monitor: Rc<MetricsHub>,
}

/// Real system sources, or the JSON-driven fake for D-Bus tests (§6.3).
fn system_sources() -> (Sources, Option<Rc<FakeSystem>>) {
    if std::env::var("UBIKIT_SYSTEM_SOURCE").as_deref() == Ok("fake") {
        let fixture = std::env::var("UBIKIT_SYSTEM_FAKE_FIXTURE").unwrap_or_default();
        tracing::warn!("using the fake system sources");
        let fake = FakeSystem::from_json(&fixture);
        return (Sources::fake(&fake), Some(fake));
    }
    let sources = Sources {
        clock: Rc::new(MonotonicClock::new()),
        system: Rc::new(ProcSource::new("/")),
        power: UPowerSource::new(),
        disks: Rc::new(UDisksService::default()),
        helper: Rc::new(HelperClient::default()),
        speed: Rc::new(GioTransport),
        notifier: Rc::new(FdoNotifier::default()),
        ticker: Rc::new(GlibTicker),
        spawner: Rc::new(GlibSpawner),
    };
    (sources, None)
}

fn audio_backend() -> (Rc<dyn AudioBackend>, Option<Rc<FakeBackend>>) {
    if std::env::var("UBIKIT_AUDIO_BACKEND").as_deref() != Ok("fake") {
        return (Rc::new(PulseBackend::new()), None);
    }
    let fixture = std::env::var("UBIKIT_AUDIO_FAKE_FIXTURE").unwrap_or_default();
    let snapshot = if fixture.trim().is_empty() {
        Default::default()
    } else {
        serde_json::from_str(&fixture).unwrap_or_else(|e| {
            tracing::warn!("UBIKIT_AUDIO_FAKE_FIXTURE is not a valid snapshot: {e}");
            Default::default()
        })
    };
    tracing::warn!("using the fake audio backend");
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
    let (sources, system_fake) = system_sources();
    let monitor = MetricsHub::new(sources, tx.clone());
    let mut features = features;
    features.extend([
        Box::new(monitor_cpu::MonitorCpu::new(monitor.clone())) as Box<dyn Feature>,
        Box::new(monitor_gpu::MonitorGpu::new(monitor.clone())),
        Box::new(monitor_memory::MonitorMemory::new(monitor.clone())),
        Box::new(monitor_network::MonitorNetwork::new(monitor.clone())),
        Box::new(monitor_disk::MonitorDisk::new(monitor.clone())),
        Box::new(monitor_power::MonitorPower::new(monitor.clone())),
        Box::new(connected_devices::ConnectedDevices::new(monitor.clone())),
    ]);
    Built {
        features,
        fake,
        system_fake,
        monitor,
    }
}
```

- [ ] **Step 2: `app.rs` ve `main.rs`**

`serve()` içinde:

```rust
    let built = features::all(&conn, &tx);
    let fake = built.fake.clone();
    let system_fake = built.system_fake.clone();
    let monitor = built.monitor.clone();
    if fake.is_some() || system_fake.is_some() {
        // … Testing nesnesi kaydı aynen …
    }
```

ileti döngüsünde:

```rust
            Msg::Testing(call) => {
                handle_testing(fake.as_deref(), system_fake.as_deref(), &monitor, call)
            }
```

ve `handle_testing`'in yeni hâli:

```rust
/// Applies Testing ops in order: audio ops to the fake sound server,
/// `sys_*`/`speed_script`/`notify_fail`/`helper` to the fake system, and
/// `sys_tick` to the hub. The reply is the system snapshot when any system
/// op was present, otherwise the audio snapshot.
fn handle_testing(
    fake: Option<&crate::audio::fake::FakeBackend>,
    system: Option<&crate::metrics::fake::FakeSystem>,
    monitor: &crate::metrics::hub::MetricsHub,
    call: TestingCall,
) {
    use crate::metrics::fake::SYSTEM_OPS;
    match call {
        TestingCall::Apply { ops, reply } => {
            let run = || -> Result<Value, String> {
                let ops: Value = serde_json::from_str(&ops).map_err(|e| e.to_string())?;
                let list = ops.as_array().ok_or("ops must be a JSON array")?;
                let mut touched_system = false;
                for op in list {
                    let name = op["op"].as_str().unwrap_or_default();
                    if name == "sys_tick" || SYSTEM_OPS.contains(&name) {
                        let system = system.ok_or("the fake system sources are not enabled")?;
                        touched_system = true;
                        if name == "sys_tick" {
                            monitor.tick_now();
                        } else {
                            system.apply_op(op)?;
                        }
                    } else {
                        let fake = fake.ok_or("the fake audio backend is not enabled")?;
                        fake.apply_ops(&Value::Array(vec![op.clone()]))?;
                    }
                }
                Ok(match (touched_system, system, fake) {
                    (true, Some(s), _) => s.snapshot_json(),
                    (_, _, Some(a)) => a.snapshot_json(),
                    (_, Some(s), None) => s.snapshot_json(),
                    (_, None, None) => Value::Null,
                })
            };
            let _ = reply.send(run().map(|v| v.to_string()));
        }
        TestingCall::Calls(reply) => {
            let mut calls: Vec<Value> = fake
                .map(|f| {
                    f.take_calls()
                        .into_iter()
                        .map(|c| serde_json::to_value(c).expect("call serializes"))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(s) = system {
                calls.extend(
                    s.take_calls()
                        .into_iter()
                        .map(|c| serde_json::to_value(c).expect("call serializes")),
                );
            }
            let _ = reply.send(Value::Array(calls).to_string());
        }
    }
}
```

`main.rs`: `// Task 13 wires the monitor features up.` ve `#[allow(dead_code)]` satırlarını sil (`mod metrics;` kalır). `features/test_support.rs`: `MonitorHarness` yapısı/impl'i ve `proc_stat` üzerindeki `#[allow(dead_code)]` satırlarını ve açıklama yorumunu sil.

Run: `cargo clippy -p ubikitd --all-targets -- -D warnings` → temiz (kullanılmayan bir öğe kalırsa onu kaldır, `allow` ekleme); `cargo test -p ubikitd --bin ubikitd` → PASS.

- [ ] **Step 3: Ortak D-Bus test düzeni**

`crates/ubikitd/tests/support/mod.rs` oluştur ve `dbus_api.rs`'ten şunları **taşı** (içerik aynı, `pub` eklenerek): `SERIAL`, `ERR`, `Ubikit` proxy trait'i, `Daemon` (+`terminate`, `Drop`), `skip_reason`, `guard!` makrosu (`#[macro_export]` ile), `FIXTURE`, `temp_state`, `start`, `start_in`, `start_with`, `proxy`, `error_name`, `parse`, `catalog`, `feature`, `state`, `Testing` proxy trait'i, `testing`, `apply`, `wait_call`, `invoke`, `install`, `wait_until`. Dosya başı:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared harness of the D-Bus tests: a real ubikitd on a private session
//! bus (`make test` wraps the tests in dbus-run-session).
#![allow(dead_code)]

use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;
```

(`#![allow(dead_code)]` gerekli: her test ikilisi düzenin yalnız bir kısmını kullanır.) `start_with` sistem sahtesini seçebilen `start_opts`'a yönlenir:

```rust
/// `fake_audio = false` leaves the real backend selected; that is safe here
/// only because no sound feature is installed, so Pulse never connects.
pub fn start_with(state_dir: &Path, fake_audio: bool) -> (Daemon, zbus::blocking::Connection) {
    start_opts(state_dir, fake_audio, None)
}

/// `system`: run the monitor on the fake system sources with this fixture
/// (JSON `FakeSnapshot`); `None` keeps the real sources, which is safe only
/// while no monitor feature is installed.
pub fn start_opts(
    state_dir: &Path,
    fake_audio: bool,
    system: Option<&str>,
) -> (Daemon, zbus::blocking::Connection) {
    let schemas = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/schemas");
    assert!(
        schemas.join("gschemas.compiled").exists(),
        "run `make schemas` first"
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_ubikitd"));
    command
        .env("GSETTINGS_SCHEMA_DIR", &schemas)
        .env("GSETTINGS_BACKEND", "memory")
        .env("UBIKIT_NO_WIZARD", "1")
        .env("UBIKIT_LOG", "debug")
        .env("XDG_STATE_HOME", state_dir);
    if fake_audio {
        command
            .env("UBIKIT_AUDIO_BACKEND", "fake")
            .env("UBIKIT_AUDIO_FAKE_FIXTURE", FIXTURE);
    } else {
        command
            .env_remove("UBIKIT_AUDIO_BACKEND")
            .env_remove("UBIKIT_AUDIO_FAKE_FIXTURE");
    }
    match system {
        Some(fixture) => {
            command
                .env("UBIKIT_SYSTEM_SOURCE", "fake")
                .env("UBIKIT_SYSTEM_FAKE_FIXTURE", fixture);
        }
        None => {
            command
                .env_remove("UBIKIT_SYSTEM_SOURCE")
                .env_remove("UBIKIT_SYSTEM_FAKE_FIXTURE");
        }
    }
    let child = command.spawn().expect("spawn ubikitd");
    // Dropping `daemon` kills the child, including on the panics below.
    let mut daemon = Daemon { child };
    let conn = zbus::blocking::Connection::session().expect("session bus");
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dbus
        .name_has_owner("io.github.furkan.Ubikit1".try_into().unwrap())
        .unwrap()
    {
        if let Some(status) = daemon.child.try_wait().expect("poll ubikitd") {
            panic!("ubikitd exited early with {status}");
        }
        assert!(
            Instant::now() < deadline,
            "ubikitd did not appear on the bus"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    (daemon, conn)
}
```

`dbus_api.rs`'in başı (testler ve yalnız orada kullanılan `FakeSessionManager`, `fake_session_manager`, `log_of`, `signal_channel`, `missing_server_signals` dosyada kalır; `only_a_private_bus_is_accepted` testi de):

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end tests against a real ubikitd on a private session bus.
//! Run them with `make test` (wraps them in dbus-run-session); a plain
//! `cargo test` skips them so it never touches the desktop session.

#[macro_use]
mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use support::*;
```

Run: `make schemas && dbus-run-session -- sh -c 'UBIKIT_TEST_BUS="$DBUS_SESSION_BUS_ADDRESS" cargo test -p ubikitd --test dbus_api -- --test-threads=1'` → 17 test PASS (davranış değişmedi).

- [ ] **Step 4: İzleyici D-Bus testleri**

`crates/ubikitd/tests/dbus_monitor.rs` (spec §14.3 maddeleri: 1 kurulum/boşta, 2 `watch`+tik+`seq`+120'de kırpılan geçmiş, 3 `unwatch`/TTL, 4 CPU uyarısı + uyarı-yalnız modda sinyal yok, 5 disk/bellek/pil uyarıları, 6 hız testi başarı/503/zaman aşımı/iptal ve testten önce bağlantı yok, 7 çıkarma/hariç tutma/`InvalidArgs`, 8 erişim akışı, 9 `_metrics` reddi ve bilinmeyen ihtiyaç, 10 dışa/içe aktarma ve seçenek dışı değer):

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end tests of the system monitor (spec §14.3): a real ubikitd on a
//! private bus with UBIKIT_SYSTEM_SOURCE=fake, driven by the Testing object
//! (`sys_set`, `sys_advance`, `sys_tick`, `speed_script`, `helper`, …).

#[macro_use]
mod support;

use std::sync::mpsc::Receiver;

use serde_json::{json, Value};
use support::*;

const MONITORS: [&str; 7] = [
    "monitor_cpu",
    "monitor_gpu",
    "monitor_memory",
    "monitor_network",
    "monitor_disk",
    "monitor_power",
    "connected_devices",
];

const MEMINFO: &str = "MemTotal: 16213997 kB\nMemFree: 1048576 kB\nMemAvailable: 7326281 kB\nBuffers: 400000 kB\nCached: 4000000 kB\nAnonPages: 6017580 kB\nShmem: 600000 kB\nSReclaimable: 118306 kB\nSwapTotal: 4194300 kB\nSwapFree: 2411700 kB\n";

fn stat(busy: u64, idle: u64) -> String {
    format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 {busy} 0 0 {idle} 0 0 0 0 0 0\n")
}

fn psi(some: f64) -> String {
    format!("some avg10={some:.2} avg60=0.00 avg300=0.00 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=1\n")
}

/// This machine, roughly: one SSD, a USB stick, Wi-Fi, the Logitech receiver,
/// a charging battery and no helper.
fn fixture() -> Value {
    json!({
        "proc_stat": stat(100, 100), "uptime": 273600.0,
        "meminfo": MEMINFO, "psi_memory": psi(0.0),
        "hwmons": [{"name": "coretemp", "temps": [{"label": "Core 0", "celsius": 67.0}]}],
        "gpus": [{"pci": "0000:00:02.0", "card": "card1", "driver": "i915", "boot_vga": true, "name": "UHD Graphics 630"}],
        "net_dev": "Inter-|\n face |\nwlp0s20f3: 1000 0 0 0 0 0 0 0 500 0 0 0 0 0 0 0\n",
        "interfaces": [{"name": "wlp0s20f3", "physical": true, "kind": "wifi", "up_running": true, "ipv4": ["192.168.0.19"]}],
        "mountinfo": "33 2 8:18 / / rw - ext4 /dev/sdb2 rw\n90 33 8:33 / /media/u/STICK rw - vfat /dev/sdc1 rw\n",
        "statvfs": {
            "/": {"blocks": 60984407, "bfree": 21923288, "bavail": 18807244, "frsize": 4096},
            "/media/u/STICK": {"blocks": 1000, "bfree": 500, "bavail": 500, "frsize": 4096}
        },
        "block_devices": [
            {"name": "sdb", "dev": "8:16"}, {"name": "sdb2", "dev": "8:18", "parent": "sdb"},
            {"name": "sdc", "dev": "8:32", "removable": true, "usb": true},
            {"name": "sdc1", "dev": "8:33", "parent": "sdc", "label": "STICK"}
        ],
        "diskstats": "8 16 sdb 0 0 0 0 0 0 0 0 0 0 0\n",
        "usb": [{"sysname": "1-2", "vendor": 1133, "product": 50475, "name": "USB Receiver", "manufacturer": "Logitech",
                 "removable": "removable", "connect_type": "hotplug", "busnum": 1, "devpath": "2"}],
        "upower": {"available": true, "devices": [
            {"kind": 1, "power_supply": true, "online": true},
            {"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2, "power_supply": true,
             "is_present": true, "state": 1, "percentage": 23.0, "capacity": 2.71, "charge_cycles": -1}]},
        "udisks": {"available": true},
        "rapl_present": true
    })
}

fn start_monitor(name: &str, fx: &Value) -> (Daemon, zbus::blocking::Connection) {
    start_opts(&temp_state(name), false, Some(&fx.to_string()))
}

fn install_all(p: &UbikitProxyBlocking) {
    for id in MONITORS {
        install(p, id);
    }
}

/// Applies ops and one sampling tick.
fn tick(t: &TestingProxyBlocking, mut ops: Vec<Value>) {
    ops.push(json!({"op": "sys_tick"}));
    apply(t, Value::Array(ops));
}

fn notifications(t: &TestingProxyBlocking) -> Vec<Value> {
    parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["op"] == "notify")
        .map(|c| c["detail"].clone())
        .collect()
}

fn import(p: &UbikitProxyBlocking, keys: Value) -> Result<Value, zbus::Error> {
    let text = json!({"format": "ubikit-settings", "version": 1, "keys": keys}).to_string();
    p.import_settings(&text).map(parse)
}

fn signal_channel(p: &UbikitProxyBlocking<'static>) -> Receiver<(String, Value)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let signals = p.receive_feature_state_changed().unwrap();
    std::thread::spawn(move || {
        for signal in signals {
            let args = signal.args().unwrap();
            if tx
                .send((args.feature().to_string(), parse(args.state().clone())))
                .is_err()
            {
                break;
            }
        }
    });
    rx
}

#[test]
fn seven_monitors_install_idle_with_their_fields() {
    guard!();
    let (_daemon, conn) = start_monitor("idle", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install_all(&p);
    for id in MONITORS {
        assert_eq!(state(&p, id)["sampling"], "idle", "{id}");
    }
    let cpu = state(&p, "monitor_cpu");
    assert!(cpu.get("usage").is_some() && cpu.get("seq").is_some() && cpu.get("point").is_some());
    let net = state(&p, "monitor_network");
    assert_eq!(net["speed_test"]["phase"], "idle");
    assert_eq!(net["access"]["network_apps"]["reason"], "not_supported");
    wait_until("helper status", || {
        state(&p, "monitor_power")["helper"] == "missing"
    });
    assert_eq!(
        state(&p, "monitor_power")["access"]["system_power"]["state"],
        "needs_permission"
    );
    assert_eq!(
        state(&p, "monitor_disk")["access"]["disk_health"]["reason"],
        "missing_tool"
    );
    assert_eq!(state(&p, "connected_devices")["count"], Value::Null);
    // Nothing was read and nothing connected (zero idle cost).
    let ops: Vec<Value> = parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["op"].clone())
        .collect();
    assert!(
        !ops.iter()
            .any(|o| o == "upower_connect" || o == "connect" || o == "smart"),
        "{ops:?}"
    );
}

#[test]
fn a_panel_watch_samples_and_history_is_capped() {
    guard!();
    let (_daemon, conn) = start_monitor("history", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_cpu");
    invoke(
        &p,
        "monitor_cpu",
        "watch",
        json!({"client": "panel", "needs": ["usage", "uptime"]}),
    );
    assert_eq!(state(&p, "monitor_cpu")["sampling"], "foreground");
    for i in 1..=125u64 {
        if i % 5 == 0 {
            // The panel renews its 15 s lease every 5 s.
            invoke(
                &p,
                "monitor_cpu",
                "watch",
                json!({"client": "panel", "needs": ["usage", "uptime"]}),
            );
        }
        tick(
            &t,
            vec![
                json!({"op": "sys_set", "patch": {"proc_stat": stat(100 + 100 * i, 100 + 100 * i)}}),
                json!({"op": "sys_advance", "ms": 2000}),
            ],
        );
    }
    wait_until("125 samples", || state(&p, "monitor_cpu")["seq"] == 125);
    let s = state(&p, "monitor_cpu");
    assert_eq!(s["usage"], 0.5);
    assert_eq!(s["uptime"], 273600);
    let h = invoke(&p, "monitor_cpu", "history", json!({}));
    assert_eq!(h["seq"], 125);
    assert_eq!(h["interval"], 2);
    assert_eq!(h["series"]["cpu"].as_array().unwrap().len(), 120);
}

#[test]
fn unwatch_and_lease_expiry_go_idle() {
    guard!();
    let (_daemon, conn) = start_monitor("leases", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_memory");
    invoke(
        &p,
        "monitor_memory",
        "watch",
        json!({"client": "topbar", "needs": ["usage"]}),
    );
    assert_eq!(state(&p, "monitor_memory")["sampling"], "background");
    invoke(&p, "monitor_memory", "unwatch", json!({"client": "topbar"}));
    assert_eq!(state(&p, "monitor_memory")["sampling"], "idle");
    invoke(
        &p,
        "monitor_memory",
        "watch",
        json!({"client": "panel", "needs": ["usage"]}),
    );
    tick(&t, vec![json!({"op": "sys_advance", "ms": 16000})]);
    wait_until("lease expiry", || {
        state(&p, "monitor_memory")["sampling"] == "idle"
    });
}

#[test]
fn high_cpu_alerts_once_and_alert_only_sampling_sends_no_signals() {
    guard!();
    let (_daemon, conn) = start_monitor("cpu-alert", &json!({"proc_stat": stat(0, 0)}));
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_cpu");
    import(
        &p,
        json!({
            "io.github.furkan.Ubikit.monitor-cpu/alert-usage": true,
            "io.github.furkan.Ubikit.monitor-cpu/alert-usage-threshold": 50,
            "io.github.furkan.Ubikit.monitor/alert-cooldown-minutes": 2
        }),
    )
    .unwrap();
    wait_until("background sampling", || {
        state(&p, "monitor_cpu")["sampling"] == "background"
    });
    let signals = signal_channel(&p);
    let mut busy = 0;
    for _ in 0..5 {
        busy += 396;
        tick(
            &t,
            vec![
                json!({"op": "sys_set", "patch": {"proc_stat": stat(busy, busy / 99)}}),
                json!({"op": "sys_advance", "ms": 4000}),
            ],
        );
    }
    let seen = wait_call(&t, "a notification", |c| c["op"] == "notify");
    let notes: Vec<&Value> = seen
        .iter()
        .filter(|c| c["op"] == "notify")
        .map(|c| &c["detail"])
        .collect();
    assert_eq!(
        notes,
        [&json!({"title": "High CPU", "body": "CPU stayed above 50% for a few seconds."})]
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    let cpu_signals = signals
        .try_iter()
        .filter(|(f, _)| f == "monitor_cpu")
        .count();
    assert_eq!(cpu_signals, 0);
}

#[test]
fn disk_memory_and_battery_alerts() {
    guard!();
    let mut fx = fixture();
    fx["statvfs"]["/"]["bavail"] = json!(1_000_000); // 1.6 % free
    fx["psi_memory"] = json!(psi(45.0));
    fx["upower"]["devices"] = json!([
        {"kind": 1, "power_supply": true, "online": false},
        {"path": "/org/freedesktop/UPower/devices/battery_BAT0", "kind": 2, "power_supply": true,
         "is_present": true, "state": 2, "percentage": 10.0, "temperature": 45.0}
    ]);
    let (_daemon, conn) = start_monitor("alerts", &fx);
    let p = proxy(&conn);
    let t = testing(&conn);
    for id in ["monitor_disk", "monitor_memory", "monitor_power"] {
        install(&p, id);
    }
    import(
        &p,
        json!({
            "io.github.furkan.Ubikit.monitor-disk/alert-low-space": true,
            "io.github.furkan.Ubikit.monitor-memory/alert-critical-pressure": true,
            "io.github.furkan.Ubikit.monitor-power/alert-low-battery": true,
            "io.github.furkan.Ubikit.monitor-power/alert-battery-temperature": true
        }),
    )
    .unwrap();
    for _ in 0..3 {
        tick(&t, vec![json!({"op": "sys_advance", "ms": 16000})]);
    }
    let mut titles: Vec<String> = Vec::new();
    wait_until("four alerts", || {
        titles.extend(
            notifications(&t)
                .iter()
                .map(|n| n["title"].as_str().unwrap().to_string()),
        );
        titles.len() >= 4
    });
    titles.sort();
    assert_eq!(
        titles,
        [
            "Critical memory",
            "Hot battery",
            "Low battery",
            "Low disk space"
        ]
    );
}

#[test]
fn the_speed_test_connects_only_on_request() {
    guard!();
    let (_daemon, conn) = start_monitor("speed", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_network");
    let steps: Vec<Value> = (0..5)
        .map(|_| json!({"path": "/__down?bytes=0", "ms": 12}))
        .chain([
            json!({"path": "/__down?bytes=90000000", "bytes": 90_000_000, "ms": 6000}),
            json!({"path": "/__up", "ms": 10_000}),
        ])
        .collect();
    apply(&t, json!([{"op": "speed_script", "steps": steps}]));
    assert!(!parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["op"] == "connect"));
    invoke(&p, "monitor_network", "speed_test", json!({}));
    wait_until("speed test done", || {
        state(&p, "monitor_network")["speed_test"]["phase"] == "done"
    });
    let s = state(&p, "monitor_network")["speed_test"].clone();
    assert_eq!(s["latency_ms"], 12);
    assert!(s["down_mbps"].as_f64().unwrap() > 100.0 && s["up_mbps"].as_f64().unwrap() > 50.0);

    apply(
        &t,
        json!([{"op": "speed_script", "steps": [{"path": "/__down?bytes=0", "status": 503}]}]),
    );
    invoke(&p, "monitor_network", "speed_test", json!({}));
    wait_until("speed test failed", || {
        state(&p, "monitor_network")["speed_test"]["phase"] == "failed"
    });
    assert_eq!(
        state(&p, "monitor_network")["speed_test"]["down_mbps"],
        Value::Null
    );

    apply(
        &t,
        json!([{"op": "speed_script", "steps": [{"path": "/__down?bytes=0", "error": "timeout"}]}]),
    );
    invoke(&p, "monitor_network", "speed_test", json!({}));
    wait_until("timeout fails", || {
        state(&p, "monitor_network")["speed_test"]["phase"] == "failed"
    });
    let s = invoke(&p, "monitor_network", "cancel_speed_test", json!({}));
    assert_eq!(s["speed_test"]["phase"], "idle");
}

#[test]
fn eject_respects_ejectability_and_exclusions() {
    guard!();
    let (_daemon, conn) = start_monitor("eject", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_disk");
    invoke(
        &p,
        "monitor_disk",
        "watch",
        json!({"client": "panel", "needs": ["usage"]}),
    );
    let err = p
        .invoke("monitor_disk", "eject", r#"{"id": "/dev/sdb2"}"#)
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidArgs"));
    import(
        &p,
        json!({"io.github.furkan.Ubikit.monitor-disk/eject-excluded": ["stick"]}),
    )
    .unwrap();
    wait_until("excluded", || {
        state(&p, "monitor_disk")["volumes"][1]["excluded"] == true
    });
    invoke(&p, "monitor_disk", "eject_all", json!({}));
    assert!(!parse(t.calls().unwrap())
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["op"] == "eject"));
    invoke(&p, "monitor_disk", "eject", json!({"id": "/dev/sdc1"}));
    wait_until("ejected", || {
        state(&p, "monitor_disk")["eject"]["last"]["outcome"] == "ejected"
    });
    wait_until("volume gone", || {
        state(&p, "monitor_disk")["volumes"]
            .as_array()
            .unwrap()
            .len()
            == 1
    });
}

#[test]
fn system_power_access_flow() {
    guard!();
    let (_daemon, conn) = start_monitor("access", &fixture());
    let p = proxy(&conn);
    let t = testing(&conn);
    install(&p, "monitor_power");
    wait_until("helper status", || {
        state(&p, "monitor_power")["helper"] == "missing"
    });
    let err = p
        .invoke(
            "monitor_power",
            "grant_access",
            r#"{"capability": "system_power"}"#,
        )
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.Failed"));
    apply(
        &t,
        json!([
            {"op": "helper", "state": {"installed": true, "caps": {"system_power": {"supported": true, "granted": false}}},
             "grant_result": "ok"},
            {"op": "sys_set", "patch": {"helper_power": {"psys": 18.4}}}
        ]),
    );
    invoke(
        &p,
        "monitor_power",
        "refresh_access",
        json!({"capability": "system_power"}),
    );
    wait_until("installed", || {
        state(&p, "monitor_power")["helper"] == "installed"
    });
    invoke(
        &p,
        "monitor_power",
        "watch",
        json!({"client": "panel", "needs": ["battery", "power"]}),
    );
    invoke(
        &p,
        "monitor_power",
        "grant_access",
        json!({"capability": "system_power"}),
    );
    wait_until("granted", || {
        state(&p, "monitor_power")["access"]["system_power"]["state"] == "granted"
    });
    tick(&t, vec![json!({"op": "sys_advance", "ms": 2000})]);
    wait_until("system watts", || {
        state(&p, "monitor_power")["system_watts"] == 18.4
    });
    assert_eq!(state(&p, "monitor_power")["system_source"], "psys");
    invoke(
        &p,
        "monitor_power",
        "revoke_access",
        json!({"capability": "system_power"}),
    );
    wait_until("revoked", || {
        state(&p, "monitor_power")["access"]["system_power"]["state"] == "needs_permission"
    });
}

#[test]
fn internal_actions_bad_needs_and_settings_files() {
    guard!();
    let (_daemon, conn) = start_monitor("errors", &fixture());
    let p = proxy(&conn);
    install(&p, "monitor_cpu");
    let err = p
        .invoke("monitor_cpu", "_metrics", r#"{"fresh": [], "plan": true}"#)
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidArgs"));
    let err = p
        .invoke(
            "monitor_cpu",
            "watch",
            r#"{"client": "panel", "needs": ["rates"]}"#,
        )
        .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidArgs"));
    let exported = parse(p.export_settings().unwrap());
    assert_eq!(
        exported["keys"]["io.github.furkan.Ubikit.monitor/interval-seconds"],
        2
    );
    let err = import(
        &p,
        json!({"io.github.furkan.Ubikit.monitor/temperature-unit": "kelvin"}),
    )
    .unwrap_err();
    assert_eq!(error_name(err), format!("{ERR}.InvalidImport"));
}
```

`Makefile` `test` hedefindeki `dbus_api` satırı:

```make
	dbus-run-session -- sh -c 'UBIKIT_TEST_BUS="$$DBUS_SESSION_BUS_ADDRESS" cargo test -p ubikitd --test dbus_api --test dbus_monitor -- --test-threads=1'
```

Run: `make test` → `dbus_api` 17, `dbus_monitor` 9, `helper_bus` 3 test PASS.

- [ ] **Step 5: Tam doğrulama ve commit**

```bash
cargo fmt --all
make lint
make test
make test-extension
git status --short po/   # boş olmalı
git add crates/ubikitd/src/features/mod.rs crates/ubikitd/src/app.rs crates/ubikitd/src/main.rs \
  crates/ubikitd/src/features/test_support.rs crates/ubikitd/tests/support crates/ubikitd/tests/dbus_api.rs \
  crates/ubikitd/tests/dbus_monitor.rs Makefile
git commit -m "feat(daemon): register the system monitors and test them over D-Bus

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 14: Eklenti saf modelleri ve çekirdek gösterge metinleri

Spec §3.9, §3.10, §4.3, §4.4, §6.5, §8.2–8.8, §14.5. Bütün kod plan yazılırken depo dışı kopyada gjs ile çalıştırıldı (dört test dosyası `ok`), ESLint temiz; Rust `readouts.rs` aynı vektörlerle geçti. Görev 2 bitmiş olmalı; servis görevleri (7–13) ve Görev 12 ile paralel çalışabilir.

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/{readout-model,graph-model,lease-model,system-model}.js`
- Modify: `crates/ubikit-core/src/monitor/readouts.rs` (iskeleti doldur)
- Create: `tests/vectors/gen-monitor-readouts.js`, `tests/vectors/monitor-readouts.json` (üreteçle)
- Create: `tests/extension/{readout-model,graph-model,system-model}.test.js`

**Interfaces:**
- Consumes: `panel/monitor-format.js` (Görev 2), `tests/extension/harness.js` (Görev 1), çekirdek `format`, `prefs`, `power::glyph_tier`.
- Produces (JS, hepsi saf, içe aktarmaları yalnız birbirleri):
  - `system-model.js`: `SECTIONS`, `BLOCKS`, `SECTION_FEATURES`, `SECTION_ICONS`, `monitorPrefs(raw) -> prefs` (GSettings anahtar adı → değer sözlüğünden temizlenmiş, snake_case alanlı nesne: `interval, temperature_unit, speed_unit, memory_metric, graph_scale, graphs{cpu…battery}, section_order, block_orders{section: [...]}, hidden, readout_order, readouts, appearance, bar_colors[3], medium, high, combine, separate, spacing, hide_icon, memory_style, disk_style, upload_first`), `cleanOrder`, `runningMonitors(states) -> Set`, `presentMonitors(states) -> Set` (çalışan **veya** `error` durumundaki izleyiciler; bölüm görünürlüğü bunu kullanır ki hata kartı görünsün), `visibleSections(present, prefs)`, `visibleBlocks(section, prefs, running)`, `pickSection(visible, remembered)`, `usageColor`, `diskColor`, `chargeColor`, `pressureClass`, `peripheralRows(list, max=5) -> {rows, more}`, `selectVolume(volumes, id)`, `powerBlockShown(block, state)`, `structureKey(section, blocks, states)`.
  - `graph-model.js`: `SLOTS = 120`, `drawable`, `points(values, w, h, ceiling) -> [{x,y}]`, `fillPolygon(points, h)`, `ceilingFor(series, values, speedUnit)`, `scaleLabel(series, ceiling, speedUnit, loc)`, `historyAction(localSeq, stateSeq) -> 'append'|'fetch'|'none'`, `class HistoryStore` (`seq`, `values(series)`, `applyState(feature, state) -> bool /*fetch*/`, `replace(feature, history)`, `forget(feature)`), `ROW_HEIGHT = 60`, `coreLayout(groups:[{kind, count}]) -> {bars:[{x, y, width}], width, height}` (çekirdek matrisi geometrisi, §8.5: satır başına ≤ 12 çubuk, dengeli satırlar, 14 px çubuk (performans çekirdeği ×1,25), 4 px aralık, gruplar arası 12 px, satır arası 6 px).
  - `lease-model.js`: `DETAIL_NEEDS`, `computeLeases({running, prefs, section, expanded: {cpu, gpu, memory, energy}, detail, readouts}) -> {panel, detail, topbar}` (her biri `{feature: [need…]}`, anahtarlar sıralı, yalnız çalışan özellikler).
  - `readout-model.js`: `READOUT_IDS`, `readoutValues(states, prefs)`, `readoutBlocks(prefs, values, loc) -> [{id, label, icon, lines, templates, bar: null|{filled, level, letters}, dot}]`, `barLevel`, `quantize(f, steps=17)`, `digitCount`, `paddedTemplate(text, minDigits)`, `batteryIcon(percent, charging)`.
- Produces (Rust, `ubikit_core::monitor::readouts`): `ReadoutPrefs` (+`from_prefs(&MonitorPrefs)`), `Bar`, `Block`, `readout_values(&BTreeMap<String, Value>, &ReadoutPrefs) -> Value`, `readout_blocks(&ReadoutPrefs, &Value, &Locale) -> Vec<Block>`, `bar_level`, `quantize`, `battery_icon` — JS ile aynı sonuçlar.

- [ ] **Step 1: `system-model.js`**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// The System tab's structure and value rules (spec §3.9, §8.2–§8.4). Pure.

export const SECTION_FEATURES = {
    system: ['monitor_cpu', 'monitor_gpu', 'monitor_memory', 'connected_devices'],
    network: ['monitor_network'],
    disk: ['monitor_disk'],
    power: ['monitor_power'],
};

export const SECTION_ICONS = {
    system: 'ubikit-cpu-symbolic',
    network: 'network-transmit-receive-symbolic',
    disk: 'drive-harddisk-symbolic',
    power: 'battery-full-charged-symbolic',
};

const SYSTEM_BLOCK_FEATURES = {
    'temps': ['monitor_cpu', 'monitor_gpu'],
    'usage': ['monitor_cpu', 'monitor_gpu'],
    'memory': ['monitor_memory'],
    'uptime': ['monitor_cpu'],
    'connected-devices': ['connected_devices'],
};

/** Monitor features that are running (`status === 'running'`). */
export function runningMonitors(states) {
    const out = new Set();
    for (const ids of Object.values(SECTION_FEATURES)) {
        for (const id of ids) {
            if (states.get(id)?.status === 'running')
                out.add(id);
        }
    }
    return out;
}

/** Monitor features that run or failed to start (their section shows the error). */
export function presentMonitors(states) {
    const out = new Set();
    for (const ids of Object.values(SECTION_FEATURES)) {
        for (const id of ids) {
            const status = states.get(id)?.status;
            if (status === 'running' || status === 'error')
                out.add(id);
        }
    }
    return out;
}

/** Sections whose feature runs (or failed) and that are not hidden, in the stored order. */
export function visibleSections(running, prefs) {
    const hidden = new Set(prefs.hidden);
    return prefs.section_order.filter(s =>
        !hidden.has(`section:${s}`) && (SECTION_FEATURES[s] ?? []).some(id => running.has(id)));
}

/** Blocks of a section in the stored order, minus hidden ones and system blocks without a running feature. */
export function visibleBlocks(section, prefs, running) {
    const hidden = new Set(prefs.hidden);
    const order = prefs.block_orders[section] ?? [];
    return order.filter(b => {
        if (hidden.has(`${section}:${b}`))
            return false;
        if (section !== 'system')
            return true;
        return (SYSTEM_BLOCK_FEATURES[b] ?? []).some(id => running.has(id));
    });
}

/** The section to show: the remembered one if still visible, else the first. */
export function pickSection(visible, remembered) {
    return visible.includes(remembered) ? remembered : visible[0] ?? null;
}

export function usageColor(f) {
    if (f >= 0.85)
        return 'critical';
    return f >= 0.60 ? 'warning' : 'accent';
}

export function diskColor(f) {
    if (f >= 0.90)
        return 'critical';
    return f >= 0.75 ? 'warning' : 'accent';
}

export function chargeColor(f) {
    if (f < 0.20)
        return 'critical';
    return f < 0.40 ? 'warning' : 'good';
}

export function pressureClass(p) {
    return {normal: 'good', caution: 'warning', critical: 'critical'}[p] ?? 'unknown';
}

/** At most `max` peripherals, lowest first; the rest as a count. */
export function peripheralRows(list, max = 5) {
    const sorted = [...(list ?? [])].sort((a, b) => a.percent - b.percent);
    return {rows: sorted.slice(0, max), more: Math.max(0, sorted.length - max)};
}

export function selectVolume(volumes, id) {
    return (volumes ?? []).some(v => v.id === id) ? id : volumes?.[0]?.id ?? null;
}

/** Power blocks show only with a value (§8.3); `access` makes "system" show its note. */
export function powerBlockShown(block, s) {
    const b = s?.battery ?? {};
    switch (block) {
    case 'charge':
        return b.present === true && b.charge !== null && b.charge !== undefined;
    case 'temperature':
        return b.present === true && b.temperature !== null && b.temperature !== undefined;
    case 'system':
        return s?.system_watts !== null && s?.system_watts !== undefined ||
            s?.access?.system_power?.state === 'needs_permission';
    case 'adapter':
        return s?.adapter?.connected === true;
    case 'battery':
        return b.present === true && b.flow_watts !== null && b.flow_watts !== undefined;
    case 'remaining':
        return b.present === true && b.state === 'battery';
    case 'health':
        return b.present === true && b.health !== null && b.health !== undefined;
    case 'peripherals':
        return (s?.peripherals ?? []).length > 0;
    default:
        return false;
    }
}

/** A string that changes when rows appear or go (rebuild); values update in place. */
export function structureKey(section, blocks, states) {
    const ids = list => (list ?? []).map(x => x.key ?? x.id).join(',');
    const cpu = states.get('monitor_cpu');
    const disk = states.get('monitor_disk');
    const net = states.get('monitor_network');
    const power = states.get('monitor_power');
    return [
        section, blocks.join(','),
        ids(cpu?.apps?.items), ids(states.get('monitor_gpu')?.apps?.items), ids(states.get('monitor_memory')?.apps?.items),
        (cpu?.cores?.usage ?? []).length, ids(disk?.volumes), ids(net?.addresses?.map(a => ({id: a.address}))),
        ids(power?.peripherals), ids(power?.energy_apps?.items),
        Object.keys(power ?? {}).length,
    ].join('|');
}

export const SECTIONS = ['system', 'network', 'disk', 'power'];
export const BLOCKS = {
    system: ['temps', 'usage', 'memory', 'uptime', 'connected-devices'],
    network: ['speed', 'totals', 'addresses', 'test'],
    disk: ['usage', 'activity', 'smart', 'protection', 'tools'],
    power: ['charge', 'temperature', 'system', 'adapter', 'battery', 'remaining', 'health', 'peripherals'],
};
const SYSTEM_ROWS = ['cpu', 'gpu', 'cpu-cores'];
const READOUTS = ['cpu', 'cpu-temperature', 'gpu', 'gpu-temperature', 'memory', 'battery', 'battery-time',
    'battery-temperature', 'peripheral-battery', 'network', 'disk-usage', 'disk-activity', 'connected-devices', 'power'];
const COLOR = /^#[0-9A-Fa-f]{6}$/;

/** Known ids in stored order without repeats, then the missing ones (§5.3). */
export function cleanOrder(stored, canonical) {
    const out = [];
    for (const id of stored ?? []) {
        if (canonical.includes(id) && !out.includes(id))
            out.push(id);
    }
    return out.concat(canonical.filter(id => !out.includes(id)));
}

function knownHidden(item) {
    const [section, id] = String(item).split(':');
    if (id === undefined)
        return false;
    if (section === 'section')
        return SECTIONS.includes(id);
    if (section === 'system' && SYSTEM_ROWS.includes(id))
        return true;
    return (BLOCKS[section] ?? []).includes(id);
}

function choice(v, allowed, fallback) {
    return allowed.includes(v) ? v : fallback;
}

/**
 * The extension's view of io.github.furkan.Ubikit.monitor: `raw` maps
 * GSettings keys to unpacked values. Same cleaning as the Rust
 * MonitorPrefs::read (unknown → default, never written back).
 */
export function monitorPrefs(raw) {
    const g = (k, d) => (raw[k] === undefined ? d : raw[k]);
    let medium = g('readout-bar-medium-threshold', 70);
    let high = g('readout-bar-high-threshold', 90);
    if (!(medium >= 1 && medium <= 99 && high >= 2 && high <= 100 && high > medium))
        [medium, high] = [70, 90];
    const readoutOrder = cleanOrder(g('readout-order', READOUTS), READOUTS);
    const enabled = new Set(g('readouts', []));
    const color = (k, d) => (COLOR.test(g(k, d)) ? g(k, d).toUpperCase() : d);
    return {
        interval: choice(g('interval-seconds', 2), [1, 2, 5], 2),
        temperature_unit: choice(g('temperature-unit', 'celsius'), ['celsius', 'fahrenheit'], 'celsius'),
        speed_unit: choice(g('network-speed-unit', 'bytes'), ['bytes', 'bits'], 'bytes'),
        memory_metric: choice(g('memory-metric', 'used'), ['used', 'app'], 'used'),
        graph_scale: g('graph-scale', true),
        graphs: Object.fromEntries(['cpu', 'gpu', 'memory', 'network', 'disk', 'power', 'battery']
            .map(n => [n, g(`graph-${n}`, true)])),
        section_order: cleanOrder(g('panel-section-order', SECTIONS), SECTIONS),
        block_orders: Object.fromEntries(SECTIONS.map(s => [s, cleanOrder(g(`panel-${s}-order`, BLOCKS[s]), BLOCKS[s])])),
        hidden: g('panel-hidden', []).filter(knownHidden),
        readout_order: readoutOrder,
        readouts: readoutOrder.filter(id => enabled.has(id)),
        appearance: choice(g('readout-appearance', 'values'), ['values', 'bars'], 'values'),
        bar_colors: [color('readout-bar-normal-color', '#64D2FF'), color('readout-bar-elevated-color', '#FFD60A'),
            color('readout-bar-critical-color', '#FF453A')],
        medium,
        high,
        combine: g('readout-combine-temperatures', true),
        separate: g('readout-separate', false),
        spacing: choice(g('readout-spacing', 'compact'), ['compact', 'standard'], 'compact'),
        hide_icon: g('readout-hide-icon', false),
        memory_style: choice(g('readout-memory-style', 'percent'), ['percent', 'dot', 'both'], 'percent'),
        disk_style: choice(g('readout-disk-style', 'percent'), ['percent', 'free', 'used'], 'percent'),
        upload_first: g('readout-network-upload-first', false),
    };
}
```

- [ ] **Step 2: `graph-model.js` ve `lease-model.js`**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Graph geometry, ceilings and history bookkeeping (spec §4.3, §4.4, §8.5).
// Pure: the cairo drawing in graph.js only follows these numbers.
import * as F from './monitor-format.js';

export const SLOTS = 120;
const PERCENT_SERIES = new Set(['cpu', 'gpu', 'memory', 'memory_app', 'battery']);

/** At least two points are needed to draw (§4.3). */
export function drawable(values) {
    return Array.isArray(values) && values.length >= 2;
}

/** Newest value at the right edge, 120 fixed slots, y clamped into the box. */
export function points(values, width, height, ceiling) {
    const v = values.slice(-SLOTS);
    const step = width / (SLOTS - 1);
    const top = ceiling > 0 ? ceiling : 1;
    return v.map((value, i) => ({
        x: width - (v.length - 1 - i) * step,
        y: Math.min(Math.max(height * (1 - value / top), 0), height),
    }));
}

/** The filled area under a line: the line, then down to the baseline. */
export function fillPolygon(pts, height) {
    if (pts.length === 0)
        return [];
    return [...pts, {x: pts[pts.length - 1].x, y: height}, {x: pts[0].x, y: height}];
}

/** Graph ceiling of one or more series drawn on a common scale. */
export function ceilingFor(series, values, speedUnit) {
    if (PERCENT_SERIES.has(series))
        return 1;
    const peak = values.reduce((m, v) => Math.max(m, v), 0);
    if (series === 'net_down' || series === 'net_up')
        return F.networkCeiling(peak, speedUnit);
    if (series === 'power')
        return F.graphCeiling(peak, 1000);
    return F.graphCeiling(peak, 1024);
}

export function scaleLabel(series, ceiling, speedUnit, loc) {
    if (PERCENT_SERIES.has(series))
        return F.percent(1, loc);
    if (series === 'net_down' || series === 'net_up')
        return F.ceilingLabel('byte_rate', ceiling, speedUnit, loc);
    if (series === 'power')
        return F.watts(ceiling, loc);
    return F.bytesRate(ceiling, loc);
}

/** What to do with a state that carries `seq` (§7): append its point, fetch the whole history, or nothing. */
export function historyAction(localSeq, stateSeq) {
    if (stateSeq === undefined || stateSeq === null)
        return 'none';
    if (localSeq === undefined || localSeq === null)
        return 'fetch';
    if (stateSeq === localSeq)
        return 'none';
    return stateSeq === localSeq + 1 ? 'append' : 'fetch';
}

/** Per-feature copies of the service's history rings. */
export class HistoryStore {
    constructor() {
        this._seq = new Map();
        this._series = new Map();
    }

    seq(feature) {
        return this._seq.get(feature);
    }

    values(series) {
        return this._series.get(series) ?? [];
    }

    /** Applies a state; returns true when the whole history must be fetched. */
    applyState(feature, state) {
        const action = historyAction(this._seq.get(feature), state?.seq);
        if (action === 'append') {
            for (const [name, v] of Object.entries(state.point ?? {})) {
                const list = this._series.get(name) ?? [];
                list.push(v);
                if (list.length > SLOTS)
                    list.splice(0, list.length - SLOTS);
                this._series.set(name, list);
            }
            this._seq.set(feature, state.seq);
        }
        return action === 'fetch';
    }

    /** `history` action result. */
    replace(feature, history) {
        for (const [name, list] of Object.entries(history?.series ?? {}))
            this._series.set(name, list.slice(-SLOTS));
        this._seq.set(feature, history?.seq);
    }

    forget(feature) {
        this._seq.delete(feature);
    }
}

const BAR_WIDTH = 14;
const BAR_GAP = 4;
const GROUP_GAP = 12;
export const ROW_HEIGHT = 60;
const ROW_GAP = 6;
const PER_ROW = 12;

/** Bar positions: at most 12 per row, rows balanced, a wider gap between groups. */
export function coreLayout(groups) {
    const total = groups.reduce((n, g) => n + g.count, 0);
    const rows = Math.max(1, Math.ceil(total / PER_ROW));
    const perRow = Math.ceil(total / rows) || 1;
    const bars = [];
    let x = 0;
    let row = 0;
    let inRow = 0;
    groups.forEach((g, gi) => {
        for (let i = 0; i < g.count; i++) {
            if (inRow === perRow) {
                row++;
                inRow = 0;
                x = 0;
            } else if (inRow > 0) {
                x += i === 0 && gi > 0 ? GROUP_GAP : BAR_GAP;
            }
            bars.push({x, y: row * (ROW_HEIGHT + ROW_GAP), width: BAR_WIDTH * (g.kind === 'performance' ? 1.25 : 1)});
            x += BAR_WIDTH * (g.kind === 'performance' ? 1.25 : 1);
            inRow++;
        }
    });
    const width = Math.max(0, ...bars.map(b => b.x + b.width));
    return {bars, width, height: rows * ROW_HEIGHT + (rows - 1) * ROW_GAP};
}
```

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Which needs the panel, the detail view and the top bar declare (spec §6.5,
// §8.7). Pure; leases.js renews them with timers.
import {visibleBlocks} from './system-model.js';

const READOUT_NEEDS = {
    'cpu': ['monitor_cpu', 'usage'],
    'cpu-temperature': ['monitor_cpu', 'temperature'],
    'gpu': ['monitor_gpu', 'usage'],
    'gpu-temperature': ['monitor_gpu', 'temperature'],
    'memory': ['monitor_memory', 'usage'],
    'battery': ['monitor_power', 'battery'],
    'battery-time': ['monitor_power', 'battery'],
    'battery-temperature': ['monitor_power', 'battery'],
    'peripheral-battery': ['monitor_power', 'peripherals'],
    'network': ['monitor_network', 'rates'],
    'disk-usage': ['monitor_disk', 'usage'],
    'disk-activity': ['monitor_disk', 'activity'],
    'connected-devices': ['connected_devices', 'devices'],
    'power': ['monitor_power', 'power'],
};

export const DETAIL_NEEDS = {
    'cpu': {monitor_cpu: ['usage', 'temperature', 'uptime', 'apps']},
    'gpu': {monitor_gpu: ['usage', 'temperature', 'apps']},
    'memory': {monitor_memory: ['usage', 'apps']},
    'network': {monitor_network: ['rates']},
    'disk': {monitor_disk: ['usage', 'activity']},
    'battery': {monitor_power: ['battery', 'peripherals']},
    'power': {monitor_power: ['battery', 'power', 'energy_apps']},
    'connected-devices': {connected_devices: ['devices']},
};

function add(map, feature, need) {
    const set = map.get(feature) ?? new Set();
    set.add(need);
    map.set(feature, set);
}

/** Sorted keys and needs, only for running features. */
function plain(map, running) {
    const out = {};
    for (const feature of [...map.keys()].sort()) {
        if (running.has(feature))
            out[feature] = [...map.get(feature)].sort();
    }
    return out;
}

/**
 * @param {object} input
 * @param {Set<string>} input.running monitor features whose status is running
 * @param {object} input.prefs panel prefs (section/block orders, hidden)
 * @param {string|null} input.section the visible System tab section, or null when the menu is closed
 * @param {object} input.expanded which rows are open: {cpu, gpu, memory, energy}
 * @param {string|null} input.detail the open detail view kind
 * @param {string[]} input.readouts the readouts shown in the top bar
 * @returns {{panel: object, detail: object, topbar: object}} feature → needs
 */
export function computeLeases({running, prefs, section, expanded, detail, readouts}) {
    const panel = new Map();
    const hidden = new Set(prefs.hidden);
    if (section && !detail) {
        const blocks = new Set(visibleBlocks(section, prefs, running));
        if (section === 'system') {
            if (blocks.has('temps')) {
                add(panel, 'monitor_cpu', 'temperature');
                add(panel, 'monitor_gpu', 'temperature');
            }
            if (blocks.has('usage')) {
                if (!hidden.has('system:cpu')) {
                    add(panel, 'monitor_cpu', 'usage');
                    if (expanded.cpu) {
                        add(panel, 'monitor_cpu', 'apps');
                        if (!hidden.has('system:cpu-cores'))
                            add(panel, 'monitor_cpu', 'cores');
                    }
                }
                if (!hidden.has('system:gpu')) {
                    add(panel, 'monitor_gpu', 'usage');
                    if (expanded.gpu)
                        add(panel, 'monitor_gpu', 'apps');
                }
            }
            if (blocks.has('memory')) {
                add(panel, 'monitor_memory', 'usage');
                if (expanded.memory)
                    add(panel, 'monitor_memory', 'apps');
            }
            if (blocks.has('uptime'))
                add(panel, 'monitor_cpu', 'uptime');
            if (blocks.has('connected-devices'))
                add(panel, 'connected_devices', 'devices');
        } else if (section === 'network') {
            if (blocks.has('speed') || blocks.has('totals'))
                add(panel, 'monitor_network', 'rates');
            if (blocks.has('addresses'))
                add(panel, 'monitor_network', 'addresses');
        } else if (section === 'disk') {
            add(panel, 'monitor_disk', 'usage');
            if (blocks.has('activity'))
                add(panel, 'monitor_disk', 'activity');
            if (blocks.has('smart'))
                add(panel, 'monitor_disk', 'smart');
        } else if (section === 'power') {
            const battery = ['charge', 'temperature', 'adapter', 'battery', 'remaining', 'health'];
            if (battery.some(b => blocks.has(b)))
                add(panel, 'monitor_power', 'battery');
            if (blocks.has('system'))
                add(panel, 'monitor_power', 'power');
            if (blocks.has('peripherals'))
                add(panel, 'monitor_power', 'peripherals');
            if (blocks.has('charge') && expanded.energy)
                add(panel, 'monitor_power', 'energy_apps');
        }
    }
    const detailMap = new Map();
    for (const [feature, needs] of Object.entries(DETAIL_NEEDS[detail] ?? {})) {
        for (const n of needs)
            add(detailMap, feature, n);
    }
    const topbar = new Map();
    for (const id of readouts) {
        const pair = READOUT_NEEDS[id];
        if (pair)
            add(topbar, pair[0], pair[1]);
    }
    return {panel: plain(panel, running), detail: plain(detailMap, running), topbar: plain(topbar, running)};
}
```

- [ ] **Step 3: `readout-model.js`**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Top bar readouts (spec §3.10, §8.7): which blocks show and what they say.
// Pure, no imports besides the formatter; the Rust twin
// (ubikit-core monitor::readouts) reads the same tests/vectors file.
import * as F from './monitor-format.js';

export const READOUT_IDS = ['cpu', 'cpu-temperature', 'gpu', 'gpu-temperature', 'memory', 'battery',
    'battery-time', 'battery-temperature', 'peripheral-battery', 'network', 'disk-usage', 'disk-activity',
    'connected-devices', 'power'];

const KIND_SHORT = {keyboard: 'KBD', mouse: 'MOU', trackpad: 'TRK', audio: 'AUD', device: 'PER'};

function running(states, id) {
    const s = states.get(id);
    return s?.status === 'running' ? s : null;
}

function num(v) {
    return typeof v === 'number' && Number.isFinite(v) ? v : null;
}

/** Feature states → the values readouts need (null = feature not running). */
export function readoutValues(states, prefs) {
    const cpu = running(states, 'monitor_cpu');
    const gpu = running(states, 'monitor_gpu');
    const mem = running(states, 'monitor_memory');
    const net = running(states, 'monitor_network');
    const disk = running(states, 'monitor_disk');
    const power = running(states, 'monitor_power');
    const usb = running(states, 'connected_devices');
    const total = num(mem?.total);
    const used = prefs.memory_metric === 'app' ? num(mem?.app) : num(mem?.used);
    const volume = disk?.volumes?.[0];
    return {
        cpu: cpu ? {usage: num(cpu.usage), temperature: num(cpu.temperature)} : null,
        gpu: gpu ? {usage: num(gpu.usage), temperature: num(gpu.temperature)} : null,
        memory: mem ? {fraction: total && used !== null ? used / total : null, pressure: mem.pressure ?? null} : null,
        battery: power ? {
            present: power.battery?.present === true,
            charge: num(power.battery?.charge),
            state: power.battery?.state ?? 'unknown',
            time_to_empty: num(power.battery?.time_to_empty),
            calculating: power.battery?.calculating === true,
            temperature: num(power.battery?.temperature),
        } : null,
        peripherals: power ? (power.peripherals ?? null) : null,
        network: net ? {down: num(net.down), up: num(net.up)} : null,
        disk: disk ? {
            used_fraction: volume && volume.total > 0 ? volume.used / volume.total : null,
            available: num(volume?.available),
            used: num(volume?.used),
            read: num(disk.read),
            write: num(disk.write),
        } : null,
        usb: usb ? {count: num(usb.count)} : null,
        power: power ? {watts: num(power.system_watts)} : null,
    };
}

export function barLevel(fraction, medium, high) {
    const p = fraction * 100;
    if (p >= high)
        return 'critical';
    if (p >= medium)
        return 'elevated';
    return 'normal';
}

/** Fill height in whole pixels of a 17-step gauge; null when unknown. */
export function quantize(fraction, steps = 17) {
    if (fraction === null || !Number.isFinite(fraction))
        return null;
    return Math.round(Math.min(Math.max(fraction, 0), 1) * steps);
}

export function digitCount(text) {
    return (String(text).match(/\d/g) ?? []).length;
}

/** Digits become 0 and the text is widened to at least `minDigits` digits. */
export function paddedTemplate(text, minDigits) {
    const t = String(text).replace(/\d/g, '0');
    const missing = minDigits - digitCount(t);
    if (missing <= 0)
        return t;
    const i = t.search(/\d/);
    const at = i < 0 ? t.length : i;
    return t.slice(0, at) + '0'.repeat(missing) + t.slice(at);
}

export function batteryIcon(percent, charging) {
    const tier = percent >= 85 ? 100 : percent >= 60 ? 70 : percent >= 35 ? 50 : percent >= 10 ? 20 : 0;
    if (charging && tier === 100)
        return 'battery-level-100-charged-symbolic';
    return `battery-level-${tier}${charging ? '-charging' : ''}-symbolic`;
}

function block(id, label, lines, templates, extra = {}) {
    return {id, label, icon: null, lines, templates, bar: null, dot: null, ...extra};
}

/**
 * Blocks in `prefs.readouts` order. A block appears only when its feature
 * runs, the hardware has it and its value is known (memory shows `--%`).
 */
export function readoutBlocks(prefs, values, loc) {
    const on = new Set(prefs.readouts);
    const bars = prefs.appearance === 'bars';
    const unit = prefs.temperature_unit;
    const tUnit = unit === 'fahrenheit' ? '°F' : '°C';
    const pct = f => F.percent(f, loc);
    const full = pct(1);
    const temp = c => F.compactTemperature(c, unit);
    const combine = !bars && prefs.combine;
    const out = [];
    const usageBlock = (id, letters, fraction, extra = {}) => {
        if (bars) {
            out.push(block(id, null, [], [], {
                bar: {filled: quantize(fraction), level: fraction === null ? 'normal' : barLevel(fraction, prefs.medium, prefs.high), letters},
                ...extra,
            }));
        } else if (fraction !== null) {
            out.push(block(id, letters, [pct(fraction)], [full], extra));
        }
    };
    const chip = (id, label, v) => {
        if (!v)
            return;
        const tempOn = on.has(`${id}-temperature`);
        if (combine && tempOn && v.temperature !== null) {
            if (v.usage !== null)
                out.push(block(id, label, [`${pct(v.usage)} ${temp(v.temperature)}`], [`${full} 999°`]));
            else
                out.push(block(id, `${label}${tUnit}`, [temp(v.temperature)], ['999°']));
            return;
        }
        usageBlock(id, label, v.usage);
    };
    for (const id of prefs.readouts) {
        const v = values;
        switch (id) {
        case 'cpu':
            chip('cpu', 'CPU', v.cpu);
            break;
        case 'gpu':
            chip('gpu', 'GPU', v.gpu);
            break;
        case 'cpu-temperature':
        case 'gpu-temperature': {
            const key = id === 'cpu-temperature' ? 'cpu' : 'gpu';
            const t = v[key]?.temperature ?? null;
            const merged = combine && on.has(key) && v[key] && t !== null;
            if (t !== null && !merged)
                out.push(block(id, `${key.toUpperCase()}${tUnit}`, [temp(t)], ['999°']));
            break;
        }
        case 'memory': {
            if (!v.memory)
                break;
            const dot = prefs.memory_style !== 'percent' ? (v.memory.pressure ?? 'unknown') : null;
            if (bars) {
                usageBlock('memory', 'RAM', v.memory.fraction, {dot});
                break;
            }
            const lines = prefs.memory_style === 'dot' ? [] : [v.memory.fraction === null ? '--%' : pct(v.memory.fraction)];
            out.push(block('memory', 'RAM', lines, prefs.memory_style === 'dot' ? [] : [full], {dot}));
            break;
        }
        case 'battery': {
            const b = v.battery;
            if (!b?.present || b.charge === null)
                break;
            const p = Math.round(b.charge * 100);
            out.push(block('battery', null, [pct(b.charge)], [full],
                {icon: batteryIcon(p, b.state === 'charging' || b.state === 'external')}));
            break;
        }
        case 'battery-time': {
            const b = v.battery;
            if (!b?.present || b.state !== 'battery')
                break;
            if (b.time_to_empty === null && !b.calculating)
                break;
            const text = b.calculating ? '…' : F.remaining(b.time_to_empty, loc);
            out.push(block(id, 'BAT', [text], [F.remaining(99 * 3600 + 59 * 60, loc)]));
            break;
        }
        case 'battery-temperature': {
            const t = v.battery?.present ? v.battery.temperature : null;
            if (t !== null && t !== undefined)
                out.push(block(id, `BAT${tUnit}`, [temp(t)], ['999°']));
            break;
        }
        case 'peripheral-battery': {
            const list = v.peripherals ?? [];
            if (list.length === 0)
                break;
            const low = list.reduce((a, b) => (b.percent < a.percent ? b : a));
            const others = Math.min(9, list.length - 1);
            const text = pct(low.percent / 100) + (others > 0 ? `+${others}` : '');
            out.push(block(id, KIND_SHORT[low.kind] ?? 'PER', [text], [`${full}+9`]));
            break;
        }
        case 'network': {
            const n = v.network;
            if (!n || n.down === null || n.up === null)
                break;
            const down = `↓${F.compactSpeed(n.down, prefs.speed_unit, loc)}`;
            const up = `↑${F.compactSpeed(n.up, prefs.speed_unit, loc)}`;
            const lines = prefs.upload_first ? [up, down] : [down, up];
            out.push(block(id, null, lines, prefs.upload_first ? ['↑0000K', '↓0000K'] : ['↓0000K', '↑0000K']));
            break;
        }
        case 'disk-usage': {
            const d = v.disk;
            if (!d || d.used_fraction === null)
                break;
            if (prefs.disk_style === 'percent') {
                usageBlock(id, 'DSK', d.used_fraction);
            } else {
                const bytes = prefs.disk_style === 'free' ? d.available : d.used;
                if (bytes !== null)
                    out.push(block(id, 'DSK', [F.diskSize(bytes, false, loc)], ['1000 GB']));
            }
            break;
        }
        case 'disk-activity': {
            const d = v.disk;
            if (!d || d.read === null || d.write === null)
                break;
            out.push(block(id, null, [`R${F.compactRate(d.read, loc)}`, `W${F.compactRate(d.write, loc)}`],
                ['R0000K', 'W0000K']));
            break;
        }
        case 'connected-devices':
            if (v.usb && v.usb.count !== null)
                out.push(block(id, 'USB', [String(v.usb.count)], ['99']));
            break;
        case 'power':
            if (v.power && v.power.watts !== null)
                out.push(block(id, 'PWR', [F.compactWatts(v.power.watts)], ['99W']));
            break;
        }
    }
    return out;
}
```

- [ ] **Step 4: Ortak gösterge vektörleri**

`tests/vectors/gen-monitor-readouts.js`:

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Regenerates tests/vectors/monitor-readouts.json from readout-model.js.
// Run from the repository root:
//   gjs -m tests/vectors/gen-monitor-readouts.js > tests/vectors/monitor-readouts.json
import * as R from '../../extension/ubikit@furkan.github.io/panel/readout-model.js';
import * as F from '../../extension/ubikit@furkan.github.io/panel/monitor-format.js';
const base = {readouts: [], appearance: 'values', combine: true, memory_style: 'percent', disk_style: 'percent',
    upload_first: false, temperature_unit: 'celsius', speed_unit: 'bytes', memory_metric: 'used', medium: 70, high: 90};
const run = s => ({status: 'running', ...s});
const states = {
    monitor_cpu: run({usage: 0.42, temperature: 67.2}),
    monitor_gpu: run({usage: null, temperature: 69.0}),
    monitor_memory: run({total: 1000, used: 610, app: 300, pressure: 'caution'}),
    monitor_network: run({down: 1258291.2, up: 327680}),
    monitor_disk: run({read: 0, write: 1048576, volumes: [{total: 250e9, used: 157.5e9, available: 81e9}]}),
    monitor_power: run({battery: {present: true, charge: 0.23, state: 'charging', time_to_empty: null, calculating: false, temperature: 31.0},
        peripherals: [{kind: 'keyboard', percent: 100}, {kind: 'mouse', percent: 40}, {kind: 'audio', percent: 80}],
        system_watts: 9.4}),
    connected_devices: run({count: 1}),
};
const all = R.READOUT_IDS;
const cases = [
    {name: 'everything, values, combined', loc: 'en', prefs: {...base, readouts: all}, states},
    {name: 'turkish percent, fahrenheit, bits, upload first', loc: 'tr',
        prefs: {...base, readouts: ['cpu', 'cpu-temperature', 'network'], temperature_unit: 'fahrenheit', speed_unit: 'bits', upload_first: true}, states},
    {name: 'not combined', loc: 'en', prefs: {...base, readouts: ['cpu', 'cpu-temperature'], combine: false}, states},
    {name: 'combined with only a temperature', loc: 'en', prefs: {...base, readouts: ['gpu', 'gpu-temperature']}, states},
    {name: 'bars', loc: 'en', prefs: {...base, appearance: 'bars', memory_style: 'both', readouts: ['cpu', 'cpu-temperature', 'memory', 'disk-usage']}, states},
    {name: 'memory dot and app metric, disk free', loc: 'en', prefs: {...base, memory_style: 'dot', memory_metric: 'app', disk_style: 'free', readouts: ['memory', 'disk-usage']}, states},
    {name: 'on battery with time and calculating', loc: 'tr', prefs: {...base, readouts: ['battery', 'battery-time']},
        states: {monitor_power: run({battery: {present: true, charge: 0.9, state: 'battery', time_to_empty: 11100, calculating: false, temperature: null}, system_watts: null})}},
    {name: 'calculating time left', loc: 'en', prefs: {...base, readouts: ['battery-time', 'battery-temperature', 'power']},
        states: {monitor_power: run({battery: {present: true, charge: 0.5, state: 'battery', time_to_empty: null, calculating: true, temperature: null}, system_watts: null})}},
    {name: 'stopped features and no battery draw nothing', loc: 'en', prefs: {...base, readouts: all},
        states: {monitor_cpu: {status: 'stopped'}, monitor_power: run({battery: {present: false}, peripherals: [], system_watts: null}),
            monitor_memory: run({total: null, used: null, pressure: null})}},
];
const out = {locales: {
    en: F.englishLocale('.'),
    tr: {radix: ',', percent: '%{}', days_hours: '{}g {}sa', hours_minutes: '{}sa {}dk', minutes: '{}dk', remaining: '{}sa {}dk'},
}, cases: []};
for (const c of cases) {
    const m = new Map(Object.entries(c.states));
    const values = R.readoutValues(m, c.prefs);
    out.cases.push({...c, values, blocks: R.readoutBlocks(c.prefs, values, out.locales[c.loc])});
}
print(JSON.stringify(out, null, 1));
```

Run: `gjs -m tests/vectors/gen-monitor-readouts.js > tests/vectors/monitor-readouts.json` ve özetle karşılaştır:
`python3 -c "import json; d=json.load(open('tests/vectors/monitor-readouts.json')); [print('##', c['name']) or [print('  ', b['id'], b['label'], b['lines'], b['templates'], b['icon'] or '', b['bar'] or '', b['dot'] or '') for b in c['blocks']] for c in d['cases']]"` çıktısı (boşluklar dışında) şu olmalı — her satırı spec §8.7 tablosuna karşı gözden geçir:

```text
## everything, values, combined
   cpu CPU ['42% 67°'] ['100% 999°']
   gpu GPU°C ['69°'] ['999°']
   memory RAM ['61%'] ['100%']
   battery None ['23%'] ['100%'] battery-level-20-charging-symbolic
   battery-temperature BAT°C ['31°'] ['999°']
   peripheral-battery MOU ['40%+2'] ['100%+9']
   network None ['↓1.2M', '↑320K'] ['↓0000K', '↑0000K']
   disk-usage DSK ['63%'] ['100%']
   disk-activity None ['R0B', 'W1.0M'] ['R0000K', 'W0000K']
   connected-devices USB ['1'] ['99']
   power PWR ['9W'] ['99W']
## turkish percent, fahrenheit, bits, upload first
   cpu CPU ['%42 153°'] ['%100 999°']
   network None ['↑2,6Mb', '↓10Mb'] ['↑0000K', '↓0000K']
## not combined
   cpu CPU ['42%'] ['100%']
   cpu-temperature CPU°C ['67°'] ['999°']
## combined with only a temperature
   gpu GPU°C ['69°'] ['999°']
## bars
   cpu None [] [] {'filled': 7, 'level': 'normal', 'letters': 'CPU'}
   cpu-temperature CPU°C ['67°'] ['999°']
   memory None [] [] {'filled': 10, 'level': 'normal', 'letters': 'RAM'} caution
   disk-usage None [] [] {'filled': 11, 'level': 'normal', 'letters': 'DSK'}
## memory dot and app metric, disk free
   memory RAM [] [] caution
   disk-usage DSK ['81 GB'] ['1000 GB']
## on battery with time and calculating
   battery None ['%90'] ['%100'] battery-level-100-symbolic
   battery-time BAT ['3sa 5dk'] ['99sa 59dk']
## calculating time left
   battery-time BAT ['…'] ['99h 59m']
## stopped features and no battery draw nothing
   memory RAM ['--%'] ['100%']
```

- [ ] **Step 5: JS testleri**

`tests/extension/readout-model.test.js`:

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Runs the shared readout vectors against the panel's readout model.
import * as R from '../../extension/ubikit@furkan.github.io/panel/readout-model.js';
import {done, eq, readJson, test} from './harness.js';

const doc = readJson('tests/vectors/monitor-readouts.json');

test('shared vectors', () => {
    for (const c of doc.cases) {
        const values = R.readoutValues(new Map(Object.entries(c.states)), c.prefs);
        eq(values, c.values);
        eq(R.readoutBlocks(c.prefs, values, doc.locales[c.loc]), c.blocks);
    }
});

test('bar levels, quantizing and battery icons', () => {
    eq([R.barLevel(0.69, 70, 90), R.barLevel(0.7, 70, 90), R.barLevel(0.95, 70, 90)], ['normal', 'elevated', 'critical']);
    eq([R.quantize(0.5), R.quantize(null), R.quantize(1.4)], [9, null, 17]);
    eq(R.batteryIcon(100, true), 'battery-level-100-charged-symbolic');
    eq(R.batteryIcon(42, false), 'battery-level-50-symbolic');
});

test('compact templates keep the session high-water digits', () => {
    eq(R.digitCount('↓1.2M'), 2);
    eq(R.paddedTemplate('9W', 2), '00W');
    eq(R.paddedTemplate('42% 67°', 4), '00% 00°');
    eq(R.paddedTemplate('%42', 3), '%000');
});

done();
```

`tests/extension/graph-model.test.js`:

```js
// SPDX-License-Identifier: GPL-3.0-or-later
import * as G from '../../extension/ubikit@furkan.github.io/panel/graph-model.js';
import {englishLocale} from '../../extension/ubikit@furkan.github.io/panel/monitor-format.js';
import {done, eq, ok, test} from './harness.js';

test('points are right-aligned and clamped', () => {
    const p = G.points([0, 0.5, 2], 238, 30, 1);
    eq(p.map(x => Math.round(x.x)), [234, 236, 238]);
    eq(p.map(x => x.y), [30, 15, 0]);
    eq(G.points(new Array(130).fill(0), 119, 10, 1).length, 120);
    ok(!G.drawable([1]) && G.drawable([1, 2]));
    eq(G.fillPolygon([{x: 1, y: 2}, {x: 3, y: 4}], 30), [{x: 1, y: 2}, {x: 3, y: 4}, {x: 3, y: 30}, {x: 1, y: 30}]);
});

test('ceilings and scale labels', () => {
    const loc = englishLocale('.');
    eq(G.ceilingFor('cpu', [0.2], 'bytes'), 1);
    eq(G.ceilingFor('net_down', [1500, 900], 'bytes'), 2048);
    eq(G.ceilingFor('net_up', [2000], 'bits'), 2500);
    eq(G.ceilingFor('power', [12.4], 'bytes'), 20);
    eq(G.ceilingFor('disk_read', [600 * 1024], 'bytes'), 1048576);
    eq(G.scaleLabel('memory', 1, 'bytes', loc), '100%');
    eq(G.scaleLabel('net_down', 2500, 'bits', loc), '20 Kbps');
    eq(G.scaleLabel('power', 20, 'bytes', loc), '20 W');
    eq(G.scaleLabel('disk_write', 1048576, 'bytes', loc), '1.0 MB/s');
});

test('history follows seq and refetches on gaps', () => {
    eq([G.historyAction(undefined, 3), G.historyAction(3, 4), G.historyAction(3, 3), G.historyAction(3, 9), G.historyAction(3, undefined)],
        ['fetch', 'append', 'none', 'fetch', 'none']);
    const h = new G.HistoryStore();
    ok(h.applyState('monitor_cpu', {seq: 5, point: {cpu: 0.1}}), 'first state fetches');
    h.replace('monitor_cpu', {seq: 5, series: {cpu: [0.1, 0.2]}});
    ok(!h.applyState('monitor_cpu', {seq: 6, point: {cpu: 0.3}}));
    eq(h.values('cpu'), [0.1, 0.2, 0.3]);
    ok(h.applyState('monitor_cpu', {seq: 9, point: {cpu: 0.9}}), 'a gap fetches');
    eq(h.values('cpu'), [0.1, 0.2, 0.3]);
    h.forget('monitor_cpu');
    ok(h.applyState('monitor_cpu', {seq: 10, point: {cpu: 1}}), 'after a restart it fetches');
});

test('core matrix layout balances rows and spaces groups', () => {
    const one = G.coreLayout([{kind: 'cpu', count: 12}]);
    eq(one.bars.length, 12);
    eq([one.bars[1].x, one.width, one.height], [18, 12 * 14 + 11 * 4, 60]);
    const hybrid = G.coreLayout([{kind: 'performance', count: 8}, {kind: 'efficiency', count: 8}]);
    eq(hybrid.height, 2 * 60 + 6);
    eq(hybrid.bars[8].y, 66); // 16 bars → two rows of 8
    eq(hybrid.bars[0].width, 17.5);
    const two = G.coreLayout([{kind: 'performance', count: 2}, {kind: 'efficiency', count: 2}]);
    eq(two.bars[2].x - (two.bars[1].x + two.bars[1].width), 12);
});

done();
```

`tests/extension/system-model.test.js`:

```js
// SPDX-License-Identifier: GPL-3.0-or-later
import * as S from '../../extension/ubikit@furkan.github.io/panel/system-model.js';
import {computeLeases} from '../../extension/ubikit@furkan.github.io/panel/lease-model.js';
import {done, eq, ok, test} from './harness.js';

const prefs = S.monitorPrefs({});
const all = new Set(['monitor_cpu', 'monitor_gpu', 'monitor_memory', 'connected_devices', 'monitor_network',
    'monitor_disk', 'monitor_power']);

test('prefs are cleaned like the service cleans them', () => {
    const p = S.monitorPrefs({
        'interval-seconds': 3, 'panel-section-order': ['power', 'bogus', 'power'],
        'panel-hidden': ['section:disk', 'power:fan', 'system:cpu-cores'], 'readouts': ['power', 'cpu', 'fan-speed'],
        'readout-bar-normal-color': '#12ab3c', 'readout-bar-medium-threshold': 80, 'readout-bar-high-threshold': 80,
        'temperature-unit': 'kelvin',
    });
    eq(p.interval, 2);
    eq(p.section_order, ['power', 'system', 'network', 'disk']);
    eq(p.hidden, ['section:disk', 'system:cpu-cores']);
    eq(p.readouts, ['cpu', 'power']);
    eq(p.bar_colors[0], '#12AB3C');
    eq([p.medium, p.high], [70, 90]);
    eq(p.temperature_unit, 'celsius');
});

test('a failed feature keeps its section so the error shows', () => {
    const states = new Map([['monitor_disk', {status: 'error'}], ['monitor_cpu', {status: 'stopped'}]]);
    eq([...S.presentMonitors(states)], ['monitor_disk']);
    eq([...S.runningMonitors(states)], []);
    eq(S.visibleSections(S.presentMonitors(states), prefs), ['disk']);
});

test('sections need a running feature and are hideable', () => {
    eq(S.visibleSections(all, prefs), ['system', 'network', 'disk', 'power']);
    eq(S.visibleSections(new Set(['monitor_disk']), prefs), ['disk']);
    eq(S.visibleSections(all, {...prefs, hidden: ['section:network']}), ['system', 'disk', 'power']);
    eq(S.visibleSections(new Set(), prefs), []);
    eq(S.pickSection(['system', 'disk'], 'disk'), 'disk');
    eq(S.pickSection(['system'], 'disk'), 'system');
    eq(S.pickSection([], 'disk'), null);
});

test('system blocks follow their features', () => {
    eq(S.visibleBlocks('system', prefs, new Set(['monitor_memory'])), ['memory']);
    eq(S.visibleBlocks('system', {...prefs, hidden: ['system:uptime']}, all), ['temps', 'usage', 'memory', 'connected-devices']);
    eq(S.visibleBlocks('power', prefs, all).length, 8);
});

test('colors, pressure and peripherals', () => {
    eq([S.usageColor(0.59), S.usageColor(0.6), S.usageColor(0.85)], ['accent', 'warning', 'critical']);
    eq([S.diskColor(0.74), S.diskColor(0.75), S.diskColor(0.9)], ['accent', 'warning', 'critical']);
    eq([S.chargeColor(0.19), S.chargeColor(0.2), S.chargeColor(0.4)], ['critical', 'warning', 'good']);
    eq([S.pressureClass('caution'), S.pressureClass(null)], ['warning', 'unknown']);
    const p = S.peripheralRows([70, 10, 50, 90, 20, 30, 40].map(percent => ({percent})));
    eq(p.rows.map(r => r.percent), [10, 20, 30, 40, 50]);
    eq(p.more, 2);
    eq(S.selectVolume([{id: 'a'}, {id: 'b'}], 'b'), 'b');
    eq(S.selectVolume([{id: 'a'}], 'gone'), 'a');
});

test('power blocks show only with a value', () => {
    const charging = {battery: {present: true, charge: 0.23, state: 'charging', flow_watts: null, health: null, temperature: null},
        system_watts: null, adapter: {connected: true}, peripherals: [], access: {system_power: {state: 'needs_permission'}}};
    const shown = S.BLOCKS.power.filter(b => S.powerBlockShown(b, charging));
    eq(shown, ['charge', 'system', 'adapter']);
});

test('leases declare what is visible', () => {
    const base = {running: all, prefs, section: 'system', expanded: {}, detail: null, readouts: []};
    eq(computeLeases(base).panel, {
        connected_devices: ['devices'], monitor_cpu: ['temperature', 'uptime', 'usage'],
        monitor_gpu: ['temperature', 'usage'], monitor_memory: ['usage'],
    });
    const open = computeLeases({...base, expanded: {cpu: true}});
    eq(open.panel.monitor_cpu, ['apps', 'cores', 'temperature', 'uptime', 'usage']);
    const noCores = computeLeases({...base, expanded: {cpu: true}, prefs: {...prefs, hidden: ['system:cpu-cores']}});
    eq(noCores.panel.monitor_cpu, ['apps', 'temperature', 'uptime', 'usage']);
    eq(computeLeases({...base, section: 'power', expanded: {energy: true}}).panel,
        {monitor_power: ['battery', 'energy_apps', 'peripherals', 'power']});
    eq(computeLeases({...base, section: null, readouts: ['cpu', 'cpu-temperature', 'power']}).topbar,
        {monitor_cpu: ['temperature', 'usage'], monitor_power: ['power']});
    const detail = computeLeases({...base, detail: 'disk'});
    eq(detail.panel, {});
    eq(detail.detail, {monitor_disk: ['activity', 'usage']});
    eq(computeLeases({...base, running: new Set(['monitor_memory'])}).panel, {monitor_memory: ['usage']});
});

test('structure keys change with rows, not values', () => {
    const states = new Map([['monitor_cpu', {usage: 0.1, apps: {items: [{key: 'app:a'}]}}]]);
    const a = S.structureKey('system', ['usage'], states);
    states.get('monitor_cpu').usage = 0.9;
    eq(S.structureKey('system', ['usage'], states), a);
    states.get('monitor_cpu').apps.items.push({key: 'kernel'});
    ok(S.structureKey('system', ['usage'], states) !== a);
});

done();
```

Run: `make test-extension` → bütün testler `ok`; `npx --no-install eslint extension tests/extension` → temiz.

- [ ] **Step 6: Rust `readouts.rs`**

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! Top bar readouts (spec §3.10, §8.7) for the settings app's live preview.
//! Same rules as the panel's readout-model.js; both read
//! tests/vectors/monitor-readouts.json.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::format::{self, Locale};
use super::prefs::{MonitorPrefs, SpeedUnit, TemperatureUnit};

/// The preferences readouts use, with the stored texts (snake_case keys, as
/// in the vectors).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadoutPrefs {
    pub readouts: Vec<String>,
    pub appearance: String,
    pub combine: bool,
    pub memory_style: String,
    pub disk_style: String,
    pub upload_first: bool,
    pub temperature_unit: String,
    pub speed_unit: String,
    pub memory_metric: String,
    pub medium: u32,
    pub high: u32,
}

impl ReadoutPrefs {
    pub fn from_prefs(p: &MonitorPrefs) -> ReadoutPrefs {
        ReadoutPrefs {
            readouts: p.readouts.clone(),
            appearance: p.appearance.as_str().into(),
            combine: p.combine_temperatures,
            memory_style: p.memory_style.as_str().into(),
            disk_style: p.disk_style.as_str().into(),
            upload_first: p.upload_first,
            temperature_unit: p.temperature_unit.as_str().into(),
            speed_unit: p.speed_unit.as_str().into(),
            memory_metric: p.memory_metric.as_str().into(),
            medium: p.bar_medium,
            high: p.bar_high,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    /// 0–17 pixels, `None` = unknown (dashed line).
    pub filled: Option<u32>,
    /// `normal`, `elevated` or `critical`.
    pub level: String,
    pub letters: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    pub label: Option<String>,
    pub icon: Option<String>,
    pub lines: Vec<String>,
    /// Width reservations, one per line (standard spacing).
    pub templates: Vec<String>,
    pub bar: Option<Bar>,
    /// Pressure dot: `normal`, `caution`, `critical` or `unknown`.
    pub dot: Option<String>,
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

fn opt(v: Option<f64>) -> Value {
    v.map_or(Value::Null, Value::from)
}

/// Feature states → the values readouts need (`null` = not running).
pub fn readout_values(states: &BTreeMap<String, Value>, prefs: &ReadoutPrefs) -> Value {
    let running = |id: &str| states.get(id).filter(|s| s["status"] == "running");
    let cpu = running("monitor_cpu");
    let gpu = running("monitor_gpu");
    let mem = running("monitor_memory");
    let net = running("monitor_network");
    let disk = running("monitor_disk");
    let power = running("monitor_power");
    let usb = running("connected_devices");
    let chip = |s: Option<&Value>| {
        s.map_or(Value::Null, |s| json!({"usage": opt(num(&s["usage"])), "temperature": opt(num(&s["temperature"]))}))
    };
    let memory = mem.map_or(Value::Null, |m| {
        let total = num(&m["total"]).filter(|t| *t > 0.0);
        let used = if prefs.memory_metric == "app" { num(&m["app"]) } else { num(&m["used"]) };
        let fraction = match (total, used) {
            (Some(t), Some(u)) => Some(u / t),
            _ => None,
        };
        json!({"fraction": opt(fraction), "pressure": m["pressure"].clone()})
    });
    let battery = power.map_or(Value::Null, |p| {
        let b = &p["battery"];
        json!({
            "present": b["present"] == true,
            "charge": opt(num(&b["charge"])),
            "state": b["state"].as_str().unwrap_or("unknown"),
            "time_to_empty": opt(num(&b["time_to_empty"])),
            "calculating": b["calculating"] == true,
            "temperature": opt(num(&b["temperature"])),
        })
    });
    let disk_v = disk.map_or(Value::Null, |d| {
        let v = &d["volumes"][0];
        let fraction = match (num(&v["total"]).filter(|t| *t > 0.0), num(&v["used"])) {
            (Some(t), Some(u)) => Some(u / t),
            _ => None,
        };
        json!({
            "used_fraction": opt(fraction), "available": opt(num(&v["available"])), "used": opt(num(&v["used"])),
            "read": opt(num(&d["read"])), "write": opt(num(&d["write"])),
        })
    });
    json!({
        "cpu": chip(cpu),
        "gpu": chip(gpu),
        "memory": memory,
        "battery": battery,
        "peripherals": power.map_or(Value::Null, |p| if p["peripherals"].is_null() { Value::Null } else { p["peripherals"].clone() }),
        "network": net.map_or(Value::Null, |n| json!({"down": opt(num(&n["down"])), "up": opt(num(&n["up"]))})),
        "disk": disk_v,
        "usb": usb.map_or(Value::Null, |u| json!({"count": opt(num(&u["count"]))})),
        "power": power.map_or(Value::Null, |p| json!({"watts": opt(num(&p["system_watts"]))})),
    })
}

pub fn bar_level(fraction: f64, medium: u32, high: u32) -> &'static str {
    let p = fraction * 100.0;
    if p >= f64::from(high) {
        "critical"
    } else if p >= f64::from(medium) {
        "elevated"
    } else {
        "normal"
    }
}

pub fn quantize(fraction: Option<f64>) -> Option<u32> {
    fraction.filter(|f| f.is_finite()).map(|f| (f.clamp(0.0, 1.0) * 17.0).round() as u32)
}

pub fn battery_icon(percent: u32, charging: bool) -> String {
    let tier = super::power::glyph_tier(percent);
    if charging && tier == 100 {
        return "battery-level-100-charged-symbolic".into();
    }
    format!("battery-level-{tier}{}-symbolic", if charging { "-charging" } else { "" })
}

fn block(id: &str, label: Option<String>, lines: Vec<String>, templates: Vec<String>) -> Block {
    Block { id: id.into(), label, icon: None, lines, templates, bar: None, dot: None }
}

fn short_kind(kind: &str) -> &'static str {
    match kind {
        "keyboard" => "KBD",
        "mouse" => "MOU",
        "trackpad" => "TRK",
        "audio" => "AUD",
        _ => "PER",
    }
}

pub fn readout_blocks(prefs: &ReadoutPrefs, values: &Value, loc: &Locale) -> Vec<Block> {
    let on: BTreeSet<&str> = prefs.readouts.iter().map(String::as_str).collect();
    let bars = prefs.appearance == "bars";
    let unit = TemperatureUnit::parse(&prefs.temperature_unit);
    let speed = SpeedUnit::parse(&prefs.speed_unit);
    let t_unit = if unit == TemperatureUnit::Fahrenheit { "°F" } else { "°C" };
    let pct = |f: f64| format::percent(f, loc);
    let full = pct(1.0);
    let temp = |c: f64| format::compact_temperature(c, unit);
    let combine = !bars && prefs.combine;
    let mut out: Vec<Block> = Vec::new();
    let usage_block = |out: &mut Vec<Block>, id: &str, letters: &str, fraction: Option<f64>, dot: Option<String>| {
        if bars {
            let level = fraction.map_or("normal", |f| bar_level(f, prefs.medium, prefs.high));
            let mut b = block(id, None, vec![], vec![]);
            b.bar = Some(Bar { filled: quantize(fraction), level: level.into(), letters: letters.into() });
            b.dot = dot;
            out.push(b);
        } else if let Some(f) = fraction {
            let mut b = block(id, Some(letters.into()), vec![pct(f)], vec![full.clone()]);
            b.dot = dot;
            out.push(b);
        }
    };
    for id in &prefs.readouts {
        let v = values;
        match id.as_str() {
            "cpu" | "gpu" => {
                let chip = &v[id.as_str()];
                if chip.is_null() {
                    continue;
                }
                let label = id.to_uppercase();
                let (usage, t) = (num(&chip["usage"]), num(&chip["temperature"]));
                if combine && on.contains(format!("{id}-temperature").as_str()) {
                    if let Some(t) = t {
                        out.push(match usage {
                            Some(u) => block(id, Some(label), vec![format!("{} {}", pct(u), temp(t))], vec![format!("{full} 999°")]),
                            None => block(id, Some(format!("{label}{t_unit}")), vec![temp(t)], vec!["999°".into()]),
                        });
                        continue;
                    }
                }
                usage_block(&mut out, id, &label, usage, None);
            }
            "cpu-temperature" | "gpu-temperature" => {
                let key = &id[..3];
                let chip = &v[key];
                let t = num(&chip["temperature"]);
                let merged = combine && on.contains(key) && !chip.is_null() && t.is_some();
                if let (Some(t), false) = (t, merged) {
                    out.push(block(id, Some(format!("{}{t_unit}", key.to_uppercase())), vec![temp(t)], vec!["999°".into()]));
                }
            }
            "memory" => {
                let m = &v["memory"];
                if m.is_null() {
                    continue;
                }
                let fraction = num(&m["fraction"]);
                let dot = (prefs.memory_style != "percent")
                    .then(|| m["pressure"].as_str().unwrap_or("unknown").to_string());
                if bars {
                    usage_block(&mut out, "memory", "RAM", fraction, dot);
                    continue;
                }
                let dot_only = prefs.memory_style == "dot";
                let lines = if dot_only { vec![] } else { vec![fraction.map_or("--%".into(), pct)] };
                let templates = if dot_only { vec![] } else { vec![full.clone()] };
                let mut b = block("memory", Some("RAM".into()), lines, templates);
                b.dot = dot;
                out.push(b);
            }
            "battery" => {
                let b = &v["battery"];
                let Some(charge) = num(&b["charge"]).filter(|_| b["present"] == true) else { continue };
                let state = b["state"].as_str().unwrap_or("unknown");
                let mut x = block("battery", None, vec![pct(charge)], vec![full.clone()]);
                x.icon = Some(battery_icon((charge * 100.0).round() as u32, state == "charging" || state == "external"));
                out.push(x);
            }
            "battery-time" => {
                let b = &v["battery"];
                if b["present"] != true || b["state"] != "battery" {
                    continue;
                }
                let calculating = b["calculating"] == true;
                let text = match (num(&b["time_to_empty"]), calculating) {
                    (_, true) => "…".to_string(),
                    (Some(t), false) => format::remaining(t, loc),
                    (None, false) => continue,
                };
                out.push(block(id, Some("BAT".into()), vec![text], vec![format::remaining(f64::from(99 * 3600 + 59 * 60), loc)]));
            }
            "battery-temperature" => {
                let b = &v["battery"];
                if let Some(t) = num(&b["temperature"]).filter(|_| b["present"] == true) {
                    out.push(block(id, Some(format!("BAT{t_unit}")), vec![temp(t)], vec!["999°".into()]));
                }
            }
            "peripheral-battery" => {
                let list = v["peripherals"].as_array().cloned().unwrap_or_default();
                let Some(low) = list.iter().min_by_key(|p| p["percent"].as_u64().unwrap_or(u64::MAX)) else { continue };
                let others = (list.len() - 1).min(9);
                let p = low["percent"].as_f64().unwrap_or(0.0) / 100.0;
                let text = if others > 0 { format!("{}+{others}", pct(p)) } else { pct(p) };
                let label = short_kind(low["kind"].as_str().unwrap_or_default());
                out.push(block(id, Some(label.into()), vec![text], vec![format!("{full}+9")]));
            }
            "network" => {
                let n = &v["network"];
                let (Some(down), Some(up)) = (num(&n["down"]), num(&n["up"])) else { continue };
                let d = format!("↓{}", format::compact_speed(down, speed, loc));
                let u = format!("↑{}", format::compact_speed(up, speed, loc));
                let (lines, templates) = if prefs.upload_first {
                    (vec![u, d], vec!["↑0000K".into(), "↓0000K".into()])
                } else {
                    (vec![d, u], vec!["↓0000K".into(), "↑0000K".into()])
                };
                out.push(block(id, None, lines, templates));
            }
            "disk-usage" => {
                let d = &v["disk"];
                let Some(fraction) = num(&d["used_fraction"]) else { continue };
                if prefs.disk_style == "percent" {
                    usage_block(&mut out, id, "DSK", Some(fraction), None);
                } else {
                    let key = if prefs.disk_style == "free" { "available" } else { "used" };
                    if let Some(bytes) = num(&d[key]) {
                        out.push(block(id, Some("DSK".into()), vec![format::disk_size(bytes, false, loc)], vec!["1000 GB".into()]));
                    }
                }
            }
            "disk-activity" => {
                let d = &v["disk"];
                let (Some(r), Some(w)) = (num(&d["read"]), num(&d["write"])) else { continue };
                out.push(block(
                    id,
                    None,
                    vec![format!("R{}", format::compact_rate(r, loc)), format!("W{}", format::compact_rate(w, loc))],
                    vec!["R0000K".into(), "W0000K".into()],
                ));
            }
            "connected-devices" => {
                if let Some(c) = num(&v["usb"]["count"]) {
                    out.push(block(id, Some("USB".into()), vec![format!("{}", c as u64)], vec!["99".into()]));
                }
            }
            "power" => {
                if let Some(w) = num(&v["power"]["watts"]) {
                    out.push(block(id, Some("PWR".into()), vec![format::compact_watts(w)], vec!["99W".into()]));
                }
            }
            _ => {}
        }
    }
    out
}
```

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn locale(v: &Value) -> Locale {
        let s = |k: &str| v[k].as_str().unwrap().to_string();
        Locale {
            radix: s("radix").chars().next().unwrap(),
            percent: s("percent"),
            days_hours: s("days_hours"),
            hours_minutes: s("hours_minutes"),
            minutes: s("minutes"),
            remaining: s("remaining"),
        }
    }

    /// Numbers as f64, so `31` from JS equals `31.0` from Rust.
    fn norm(v: &Value) -> Value {
        match v {
            Value::Number(n) => json!(n.as_f64().unwrap()),
            Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
            Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect()),
            other => other.clone(),
        }
    }

    #[test]
    fn shared_vectors() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/vectors/monitor-readouts.json");
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for case in doc["cases"].as_array().unwrap() {
            let prefs: ReadoutPrefs = serde_json::from_value(case["prefs"].clone()).unwrap();
            let states: BTreeMap<String, Value> = serde_json::from_value(case["states"].clone()).unwrap();
            let values = readout_values(&states, &prefs);
            assert_eq!(norm(&values), norm(&case["values"]), "values of {}", case["name"]);
            let loc = locale(&doc["locales"][case["loc"].as_str().unwrap()]);
            let blocks: Vec<Block> = serde_json::from_value(case["blocks"].clone()).unwrap();
            assert_eq!(readout_blocks(&prefs, &values, &loc), blocks, "blocks of {}", case["name"]);
        }
    }

    #[test]
    fn levels_quantizing_and_icons() {
        assert_eq!(bar_level(0.69, 70, 90), "normal");
        assert_eq!(bar_level(0.70, 70, 90), "elevated");
        assert_eq!(bar_level(0.95, 70, 90), "critical");
        assert_eq!(quantize(Some(0.5)), Some(9));
        assert_eq!(quantize(None), None);
        assert_eq!(battery_icon(100, true), "battery-level-100-charged-symbolic");
        assert_eq!(battery_icon(42, false), "battery-level-50-symbolic");
        assert_eq!(battery_icon(5, true), "battery-level-0-charging-symbolic");
    }

    #[test]
    fn prefs_come_from_monitor_prefs() {
        let p = ReadoutPrefs::from_prefs(&MonitorPrefs::default());
        assert_eq!((p.appearance.as_str(), p.medium, p.high, p.combine), ("values", 70, 90, true));
    }
}
```

Run: `cargo test -p ubikit-core monitor::readouts` → 3 test PASS.

- [ ] **Step 7: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikit-core --all-targets -- -D warnings
make test-extension
npx --no-install eslint extension tests/extension
git add extension/ubikit@furkan.github.io/panel/system-model.js extension/ubikit@furkan.github.io/panel/graph-model.js \
  extension/ubikit@furkan.github.io/panel/lease-model.js extension/ubikit@furkan.github.io/panel/readout-model.js \
  crates/ubikit-core/src/monitor/readouts.rs tests/vectors/gen-monitor-readouts.js tests/vectors/monitor-readouts.json \
  tests/extension/readout-model.test.js tests/extension/graph-model.test.js tests/extension/system-model.test.js
git commit -m "feat(extension): add the System tab, graph, lease and readout models

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---
### Task 15: Eklenti — Sistem sekmesi, grafikler, ayrıntı görünümü

Spec §8.1–8.6, §8.8, §6.5 (kiralamalar), §14.5. Görev 14'ün saf modellerini Shell'e bağlar. Kod plan yazılırken depo dışı kopyada ESLint'ten temiz geçti ve **yalıtılmış başsız GNOME Shell 46'da** (`gnome-shell --headless --mode=user`, gerçek kaynaklarla `ubikitd`) çalıştırıldı: dört bölüm, açılır CPU satırı (çekirdek matrisi + uygulama listesi), ayrıntı görünümleri ve kapanınca kiralamaların bırakılması hatasız. Bulunan iki tuzak koda işlendi: `St` erişilebilir nesnesinde `set_description()` Atk.Action'ınkiyle çakışır (→ `accessible_description` özelliği); Clutter, doğal genişlik minimumdan küçükse süreci düşürür (→ Görev 16'da `min-width` CSS ile). Shell içinde çalışan kod gjs ile test edilemez; davranış saf modellerde (Görev 14) test edilir, burada elle duman yapılır. Görev 7–13, 17, 18 ile paralel çalışabilir (dosyalar ayrık). **Görev 16 bu görevden sonra** (`indicator.js`, `stylesheet.css` ortak).

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/graph.js`, `panel/system-widgets.js`, `panel/leases.js`, `panel/system.js`
- Create: `extension/ubikit@furkan.github.io/icons/ubikit-{cpu,gpu,memory,thermometer,usb}-symbolic.svg`
- Modify: `extension/ubikit@furkan.github.io/panel/indicator.js`, `extension/ubikit@furkan.github.io/dbus/client.js`, `extension/ubikit@furkan.github.io/stylesheet.css`

**Interfaces:**
- Consumes: Görev 14 — `graph-model.js` (`HistoryStore`, `ceilingFor`, `scaleLabel`, `coreLayout`, `ROW_HEIGHT`, `drawable`, `points`, `fillPolygon`), `lease-model.js` (`computeLeases`), `system-model.js` (`monitorPrefs`, `runningMonitors`, `presentMonitors`, `visibleSections`, `visibleBlocks`, `pickSection`, `structureKey`, renk/hap yardımcıları, `BLOCKS`, `SECTION_FEATURES`, `SECTION_ICONS`, `peripheralRows`, `selectVolume`, `powerBlockShown`); Görev 2 — `monitor-format.js`. Servis eylemleri (Görev 10/11/13): `watch {client, needs}`, `unwatch {client}`, `history` → `{seq, series: {name: [..]}}`, `retry`, `set_speed_unit {unit}`, `speed_test`, `eject {id}`, `eject_all`. Durum JSON anahtarları (Görev 10/11): `seq`, `point`, `usage`, `temperature`, `uptime`, `cores {groups[{kind,name,count}], usage[]}`, `apps[{key,name,app_id,value}]`, `gpus[{name,usage,temperature,asleep}]`, `access.{gpu_usage,disk_health,system_power}.state`, bellek `used/app/total/pressure/compressed/cached/swap_used`, ağ `down/up/session/addresses[{address,kind}]/speed_test{phase,down_mbps,up_mbps,latency_ms}`, disk `volumes[{id,name,fs,internal,ejectable,excluded,mount,used,total,available,read,write,session_read,session_written,smart}]/eject{busy,last}`, güç `battery{charge,temperature,flow_watts,time_to_empty,calculating,health,cycles}/adapter{watts,max_watts}/system_watts/system_source/peripherals/energy_apps`, `connected_devices` `count/devices[{name,vendor}]`.
- Produces (Görev 16 kullanır):
  - `UbikitClient.invoke(feature, action, args = {}, {quiet = false} = {})` — `quiet` hata balonunu bastırır, yalnız `console.debug`.
  - `LeaseManager(client)`: `set(client: 'panel'|'detail'|'topbar', needs: {feature: [need]})`, `resend()`, `destroy()`; yenileme 5 s (`topbar` 20 s).
  - `SystemView({client, extension, section, history, leases, closeMenu})`: `setPrefs(prefs)`, `update(states: Map)`, `setOpen(bool)`, `showDetail(kind)`, `destroy()`. Ayrıntı türleri: `cpu`, `gpu`, `memory`, `network`, `disk`, `battery`, `power`, `connected-devices`.
  - `UbikitIndicator`: `this._box` (simge kutusu), `this._monitorPrefs` (temiz tercih nesnesi), `this._leases`, `openDetail(kind)`; tercihler `_queuePrefs()` içinde okunur.
  - `graph.js`: `Sparkline`, `GraphBox`, `CoreMatrix`, `readAccent(parent) -> Clutter.Color`.
  - CSS: `.ubikit-system`, `.ubikit-graph-<seri>` (`-ubikit-graph-primary/secondary`), `.ubikit-bar-<renk>` (`-ubikit-bar-fill`), `.ubikit-pill-<sınıf>`, `.ubikit-tile-*`, `.ubikit-detail-*`.

- [ ] **Step 1: İstemci — sessiz çağrılar**

`extension/ubikit@furkan.github.io/dbus/client.js`:

Değişiklik 1 — bul:

```js
    }

    /** Parsed result, or null after reporting the error. */
    async invoke(feature, action, args = {}) {
        if (!this._proxy || this._versionMismatch())
            return null;
```

yerine:

```js
    }

    /**
     * Parsed result, or null after reporting the error. `quiet` calls (lease
     * renewals, history fetches) only log: a feature that just stopped must
     * not raise an error banner.
     */
    async invoke(feature, action, args = {}, {quiet = false} = {}) {
        if (!this._proxy || this._versionMismatch())
            return null;
```

Değişiklik 2 — bul:

```js
            if (this._destroyed)
                return null;
            this._report(messageOf(e));
            this._refreshAfterFailure();
```

yerine:

```js
            if (this._destroyed)
                return null;
            if (quiet) {
                console.debug(`Ubikit: ${feature}.${action}: ${messageOf(e)}`);
                return null;
            }
            this._report(messageOf(e));
            this._refreshAfterFailure();
```


- [ ] **Step 2: Özgün simgeler**

Adwaita/Yaru'da `processor`/`memory`/`temperature` simgeleri yok (doğrulama notları). 16×16, tek renk `#bebebe` (Shell sembolik renklendirir), Vorssaint'ten bağımsız çizim:

`extension/ubikit@furkan.github.io/icons/ubikit-cpu-symbolic.svg`:

```xml
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
  <path fill="#bebebe" d="M5 1h1v2h1.5V1h1v2H10V1h1v2h1a1 1 0 0 1 1 1v1h2v1h-2v1.5h2v1h-2V10h2v1h-2v1a1 1 0 0 1-1 1h-1v2h-1v-2H8.5v2h-1v-2H6v2H5v-2H4a1 1 0 0 1-1-1v-1H1v-1h2V8.5H1v-1h2V6H1V5h2V4a1 1 0 0 1 1-1h1zm-1 1.999V12h8V3.999zM6 6h4v4H6z"/>
</svg>
```

`extension/ubikit@furkan.github.io/icons/ubikit-gpu-symbolic.svg`:

```xml
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
  <path fill="#bebebe" d="M1 3h14v9H9v2H8v-2H4v2H3v-2H1zm1 1v7h12V4zm7.5 1a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5zm0 1a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3zM3 5h3v1H3zm0 2h3v1H3zm0 2h3v1H3z"/>
</svg>
```

`extension/ubikit@furkan.github.io/icons/ubikit-memory-symbolic.svg`:

```xml
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
  <path fill="#bebebe" d="M1 4h14v6h-1v2H2v-2H1zm1 1v4h1v2h10V9h1V5zm1 1h2v2H3zm3 0h2v2H6zm3 0h2v2H9zm3 0h1v2h-1zM4 10h1v1H4zm2 0h1v1H6zm2 0h1v1H8zm2 0h1v1h-1z"/>
</svg>
```

`extension/ubikit@furkan.github.io/icons/ubikit-thermometer-symbolic.svg`:

```xml
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
  <path fill="#bebebe" d="M8 1a2 2 0 0 1 2 2v6.27A3.5 3.5 0 1 1 6 9.27V3a2 2 0 0 1 2-2zm0 1a1 1 0 0 0-1 1v6.84l-.25.15a2.5 2.5 0 1 0 2.5 0L9 9.84V3a1 1 0 0 0-1-1zm-.5 3h1v5.55a1.5 1.5 0 1 1-1 0zM11 3h3v1h-3zm0 2h2v1h-2zm0 2h3v1h-3z"/>
</svg>
```

`extension/ubikit@furkan.github.io/icons/ubikit-usb-symbolic.svg`:

```xml
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
  <path fill="#bebebe" d="M8 0l2 3H8.5v7.3l2.5-1.5V7h-.5V5h2v2H12v2.37l-3.5 2.1v.6a1.75 1.75 0 1 1-1 0v-1.34L4 8.63V6.86a1 1 0 1 1 1 0v1.21l2.5 1.5V3H6zm0 13a.75.75 0 1 0 0 1.5A.75.75 0 0 0 8 13z"/>
</svg>
```


- [ ] **Step 3: `panel/graph.js`**

Kurallar: `vfunc_repaint` içinde `get_context()` → çizim → `cr.$dispose()`; `queue_repaint()` yalnız `mapped` iken (menü kapalıyken çizim yok); renkler tema düğümünden (`lookup_color('-ubikit-graph-primary')`), yoksa vurgu; vurgu `readAccent()` ile gizli `.slider`'dan (GNOME 46'da `-st-accent-color` yok). Ölçek etiketi grafiğe bindirilmiş `St.Label` (Plan kararı 9).

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Sparklines and the per-core matrix (spec §8.5), drawn with cairo in
// St.DrawingArea. Geometry comes from graph-model.js; colors come from the
// theme (`-ubikit-graph-primary`/`-secondary` on the series' style class),
// or from the accent color the view passes for accent series.
import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {coreLayout, drawable, fillPolygon, points, ROW_HEIGHT} from './graph-model.js';

const FALLBACK_ACCENT = new Clutter.Color({red: 0x35, green: 0x84, blue: 0xe4, alpha: 255});

function source(cr, color, alpha = 1) {
    cr.setSourceRGBA(color.red / 255, color.green / 255, color.blue / 255, (color.alpha / 255) * alpha);
}

function lookup(node, property, fallback) {
    const [found, color] = node.lookup_color(property, false);
    return found ? color : fallback;
}

/**
 * The theme's accent (GNOME 46 has no -st-accent-color): the slider fill
 * color of a hidden probe placed in `parent` (it must be on the stage).
 */
export function readAccent(parent) {
    const probe = new St.Widget({style_class: 'slider', visible: false});
    parent.add_child(probe);
    let color = FALLBACK_ACCENT;
    try {
        color = lookup(probe.get_theme_node(), '-barlevel-active-background-color', FALLBACK_ACCENT);
    } catch (e) {
        logError(e, 'Ubikit: cannot read the accent color');
    }
    probe.destroy();
    return color;
}

export const Sparkline = GObject.registerClass(
class UbikitSparkline extends St.DrawingArea {
    /**
     * @param {object} params
     * @param {string} params.series style class suffix (`cpu`, `net`, `disk`, …)
     * @param {number} params.height 30 in cards, 38 in the detail view
     */
    _init({series, height = 30}) {
        super._init({style_class: `ubikit-graph ubikit-graph-${series}`, x_expand: true, height});
        this._primary = [];
        this._secondary = [];
        this._ceiling = 1;
        this._scale = false;
        this._accent = FALLBACK_ACCENT;
    }

    /** Values oldest first; the secondary series is a line only. */
    setData(primary, secondary, ceiling, scale, accent) {
        this._primary = primary ?? [];
        this._secondary = secondary ?? [];
        this._ceiling = ceiling;
        this._scale = scale;
        if (accent)
            this._accent = accent;
        if (this.mapped)
            this.queue_repaint();
    }

    vfunc_repaint() {
        const cr = this.get_context();
        const [width, height] = this.get_surface_size();
        const node = this.get_theme_node();
        const primary = lookup(node, '-ubikit-graph-primary', this._accent);
        const secondary = lookup(node, '-ubikit-graph-secondary', primary);
        cr.setLineWidth(1.5);
        if (drawable(this._primary)) {
            const pts = points(this._primary, width, height, this._ceiling);
            const area = fillPolygon(pts, height);
            cr.moveTo(area[0].x, area[0].y);
            for (const p of area.slice(1))
                cr.lineTo(p.x, p.y);
            cr.closePath();
            source(cr, primary, 0.25);
            cr.fill();
            cr.moveTo(pts[0].x, pts[0].y);
            for (const p of pts.slice(1))
                cr.lineTo(p.x, p.y);
            source(cr, primary);
            cr.stroke();
        }
        if (drawable(this._secondary)) {
            const pts = points(this._secondary, width, height, this._ceiling);
            cr.moveTo(pts[0].x, pts[0].y);
            for (const p of pts.slice(1))
                cr.lineTo(p.x, p.y);
            source(cr, secondary);
            cr.stroke();
        }
        if (this._scale) {
            cr.setLineWidth(1);
            cr.setDash([3, 3], 0);
            source(cr, node.get_foreground_color(), 0.35);
            cr.moveTo(0, 0.5);
            cr.lineTo(width, 0.5);
            cr.stroke();
            cr.setDash([], 0);
        }
        cr.$dispose();
    }
});

/** A sparkline with its scale label in the top-left corner (an St.Label, like the Shell's own overlays). */
export const GraphBox = GObject.registerClass(
class UbikitGraphBox extends St.Widget {
    _init({series, height = 30}) {
        super._init({layout_manager: new Clutter.BinLayout(), x_expand: true, style_class: 'ubikit-graph-box'});
        this.graph = new Sparkline({series, height});
        this._label = new St.Label({style_class: 'ubikit-graph-scale', x_align: Clutter.ActorAlign.START,
            y_align: Clutter.ActorAlign.START, visible: false});
        this.add_child(this.graph);
        this.add_child(this._label);
    }

    /** `scaleText` null hides the scale (setting off). */
    setData(primary, secondary, ceiling, scaleText, accent) {
        const drawn = drawable(primary) || drawable(secondary);
        this.visible = drawn;
        this._label.visible = drawn && scaleText !== null;
        if (scaleText !== null)
            this._label.text = scaleText;
        this.graph.setData(primary, secondary, ceiling, scaleText !== null, accent);
    }
});

export const CoreMatrix = GObject.registerClass(
class UbikitCoreMatrix extends St.DrawingArea {
    _init() {
        super._init({style_class: 'ubikit-core-matrix', x_align: Clutter.ActorAlign.START});
        this._layout = coreLayout([]);
        this._usage = [];
        this._accent = FALLBACK_ACCENT;
    }

    /** `usage` is ordered group by group, like the service sends it; null = no change counted. */
    setCores(groups, usage, accent) {
        this._layout = coreLayout(groups);
        this._usage = usage ?? [];
        if (accent)
            this._accent = accent;
        this.set_size(this._layout.width, this._layout.height);
        if (this.mapped)
            this.queue_repaint();
    }

    vfunc_repaint() {
        const cr = this.get_context();
        const fg = this.get_theme_node().get_foreground_color();
        this._layout.bars.forEach((b, i) => {
            const u = this._usage[i];
            source(cr, fg, 0.12);
            cr.rectangle(b.x, b.y, b.width, ROW_HEIGHT);
            cr.fill();
            if (u === null || u === undefined) {
                cr.setLineWidth(1);
                cr.setDash([2, 2], 0);
                source(cr, fg, 0.5);
                cr.moveTo(b.x, b.y + ROW_HEIGHT / 2 + 0.5);
                cr.lineTo(b.x + b.width, b.y + ROW_HEIGHT / 2 + 0.5);
                cr.stroke();
                cr.setDash([], 0);
                return;
            }
            const h = Math.round(Math.min(Math.max(u, 0), 1) * ROW_HEIGHT);
            source(cr, this._accent);
            cr.rectangle(b.x, b.y + ROW_HEIGHT - h, b.width, h);
            cr.fill();
        });
        cr.$dispose();
    }
});
```

- [ ] **Step 4: `panel/system-widgets.js`**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Small building blocks of the System tab (spec §8.3, §8.4).
import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';
import Pango from 'gi://Pango';
import Shell from 'gi://Shell';
import St from 'gi://St';

const ICON_FALLBACK = 'application-x-executable-symbolic';

/** A label that never shrinks below its text; `selectable` for addresses. */
export function label(text, styleClass, params = {}) {
    const l = new St.Label({text: text ?? '', style_class: styleClass ?? '', y_align: Clutter.ActorAlign.CENTER, ...params});
    l.clutter_text.ellipsize = Pango.EllipsizeMode.END;
    return l;
}

export function hbox(styleClass = '', params = {}) {
    return new St.BoxLayout({style_class: styleClass, x_expand: true, ...params});
}

export function vbox(styleClass = '', params = {}) {
    return new St.BoxLayout({vertical: true, style_class: styleClass, x_expand: true, ...params});
}

export function spacer() {
    return new St.Widget({x_expand: true});
}

/** A rounded usage bar; the fill color comes from `ubikit-bar-<color>`. */
export const CapsuleBar = GObject.registerClass(
class UbikitCapsuleBar extends St.DrawingArea {
    _init(height = 6) {
        super._init({style_class: 'ubikit-capsule', x_expand: true, height, y_align: Clutter.ActorAlign.CENTER});
        this._fraction = 0;
        this._color = 'accent';
        this._accent = null;
    }

    update(fraction, color, accent) {
        const f = Math.min(Math.max(fraction ?? 0, 0), 1);
        if (f === this._fraction && color === this._color && accent === this._accent)
            return;
        if (color !== this._color) {
            this.remove_style_class_name(`ubikit-bar-${this._color}`);
            this.add_style_class_name(`ubikit-bar-${color}`);
        }
        this._fraction = f;
        this._color = color;
        this._accent = accent;
        if (this.mapped)
            this.queue_repaint();
    }

    vfunc_repaint() {
        const cr = this.get_context();
        const [w, h] = this.get_surface_size();
        const node = this.get_theme_node();
        const fg = node.get_foreground_color();
        const [found, fill] = node.lookup_color('-ubikit-bar-fill', false);
        const c = found ? fill : this._accent ?? fg;
        const r = h / 2;
        const capsule = width => {
            if (width <= 0)
                return;
            cr.newSubPath();
            cr.arc(r, r, r, Math.PI / 2, Math.PI * 3 / 2);
            cr.arc(Math.max(width - r, r), r, r, -Math.PI / 2, Math.PI / 2);
            cr.closePath();
        };
        cr.setSourceRGBA(fg.red / 255, fg.green / 255, fg.blue / 255, 0.15);
        capsule(w);
        cr.fill();
        cr.setSourceRGBA(c.red / 255, c.green / 255, c.blue / 255, c.alpha / 255);
        capsule(Math.max(Math.round(w * this._fraction), this._fraction > 0 ? h : 0));
        cr.fill();
        cr.$dispose();
    }
});

/** A colored pill: good / warning / critical / unknown. */
export function pill(text, cls) {
    return label(text, `ubikit-pill ubikit-pill-${cls}`);
}

export function setPill(widget, text, cls) {
    widget.text = text;
    widget.style_class = `ubikit-pill ubikit-pill-${cls}`;
}

/** `[chevron] label [bar] value`; clicking toggles the row's list. */
export const UsageRow = GObject.registerClass({
    Signals: {'toggled': {param_types: [GObject.TYPE_BOOLEAN]}},
}, class UbikitUsageRow extends St.Button {
    _init(title) {
        const box = hbox('ubikit-usage-row');
        super._init({child: box, x_expand: true, can_focus: true, style_class: 'ubikit-row-button'});
        this._expanded = false;
        this._chevron = new St.Icon({icon_name: 'pan-end-symbolic', style_class: 'ubikit-chevron'});
        this._title = label(title, 'ubikit-usage-label');
        this.bar = new CapsuleBar();
        this._value = label('', 'ubikit-usage-value', {x_align: Clutter.ActorAlign.END});
        box.add_child(this._chevron);
        box.add_child(this._title);
        box.add_child(this.bar);
        box.add_child(this._value);
        this.connect('clicked', () => this.setExpanded(!this._expanded, true));
    }

    get expanded() {
        return this._expanded;
    }

    setExpanded(on, notify = false) {
        this._expanded = on;
        this._chevron.icon_name = on ? 'pan-down-symbolic' : 'pan-end-symbolic';
        if (notify)
            this.emit('toggled', on);
    }

    /** `fraction` null: an em dash and no bar. */
    update(fraction, text, color, accent) {
        this._value.text = text;
        this.bar.visible = fraction !== null && fraction !== undefined;
        if (this.bar.visible)
            this.bar.update(fraction, color, accent);
    }
});

/** `label …… value` with an optional subtitle under the label. */
export class KeyValueRow {
    constructor(title, styleClass = 'ubikit-kv') {
        this.actor = vbox(styleClass);
        const line = hbox();
        this._title = label(title, 'ubikit-kv-label');
        this._value = label('', 'ubikit-kv-value', {x_align: Clutter.ActorAlign.END, x_expand: true});
        this._subtitle = label('', 'ubikit-secondary ubikit-kv-subtitle', {visible: false});
        line.add_child(this._title);
        line.add_child(this._value);
        this.actor.add_child(line);
        this.actor.add_child(this._subtitle);
    }

    update(value, subtitle = null) {
        this._value.text = value ?? '–';
        this._subtitle.visible = subtitle !== null && subtitle !== '';
        if (this._subtitle.visible)
            this._subtitle.text = subtitle;
    }

    setTitle(text) {
        this._title.text = text;
    }
}

/** Two equal tiles (CPU / GPU temperatures). */
export class Tile {
    constructor(iconName, gicon, title) {
        this.actor = vbox('ubikit-tile');
        const top = hbox();
        top.add_child(new St.Icon({icon_name: iconName ?? null, gicon: gicon ?? null, style_class: 'ubikit-tile-icon'}));
        top.add_child(label(title, 'ubikit-tile-label'));
        this._value = label('–', 'ubikit-tile-value');
        this.actor.add_child(top);
        this.actor.add_child(this._value);
    }

    update(text) {
        this._value.text = text;
    }
}

function appIcon(item) {
    const system = Shell.AppSystem.get_default();
    if (item.key === 'kernel')
        return {gicon: null, icon_name: 'ubikit-cpu-symbolic'};
    const app = item.app_id
        ? system.lookup_app(`${item.app_id}.desktop`) ?? system.lookup_heuristic_basename(item.app_id)
        : null;
    return app ? {gicon: app.get_icon(), app} : {icon_name: ICON_FALLBACK};
}

/**
 * Apps by usage (§8.4). `format(value)` gives the right-hand text;
 * clicking an app row brings the app forward and closes the menu.
 */
export class AppList {
    constructor({emptyText, measuringText, format, onActivate}) {
        this.actor = vbox('ubikit-app-list');
        this._emptyText = emptyText;
        this._measuringText = measuringText;
        this._format = format;
        this._onActivate = onActivate;
        this._key = null;
        this._values = [];
    }

    update(apps) {
        const items = apps?.items ?? [];
        const key = JSON.stringify([apps?.measuring === true, items.map(i => i.key)]);
        if (key !== this._key) {
            this._key = key;
            this._rebuild(apps?.measuring === true, items);
        }
        items.forEach((item, i) => {
            if (this._values[i])
                this._values[i].text = this._format(item.value);
        });
    }

    _rebuild(measuring, items) {
        this.actor.destroy_all_children();
        this._values = [];
        if (measuring || items.length === 0) {
            this.actor.add_child(label(measuring ? this._measuringText : this._emptyText, 'ubikit-secondary'));
            return;
        }
        for (const item of items) {
            const row = hbox('ubikit-app-row');
            const {gicon, icon_name: iconName, app} = appIcon(item);
            row.add_child(new St.Icon({gicon: gicon ?? null, icon_name: iconName ?? null, icon_size: 16, style_class: 'ubikit-app-icon'}));
            const name = label(item.name, 'ubikit-app-name', {x_expand: true});
            name.clutter_text.ellipsize = Pango.EllipsizeMode.MIDDLE;
            row.add_child(name);
            const value = label(this._format(item.value), 'ubikit-app-value');
            row.add_child(value);
            this._values.push(value);
            if (app) {
                const button = new St.Button({child: row, x_expand: true, style_class: 'ubikit-row-button', can_focus: true});
                button.connect('clicked', () => this._onActivate(app));
                this.actor.add_child(button);
            } else {
                this.actor.add_child(row);
            }
        }
    }
}

/** "Access needed · Settings…" under a value only a grant can give (§9.5). */
export function accessNote(text, onClick) {
    const button = new St.Button({label: text, style_class: 'ubikit-access-note', x_align: Clutter.ActorAlign.START, can_focus: true});
    button.connect('clicked', () => onClick());
    return button;
}

/** A thin separator between blocks. */
export function divider() {
    return new St.Widget({style_class: 'ubikit-divider', x_expand: true});
}
```

- [ ] **Step 5: `panel/leases.js`**

Kiralama yenileyicileri: `panel`/`detail` 5 s, `topbar` 20 s (TTL 15/60 s). Çağrılar `quiet` — duran özellik hata balonu açmaz. Saf kısım `lease-model.js`'tedir (Görev 14).

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Keeps the service's consumer leases alive (spec §6.5): `watch` when a
// surface starts showing a feature, renewal every 5 s (20 s for the top
// bar) while it does, `unwatch` when it stops. Needs come from
// lease-model.js.
import GLib from 'gi://GLib';

const RENEW_SECONDS = {panel: 5, detail: 5, topbar: 20};

function same(a, b) {
    return JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
}

export class LeaseManager {
    constructor(client) {
        this._client = client;
        this._wanted = {panel: {}, detail: {}, topbar: {}};
        this._timers = {panel: 0, detail: 0, topbar: 0};
    }

    _call(feature, action, args) {
        // Quiet: a feature that just stopped must not raise an error banner.
        this._client?.invoke(feature, action, args, {quiet: true});
    }

    /** `needs` maps feature → needs for one client (`panel`, `detail`, `topbar`). */
    set(client, needs) {
        const old = this._wanted[client];
        this._wanted[client] = needs;
        for (const feature of Object.keys(old)) {
            if (!(feature in needs))
                this._call(feature, 'unwatch', {client});
        }
        for (const [feature, list] of Object.entries(needs)) {
            if (!same(old[feature], list))
                this._call(feature, 'watch', {client, needs: list});
        }
        const active = Object.keys(needs).length > 0;
        if (active && !this._timers[client]) {
            this._timers[client] = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, RENEW_SECONDS[client], () => {
                for (const [feature, list] of Object.entries(this._wanted[client]))
                    this._call(feature, 'watch', {client, needs: list});
                return GLib.SOURCE_CONTINUE;
            });
        } else if (!active && this._timers[client]) {
            GLib.source_remove(this._timers[client]);
            this._timers[client] = 0;
        }
    }

    /** After the service restarted: every lease again. */
    resend() {
        for (const [client, needs] of Object.entries(this._wanted)) {
            for (const [feature, list] of Object.entries(needs))
                this._call(feature, 'watch', {client, needs: list});
        }
    }

    destroy() {
        for (const client of Object.keys(this._wanted))
            this.set(client, {});
        this._client = null;
    }
}
```

- [ ] **Step 6: `panel/system.js`**

Yapı anahtarı (`structureKey` + bölüm/ayrıntı/açılır satırlar/seçili disk/hata durumu) değişmedikçe yeniden kurulmaz; değerler `_refreshers` ile yerinde güncellenir (§8.8). Uygulama yüzdeleri tek ondalık (§4.14). En yüksek boy çalışma alanının %70'i iç `St.ScrollView`'a verilir (menünün kendi `max-height`'ı her açılışta ezilir). Hata durumundaki özelliğin bölümü görünür kalır (`presentMonitors`) ve "Tekrar dene" gösterir.

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// The System tab (spec §8.2–§8.6): a section bar, the blocks of one section
// and the detail view. Rebuilt only when its structure changes; values and
// graphs update in place.
/* global global */
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import St from 'gi://St';
import Shell from 'gi://Shell';

import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {ceilingFor, scaleLabel} from './graph-model.js';
import {CoreMatrix, GraphBox, readAccent} from './graph.js';
import {computeLeases} from './lease-model.js';
import * as F from './monitor-format.js';
import {
    BLOCKS, chargeColor, diskColor, peripheralRows, pickSection, powerBlockShown, presentMonitors, pressureClass,
    runningMonitors, SECTION_FEATURES, SECTION_ICONS, selectVolume, structureKey, usageColor, visibleBlocks,
    visibleSections,
} from './system-model.js';
import {
    AppList, accessNote, CapsuleBar, divider, hbox, KeyValueRow, label, pill, setPill, spacer, Tile, UsageRow, vbox,
} from './system-widgets.js';

const SECTION_NAMES = {
    system: () => _('System'),
    network: () => _('Network'),
    disk: () => _('Disks'),
    power: () => _('Power'),
};

const MONITORS = ['monitor_cpu', 'monitor_gpu', 'monitor_memory', 'monitor_network', 'monitor_disk',
    'monitor_power'];

function fmt(template, value) {
    return template.replace('%s', () => value);
}

export class SystemView {
    /**
     * @param {object} params
     * @param {object} params.client UbikitClient
     * @param {object} params.extension the Extension (icon paths)
     * @param {object} params.section PopupMenuSection that hosts the tab
     * @param {object} params.history HistoryStore
     * @param {object} params.leases LeaseManager
     * @param {Function} params.closeMenu closes the Ubikit menu
     */
    constructor({client, extension, section, history, leases, closeMenu}) {
        this._client = client;
        this._extension = extension;
        this._section = section;
        this._history = history;
        this._leases = leases;
        this._closeMenu = closeMenu;
        this._states = new Map();
        this._prefs = null;
        this._open = false;
        this._chosen = 'system';
        this._detail = null;
        this._expanded = {cpu: false, gpu: false, memory: false, energy: false};
        this._volume = null;
        this._fetching = new Set();
        this._key = null;
        this._refreshers = [];
        this._accent = null;

        this._item = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false, style_class: 'ubikit-system-item'});
        this._box = vbox('ubikit-system');
        this._scroll = new St.ScrollView({
            child: this._box, x_expand: true,
            hscrollbar_policy: St.PolicyType.NEVER, vscrollbar_policy: St.PolicyType.AUTOMATIC,
        });
        this._item.add_child(this._scroll);
        this._section.addMenuItem(this._item);
    }

    get loc() {
        return {radix: F.regionRadix(), percent: _('{}%'), days_hours: _('{}d {}h'), hours_minutes: _('{}h {}min'),
            minutes: _('{}min'), remaining: _('{}h {}m')};
    }

    _gicon(name) {
        return Gio.icon_new_for_string(`${this._extension.path}/icons/${name}.svg`);
    }

    _icon(name, styleClass = 'ubikit-block-icon') {
        return name.startsWith('ubikit-')
            ? new St.Icon({gicon: this._gicon(name), style_class: styleClass})
            : new St.Icon({icon_name: name, style_class: styleClass});
    }

    setPrefs(prefs) {
        this._prefs = prefs;
        this._key = null;
        this._render();
    }

    /** Live states; also feeds the graph history. */
    update(states) {
        this._states = states;
        for (const id of MONITORS) {
            const s = states.get(id);
            if (s?.status !== 'running') {
                this._history.forget(id);
                continue;
            }
            if (this._history.applyState(id, s))
                this._fetchHistory(id);
        }
        this._render();
    }

    async _fetchHistory(id) {
        if (this._fetching.has(id))
            return;
        this._fetching.add(id);
        const h = await this._client?.invoke(id, 'history', {}, {quiet: true});
        this._fetching.delete(id);
        if (h) {
            this._history.replace(id, h);
            this._refresh();
        }
    }

    setOpen(open) {
        this._open = open;
        if (!open)
            this._detail = null;
        this._key = null;
        this._render();
    }

    /** Opens on a metric's detail view (separate readouts, Connected Devices row). */
    showDetail(kind) {
        this._detail = kind;
        this._key = null;
        this._render();
    }

    destroy() {
        this._leases?.set('panel', {});
        this._leases?.set('detail', {});
        this._client = null;
        this._leases = null;
    }

    _syncLeases(section) {
        if (!this._leases || !this._prefs)
            return;
        const leases = computeLeases({
            running: runningMonitors(this._states), prefs: this._prefs, section: this._open ? section : null,
            expanded: this._expanded, detail: this._open ? this._detail : null, readouts: [],
        });
        this._leases.set('panel', leases.panel);
        this._leases.set('detail', leases.detail);
    }

    _render() {
        if (!this._prefs)
            return;
        const running = runningMonitors(this._states);
        const visible = visibleSections(presentMonitors(this._states), this._prefs);
        const section = pickSection(visible, this._chosen);
        const blocks = section ? visibleBlocks(section, this._prefs, running) : [];
        const errors = MONITORS.concat('connected_devices').map(id => this._states.get(id)?.status === 'error');
        const key = JSON.stringify([section, visible, this._detail, this._expanded, this._volume, errors,
            this._open, structureKey(section, blocks, this._states)]);
        if (key !== this._key) {
            this._key = key;
            this._rebuild(visible, section, blocks);
        }
        this._refresh();
        this._syncLeases(section);
    }

    _refresh() {
        if (!this._accent && this._box.get_stage())
            this._accent = readAccent(this._box);
        for (const r of this._refreshers)
            r();
    }

    _rebuild(visible, section, blocks) {
        this._box.destroy_all_children();
        this._refreshers = [];
        this._accent = null;
        this._applyMaxHeight();
        if (this._detail) {
            this._buildDetail(this._detail);
            return;
        }
        if (!section) {
            const empty = new St.Button({label: _('Install features from the Features hub…'), style_class: 'ubikit-link', can_focus: true});
            empty.connect('clicked', () => this._client?.openSettings('hub'));
            this._box.add_child(empty);
            return;
        }
        if (visible.length > 1)
            this._box.add_child(this._sectionBar(visible, section));
        const errors = SECTION_FEATURES[section].map(id => this._errorBlock(id)).filter(Boolean);
        for (const e of errors)
            this._box.add_child(e);
        if (section !== 'system' && errors.length > 0)
            return;
        let first = errors.length === 0;
        for (const block of blocks) {
            const built = this._buildBlock(section, block);
            if (!built)
                continue;
            if (!first)
                this._box.add_child(divider());
            first = false;
            this._box.add_child(built);
        }
    }

    /** 70 % of the work area at most; the menu's own max-height is reset on every open. */
    _applyMaxHeight() {
        const area = Main.layoutManager.getWorkAreaForMonitor(Main.layoutManager.primaryIndex);
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        this._scroll.style = `max-height: ${Math.round(0.7 * area.height / scale)}px;`;
    }

    _sectionBar(visible, section) {
        const bar = hbox('ubikit-section-bar');
        for (const s of visible) {
            const button = new St.Button({
                child: this._icon(SECTION_ICONS[s], 'ubikit-section-icon'),
                style_class: s === section ? 'button ubikit-section ubikit-section-active' : 'button ubikit-section',
                accessible_name: SECTION_NAMES[s](), x_expand: true, can_focus: true,
            });
            button.connect('clicked', () => {
                this._chosen = s;
                this._render();
            });
            bar.add_child(button);
        }
        return bar;
    }

    /** A feature in the error state shows its message and "Try again" (Phase 0 rule). */
    _errorBlock(id) {
        const s = this._states.get(id);
        if (s?.status !== 'error')
            return null;
        const box = vbox('ubikit-block');
        box.add_child(label(s.message ?? '', 'ubikit-warning-text'));
        const retry = new St.Button({label: _('Try again'), style_class: 'button', x_align: Clutter.ActorAlign.START});
        retry.connect('clicked', () => this._client?.invoke(id, 'retry'));
        box.add_child(retry);
        return box;
    }

    _graph(series, primary, secondary, height = 30) {
        const box = new GraphBox({series, height});
        const refresh = () => {
            const a = this._history.values(primary);
            const b = secondary ? this._history.values(secondary) : [];
            const on = this._graphOn(series);
            box.visible = on;
            if (!on)
                return;
            const ceiling = ceilingFor(primary, a.concat(b), this._prefs.speed_unit);
            const text = this._prefs.graph_scale ? scaleLabel(primary, ceiling, this._prefs.speed_unit, this.loc) : null;
            box.setData(a, b, ceiling, text, this._accent);
        };
        this._refreshers.push(refresh);
        return box;
    }

    _graphOn(series) {
        const g = this._prefs.graphs;
        return {cpu: g.cpu, gpu: g.gpu, memory: g.memory, net: g.network, disk: g.disk, power: g.power, battery: g.battery}[series] ?? true;
    }

    /**
     * A list of key/value rows that is rebuilt only when its titles change
     * and otherwise updated in place (§8.8). Returns `update(pairs)`.
     */
    _kvList(box) {
        let titles = null;
        let rows = [];
        return pairs => {
            const next = JSON.stringify(pairs.map(([k]) => k));
            if (next !== titles) {
                titles = next;
                box.destroy_all_children();
                rows = pairs.map(([k]) => {
                    const r = new KeyValueRow(k);
                    box.add_child(r.actor);
                    return r;
                });
            }
            pairs.forEach(([, v], i) => rows[i].update(v));
        };
    }

    _title(text, extra = null) {
        const row = hbox('ubikit-block-title-row');
        row.add_child(label(text, 'ubikit-block-title', {x_expand: true}));
        if (extra)
            row.add_child(extra);
        return row;
    }

    /** One decimal for app shares: "49.8%" (§4.14). */
    _appPercent(v) {
        const text = (Math.round(v * 10) / 10).toFixed(1);
        const loc = this.loc;
        return loc.percent.replace('{}', () => (loc.radix === '.' ? text : text.replace('.', () => loc.radix)));
    }

    _buildBlock(section, block) {
        const builders = {
            'system:temps': () => this._temps(),
            'system:usage': () => this._usage(),
            'system:memory': () => this._memory(),
            'system:uptime': () => this._uptime(),
            'system:connected-devices': () => this._devices(),
            'network:speed': () => this._speed(),
            'network:totals': () => this._totals(),
            'network:addresses': () => this._addresses(),
            'network:test': () => this._speedTest(),
            'disk:usage': () => this._diskUsage(),
            'disk:activity': () => this._diskActivity(),
            'disk:smart': () => this._smart(),
            'disk:protection': () => this._protection(),
            'disk:tools': () => this._tools(),
        };
        if (section === 'power')
            return this._powerBlock(block);
        return builders[`${section}:${block}`]?.() ?? null;
    }

    // ---- System -----------------------------------------------------------

    _temps() {
        const cpu = this._states.get('monitor_cpu');
        const gpu = this._states.get('monitor_gpu');
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('Temperatures')));
        const row = hbox('ubikit-tiles');
        const tiles = [];
        if (cpu?.status === 'running')
            tiles.push(['monitor_cpu', new Tile(null, this._gicon('ubikit-thermometer-symbolic'), 'CPU')]);
        if (gpu?.status === 'running')
            tiles.push(['monitor_gpu', new Tile(null, this._gicon('ubikit-gpu-symbolic'), 'GPU')]);
        for (const [, t] of tiles)
            row.add_child(t.actor);
        const none = label(_('Sensors unavailable on this computer'), 'ubikit-secondary', {visible: false});
        box.add_child(row);
        box.add_child(none);
        this._refreshers.push(() => {
            let known = false;
            for (const [id, tile] of tiles) {
                const s = this._states.get(id);
                const asleep = id === 'monitor_gpu' && (s?.gpus ?? []).length > 0 && s.gpus.every(g => g.asleep);
                const t = s?.temperature;
                known ||= t !== null && t !== undefined;
                tile.update(asleep ? _('Asleep') : t === null || t === undefined ? '–' : F.temperature(t, this._prefs.temperature_unit));
            }
            row.visible = known;
            none.visible = !known;
        });
        return box;
    }

    _usage() {
        const box = vbox('ubikit-block');
        const monitorApp = Shell.AppSystem.get_default().lookup_app('org.gnome.SystemMonitor.desktop');
        let open = null;
        if (monitorApp) {
            open = new St.Button({child: new St.Icon({icon_name: 'utilities-system-monitor-symbolic', fallback_icon_name: 'computer-symbolic', style_class: 'popup-menu-icon'}),
                style_class: 'ubikit-icon-button', accessible_name: _('Open System Monitor'), can_focus: true});
            open.connect('clicked', () => {
                monitorApp.activate();
                this._closeMenu();
            });
        }
        box.add_child(this._title(_('Hardware usage'), open));
        const hidden = new Set(this._prefs.hidden);
        const rows = [
            ['cpu', 'monitor_cpu', 'CPU', _('Apps using CPU')],
            ['gpu', 'monitor_gpu', 'GPU', _('Apps using GPU')],
        ];
        for (const [key, id, name, appsTitle] of rows) {
            if (hidden.has(`system:${key}`) || this._states.get(id)?.status !== 'running')
                continue;
            const row = new UsageRow(name);
            row.setExpanded(this._expanded[key]);
            row.connect('toggled', (_row, on) => {
                this._expanded[key] = on;
                this._render();
            });
            box.add_child(row);
            box.add_child(this._graph(key, key));
            const note = key === 'gpu' ? label('', 'ubikit-secondary', {visible: false}) : null;
            if (note)
                box.add_child(note);
            const more = vbox('ubikit-indent', {visible: this._expanded[key]});
            let matrix = null;
            let matrixTitle = null;
            if (key === 'cpu' && !hidden.has('system:cpu-cores')) {
                matrixTitle = label('', 'ubikit-secondary', {accessible_name: _('Logical CPU cores')});
                matrix = new CoreMatrix();
                // A property, not set_description(): StWidgetAccessible also
                // implements Atk.Action, whose set_description takes two arguments.
                const accessible = matrix.get_accessible();
                if (accessible) {
                    accessible.accessible_description =
                        _('Each bar is one logical core. Fill height shows usage, not remaining performance.');
                }
                more.add_child(matrixTitle);
                more.add_child(matrix);
            }
            more.add_child(label(appsTitle, 'ubikit-list-title'));
            const apps = new AppList({
                emptyText: _('No significant use right now'), measuringText: _('Measuring…'),
                format: v => this._appPercent(v),
                onActivate: app => {
                    app.activate();
                    this._closeMenu();
                },
            });
            more.add_child(apps.actor);
            box.add_child(more);
            this._refreshers.push(() => {
                const s = this._states.get(id);
                const u = s?.usage;
                const known = u !== null && u !== undefined;
                row.update(known ? u : null, known ? F.percent(u, this.loc) : '–', known ? usageColor(u) : 'accent', this._accent);
                if (note) {
                    const unavailable = s?.access?.gpu_usage?.state === 'unavailable';
                    note.visible = unavailable && !known;
                    note.text = _('This driver does not report GPU usage. Temperature is shown.');
                }
                if (matrix && s?.cores) {
                    matrixTitle.text = s.cores.groups.map(g => `${g.name} ×${g.count}`).join(' · ');
                    matrix.setCores(s.cores.groups, s.cores.usage, this._accent);
                }
                apps.update(s?.apps);
            });
        }
        return box;
    }

    _memory() {
        const box = vbox('ubikit-block');
        const head = new St.Button({x_expand: true, can_focus: true, style_class: 'ubikit-row-button'});
        const line = hbox();
        const chevron = new St.Icon({icon_name: this._expanded.memory ? 'pan-down-symbolic' : 'pan-end-symbolic', style_class: 'ubikit-chevron'});
        line.add_child(chevron);
        line.add_child(label(_('Memory'), 'ubikit-block-title'));
        line.add_child(label(_('Pressure'), 'ubikit-secondary'));
        const pressure = pill('–', 'unknown');
        line.add_child(pressure);
        line.add_child(spacer());
        const value = label('', 'ubikit-kv-value');
        line.add_child(value);
        head.set_child(line);
        head.connect('clicked', () => {
            this._expanded.memory = !this._expanded.memory;
            this._render();
        });
        box.add_child(head);
        const compressed = new KeyValueRow(_('Compressed'), 'ubikit-kv ubikit-indent');
        const cached = new KeyValueRow(_('Cached files'), 'ubikit-kv ubikit-indent');
        const swap = new KeyValueRow(_('Swap used'), 'ubikit-kv ubikit-indent');
        for (const r of [compressed, cached, swap])
            box.add_child(r.actor);
        const app = this._prefs.memory_metric === 'app';
        box.add_child(this._graph('memory', app ? 'memory_app' : 'memory'));
        const more = vbox('ubikit-indent', {visible: this._expanded.memory});
        more.add_child(label(_('Apps using memory'), 'ubikit-list-title'));
        const apps = new AppList({
            emptyText: _('No significant use right now'), measuringText: _('Measuring…'),
            format: v => F.bytes(v, this.loc),
            onActivate: a => {
                a.activate();
                this._closeMenu();
            },
        });
        more.add_child(apps.actor);
        box.add_child(more);
        const names = {normal: _('Normal'), caution: _('Caution'), critical: _('Critical')};
        this._refreshers.push(() => {
            const s = this._states.get('monitor_memory') ?? {};
            setPill(pressure, names[s.pressure] ?? '–', pressureClass(s.pressure));
            const used = app ? s.app : s.used;
            value.text = s.total ? `${F.bytes(used, this.loc)} / ${F.bytes(s.total, this.loc)}` : '–';
            compressed.actor.visible = s.compressed !== null && s.compressed !== undefined;
            compressed.update(F.bytes(s.compressed ?? 0, this.loc));
            cached.actor.visible = s.cached !== null && s.cached !== undefined;
            cached.update(F.bytes(s.cached ?? 0, this.loc));
            swap.actor.visible = s.swap_used !== null && s.swap_used !== undefined;
            swap.update(F.bytes(s.swap_used ?? 0, this.loc));
            apps.update(s.apps);
        });
        return box;
    }

    _uptime() {
        const row = hbox('ubikit-block');
        row.add_child(this._icon('preferences-system-time-symbolic'));
        const text = label('', null, {x_expand: true});
        row.add_child(text);
        this._refreshers.push(() => {
            const up = this._states.get('monitor_cpu')?.uptime;
            text.text = fmt(_('Up for %s'), up === null || up === undefined ? '–' : F.uptime(up, this.loc));
        });
        return row;
    }

    _devices() {
        const button = new St.Button({x_expand: true, can_focus: true, style_class: 'ubikit-row-button ubikit-block'});
        const row = hbox();
        row.add_child(this._icon('ubikit-usb-symbolic'));
        row.add_child(label(_('Connected Devices'), null, {x_expand: true}));
        const count = label('', 'ubikit-kv-value');
        row.add_child(count);
        row.add_child(new St.Icon({icon_name: 'go-next-symbolic', style_class: 'ubikit-chevron'}));
        button.set_child(row);
        button.connect('clicked', () => this.showDetail('connected-devices'));
        this._refreshers.push(() => {
            const n = this._states.get('connected_devices')?.count;
            count.text = n === null || n === undefined ? '–' : String(n);
        });
        return button;
    }

    // ---- Network ----------------------------------------------------------

    _speed() {
        const box = vbox('ubikit-block');
        const unit = new St.Button({label: this._prefs.speed_unit === 'bits' ? 'bit/s' : 'B/s', style_class: 'ubikit-unit-button', can_focus: true});
        unit.connect('clicked', () => this._client?.invoke('monitor_network', 'set_speed_unit',
            {unit: this._prefs.speed_unit === 'bits' ? 'bytes' : 'bits'}));
        const cols = hbox('ubikit-speed');
        const down = label('', 'ubikit-speed-value');
        const up = label('', 'ubikit-speed-value');
        const col = (arrow, title, value) => {
            const c = vbox();
            c.add_child(label(`${arrow} ${title}`, 'ubikit-secondary'));
            c.add_child(value);
            return c;
        };
        cols.add_child(col('↓', _('Download'), down));
        cols.add_child(col('↑', _('Upload'), up));
        cols.add_child(unit);
        box.add_child(cols);
        box.add_child(this._graph('net', 'net_down', 'net_up'));
        this._refreshers.push(() => {
            const s = this._states.get('monitor_network') ?? {};
            const text = v => (v === null || v === undefined ? _('Measuring…') : F.speed(v, this._prefs.speed_unit, this.loc));
            down.text = text(s.down);
            up.text = text(s.up);
        });
        return box;
    }

    _totals() {
        const row = new KeyValueRow(_('This session'), 'ubikit-kv ubikit-block');
        this._refreshers.push(() => {
            const t = this._states.get('monitor_network')?.session ?? {down: 0, up: 0};
            row.update(`↓ ${F.bytes(t.down, this.loc)}  ↑ ${F.bytes(t.up, this.loc)}`);
        });
        return row.actor;
    }

    _addresses() {
        const row = hbox('ubikit-block');
        row.add_child(label(_('Local IPv4'), null, {y_align: Clutter.ActorAlign.START}));
        const list = label('', 'ubikit-kv-value', {x_expand: true, x_align: Clutter.ActorAlign.END, reactive: true});
        list.clutter_text.selectable = true;
        list.clutter_text.line_wrap = true;
        row.add_child(list);
        const kinds = {wifi: _('Wi-Fi'), ethernet: _('Ethernet'), wwan: _('Mobile broadband')};
        this._refreshers.push(() => {
            const a = this._states.get('monitor_network')?.addresses ?? [];
            list.text = a.length ? a.map(x => (kinds[x.kind] ? `${x.address} (${kinds[x.kind]})` : x.address)).join('\n') : '–';
        });
        return row;
    }

    _speedTest() {
        const box = vbox('ubikit-block');
        const line = hbox();
        const button = new St.Button({label: _('Speed test'), style_class: 'button', can_focus: true});
        button.connect('clicked', () => this._client?.invoke('monitor_network', 'speed_test'));
        line.add_child(button);
        line.add_child(spacer());
        const result = label('', 'ubikit-kv-value');
        line.add_child(result);
        box.add_child(line);
        const note = label('', 'ubikit-secondary');
        box.add_child(note);
        box.add_child(label(_('Connects to speed.cloudflare.com'), 'ubikit-secondary ubikit-small'));
        this._refreshers.push(() => {
            const t = this._states.get('monitor_network')?.speed_test ?? {phase: 'idle'};
            const running = ['latency', 'download', 'upload'].includes(t.phase);
            button.reactive = !running;
            button.label = running ? _('Testing…') : t.phase === 'done' || t.phase === 'failed' ? _('Test again') : _('Speed test');
            result.text = t.phase === 'done' ? `↓ ${F.mbps(t.down_mbps, this.loc)}  ↑ ${F.mbps(t.up_mbps, this.loc)} Mbps` : '';
            note.visible = t.phase === 'done' || t.phase === 'failed';
            note.style_class = t.phase === 'failed' ? 'ubikit-warning-text' : 'ubikit-secondary';
            note.text = t.phase === 'failed' ? _('Test failed')
                : _('Latency: %d ms').replace('%d', () => (t.latency_ms === null || t.latency_ms === undefined ? '–' : String(t.latency_ms)));
        });
        return box;
    }

    // ---- Disks ------------------------------------------------------------

    _volumes() {
        return this._states.get('monitor_disk')?.volumes ?? [];
    }

    _selected() {
        const volumes = this._volumes();
        this._volume = selectVolume(volumes, this._volume);
        return volumes.find(v => v.id === this._volume) ?? null;
    }

    _diskUsage() {
        const box = vbox('ubikit-block');
        const volumes = this._volumes();
        if (volumes.length === 0) {
            box.add_child(label(_('No mounted disks found.'), 'ubikit-secondary'));
            return box;
        }
        if (volumes.length > 1) {
            const flow = new St.Widget({
                layout_manager: new Clutter.FlowLayout({orientation: Clutter.Orientation.HORIZONTAL, column_spacing: 6, row_spacing: 6}),
                x_expand: true, accessible_name: _('Select disk'),
            });
            for (const v of volumes) {
                const b = hbox();
                b.add_child(new St.Icon({icon_name: v.internal ? 'drive-harddisk-symbolic' : 'drive-removable-media-symbolic', style_class: 'popup-menu-icon'}));
                b.add_child(label(v.name));
                b.add_child(label(fmt(_('%s used'), F.percent(v.used / v.total, this.loc)), 'ubikit-secondary'));
                if (v.ejectable)
                    b.add_child(new St.Icon({icon_name: 'media-eject-symbolic', style_class: 'popup-menu-icon'}));
                const button = new St.Button({child: b, can_focus: true,
                    style_class: v.id === this._volume ? 'button ubikit-volume ubikit-volume-active' : 'button ubikit-volume'});
                button.connect('clicked', () => {
                    this._volume = v.id;
                    this._render();
                });
                flow.add_child(button);
            }
            box.add_child(flow);
        }
        const head = hbox();
        const name = label('', 'ubikit-block-title');
        const fs = label('', 'ubikit-badge');
        const where = label('', 'ubikit-secondary', {x_expand: true, x_align: Clutter.ActorAlign.END});
        head.add_child(name);
        head.add_child(fs);
        head.add_child(where);
        box.add_child(head);
        const capsule = new CapsuleBar();
        box.add_child(capsule);
        const line = hbox();
        const used = label('', null, {x_expand: true});
        const avail = label('', 'ubikit-secondary');
        line.add_child(used);
        line.add_child(avail);
        box.add_child(line);
        const total = label('', 'ubikit-secondary');
        box.add_child(total);
        this._refreshers.push(() => {
            const v = this._selected();
            if (!v)
                return;
            const f = v.used / v.total;
            name.text = v.name;
            fs.visible = Boolean(v.fs);
            fs.text = v.fs ?? '';
            where.text = v.internal ? _('Internal') : _('External');
            capsule.update(f, diskColor(f), this._accent);
            used.text = fmt(_('%s used'), F.percent(f, this.loc));
            avail.text = fmt(_('%s available'), F.diskSize(v.available, false, this.loc));
            total.text = `${F.diskSize(v.used, false, this.loc)} / ${F.diskSize(v.total, false, this.loc)}`;
        });
        return box;
    }

    _diskActivity() {
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('Live activity')));
        const read = new KeyValueRow(_('Read'), 'ubikit-kv ubikit-disk-read');
        const write = new KeyValueRow(_('Write'), 'ubikit-kv ubikit-disk-write');
        box.add_child(read.actor);
        box.add_child(write.actor);
        box.add_child(this._graph('disk', 'disk_read', 'disk_write'));
        const session = new KeyValueRow(_('This session'));
        box.add_child(session.actor);
        this._refreshers.push(() => {
            const v = this._selected();
            const rate = x => (x === null || x === undefined ? _('Measuring…') : F.bytesRate(x, this.loc));
            read.update(rate(v?.read));
            write.update(rate(v?.write));
            session.update(`↓ ${F.bytes(v?.session_read ?? 0, this.loc)}  ↑ ${F.bytes(v?.session_written ?? 0, this.loc)}`);
        });
        return box;
    }

    _smart() {
        const box = vbox('ubikit-block');
        box.add_child(this._title('SMART'));
        const rows = {
            status: new KeyValueRow(_('Status')),
            total_written: new KeyValueRow(_('Total written')),
            total_read: new KeyValueRow(_('Total read')),
            temperature: new KeyValueRow(_('Temperature')),
            health: new KeyValueRow(_('Health')),
            power_cycles: new KeyValueRow(_('Power cycles')),
            power_on_hours: new KeyValueRow(_('Power on hours')),
        };
        for (const r of Object.values(rows))
            box.add_child(r.actor);
        const none = label(_('SMART unavailable for this disk'), 'ubikit-secondary');
        box.add_child(none);
        const note = accessNote(_('Access needed · Settings…'), () => {
            this._client?.openSettings('monitor_disk');
            this._closeMenu();
        });
        box.add_child(note);
        const statusText = {verified: _('Verified'), failing: _('Failing')};
        this._refreshers.push(() => {
            const s = this._selected()?.smart ?? null;
            const values = s ? {
                status: statusText[s.status] ?? null,
                total_written: s.total_written === null ? null : F.diskSize(s.total_written, false, this.loc),
                total_read: s.total_read === null ? null : F.diskSize(s.total_read, false, this.loc),
                temperature: s.temperature === null ? null : F.temperature(s.temperature, this._prefs.temperature_unit),
                health: s.health === null ? null : F.percent(s.health / 100, this.loc),
                power_cycles: s.power_cycles === null ? null : String(s.power_cycles),
                power_on_hours: s.power_on_hours === null ? null : String(s.power_on_hours),
            } : {};
            let any = false;
            for (const [k, r] of Object.entries(rows)) {
                const v = values[k] ?? null;
                r.actor.visible = v !== null;
                any ||= v !== null;
                r.update(v);
            }
            none.visible = !any;
            note.visible = this._states.get('monitor_disk')?.access?.disk_health?.state === 'needs_permission';
        });
        return box;
    }

    _protection() {
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('External protection')));
        const line = hbox();
        const eject = new St.Button({label: _('Eject'), style_class: 'button', can_focus: true});
        const all = new St.Button({label: _('Eject all'), style_class: 'button', can_focus: true});
        eject.connect('clicked', () => {
            const v = this._selected();
            if (v?.ejectable)
                this._client?.invoke('monitor_disk', 'eject', {id: v.id});
        });
        all.connect('clicked', () => this._client?.invoke('monitor_disk', 'eject_all'));
        line.add_child(eject);
        line.add_child(all);
        box.add_child(line);
        const caption = label('', 'ubikit-secondary');
        box.add_child(caption);
        this._refreshers.push(() => {
            const s = this._states.get('monitor_disk') ?? {};
            const ready = this._volumes().some(v => v.ejectable && !v.excluded);
            eject.reactive = this._selected()?.ejectable === true && !s.eject?.busy;
            all.reactive = ready && !s.eject?.busy;
            const last = s.eject?.last;
            if (s.eject?.busy)
                caption.text = _('Ejecting…');
            else if (last?.outcome === 'ejected')
                caption.text = _('Safe to remove');
            else if (last?.outcome === 'failed')
                caption.text = _('Could not eject: %s').replace('%s', () => last.message ?? '');
            else
                caption.text = ready ? _('Eject before unplugging.') : _('No external disk ready to eject.');
        });
        return box;
    }

    _tools() {
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('Tools')));
        const line = hbox();
        const open = new St.Button({label: _('Open'), style_class: 'button', can_focus: true});
        open.connect('clicked', () => {
            const v = this._selected();
            if (!v)
                return;
            try {
                Gio.AppInfo.launch_default_for_uri(Gio.File.new_for_path(v.mount).get_uri(), global.create_app_launch_context(0, -1));
            } catch (e) {
                logError(e, 'Ubikit: cannot open the disk');
            }
            this._closeMenu();
        });
        line.add_child(open);
        const baobab = Shell.AppSystem.get_default().lookup_app('org.gnome.baobab.desktop');
        if (baobab) {
            const storage = new St.Button({label: _('Storage'), style_class: 'button', can_focus: true});
            storage.connect('clicked', () => {
                baobab.activate();
                this._closeMenu();
            });
            line.add_child(storage);
        }
        box.add_child(line);
        return box;
    }

    // ---- Power ------------------------------------------------------------

    _powerBlock(block) {
        const s = this._states.get('monitor_power');
        if (!powerBlockShown(block, s)) {
            const anything = BLOCKS.power.some(b => powerBlockShown(b, s));
            const first = visibleBlocks('power', this._prefs, runningMonitors(this._states))[0];
            if (!anything && block === first)
                return label(_('Power metrics unavailable on this computer'), 'ubikit-secondary ubikit-block');
            return null;
        }
        switch (block) {
        case 'charge':
            return this._charge();
        case 'temperature':
            return this._kv(_('Battery temperature'), st => F.temperature(st.battery.temperature, this._prefs.temperature_unit));
        case 'system':
            return this._systemPower();
        case 'adapter':
            return this._kv(_('Adapter'), st => (st.adapter.watts === null ? '' : F.watts(st.adapter.watts, this.loc)),
                st => (st.adapter.max_watts === null ? _('Plugged in') : fmt(_('%s max'), F.watts(st.adapter.max_watts, this.loc))));
        case 'battery':
            return this._kv(_('Battery'), st => F.watts(Math.abs(st.battery.flow_watts), this.loc),
                st => (st.battery.flow_watts > 0 ? _('Charging') : _('On battery')));
        case 'remaining':
            return this._kv(_('Battery time remaining'),
                st => (st.battery.calculating || st.battery.time_to_empty === null ? '…' : F.remaining(st.battery.time_to_empty, this.loc)),
                st => (st.battery.calculating || st.battery.time_to_empty === null ? _('Calculating…') : _('System estimate')));
        case 'health':
            return this._kv(_('Battery health'), st => F.percent(st.battery.health / 100, this.loc),
                st => (st.battery.cycles ? ngettext('%d cycle', '%d cycles', st.battery.cycles).replace('%d', () => String(st.battery.cycles)) : null));
        case 'peripherals':
            return this._peripherals();
        }
        return null;
    }

    _kv(title, value, subtitle = () => null) {
        const row = new KeyValueRow(title, 'ubikit-kv ubikit-block');
        this._refreshers.push(() => {
            const st = this._states.get('monitor_power');
            if (st?.status === 'running')
                row.update(value(st), subtitle(st));
        });
        return row.actor;
    }

    _charge() {
        const box = vbox('ubikit-block');
        const row = new UsageRow(_('Battery'));
        row.setExpanded(this._expanded.energy);
        row.connect('toggled', (_row, on) => {
            this._expanded.energy = on;
            this._render();
        });
        box.add_child(row);
        box.add_child(this._graph('battery', 'battery'));
        const more = vbox('ubikit-indent', {visible: this._expanded.energy});
        more.add_child(label(_('Apps using significant energy'), 'ubikit-list-title'));
        const apps = new AppList({
            emptyText: _('No significant energy use'), measuringText: _('Measuring…'),
            format: v => this._appPercent(v),
            onActivate: a => {
                a.activate();
                this._closeMenu();
            },
        });
        more.add_child(apps.actor);
        box.add_child(more);
        this._refreshers.push(() => {
            const st = this._states.get('monitor_power') ?? {};
            const c = st.battery?.charge ?? 0;
            row.update(c, F.percent(c, this.loc), chargeColor(c), this._accent);
            apps.update(st.energy_apps);
        });
        return box;
    }

    _systemPower() {
        const box = vbox('ubikit-block');
        const row = new KeyValueRow(_('System'));
        box.add_child(row.actor);
        box.add_child(this._graph('power', 'power'));
        const note = accessNote(_('Access needed · Settings…'), () => {
            this._client?.openSettings('monitor_power');
            this._closeMenu();
        });
        box.add_child(note);
        this._refreshers.push(() => {
            const st = this._states.get('monitor_power') ?? {};
            const w = st.system_watts;
            row.update(w === null || w === undefined ? '–' : F.watts(w, this.loc),
                st.system_source === 'package' ? _('CPU package only') : null);
            note.visible = (w === null || w === undefined) && st.access?.system_power?.state === 'needs_permission';
        });
        return box;
    }

    _peripherals() {
        const box = vbox('ubikit-block');
        box.add_child(this._title(_('Peripheral battery')));
        const list = vbox();
        box.add_child(list);
        const extra = label('', 'ubikit-secondary');
        box.add_child(extra);
        const update = this._kvList(list);
        this._refreshers.push(() => {
            const {rows, more} = peripheralRows(this._states.get('monitor_power')?.peripherals);
            update(rows.map(p => [p.name, F.percent(p.percent / 100, this.loc)]));
            extra.visible = more > 0;
            extra.text = `+${more}`;
        });
        return box;
    }

    // ---- Detail view (§8.6) -----------------------------------------------

    _buildDetail(kind) {
        const back = new St.Button({style_class: 'ubikit-row-button', can_focus: true, x_expand: true});
        const backRow = hbox();
        backRow.add_child(new St.Icon({icon_name: 'go-previous-symbolic', style_class: 'popup-menu-icon'}));
        backRow.add_child(label(_('Back')));
        back.set_child(backRow);
        back.connect('clicked', () => {
            this._detail = null;
            this._render();
        });
        this._box.add_child(back);
        const card = vbox('ubikit-detail-card');
        const top = hbox();
        const icons = {cpu: 'ubikit-cpu-symbolic', gpu: 'ubikit-gpu-symbolic', memory: 'ubikit-memory-symbolic',
            network: 'network-transmit-receive-symbolic', disk: 'drive-harddisk-symbolic', battery: 'battery-full-charged-symbolic',
            power: 'battery-full-charged-symbolic', 'connected-devices': 'ubikit-usb-symbolic'};
        top.add_child(this._icon(icons[kind] ?? 'computer-symbolic', 'ubikit-detail-icon'));
        const primary = label('', 'ubikit-detail-primary');
        const secondary = label('', 'ubikit-detail-secondary');
        const texts = vbox();
        texts.add_child(primary);
        texts.add_child(secondary);
        top.add_child(texts);
        card.add_child(top);
        const graphs = {cpu: ['cpu', 'cpu'], gpu: ['gpu', 'gpu'], memory: ['memory', this._prefs.memory_metric === 'app' ? 'memory_app' : 'memory'],
            network: ['net', 'net_down', 'net_up'], disk: ['disk', 'disk_read', 'disk_write'], battery: ['battery', 'battery'], power: ['power', 'power']};
        if (graphs[kind])
            card.add_child(this._graph(graphs[kind][0], graphs[kind][1], graphs[kind][2], 38));
        this._box.add_child(card);
        const rows = vbox('ubikit-block');
        this._box.add_child(rows);
        const updateRows = this._kvList(rows);
        if (kind === 'network')
            this._box.add_child(this._speedTest());
        const appsTitle = {cpu: _('Apps using CPU'), gpu: _('Apps using GPU'), memory: _('Apps using memory'), power: _('Apps using significant energy')}[kind];
        let apps = null;
        if (appsTitle) {
            const procs = vbox('ubikit-block');
            procs.add_child(label(appsTitle, 'ubikit-list-title'));
            apps = new AppList({
                emptyText: kind === 'power' ? _('No significant energy use') : _('No significant use right now'),
                measuringText: _('Measuring…'),
                format: v => (kind === 'memory' ? F.bytes(v, this.loc) : this._appPercent(v)),
                onActivate: a => {
                    a.activate();
                    this._closeMenu();
                },
            });
            procs.add_child(apps.actor);
            this._box.add_child(procs);
        }
        this._refreshers.push(() => {
            const d = this._detailValues(kind);
            primary.text = d.primary;
            secondary.text = d.secondary;
            updateRows(d.rows);
            apps?.update(d.apps);
        });
    }

    /** Summary text, detail rows and apps of one detail kind (R§2.5). */
    _detailValues(kind) {
        const loc = this.loc;
        const unit = this._prefs.temperature_unit;
        const t = v => (v === null || v === undefined ? '–' : F.temperature(v, unit));
        const p = v => (v === null || v === undefined ? '–' : F.percent(v, loc));
        const s = id => this._states.get(id) ?? {};
        switch (kind) {
        case 'cpu': {
            const c = s('monitor_cpu');
            return {primary: p(c.usage), secondary: t(c.temperature), apps: c.apps,
                rows: [[_('Usage'), p(c.usage)], [_('Temperatures'), t(c.temperature)],
                    [_('Uptime'), c.uptime === null || c.uptime === undefined ? '–' : F.uptime(c.uptime, loc)]]};
        }
        case 'gpu': {
            const g = s('monitor_gpu');
            return {primary: p(g.usage), secondary: t(g.temperature), apps: g.apps,
                rows: (g.gpus ?? []).map(x => [x.name, `${p(x.usage)} · ${x.asleep ? _('Asleep') : t(x.temperature)}`])};
        }
        case 'memory': {
            const m = s('monitor_memory');
            const names = {normal: _('Normal'), caution: _('Caution'), critical: _('Critical')};
            const b = v => (v === null || v === undefined ? null : F.bytes(v, loc));
            return {primary: m.total ? p(m.used / m.total) : '–', secondary: names[m.pressure] ?? '–', apps: m.apps,
                rows: [[_('Memory'), m.total ? `${b(m.used)} / ${b(m.total)}` : '–'], [_('Pressure'), names[m.pressure] ?? '–'],
                    [_('Compressed'), b(m.compressed)], [_('Cached files'), b(m.cached)], [_('Swap used'), b(m.swap_used)]]
                    .filter(([, v]) => v !== null)};
        }
        case 'network': {
            const n = s('monitor_network');
            const r = v => (v === null || v === undefined ? _('Measuring…') : F.speed(v, this._prefs.speed_unit, loc));
            return {primary: `↓ ${r(n.down)}`, secondary: `↑ ${r(n.up)}`,
                rows: [[_('Download'), r(n.down)], [_('Upload'), r(n.up)],
                    [_('This session'), `↓ ${F.bytes(n.session?.down ?? 0, loc)}  ↑ ${F.bytes(n.session?.up ?? 0, loc)}`]]};
        }
        case 'disk': {
            const v = this._selected();
            const rate = x => (x === null || x === undefined ? _('Measuring…') : F.bytesRate(x, loc));
            return {primary: v ? p(v.used / v.total) : '–', secondary: v?.name ?? '',
                rows: v ? [[v.name, p(v.used / v.total)], [_('Available'), F.diskSize(v.available, false, loc)],
                    [_('Read'), rate(v.read)], [_('Write'), rate(v.write)]] : []};
        }
        case 'battery':
        case 'power': {
            const pw = s('monitor_power');
            const b = pw.battery ?? {};
            if (kind === 'battery') {
                return {primary: p(b.charge), secondary: t(b.temperature),
                    rows: [[_('Battery'), p(b.charge)], [_('Battery temperature'), t(b.temperature)],
                        [_('Battery health'), b.health === null || b.health === undefined ? '–' : p(b.health / 100)],
                        ...(pw.peripherals ?? []).map(x => [x.name, p(x.percent / 100)])]};
            }
            const w = v => (v === null || v === undefined ? '–' : F.watts(Math.abs(v), loc));
            return {primary: w(pw.system_watts), secondary: pw.system_source === 'package' ? _('CPU package only') : '',
                apps: pw.energy_apps,
                rows: [[_('System'), w(pw.system_watts)], [_('Adapter'), w(pw.adapter?.watts)], [_('Battery'), w(b.flow_watts)],
                    [_('Battery time remaining'), b.time_to_empty ? F.remaining(b.time_to_empty, loc) : '…']]};
        }
        case 'connected-devices': {
            const list = s('connected_devices').devices ?? [];
            const n = list.length;
            return {primary: String(n), secondary: ngettext('%d device connected', '%d devices connected', n).replace('%d', () => String(n)),
                rows: n ? list.map(d => [d.vendor ? `${d.name || _('USB Device')} · ${d.vendor}` : d.name || _('USB Device'), ''])
                    : [[_('No external devices connected'), '']]};
        }
        }
        return {primary: '', secondary: '', rows: []};
    }
}
```

- [ ] **Step 7: `panel/indicator.js` bağlantısı**

Sistem sekmesi, Mixer gibi kendi `PopupMenuSection`'ında yerinde güncellenir. `panel` kiralaması yalnız menü açık **ve** Sistem sekmesi seçiliyken verilir (`_syncSystemActive`); menü kapanınca `setOpen(false)` kiralamaları bırakır ve ayrıntı görünümünü kapatır. `io.github.furkan.Ubikit.monitor` yalnız okunur; `changed` sinyalleri bir boşta-çağrıda birleştirilir. Şema yoksa (yarım güncelleme) varsayılanlarla çalışır. `destroy()` sırası: kısayollar → ayar bağlantısı → SystemView → LeaseManager (son `unwatch`'lar gitsin) → istemci → MixerView.

Değişiklik 1 — bul:

```js
import {UbikitClient} from '../dbus/client.js';
import {ShortcutManager, showMicOutcome} from '../shortcuts.js';
import {MixerView} from './mixer.js';
import {buildPanelModel, DEFAULT_TAB, formatUntil, micRowModel, stateChangeNeedsRender} from './model.js';
import {closeOpenPicker, closeOpenStrip} from './sound-widgets.js';

// Functions, so gettext runs after the extension bound its domain.
```

yerine:

```js
import {UbikitClient} from '../dbus/client.js';
import {ShortcutManager, showMicOutcome} from '../shortcuts.js';
import {HistoryStore} from './graph-model.js';
import {LeaseManager} from './leases.js';
import {MixerView} from './mixer.js';
import {buildPanelModel, DEFAULT_TAB, formatUntil, micRowModel, stateChangeNeedsRender} from './model.js';
import {closeOpenPicker, closeOpenStrip} from './sound-widgets.js';
import {SystemView} from './system.js';
import {monitorPrefs} from './system-model.js';

// Shared System Monitor settings (spec §5.1); the extension only reads them.
const MONITOR_SCHEMA = 'io.github.furkan.Ubikit.monitor';

// Functions, so gettext runs after the extension bound its domain.
```

Değişiklik 2 — bul:

```js
        this._health = {loading: true, serviceDown: false, versionMismatch: false};
        this._renderId = 0;
        this._tabButtons = new Map();

        const gicon = Gio.icon_new_for_string(`${extension.path}/icons/ubikit-symbolic.svg`);
```

yerine:

```js
        this._health = {loading: true, serviceDown: false, versionMismatch: false};
        this._renderId = 0;
        this._prefsId = 0;
        this._tabButtons = new Map();
        this._onSystem = false;
        this._systemActive = false;

        const gicon = Gio.icon_new_for_string(`${extension.path}/icons/ubikit-symbolic.svg`);
```

Değişiklik 3 — bul:

```js
        this.menu.addMenuItem(this._mixerSection);

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction(_('Ubikit Settings'), () => this._client?.openSettings(''));
```

yerine:

```js
        this.menu.addMenuItem(this._mixerSection);

        this._systemSection = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._systemSection);

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction(_('Ubikit Settings'), () => this._client?.openSettings(''));
```

Değişiklik 4 — bul:

```js
                this._shortcuts?.update(this._states);
                this._updateMicIcon();
                this._queueRender();
            },
```

yerine:

```js
                this._shortcuts?.update(this._states);
                this._updateMicIcon();
                // The service may have restarted and lost every lease.
                this._leases?.resend();
                this._queueRender();
            },
```

Değişiklik 5 — bul:

```js
        });
        this._mixerView = new MixerView({client: this._client, extension, section: this._mixerSection});
        this._shortcuts = new ShortcutManager(extension, this._client);
        this.menu.connect('open-state-changed', (_menu, open) => {
```

yerine:

```js
        });
        this._mixerView = new MixerView({client: this._client, extension, section: this._mixerSection});
        this._history = new HistoryStore();
        this._leases = new LeaseManager(this._client);
        this._systemView = new SystemView({
            client: this._client, extension, section: this._systemSection, history: this._history,
            leases: this._leases, closeMenu: () => this.menu.close(),
        });
        this._monitorSettings = this._openMonitorSettings(extension);
        this._monitorSettingsId = this._monitorSettings?.connect('changed', () => this._queuePrefs()) ?? 0;
        this._monitorPrefs = this._readMonitorPrefs();
        this._systemView.setPrefs(this._monitorPrefs);
        this._shortcuts = new ShortcutManager(extension, this._client);
        this.menu.connect('open-state-changed', (_menu, open) => {
```

Değişiklik 6 — bul:

```js
                closeOpenStrip();
            }
        });
        this._render();
    }

```

yerine:

```js
                closeOpenStrip();
            }
            this._syncSystemActive();
        });
        this._render();
    }

    // A missing schema (half-installed update) leaves the defaults in place.
    _openMonitorSettings(extension) {
        try {
            return extension.getSettings(MONITOR_SCHEMA);
        } catch (e) {
            console.warn(`Ubikit: ${e.message}`);
            return null;
        }
    }

    _readMonitorPrefs() {
        const raw = {};
        const settings = this._monitorSettings;
        if (settings) {
            for (const key of settings.settings_schema.list_keys())
                raw[key] = settings.get_value(key).recursiveUnpack();
        }
        return monitorPrefs(raw);
    }

    // The settings app writes several keys at once (a reorder); one rebuild.
    _queuePrefs() {
        if (this._prefsId)
            return;
        this._prefsId = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._prefsId = 0;
            this._monitorPrefs = this._readMonitorPrefs();
            this._systemView?.setPrefs(this._monitorPrefs);
            return GLib.SOURCE_REMOVE;
        });
    }

    // The System tab holds `panel` leases only while it is really on screen.
    _syncSystemActive() {
        const active = this.menu.isOpen && this._onSystem;
        if (active === this._systemActive)
            return;
        this._systemActive = active;
        this._systemView?.setOpen(active);
    }

    /** Opens the menu on the System tab's detail view of `kind` (spec §8.6). */
    openDetail(kind) {
        this._activeTab = 'system';
        this._systemView?.showDetail(kind);
        if (this.menu.isOpen)
            this._queueRender();
        else
            this.menu.open();
    }

```

Değişiklik 7 — bul:

```js
        this._tabItem.visible = model.kind === 'ok';
        const onMixer = model.kind === 'ok' && model.tab === 'mixer' && !model.empty;
        // The Mixer tab updates in place, so sliders survive state changes.
        this._mixerSection.actor.visible = onMixer;
        this._content.actor.visible = !onMixer;
        if (!onMixer)
            this._content.removeAll();

        if (model.kind === 'loading') {
```

yerine:

```js
        this._tabItem.visible = model.kind === 'ok';
        const onMixer = model.kind === 'ok' && model.tab === 'mixer' && !model.empty;
        const onSystem = model.kind === 'ok' && model.tab === 'system' && !model.empty;
        // The Mixer and System tabs update in place, so sliders and graphs
        // survive state changes.
        this._mixerSection.actor.visible = onMixer;
        this._systemSection.actor.visible = onSystem;
        this._content.actor.visible = !onMixer && !onSystem;
        if (!onMixer && !onSystem)
            this._content.removeAll();
        this._onSystem = onSystem;
        this._syncSystemActive();

        if (model.kind === 'loading') {
```

Değişiklik 8 — bul:

```js
            const names = new Map(this._catalog.features.map(f => [f.id, f.name]));
            this._mixerView.update(this._states, installed, names);
            return;
        }
```

yerine:

```js
            const names = new Map(this._catalog.features.map(f => [f.id, f.name]));
            this._mixerView.update(this._states, installed, names);
            return;
        }
        if (onSystem) {
            this._systemView.update(this._states);
            return;
        }
```

Değişiklik 9 — bul:

```js
        this._shortcuts?.destroy();
        this._shortcuts = null;
        // First, so a commit that the view flushes while closing goes nowhere.
        this._client?.destroy();
        this._client = null;
```

yerine:

```js
        this._shortcuts?.destroy();
        this._shortcuts = null;
        if (this._monitorSettingsId)
            this._monitorSettings.disconnect(this._monitorSettingsId);
        this._monitorSettingsId = 0;
        this._monitorSettings = null;
        if (this._prefsId) {
            GLib.source_remove(this._prefsId);
            this._prefsId = 0;
        }
        // Before the client: the views' last `unwatch` calls still go out.
        this._systemView?.destroy();
        this._systemView = null;
        this._leases?.destroy();
        this._leases = null;
        // Before the mixer view, so a commit it flushes while closing goes nowhere.
        this._client?.destroy();
        this._client = null;
```


- [ ] **Step 8: Stil**

`stylesheet.css` sonuna ekle (`-ubikit-*` özel özellikleri cairo `lookup_color` ile okunur; seri sınıfı tanımsızsa vurgu kullanılır):

```css
/* System tab (Phase 2, spec §8.2–§8.6). Series and bar colors are custom
   properties read by cairo (`-ubikit-graph-primary`/`-secondary`,
   `-ubikit-bar-fill`); a series without one uses the accent. */
.ubikit-system-item { padding: 0; }
.ubikit-system { min-width: 24em; spacing: 6px; padding: 4px 12px; }
.ubikit-section-bar { spacing: 4px; padding-bottom: 4px; }
.ubikit-section { padding: 4px 8px; border-radius: 999px; }
.ubikit-section-active { background-color: rgba(255, 255, 255, 0.16); }
.ubikit-section-icon { icon-size: 16px; }
.ubikit-block { spacing: 4px; }
.ubikit-block-title-row { spacing: 6px; }
.ubikit-block-title { font-weight: bold; }
.ubikit-block-icon { icon-size: 16px; }
.ubikit-divider { height: 1px; background-color: rgba(255, 255, 255, 0.1); margin: 4px 0; }
.ubikit-small { font-size: 0.8em; }
.ubikit-link { padding: 6px 0; text-decoration: underline; }
.ubikit-row-button { padding: 2px 0; border-radius: 6px; }
.ubikit-row-button:hover { background-color: rgba(255, 255, 255, 0.06); }
.ubikit-chevron { icon-size: 12px; margin-right: 4px; }
.ubikit-list-title { font-size: 0.9em; padding-top: 4px; }

.ubikit-tiles { spacing: 8px; }
.ubikit-tile { spacing: 2px; padding: 8px; border-radius: 8px; background-color: rgba(255, 255, 255, 0.06); }
.ubikit-tile-icon { icon-size: 16px; }
.ubikit-tile-label { font-size: 10pt; color: rgba(255, 255, 255, 0.6); }
.ubikit-tile-value { font-size: 15pt; font-weight: 600; font-feature-settings: "tnum"; }

.ubikit-usage-row { spacing: 6px; }
.ubikit-usage-label { min-width: 4em; }
.ubikit-usage-value { min-width: 3em; text-align: right; font-feature-settings: "tnum"; }
.ubikit-capsule { min-width: 60px; }
.ubikit-bar-good { -ubikit-bar-fill: #2ec27e; }
.ubikit-bar-warning { -ubikit-bar-fill: #f6d32d; }
.ubikit-bar-critical { -ubikit-bar-fill: #e01b24; }

.ubikit-pill { font-size: 0.85em; font-weight: bold; padding: 0 8px; border-radius: 999px; }
.ubikit-pill-good { background-color: rgba(46, 194, 126, 0.25); color: #8ff0a4; }
.ubikit-pill-warning { background-color: rgba(246, 211, 45, 0.25); color: #f9f06b; }
.ubikit-pill-critical { background-color: rgba(224, 27, 36, 0.3); color: #ff7b63; }
.ubikit-pill-unknown { background-color: rgba(255, 255, 255, 0.12); color: rgba(255, 255, 255, 0.6); }

.ubikit-kv { spacing: 6px; }
.ubikit-kv-label { min-width: 8em; }
.ubikit-kv-value { text-align: right; font-feature-settings: "tnum"; }
.ubikit-kv-subtitle { font-size: 0.85em; }

.ubikit-speed { spacing: 12px; }
.ubikit-speed-value { font-size: 13.5pt; font-weight: 600; font-feature-settings: "tnum"; }
.ubikit-unit-button { font-size: 0.8em; padding: 0 6px; border-radius: 999px; }
.ubikit-disk-read { color: #62a0ea; }
.ubikit-disk-write { color: #f5a3c7; }

.ubikit-volume { padding: 4px 8px; border-radius: 8px; spacing: 4px; }
.ubikit-volume-active { background-color: rgba(255, 255, 255, 0.16); }

.ubikit-app-list { spacing: 2px; padding-left: 16px; }
.ubikit-app-row { spacing: 6px; padding: 2px 4px; border-radius: 6px; }
.ubikit-app-row:hover { background-color: rgba(255, 255, 255, 0.06); }
.ubikit-app-name { min-width: 10em; }
.ubikit-app-value { text-align: right; font-feature-settings: "tnum"; }
.ubikit-access-note { font-size: 0.85em; color: #99c1f1; padding: 2px 0; }

.ubikit-detail-card { spacing: 4px; padding: 8px; border-radius: 8px; background-color: rgba(255, 255, 255, 0.06); }
.ubikit-detail-icon { icon-size: 24px; }
.ubikit-detail-primary { font-size: 28pt; font-weight: 600; font-feature-settings: "tnum"; }
.ubikit-detail-secondary { font-size: 10.5pt; color: rgba(255, 255, 255, 0.6); }

.ubikit-graph-box { margin-top: 2px; }
.ubikit-graph { color: rgba(255, 255, 255, 0.8); }
.ubikit-graph-scale { font-size: 8pt; color: rgba(255, 255, 255, 0.6); padding: 1px 3px; }
.ubikit-graph-gpu { -ubikit-graph-primary: #33c7de; }
.ubikit-graph-memory { -ubikit-graph-primary: #5be0b3; }
.ubikit-graph-net { -ubikit-graph-secondary: #2ec27e; }
.ubikit-graph-disk { -ubikit-graph-secondary: #f5a3c7; }
.ubikit-graph-power { -ubikit-graph-primary: #ffa348; }
.ubikit-graph-battery { -ubikit-graph-primary: #2ec27e; }
.ubikit-core-matrix { color: rgba(255, 255, 255, 0.8); margin: 4px 0; }
```

- [ ] **Step 9: Doğrulama**

Run:

```bash
npx --no-install eslint extension tests/extension
make test-extension
```

Expected: ESLint çıktısız; bütün test dosyaları `ok` (Görev 14'ün testleri değişmeden geçer). `po/` değiştiyse `git checkout -- po/`.

Elle duman (Görev 13 birleşmişse; değilse atla ve raporda belirt — Görev 19 kabul çalıştırması kapsar). Kendi oturum ayarlarını kirletmemek için ayrı dconf dizini. **`XDG_CONFIG_HOME` `make nested-shell`'den ÖNCE verilmelidir**: iç içe bus'ın `dconf-service`'i ortamını bus'tan alır; sonradan `export` etmek yazıları gerçek `~/.config/dconf/user`'a gönderir (plan yazılırken bu hata yaşandı). `test -f` satırı uyarı verirse dur ve gerçek ayarları geri yükle.

```bash
make install
XDG_CONFIG_HOME=/tmp/ubk-nested-config make nested-shell     # pencere açılır, "Nested session bus: unix:path=…" yazar
# ikinci terminalde (adres bir önceki çıktıdan):
export DBUS_SESSION_BUS_ADDRESS='unix:path=…' XDG_CONFIG_HOME=/tmp/ubk-nested-config
gsettings set io.github.furkan.Ubikit has-onboarded true      # yoksa ubikitd sihirbazı açar
test -f /tmp/ubk-nested-config/dconf/user || echo 'DUR: yazılar gerçek ayarlara gitti'
gsettings set io.github.furkan.Ubikit installed-features "['monitor_cpu','monitor_gpu','monitor_memory','monitor_network','monitor_disk','monitor_power','connected_devices']"
~/.local/bin/ubikitd &
gnome-extensions enable ubikit@furkan.github.io
```

İç içe pencerede Ubikit menüsü → "System" sekmesi: dört bölüm düğmesi; Sistem bölümünde sıcaklık karoları, CPU/GPU satırları + 30 px grafik (birkaç saniyede dolar), CPU satırına tıklayınca çekirdek matrisi ve "Apps using CPU"; Ağ bölümünde hızlar ve `B/s` düğmesi; Diskler bölümünde birim seçici ve kullanım çubuğu; Güç bölümünde pil satırı. "Connected Devices" satırı ayrıntı görünümünü açar, "Back" geri döner. `gdbus call --session -d io.github.furkan.Ubikit1 -o /io/github/furkan/Ubikit -m io.github.furkan.Ubikit1.GetState monitor_cpu` menü açıkken `"leases"` içinde `panel` gösterir, menü kapatıldıktan ≤ 15 s sonra göstermez. Nested shell çıktısında `JS ERROR` olmamalı. Bitince `kill %1`, pencereyi kapat, `rm -rf /tmp/ubk-nested-config`.

- [ ] **Step 10: Commit**

```bash
git add extension/ubikit@furkan.github.io/panel/graph.js extension/ubikit@furkan.github.io/panel/system-widgets.js \
  extension/ubikit@furkan.github.io/panel/leases.js extension/ubikit@furkan.github.io/panel/system.js \
  extension/ubikit@furkan.github.io/panel/indicator.js extension/ubikit@furkan.github.io/dbus/client.js \
  extension/ubikit@furkan.github.io/stylesheet.css extension/ubikit@furkan.github.io/icons/ubikit-cpu-symbolic.svg \
  extension/ubikit@furkan.github.io/icons/ubikit-gpu-symbolic.svg extension/ubikit@furkan.github.io/icons/ubikit-memory-symbolic.svg \
  extension/ubikit@furkan.github.io/icons/ubikit-thermometer-symbolic.svg extension/ubikit@furkan.github.io/icons/ubikit-usb-symbolic.svg
git commit -m "feat(extension): add the System tab with graphs and detail view

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 16: Eklenti — üst bar göstergeleri

Spec §8.7, §3.10, §6.5 (`topbar` kiralaması). Görev 15'ten sonra (aynı `indicator.js`/`stylesheet.css`). Kod, Görev 15 ile birlikte yalıtılmış başsız GNOME Shell 46'da çalıştırıldı: birleşik şerit (`CPU 27% 96° · RAM 37% · 23% · ↓5.2K ↑3.5K · DSK 68% · R4.1K W1.5M · USB 1`), bars modu (simge gizli), ayrı mod (8 `ReadoutButton`, Ubikit düğmesinin hemen solunda), ayrı düğmeye tıklayınca menü bellek ayrıntısıyla açıldı, geri dönüş ve eklenti kapatma temiz.

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/readouts.js`
- Modify: `extension/ubikit@furkan.github.io/panel/readout-model.js` (+`holdBlocks`), `tests/extension/readout-model.test.js`, `extension/ubikit@furkan.github.io/panel/indicator.js`, `extension/ubikit@furkan.github.io/stylesheet.css`

**Interfaces:**
- Consumes: Görev 14 `readoutBlocks`, `readoutValues`, `digitCount`, `paddedTemplate`, `computeLeases` (`readouts` → `topbar`), `runningMonitors`; Görev 15 `LeaseManager.set('topbar', …)`, `UbikitIndicator.openDetail(kind)`, `this._box`, `this._monitorPrefs`, `_queuePrefs`.
- Produces: `ReadoutView({indicator, box, icon, uuid, leases, onDetail})` — `setPrefs(prefs)`, `update(states)`, `destroy()`; `holdBlocks(previous, current, misses, order, limit = 5) -> {ids, misses}`. Durum alanı rolleri `<uuid>-readout-<id>`.

Kurallar (koda işlendi): şerit Ubikit düğmesinin **tek çocuğu** `this._box`'ın 0. sırasına girer (ButtonBox yalnız ilk çocuğu yerleştirir); `readout-hide-icon` yalnız birleşik modda ve en az bir blok varken simgeyi gizler; ayrı mod bloklarının her biri `dontCreateMenu` `PanelMenu.Button`'dır, `vfunc_event` bırakma/dokunma sonunda `openDetail` çağırır (Shell'in `ActivitiesButton` deseni); kaybolan blok ayrı modda 5 yenileme yerini tutar; genişlik şablonu `standard`'da blok şablonu, `compact`'ta oturumluk en yüksek hane sayısı (≥ 2) ile `paddedTemplate`; ölçüm etiketin kendi fontuyla `clutter_text.get_layout().get_pixel_size()`, yalnız şablon veya stil değişince; **genişlik `min_width` özelliğiyle değil `min-width` CSS'iyle verilir** (özellik doğal genişliği yükseltmez, Mutter 46 `natural < minimum` için süreci düşürür — başsız denemede çöktü); bars renkleri `prefs.bar_colors[normal, elevated, critical]`.

- [ ] **Step 1: `holdBlocks` (test önce)**

`tests/extension/readout-model.test.js` sonundaki `done();`'dan önce:

```js
test('separate mode holds a vanished block for five refreshes', () => {
    const order = ['cpu', 'memory', 'network'];
    let r = R.holdBlocks(['cpu', 'memory'], ['cpu'], {}, order);
    eq(r, {ids: ['cpu', 'memory'], misses: {memory: 1}});
    for (let i = 2; i <= 5; i++)
        r = R.holdBlocks(r.ids, ['cpu'], r.misses, order);
    eq(r, {ids: ['cpu', 'memory'], misses: {memory: 5}});
    r = R.holdBlocks(r.ids, ['cpu'], r.misses, order);
    eq(r, {ids: ['cpu'], misses: {}});
    r = R.holdBlocks(['cpu'], ['network', 'cpu'], {}, order);
    eq(r, {ids: ['cpu', 'network'], misses: {}});
});
```

Run: `gjs -m tests/extension/readout-model.test.js` → FAIL (`R.holdBlocks is not a function`).

`readout-model.js`'te `batteryIcon`'dan önce:

```js
/**
 * Separate mode (§8.7): a block whose value vanished keeps its place for
 * `limit` empty refreshes so the top bar does not flicker.
 *
 * @param {string[]} previous ids shown last time
 * @param {string[]} current ids that have a block now
 * @param {object} misses id → empty refreshes so far
 * @param {string[]} order the readout order
 * @param {number} limit refreshes to hold
 * @returns {{ids: string[], misses: object}} ids to show (in `order`) and the new counts
 */
export function holdBlocks(previous, current, misses, order, limit = 5) {
    const now = new Set(current);
    const next = {};
    for (const id of previous) {
        if (now.has(id))
            continue;
        const n = (misses[id] ?? 0) + 1;
        if (n <= limit)
            next[id] = n;
    }
    return {ids: order.filter(id => now.has(id) || id in next), misses: next};
}
```

Run: `gjs -m tests/extension/readout-model.test.js` → 4 × `ok`.

- [ ] **Step 2: `panel/readouts.js`**

```js
// SPDX-License-Identifier: GPL-3.0-or-later
// Top bar readouts (spec §8.7): a strip left of the Ubikit icon, or one
// panel button per block (separate mode). What the blocks say comes from
// readout-model.js; this file only draws and keeps the `topbar` lease.
import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';

import {computeLeases} from './lease-model.js';
import * as F from './monitor-format.js';
import {digitCount, holdBlocks, paddedTemplate, readoutBlocks, readoutValues} from './readout-model.js';
import {runningMonitors} from './system-model.js';

// The detail view a separate readout opens (§8.6).
const DETAIL_OF = {
    'cpu': 'cpu', 'cpu-temperature': 'cpu', 'gpu': 'gpu', 'gpu-temperature': 'gpu', 'memory': 'memory',
    'battery': 'battery', 'battery-time': 'battery', 'battery-temperature': 'battery', 'peripheral-battery': 'battery',
    'network': 'network', 'disk-usage': 'disk', 'disk-activity': 'disk', 'connected-devices': 'connected-devices',
    'power': 'power',
};
const LEVELS = ['normal', 'elevated', 'critical'];

function rgb(hex) {
    const n = parseInt(hex.slice(1), 16);
    return [(n >> 16 & 255) / 255, (n >> 8 & 255) / 255, (n & 255) / 255];
}

/** A 10×20 px vertical gauge with 17 fill steps; null draws a dashed midline. */
const ReadoutGauge = GObject.registerClass(
class UbikitReadoutGauge extends St.DrawingArea {
    _init() {
        super._init({style_class: 'ubikit-readout-gauge', width: 10, height: 20, y_align: Clutter.ActorAlign.CENTER});
        this._filled = null;
        this._color = '#FFFFFF';
    }

    setBar(filled, color) {
        if (filled === this._filled && color === this._color)
            return;
        this._filled = filled;
        this._color = color;
        if (this.mapped)
            this.queue_repaint();
    }

    vfunc_repaint() {
        const cr = this.get_context();
        const [w, h] = this.get_surface_size();
        const fg = this.get_theme_node().get_foreground_color();
        cr.setLineWidth(1);
        cr.setSourceRGBA(fg.red / 255, fg.green / 255, fg.blue / 255, 0.5);
        cr.rectangle(0.5, 0.5, w - 1, h - 1);
        cr.stroke();
        if (this._filled === null) {
            cr.setDash([2, 2], 0);
            cr.moveTo(2, Math.round(h / 2) + 0.5);
            cr.lineTo(w - 2, Math.round(h / 2) + 0.5);
            cr.stroke();
            cr.setDash([], 0);
        } else if (this._filled > 0) {
            const [r, g, b] = rgb(this._color);
            const px = this._filled * (h - 3) / 17;
            cr.setSourceRGBA(r, g, b, 1);
            cr.rectangle(1.5, h - 1.5 - px, w - 3, px);
            cr.fill();
        }
        cr.$dispose();
    }
});

/**
 * A label in a bin whose minimum width is the width of a template text, so
 * values do not make the top bar jump; the text is centered in it. Measured
 * with the label's own font, again when its style (font) changes.
 */
class SizedLabel {
    constructor(styleClass) {
        this._label = new St.Label({style_class: styleClass, y_align: Clutter.ActorAlign.CENTER,
            x_align: Clutter.ActorAlign.CENTER});
        this.actor = new St.Bin({child: this._label, y_align: Clutter.ActorAlign.CENTER});
        this._template = null;
        this._label.connect('style-changed', () => this._measure());
    }

    set(text, template) {
        if (this._label.text !== text)
            this._label.text = text;
        if (template !== this._template) {
            this._template = template;
            this._measure();
        }
    }

    _measure() {
        if (!this._template) {
            this.actor.style = null;
            return;
        }
        const real = this._label.text;
        this._label.text = this._template;
        const [width] = this._label.clutter_text.get_layout().get_pixel_size();
        this._label.text = real;
        // CSS min-width, not the min_width property: St raises the natural
        // width with it, Clutter aborts when natural < minimum.
        this.actor.style = `min-width: ${width}px;`;
    }
}

/** One block: [letters gauge dot] or [icon] + label over value line(s). */
class ReadoutBlock {
    constructor(block) {
        this.actor = new St.BoxLayout({style_class: 'ubikit-readout', y_align: Clutter.ActorAlign.CENTER});
        this._gauge = null;
        this._dot = null;
        this._icon = null;
        this._label = null;
        this._lines = [];
        if (block.bar) {
            this.actor.add_child(new St.Label({text: block.bar.letters.split('').join('\n'),
                style_class: 'ubikit-readout-letters', y_align: Clutter.ActorAlign.CENTER}));
            this._gauge = new ReadoutGauge();
            this.actor.add_child(this._gauge);
        }
        if (block.icon) {
            this._icon = new St.Icon({icon_name: block.icon, style_class: 'ubikit-readout-icon'});
            this.actor.add_child(this._icon);
        }
        const column = new St.BoxLayout({vertical: true, style_class: 'ubikit-readout-column',
            y_align: Clutter.ActorAlign.CENTER});
        if (block.label !== null && !block.bar) {
            this._label = new St.Label({style_class: 'ubikit-readout-label', x_align: Clutter.ActorAlign.CENTER});
            column.add_child(this._label);
        }
        const valueRow = new St.BoxLayout({x_align: Clutter.ActorAlign.CENTER});
        if (block.dot !== null) {
            this._dot = new St.Widget({y_align: Clutter.ActorAlign.CENTER});
            (block.bar ? this.actor : valueRow).add_child(this._dot);
        }
        const two = block.lines.length > 1;
        for (let i = 0; i < block.lines.length; i++) {
            const line = new SizedLabel(two ? 'ubikit-readout-line' : 'ubikit-readout-value');
            this._lines.push(line);
            (two ? column : valueRow).add_child(line.actor);
        }
        if (!two)
            column.add_child(valueRow);
        if (this._label || this._lines.length > 0 || (this._dot && !block.bar))
            this.actor.add_child(column);
    }

    update(block, templates, colors) {
        if (this._label)
            this._label.text = block.label;
        if (this._icon)
            this._icon.icon_name = block.icon;
        if (this._gauge)
            this._gauge.setBar(block.bar.filled, colors[LEVELS.indexOf(block.bar.level)] ?? colors[0]);
        if (this._dot)
            this._dot.style_class = `ubikit-readout-dot ubikit-readout-dot-${block.dot}`;
        block.lines.forEach((text, i) => this._lines[i]?.set(text, templates[i]));
    }
}

/** Separate mode: a panel button without a menu; a click opens the detail view. */
const ReadoutButton = GObject.registerClass(
class UbikitReadoutButton extends PanelMenu.Button {
    _init(name, onActivate) {
        super._init(0.5, name, true);
        this._onActivate = onActivate;
    }

    vfunc_event(event) {
        const type = event.type();
        if (type === Clutter.EventType.BUTTON_RELEASE || type === Clutter.EventType.TOUCH_END) {
            this._onActivate();
            return Clutter.EVENT_STOP;
        }
        return Clutter.EVENT_PROPAGATE;
    }

    vfunc_key_release_event(event) {
        const symbol = event.get_key_symbol();
        if (symbol === Clutter.KEY_Return || symbol === Clutter.KEY_space) {
            this._onActivate();
            return Clutter.EVENT_STOP;
        }
        return Clutter.EVENT_PROPAGATE;
    }
});

function shapeOf(b) {
    return [b.id, b.label, Boolean(b.icon), b.lines.length, b.bar?.letters ?? null, b.dot !== null];
}

export class ReadoutView {
    /**
     * @param {object} params
     * @param {object} params.indicator the Ubikit PanelMenu.Button
     * @param {object} params.box the indicator's icon box (its only child)
     * @param {object} params.icon the Ubikit icon inside `box`
     * @param {string} params.uuid extension uuid (status area roles)
     * @param {object} params.leases LeaseManager
     * @param {Function} params.onDetail opens the menu on a detail view kind
     */
    constructor({indicator, box, icon, uuid, leases, onDetail}) {
        this._indicator = indicator;
        this._box = box;
        this._icon = icon;
        this._uuid = uuid;
        this._leases = leases;
        this._onDetail = onDetail;
        this._prefs = null;
        this._states = new Map();
        this._strip = new St.BoxLayout({style_class: 'ubikit-readouts', y_align: Clutter.ActorAlign.CENTER, visible: false});
        this._box.insert_child_at_index(this._strip, 0);
        this._widgets = new Map();   // id → ReadoutBlock
        this._buttons = new Map();   // id → ReadoutButton (separate mode)
        this._shape = null;
        this._shown = [];
        this._misses = {};
        this._last = new Map();        // id → last block (a held block keeps it)
        this._highWater = new Map();   // `${id}:${line}` → digits seen this session
    }

    setPrefs(prefs) {
        this._prefs = prefs;
        this._shape = null;
        this._highWater.clear();
        this._render();
    }

    update(states) {
        this._states = states;
        this._render();
    }

    destroy() {
        this._leases?.set('topbar', {});
        this._leases = null;
        this._clear();
        this._strip.destroy();
        this._icon.visible = true;
    }

    _clear() {
        for (const button of this._buttons.values())
            button.destroy();
        this._buttons.clear();
        this._strip.destroy_all_children();
        this._widgets.clear();
    }

    _templates(block) {
        if (this._prefs.spacing === 'standard')
            return block.templates;
        return block.lines.map((text, i) => {
            const key = `${block.id}:${i}`;
            const digits = Math.max(this._highWater.get(key) ?? 0, digitCount(text), 2);
            this._highWater.set(key, digits);
            return paddedTemplate(text, digits);
        });
    }

    _render() {
        if (!this._prefs)
            return;
        const running = runningMonitors(this._states);
        const topbar = computeLeases({running, prefs: this._prefs, section: null, expanded: {}, detail: null,
            readouts: this._prefs.readouts}).topbar;
        this._leases?.set('topbar', topbar);

        const blocks = readoutBlocks(this._prefs, readoutValues(this._states, this._prefs), this._locale());
        const byId = new Map(blocks.map(b => [b.id, b]));
        const separate = this._prefs.separate;
        let ids = blocks.map(b => b.id);
        if (separate) {
            const held = holdBlocks(this._shown, ids, this._misses, this._prefs.readout_order);
            ids = held.ids;
            this._misses = held.misses;
        } else {
            this._misses = {};
        }
        // A held block keeps its last shape and text until it returns or expires.
        for (const b of blocks)
            this._last.set(b.id, b);
        for (const id of [...this._last.keys()]) {
            if (!ids.includes(id))
                this._last.delete(id);
        }
        const shape = JSON.stringify([separate, this._prefs.appearance, ids.map(id => shapeOf(this._last.get(id)))]);
        if (shape !== this._shape) {
            this._shape = shape;
            this._rebuild(ids, separate);
        }
        this._shown = ids;
        for (const [id, widget] of this._widgets) {
            const block = byId.get(id);
            if (block)
                widget.update(block, this._templates(block), this._prefs.bar_colors);
        }
        const any = ids.length > 0;
        this._strip.visible = !separate && any;
        this._icon.visible = separate || !(this._prefs.hide_icon && any);
    }

    _rebuild(ids, separate) {
        this._clear();
        const container = this._indicator.container;
        const parent = container.get_parent();
        let position = parent ? parent.get_children().indexOf(container) : 0;
        for (const id of ids) {
            const block = this._last.get(id);
            const widget = new ReadoutBlock(block);
            widget.update(block, this._templates(block), this._prefs.bar_colors);
            this._widgets.set(id, widget);
            if (separate) {
                const button = new ReadoutButton(block.label ?? id, () => this._onDetail(DETAIL_OF[id] ?? 'cpu'));
                button.add_child(widget.actor);
                Main.panel.addToStatusArea(`${this._uuid}-readout-${id}`, button, Math.max(position, 0), 'right');
                position++;
                this._buttons.set(id, button);
            } else {
                this._strip.add_child(widget.actor);
            }
        }
    }

    // Same patterns as the System tab (SystemView.loc).
    _locale() {
        return {radix: F.regionRadix(), percent: _('{}%'), days_hours: _('{}d {}h'), hours_minutes: _('{}h {}min'),
            minutes: _('{}min'), remaining: _('{}h {}m')};
    }
}
```

- [ ] **Step 3: `indicator.js` bağlantısı**

Değişiklik 1 — bul:

```js
import {MixerView} from './mixer.js';
import {buildPanelModel, DEFAULT_TAB, formatUntil, micRowModel, stateChangeNeedsRender} from './model.js';
import {closeOpenPicker, closeOpenStrip} from './sound-widgets.js';
import {SystemView} from './system.js';
```

yerine:

```js
import {MixerView} from './mixer.js';
import {buildPanelModel, DEFAULT_TAB, formatUntil, micRowModel, stateChangeNeedsRender} from './model.js';
import {ReadoutView} from './readouts.js';
import {closeOpenPicker, closeOpenStrip} from './sound-widgets.js';
import {SystemView} from './system.js';
```

Değişiklik 2 — bul:

```js
        const gicon = Gio.icon_new_for_string(`${extension.path}/icons/ubikit-symbolic.svg`);
        this._box = new St.BoxLayout({style_class: 'panel-status-indicators-box'});
        this._box.add_child(new St.Icon({gicon, style_class: 'system-status-icon'}));
        this._micIcon = new St.Icon({icon_name: 'microphone-disabled-symbolic',
            style_class: 'system-status-icon ubikit-mic-muted', visible: false});
```

yerine:

```js
        const gicon = Gio.icon_new_for_string(`${extension.path}/icons/ubikit-symbolic.svg`);
        this._box = new St.BoxLayout({style_class: 'panel-status-indicators-box'});
        this._icon = new St.Icon({gicon, style_class: 'system-status-icon'});
        this._box.add_child(this._icon);
        this._micIcon = new St.Icon({icon_name: 'microphone-disabled-symbolic',
            style_class: 'system-status-icon ubikit-mic-muted', visible: false});
```

Değişiklik 3 — bul:

```js
                // The service may have restarted and lost every lease.
                this._leases?.resend();
                this._queueRender();
            },
```

yerine:

```js
                // The service may have restarted and lost every lease.
                this._leases?.resend();
                this._readouts?.update(this._states);
                this._queueRender();
            },
```

Değişiklik 4 — bul:

```js
                this._shortcuts?.update(this._states);
                this._updateMicIcon();
                if (stateChangeNeedsRender(this._catalog, this._activeTab, id))
                    this._queueRender();
```

yerine:

```js
                this._shortcuts?.update(this._states);
                this._updateMicIcon();
                if (id.startsWith('monitor_') || id === 'connected_devices')
                    this._readouts?.update(this._states);
                if (stateChangeNeedsRender(this._catalog, this._activeTab, id))
                    this._queueRender();
```

Değişiklik 5 — bul:

```js
                    this._shortcuts?.removeAll();
                    this._micIcon.visible = false;
                }
                this._queueRender();
```

yerine:

```js
                    this._shortcuts?.removeAll();
                    this._micIcon.visible = false;
                    this._readouts?.update(new Map());
                }
                this._queueRender();
```

Değişiklik 6 — bul:

```js
        this._monitorPrefs = this._readMonitorPrefs();
        this._systemView.setPrefs(this._monitorPrefs);
        this._shortcuts = new ShortcutManager(extension, this._client);
        this.menu.connect('open-state-changed', (_menu, open) => {
```

yerine:

```js
        this._monitorPrefs = this._readMonitorPrefs();
        this._systemView.setPrefs(this._monitorPrefs);
        this._readouts = new ReadoutView({
            indicator: this, box: this._box, icon: this._icon, uuid: extension.uuid, leases: this._leases,
            onDetail: kind => this.openDetail(kind),
        });
        this._readouts.setPrefs(this._monitorPrefs);
        this._shortcuts = new ShortcutManager(extension, this._client);
        this.menu.connect('open-state-changed', (_menu, open) => {
```

Değişiklik 7 — bul:

```js
            this._monitorPrefs = this._readMonitorPrefs();
            this._systemView?.setPrefs(this._monitorPrefs);
            return GLib.SOURCE_REMOVE;
        });
```

yerine:

```js
            this._monitorPrefs = this._readMonitorPrefs();
            this._systemView?.setPrefs(this._monitorPrefs);
            this._readouts?.setPrefs(this._monitorPrefs);
            return GLib.SOURCE_REMOVE;
        });
```

Değişiklik 8 — bul:

```js
        }
        // Before the client: the views' last `unwatch` calls still go out.
        this._systemView?.destroy();
        this._systemView = null;
```

yerine:

```js
        }
        // Before the client: the views' last `unwatch` calls still go out.
        this._readouts?.destroy();
        this._readouts = null;
        this._systemView?.destroy();
        this._systemView = null;
```


- [ ] **Step 4: Stil** — `stylesheet.css` sonuna:

```css
/* Top bar readouts (spec §8.7). */
.ubikit-readouts { spacing: 8px; margin-right: 6px; }
.ubikit-readout { spacing: 3px; }
.ubikit-readout-column { spacing: 0; }
.ubikit-readout-label { font-size: 7pt; letter-spacing: 0.05em; color: rgba(255, 255, 255, 0.7); }
.ubikit-readout-value { font-size: 10pt; font-weight: bold; font-feature-settings: "tnum"; }
.ubikit-readout-line { font-size: 8pt; font-weight: bold; font-feature-settings: "tnum"; }
.ubikit-readout-letters { font-size: 6pt; font-weight: bold; color: rgba(255, 255, 255, 0.7); }
.ubikit-readout-icon { icon-size: 16px; }
.ubikit-readout-dot { width: 6px; height: 6px; border-radius: 3px; margin: 0 2px; }
.ubikit-readout-dot-normal { background-color: #2ec27e; }
.ubikit-readout-dot-caution { background-color: #f6d32d; }
.ubikit-readout-dot-critical { background-color: #e01b24; }
.ubikit-readout-dot-unknown { background-color: rgba(255, 255, 255, 0.4); }
```

- [ ] **Step 5: Doğrulama**

```bash
npx --no-install eslint extension tests/extension
make test-extension
```

Expected: temiz; bütün test dosyaları `ok`. Elle duman (Görev 15 Step 9'daki yalıtılmış iç içe oturum): `gsettings set io.github.furkan.Ubikit.monitor readouts "['cpu','cpu-temperature','memory','network','disk-usage']"` → simgenin solunda şerit; `readout-appearance bars` → CPU/RAM/DSK dikey göstergeleri; `readout-separate true` → her blok ayrı düğme, tıklayınca menü o ölçümün ayrıntısında açılır; `readout-separate false` → şerit geri gelir. Menü kapalıyken `GetState monitor_cpu` `"sampling":"background"` gösterir (yalnız `topbar` kiralaması). `JS ERROR` / `Clutter-ERROR` olmamalı.

- [ ] **Step 6: Commit**

```bash
git add extension/ubikit@furkan.github.io/panel/readouts.js extension/ubikit@furkan.github.io/panel/readout-model.js \
  tests/extension/readout-model.test.js extension/ubikit@furkan.github.io/panel/indicator.js extension/ubikit@furkan.github.io/stylesheet.css
git commit -m "feat(extension): add top bar readouts

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 17: Ayarlar I — yönlendirme, arama kaydı, "Sistem İzleyici" sayfa iskeleti, Üst barda, Panelde

Spec §10.1–10.3, §3.9, §3.10, §5.1, §5.3. Görev 14'ten sonra; Görev 7–13, 15, 16 ile paralel (dosyalar ayrık). Görev 18 bu görevden sonra (aynı sayfa ve `search.rs`). Bu görev **GTK yapıştırıcısıdır**: aşağıdaki kod parçaları sözleşmelerdir (adlar, imzalar, satır kimlikleri, anahtar eşlemeleri); satırların görsel kurulumu Aşama 1 sayfalarının (`keep_awake.rs`, `audio_priority.rs`, `mixer.rs`) deseniyle yazılır.

**Files:**
- Modify: `crates/ubikit-settings/src/client.rs` (`MONITOR_IDS`, `MONITOR_PAGE`, `is_monitor`, `page_of`, `has_page`), `src/window.rs` (kenar çubuğu, `route`, `land_on`, sayfa önbelleği), `src/search.rs` (kayıtlar + testler), `src/device_list.rs` (göz/onay düğmesi), `src/audio_priority.rs` (yalnız `ListItem` alanı), `src/main.rs` (`mod monitor;`)
- Create: `crates/ubikit-settings/src/monitor/{mod,snapshot,lease,preview,topbar,panel_layout}.rs`
- Create (Görev 18 dolduracak iskeletler, her biri `pub fn group(_ctx: &Rc<Ctx>) -> Option<adw::PreferencesGroup> { None }`): `src/monitor/{readings,alerts,features,access,helper_install}.rs`

**Interfaces:**
- Consumes: `ubikit_core::monitor::{prefs::{MonitorPrefs, clean_order, clean_color, clean_thresholds, SECTIONS, SYSTEM_ROWS, blocks_of}, readouts::{ReadoutPrefs, readout_values, readout_blocks, Block}, format::Locale}`, `ubikit_core::settings::{schema_defaults, MemoryBackend, SettingsBackend, SettingValue, MONITOR_SCHEMA, MON_*}`; `live::{watch, invoke, send, status_banner, show_status, toast}`; `landing::{find_named, land}`; D-Bus `watch {client: "settings", needs}` / `unwatch {client: "settings"}` (Görev 13).
- Produces (Görev 18 kullanır):
  - `client::{MONITOR_IDS: [&str; 7], MONITOR_PAGE = "monitor", is_monitor(&str) -> bool, page_of(&str) -> &str}`.
  - `monitor::feature_row(id) -> String` (`"monitor-feature-" + kebab(id)`, ör. `monitor-feature-connected-devices`).
  - `monitor::Ctx { proxy, settings: gio::Settings /*monitor şeması*/, toast: glib::WeakRef<adw::ToastOverlay>, installed: RefCell<BTreeSet<String>>, states: RefCell<BTreeMap<String, Value>>, listeners: RefCell<Vec<Box<dyn Fn()>>> }` + `Ctx::on_change(&self, f: impl Fn() + 'static)`, `Ctx::prefs(&self) -> MonitorPrefs`, `Ctx::is_installed(&self, id) -> bool`.
  - Bağlama yardımcıları: `monitor::bind_choice(settings, key, row: &adw::ComboRow, values: &'static [&'static str])`, `monitor::bind_u32_choice(settings, key, row, values: &'static [u32])`, `monitor::string_list(labels: &[String]) -> gtk::StringList`.
  - `MonitorPage::new(proxy, catalog, toast) -> Rc<MonitorPage>`, `update(&self, catalog)`, `widget(&self) -> gtk::Widget`. Grup sırası: Üst barda, Panelde, Grafikler (T17) · Ölçümler, Uyarılar (T18) · Özellikler (T18) · Yönetici yardımcısı (T18).

**Plan kararı 19:** spec §10.2'deki gösterge "satır seçenekleri" (bellek basınç noktası, ağ yükleme üstte, disk gösterimi) liste satırının içinde değil, listenin hemen altında ayrı satırlardır (`device_list.rs` sürükle-bırak satırlarını sade tutar; davranış aynı).

- [ ] **Step 1: Yönlendirme sözleşmesi (test önce)**

`client.rs`:

```rust
/// The seven System Monitor features share one settings page (spec §10.1).
pub const MONITOR_IDS: [&str; 7] = [
    "monitor_cpu",
    "monitor_gpu",
    "monitor_memory",
    "monitor_network",
    "monitor_disk",
    "monitor_power",
    "connected_devices",
];
pub const MONITOR_PAGE: &str = "monitor";

pub fn is_monitor(id: &str) -> bool {
    MONITOR_IDS.contains(&id)
}

/// The sidebar page that holds feature `id`'s settings.
pub fn page_of(id: &str) -> &str {
    if is_monitor(id) {
        MONITOR_PAGE
    } else {
        id
    }
}

/// Features with a page in this app (the monitors through the shared one).
pub fn has_page(id: &str) -> bool {
    matches!(
        id,
        "keep_awake" | "mixer" | "sound_output_switcher" | "audio_priority" | "mic_mute" | MONITOR_PAGE
    ) || is_monitor(id)
}
```

`window.rs` — `sidebar_entries` monitörleri tek girdiye toplar; `route` `--page`/`OpenSettings` hedefini çözer (D31):

```rust
/// Sidebar pages: the hub, General, then each installed feature with
/// settings; the System Monitor features share one "monitor" entry, placed
/// where the first of them is.
pub fn sidebar_entries(catalog: Option<&Catalog>) -> Vec<(String, String)> {
    let mut entries = vec![
        ("hub".to_string(), gettext("Features")),
        ("general".to_string(), gettext("General")),
    ];
    for f in catalog.iter().flat_map(|c| c.pages()) {
        if !client::is_monitor(&f.id) {
            entries.push((f.id.clone(), f.name.clone()));
        } else if !entries.iter().any(|(id, _)| id == client::MONITOR_PAGE) {
            entries.push((client::MONITOR_PAGE.to_string(), gettext("System Monitor")));
        }
    }
    entries
}

/// A requested page: a monitor feature opens the shared page on its row.
pub fn route(page: &str) -> (String, Option<String>) {
    if client::is_monitor(page) {
        (client::MONITOR_PAGE.to_string(), Some(monitor::feature_row(page)))
    } else {
        (page.to_string(), None)
    }
}
```

`window.rs` testleri (`#[cfg(test)] mod tests` yoksa ekle; `search.rs` testlerindeki `catalog(&[..])` yardımcısının aynısını kullan):

```rust
#[test]
fn monitors_share_one_sidebar_entry() {
    let c = catalog(&["keep_awake", "monitor_cpu", "monitor_disk"]);
    let ids: Vec<_> = sidebar_entries(Some(&c)).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["hub", "general", "keep_awake", "monitor"]);
}

#[test]
fn monitor_pages_route_to_their_row() {
    assert_eq!(route("monitor_gpu"), ("monitor".into(), Some("monitor-feature-gpu".into())));
    assert_eq!(route("connected_devices"), ("monitor".into(), Some("monitor-feature-connected-devices".into())));
    assert_eq!(route("keep_awake"), ("keep_awake".into(), None));
}
```

(`catalog` yardımcısı katalog sırasını korur; `keep_awake` katalogda monitörlerden önceyse beklenen sıra yukarıdaki gibidir — değilse beklentiyi katalog sırasına göre yaz.)

`feature_row` `monitor/mod.rs`'te:

```rust
pub fn feature_row(id: &str) -> String {
    format!("monitor-feature-{}", id.trim_start_matches("monitor_").replace('_', "-"))
}
```

`present()` ve arama `open()` aynı iniş yolunu kullanır: `open()`'daki "sayfa hâlâ kenar çubuğunda mı → `body.content()` → `landing::find_named` → `landing::land`" bölümünü `fn land_on(self: &Rc<Self>, page: &str, row: &str)`'a taşı; `present()`:

```rust
let (page, row) = route(page);
ui.state.borrow_mut().page = page.clone();
ui.render();
ui.window.present();
if let Some(row) = row {
    ui.land_on(&page, &row);
}
```

Sayfa önbelleği: `Ui`'ye `monitor: RefCell<Option<Rc<monitor::MonitorPage>>>`; `page_widget`'te `"monitor"` kolu `get_or_insert_with(|| MonitorPage::new(proxy, catalog, &self.toast))`, sonra `page.update(catalog)` ve `page.widget()` (hub deseni). `render()`'daki `retain` monitör sayfası kenar çubuğundan düşünce `*self.monitor.borrow_mut() = None` da yapar.

Run: `cargo test -p ubikit-settings window::tests` → 2 PASS.

- [ ] **Step 2: Arama kaydı (`search.rs`)**

Koordinatör notu (bağlayıcı): **yeni her Sistem İzleyici satırı `ENTRIES`'e kaydedilir ve kararlı widget adı taşır** (`.name("<row_id>")` / `set_widget_name("<row_id>")`); `title`/`subtitle` sayfanın `gettext("…")`'e verdiği msgid'in aynısıdır.

1. `items()`: kurulu ve uygulanmış monitör özellikleri hub satırı yerine sayfadaki satırlarına götürür:

```rust
for f in catalog.iter().flat_map(|c| &c.features) {
    if client::is_monitor(&f.id) && f.installed && f.implemented {
        out.push(Item {
            page: client::MONITOR_PAGE.into(),
            row: Some(crate::monitor::feature_row(&f.id)),
            title: f.name.clone(),
            subtitle: f.description.clone(),
            keywords: Vec::new(),
        });
    } else if !shown(&f.id) {
        // … mevcut hub satırı …
    }
}
```

2. Testler: `page_source` `String` döndürür; `"monitor"` kolu sayfanın bütün dosyalarını birleştirir:

```rust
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
```

(diğer kollar `.to_string()`; çağıranlar `&page_source(..)` kullanır). `every_feature_page_has_entries` sayfa kümesini `client::page_of` ile toplar (yedi monitör → tek `"monitor"`), tekrarları atar. Yeni test:

```rust
#[test]
fn installed_monitors_are_found_on_their_shared_page() {
    let items = items(Some(&catalog(&["monitor_cpu"])));
    assert!(items.iter().any(|i| i.page == "monitor" && i.row.is_none()));
    let cpu = items.iter().find(|i| i.row.as_deref() == Some("monitor-feature-cpu")).unwrap();
    assert_eq!(cpu.page, "monitor");
    assert!(items.iter().any(|i| i.row.as_deref() == Some("feature:monitor_gpu") && i.page == "hub"));
}
```

3. Kural: bu sayfada `.name(..)` taşıyan **her** satırın bir `ENTRIES` girdisi vardır (dinamik liste satırları hariç: göstergeler, bölümler, bloklar). Bu görevin girdileri (`page: "monitor"`, sayfa kenar çubuğu sırasında `general`'den sonra, ses sayfalarıyla aynı blokta):

| row | title (msgid) | subtitle | keywords |
|---|---|---|---|
| `monitor-topbar` | `In the Top Bar` | `Choose what appears next to the Ubikit icon.` | `readouts, indicator, panel` |
| `monitor-readout-appearance` | `Usage Display` | `Bars apply to CPU, GPU, memory and disk usage. Other readings stay numeric.` | `bars, values, style` |
| `monitor-bar-colors` | `Bar Colors and Thresholds` | `` | `color, threshold` |
| `monitor-combine` | `Combine Usage and Temperature` | `` | `` |
| `monitor-separate` | `Separate Readouts` | `Show each reading as its own top bar item.` | `split` |
| `monitor-spacing` | `Top Bar Spacing` | `` | `compact, standard, width` |
| `monitor-hide-icon` | `Hide the App Icon While Showing Readings` | `` | `` |
| `monitor-panel` | `In the Panel` | `Drag sections to reorder them; show or hide them with the eye.` | `sections, blocks, order, hide` |
| `monitor-memory-dot` | `Memory pressure dot` | `` | `RAM` |
| `monitor-upload-first` | `Show upload first` | `` | `network` |
| `monitor-disk-style` | `Disk display` | `` | `free, used, space` |
| `monitor-graphs` | `Graphs` | `` | `history, chart` |
| `monitor-graph-cpu` … `monitor-graph-battery` (7 satır) | `CPU`, `GPU`, `Memory`, `Network`, `Disk activity`, `System power`, `Battery` | `` | `graph` |
| `monitor-graph-scale` | `Show Graph Scale` | `` | `ceiling, axis` |

Run: `cargo test -p ubikit-settings search` → PASS (Step 4–6'da satırlar adlandırıldıktan sonra; o zamana kadar `every_entry_matches_its_page_source` kırmızıdır — beklenen).

- [ ] **Step 3: `device_list.rs` — göz/onay düğmesi**

`ListItem`'e `pub toggle: Option<Toggle>` eklenir (`#[derive(Clone, Copy, PartialEq)] pub enum Toggle { Check(bool), Eye(bool) }`); `audio_priority.rs:93`'teki tek kurulum `toggle: None` alır. `DeviceList::with_toggle(on_move, on_toggle: Rc<dyn Fn(String, bool)>)`; satırda `Check` → önek `gtk::CheckButton` (`valign Center`), `Eye(shown)` → sonek düz `gtk::ToggleButton` (`icon_name` `view-reveal-symbolic`/`view-conceal-symbolic`, `tooltip_text` `gettext("Show")`/`gettext("Hide")`, `css_classes ["flat"]`); gizli satır `dim-label` + alt yazı `gettext("Hidden")`. Düğme işleyicisi satırı değil, yalnız id'yi ve yeni değeri `on_toggle`'a verir (Aşama 1 kuralı: işleyici bağlandığı öğeyi yakalamaz). Mevcut iki saf testi değiştirme.

- [ ] **Step 4: Sayfa iskeleti (`monitor/mod.rs`, `snapshot.rs`, `lease.rs`)**

`snapshot.rs` — çekirdeğin `MonitorPrefs::read`'i `SettingsBackend` ister; ayarlar uygulaması gio'dan bir anlık kopya kurar:

```rust
//! A MemoryBackend copy of the monitor schema, so the settings app reads
//! preferences with the same cleaning rules as ubikitd (MonitorPrefs::read).
use ubikit_core::monitor::prefs::MonitorPrefs;
use ubikit_core::settings::{schema_defaults, MemoryBackend, SettingValue, SettingsBackend, MONITOR_SCHEMA};

pub fn prefs(settings: &gio::Settings) -> MonitorPrefs {
    use gio::prelude::*;
    let mut b = MemoryBackend::with_defaults();
    for (schema, keys) in schema_defaults() {
        if schema != MONITOR_SCHEMA {
            continue;
        }
        for (key, default) in keys {
            let v = match default {
                SettingValue::Bool(_) => SettingValue::Bool(settings.boolean(key)),
                SettingValue::U32(_) => SettingValue::U32(settings.uint(key)),
                SettingValue::Str(_) => SettingValue::Str(settings.string(key).into()),
                SettingValue::StrList(_) => {
                    SettingValue::StrList(settings.strv(key).iter().map(|s| s.to_string()).collect())
                }
            };
            // Out-of-range values stay at the default, like MonitorPrefs::read.
            let _ = b.set(MONITOR_SCHEMA, key, v);
        }
    }
    MonitorPrefs::read(&b)
}
```

Test (`snapshot.rs`, `gio::Settings` ister → `#[ignore]`'suz yalnız `MemoryBackend` tarafı): `MonitorPrefs::read(&MemoryBackend::with_defaults()) == MonitorPrefs::default()` zaten çekirdekte; burada test yok, `make test` sırasında şema derli değil.

`lease.rs` — sayfa görünürken (`map`) kurulu monitörler için `watch {client: "settings", needs}` 5 s'de bir; `unmap`/`destroy`'da `unwatch`. İhtiyaçlar: açık göstergelerin `topbar` ihtiyaçları (önizleme için) — eklentideki `READOUT_NEEDS` tablosunun Rust kopyası; göstergesi olmayan kurulu özellik kiralama almaz (erişim/durum alanları kiralamasız da yayınlanır):

```rust
pub const READOUT_NEEDS: &[(&str, &str, &str)] = &[
    ("cpu", "monitor_cpu", "usage"), ("cpu-temperature", "monitor_cpu", "temperature"),
    ("gpu", "monitor_gpu", "usage"), ("gpu-temperature", "monitor_gpu", "temperature"),
    ("memory", "monitor_memory", "usage"), ("battery", "monitor_power", "battery"),
    ("battery-time", "monitor_power", "battery"), ("battery-temperature", "monitor_power", "battery"),
    ("peripheral-battery", "monitor_power", "peripherals"), ("network", "monitor_network", "rates"),
    ("disk-usage", "monitor_disk", "usage"), ("disk-activity", "monitor_disk", "activity"),
    ("connected-devices", "connected_devices", "devices"), ("power", "monitor_power", "power"),
];

/// feature → sorted needs for the enabled readouts of installed features.
pub fn needs(readouts: &[String], installed: &BTreeSet<String>) -> BTreeMap<String, Vec<String>> { … }
```

Test: `needs(&["cpu".into(), "cpu-temperature".into(), "power".into()], &{"monitor_cpu"})` → `{"monitor_cpu": ["temperature", "usage"]}` (kurulu olmayan `monitor_power` yok). Zamanlayıcı `glib::timeout_add_seconds_local(5, …)` sayfanın `map`'inde kurulur, `unmap`'te `SourceId::remove()` + her özelliğe `unwatch`; kapanış zayıf referansla (`downgrade`).

`mod.rs` — `MonitorPage`: kök `gtk::Box` (dikey) = `live::status_banner()` + `adw::PreferencesPage` (`description(gettext("What the top bar and the panel show about your computer, and when you are warned."))`). `Ctx`'i kurar; her kurulu monitör için `live::watch(proxy, id, &root, …)` durumu `ctx.states`'e yazar ve dinleyicileri çağırır; `error` durumundaki özellik için banner (`live::show_status`, "Tekrar dene" → `retry`). Grupları sırayla ekler (`topbar::group`, `panel_layout::groups`, `readings::group`, `alerts::group`, `features::group`, `helper_install::group`; `None` dönenler atlanır). `update(catalog)` kurulu kümeyi yeniler, değiştiyse sayfayı yeniden kurar (önbellekteki widget yerine yenisi; `window.rs` her render'da `widget()`'ı yeniden okur). `bind_choice`:

```rust
/// Binds a string key with `<choices>` to a combo row; `values[i]` is item i.
pub fn bind_choice(settings: &gio::Settings, key: &'static str, row: &adw::ComboRow, values: &'static [&'static str]) {
    settings
        .bind(key, row, "selected")
        .mapping(move |v, _| {
            let s: String = v.get()?;
            Some((values.iter().position(|x| *x == s).unwrap_or(0) as u32).to_value())
        })
        .set_mapping(move |v, _| {
            let i: u32 = v.get().ok()?;
            values.get(i as usize).map(|s| s.to_variant())
        })
        .build();
}
```

`bind_u32_choice` aynı, `u32` değerlerle (`interval-seconds` 1/2/5). Aşama 1 kuralları: `use_markup(false)` `.title()`'dan önce (sistemden gelen metinler için), işleyiciler kökü zayıf tutar.

- [ ] **Step 5: "Üst barda" grubu (`topbar.rs`, `preview.rs`)**

Grup `.name("monitor-topbar")`, başlık `gettext("In the Top Bar")`, açıklama `gettext("Choose what appears next to the Ubikit icon.")`.
- **Önizleme** (`preview.rs`): koyu yuvarlatılmış `gtk::Box` (`css_classes ["card"]`, yatay); `ReadoutPrefs::from_prefs(&ctx.prefs())`, `readout_values(&ctx.states, &rp)`, `readout_blocks(&rp, &values, &locale())` → her blok için dikey kutu: etiket (`caption`, `dim-label`) + değer satır(lar)ı (`numeric` sınıfı); `bar` varsa 10×20 `gtk::DrawingArea` (`set_draw_func`: çerçeve + `filled`/17 doluluk, renk `prefs.bar_colors[level]`, `None` → kesik orta çizgi); `icon` → `gtk::Image::from_icon_name`; `dot` → 8 px renkli nokta. Blok yoksa `dim-label` "Açık gösterge yok" (`gettext("No readouts on")`). `ctx.on_change` ve monitör ayar `changed` sinyalinde yeniden çizilir. `locale()` = `ubikit_core::monitor::format::Locale { radix: radix(), percent: gettext("{}%"), … }` (ubikitd'deki `monitor_common::locale` ile aynı alanlar; radix `libc::nl_langinfo(RADIXCHAR)` — `libc` Görev 1'de eklendi).
- **Gösterge listesi:** `DeviceList::with_toggle` (`Toggle::Check(on)`), öğeler `prefs.readout_order` sırasıyla; başlıklar: `cpu` "CPU usage", `cpu-temperature` "CPU temperature", `gpu` "GPU usage", `gpu-temperature` "GPU temperature", `memory` "Memory", `battery` "Battery", `battery-time` "Battery time remaining", `battery-temperature` "Battery temperature", `peripheral-battery` "Peripheral battery", `network` "Network speed", `disk-usage` "Disk usage", `disk-activity` "Disk activity", `connected-devices` "Connected Devices", `power` "System power" (hepsi `gettext`). Özelliği kurulu değilse `dimmed` + alt yazı `gettext("Feature not installed")` ve onay duyarsız. Taşıma → `readout-order` = `clean_order(yeni sıra)`; onay → `readouts` listesine ekle/çıkar.
- Liste altı satırlar (Plan kararı 19): `SwitchRow` "Memory pressure dot" (`.name("monitor-memory-dot")`; açık = `readout-memory-style` `both`, kapalı `percent`; `dot` değeri açık sayılır), `SwitchRow` "Show upload first" (`readout-network-upload-first`, `.name("monitor-upload-first")`), `ComboRow` "Disk display" (`.name("monitor-disk-style")`; "Usage percent"/"Available space"/"Used space" ↔ `percent`/`free`/`used`, `bind_choice`).
- `ComboRow` `.name("monitor-readout-appearance")` "Usage Display" (Values/Bars ↔ `values`/`bars`) + alt yazı tablodaki metin. `ExpanderRow` `.name("monitor-bar-colors")` "Bar Colors and Thresholds": üç `adw::ActionRow` + `gtk::ColorDialogButton` (Normal/Medium/High; başlangıç `gdk::RGBA::parse(&prefs.bar_colors[i])`; `notify::rgba` → `#RRGGBB` büyük harf, `clean_color` ile yaz), iki `SpinRow` "Medium starts at" (1–99) / "High starts at" (2–100); değişince `clean_thresholds(medium, high)` sonucu iki anahtara yazılır (yüksek ≤ orta ise varsayılana döner — çekirdek kuralı). `SwitchRow`'lar: `monitor-combine` (`readout-combine-temperatures`), `monitor-separate` (`readout-separate`, alt yazı tablodaki), `monitor-hide-icon` (`readout-hide-icon`); `ComboRow` `monitor-spacing` "Top Bar Spacing" (Compact/Standard ↔ `compact`/`standard`).

- [ ] **Step 6: "Panelde" ve "Grafikler" grupları (`panel_layout.rs`)**

Grup `.name("monitor-panel")` "In the Panel", açıklama tablodaki. Bölüm listesi `DeviceList::with_toggle` (`Toggle::Eye(!hidden.contains("section:<id>"))`), başlıklar "System"/"Network"/"Disks"/"Power"; sıra `panel-section-order`. Her bölüm için `adw::ExpanderRow` (başlık bölüm adı) içinde blok listesi (aynı bileşen, `Toggle::Eye`, gizli öğe `"<bölüm>:<blok>"`), sıra `panel-<bölüm>-order`; Sistem bölümünde ayrıca "CPU", "GPU", "Per-core usage" göz satırları (`system:cpu`, `system:gpu`, `system:cpu-cores`). Blok başlıkları: system `temps` "Temperatures", `usage` "Hardware usage", `memory` "Memory", `uptime` "Uptime", `connected-devices` "Connected Devices"; network `speed` "Speed", `totals` "This session", `addresses` "Local IPv4", `test` "Speed test"; disk `usage` "Disk usage", `activity` "Live activity", `smart` "SMART", `protection` "External protection", `tools` "Tools"; power `charge` "Battery", `temperature` "Battery temperature", `system` "System", `adapter` "Adapter", `battery` "Battery flow", `remaining` "Battery time remaining", `health` "Battery health", `peripherals` "Peripheral battery". Yazımlar: sıra `clean_order(&yeni, canonical)`, gizli küme sıralı `strv`. "Reset" düğmesi (grup başlık soneki, `.name("monitor-panel-reset")`): beş sıra anahtarını `reset`, `panel-hidden` = `[]`.

"Graphs" grubu `.name("monitor-graphs")`: yedi `SwitchRow` (`.name("monitor-graph-<ad>")`; `graph-cpu` "CPU", `graph-gpu` "GPU", `graph-memory` "Memory", `graph-network` "Network", `graph-disk` "Disk activity", `graph-power` "System power", `graph-battery` "Battery"; `settings.bind(key, &row, "active")`) + `SwitchRow` `.name("monitor-graph-scale")` "Show Graph Scale" (`graph-scale`).

- [ ] **Step 7: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikit-settings --all-targets -- -D warnings
cargo test -p ubikit-settings
git checkout -- po/ 2>/dev/null || true
```

Expected: temiz; `search` testlerinin hepsi (yeni `installed_monitors_are_found_on_their_shared_page` dahil) ve `window::tests` PASS. Elle duman (Görev 15'teki yalıtılmış iç içe oturum veya gerçek oturumda yalnız okuma): `ubikit-settings --page=monitor_disk` → "System Monitor" sayfası açılır (Özellikler satırı Görev 18'de gelir; o zamana kadar sayfa başında kalır); arama alanına "bars" → "Usage Display" sonucu, Enter → satıra iner; gösterge onayı → `gsettings get io.github.furkan.Ubikit.monitor readouts` değişir, önizleme güncellenir.

```bash
git add crates/ubikit-settings/src/client.rs crates/ubikit-settings/src/window.rs crates/ubikit-settings/src/search.rs \
  crates/ubikit-settings/src/device_list.rs crates/ubikit-settings/src/audio_priority.rs crates/ubikit-settings/src/main.rs \
  crates/ubikit-settings/src/monitor
git commit -m "feat(settings): add the System Monitor page with top bar and panel layout

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 18: Ayarlar II — Ölçümler, Uyarılar, Özellikler, erişim satırları, yardımcı kurulumu

Spec §10.2 (3–5), §10.5, §3.11, §9.4–9.6. Görev 17'den sonra (aynı sayfa ve `search.rs`); Görev 13, 15, 16 ile paralel. Saf kısımlar (erişim satırı modeli, °F dönüşümü, bildirim izni yorumu, pkexec sonucu) birim testlidir; GTK kurulumu Görev 17'nin `Ctx`/`bind_choice` desenini kullanır.

**Files:**
- Modify (Görev 17'nin iskeletlerini doldur): `crates/ubikit-settings/src/monitor/{readings,alerts,features,access,helper_install}.rs`
- Modify: `crates/ubikit-settings/src/search.rs` (yalnız `ENTRIES`'e ekleme)

**Interfaces:**
- Consumes: Görev 17 `monitor::{Ctx, bind_choice, bind_u32_choice, feature_row}`, `client::{MONITOR_IDS, is_monitor}`; `ubikit_core::settings::{MON_INTERVAL, MON_TEMPERATURE_UNIT, MON_SPEED_UNIT, MON_MEMORY_METRIC, MON_COOLDOWN, ALERT_*, DISK_EJECT_EXCLUDED}`, `ubikit_core::catalog::schema_id`, `ubikit_core::monitor::prefs::clean_excluded`; servis eylemleri `grant_access` / `revoke_access` / `refresh_access {capability}` (`monitor_power`: `system_power`, `monitor_disk`: `disk_health`), `retry`; durum alanları `access.<anahtar>.{state, reason}`, `helper` (`missing|installed|outdated|unreachable`), disk `volumes[].{name, ejectable}`.
- Produces: kullanıcıya görünen son ayarlar; `ENTRIES` girdileri (aşağıda).

- [ ] **Step 1: Saf modeller (test önce) — `access.rs`, `alerts.rs`, `helper_install.rs`**

`access.rs`:

```rust
#[derive(Debug, PartialEq)]
pub enum Suffix { Grant, Revoke, Spinner, None }

#[derive(Debug, PartialEq)]
pub struct RowModel { pub title: String, pub subtitle: String, pub suffix: Suffix }

/// One access row (spec §10.5). `key` is the `access` map key, `entry` its
/// value; unknown keys get no row.
pub fn row_model(key: &str, entry: &Value) -> Option<RowModel> {
    let title = match key {
        "system_power" => gettext("System power"),
        "disk_health" => gettext("Disk health (SMART details)"),
        "gpu_usage" => gettext("GPU usage"),
        "network_apps" => gettext("Network use per app"),
        "energy_impact" => gettext("Energy use per app"),
        _ => return None,
    };
    let needs = match key {
        "system_power" => gettext("This reading needs administrator permission. Ubikit only reads average watts over at least 1 second; raw energy counters never leave the helper."),
        _ => gettext("This reading needs administrator permission. Adds power cycles, total read and written, and health percentage; the serial number is not read."),
    };
    let (subtitle, suffix) = match (entry["state"].as_str(), entry["reason"].as_str()) {
        (Some("needs_permission"), _) => (needs, Suffix::Grant),
        (Some("pending"), _) => (gettext("Waiting for permission…"), Suffix::Spinner),
        (Some("granted"), _) => (gettext("Permission granted. Measuring."), Suffix::Revoke),
        (Some("unavailable"), reason) => (unavailable_note(key, reason), Suffix::None),
        _ => return None,
    };
    Some(RowModel { title, subtitle, suffix })
}

fn unavailable_note(key: &str, reason: Option<&str>) -> String {
    match (key, reason) {
        ("gpu_usage", _) => gettext("This driver (nouveau) does not report GPU usage. Temperature is shown."),
        ("network_apps", _) => gettext("Network use per app needs counting rules or an eBPF program in the kernel; Ubikit's read-only helper does not do that."),
        ("energy_impact", _) => gettext("Linux does not measure energy per app; the list adds up each app's CPU and GPU share (the same approach as Vorssaint)."),
        (_, Some("missing_tool")) => gettext("This reading needs the smartmontools package (sudo apt install smartmontools)."),
        _ => gettext("Not available on this hardware."),
    }
}

/// The capability behind a grantable row and the feature that owns it.
pub fn capability(key: &str) -> Option<(&'static str, &'static str)> {
    match key {
        "system_power" => Some(("monitor_power", "system_power")),
        "disk_health" => Some(("monitor_disk", "disk_health")),
        _ => None,
    }
}
```

Testler: `needs_permission` → `Suffix::Grant`; `granted` → `Revoke`; `pending` → `Spinner`; `unavailable` + `missing_tool` → alt yazı "smartmontools" içerir; `gpu_usage`/`unavailable` → nouveau notu; bilinmeyen anahtar → `None`; `capability("disk_health") == Some(("monitor_disk", "disk_health"))`.

`alerts.rs` — sıcaklıklar °C saklanır, seçili birimde gösterilir:

```rust
/// Display value of a stored °C threshold.
pub fn shown(celsius: u32, fahrenheit: bool) -> f64 {
    if fahrenheit { (celsius as f64 * 9.0 / 5.0 + 32.0).round() } else { celsius as f64 }
}

/// Stored °C of a displayed value, clamped to the key's range and rounded to the 5-step.
pub fn stored(display: f64, fahrenheit: bool, min: u32, max: u32) -> u32 {
    let c = if fahrenheit { (display - 32.0) * 5.0 / 9.0 } else { display };
    let stepped = (c / 5.0).round() * 5.0;
    (stepped.max(min as f64).min(max as f64)) as u32
}

/// §10.2: notifications off for Ubikit → warning; banners off (Do Not Disturb) → info.
#[derive(Debug, PartialEq)]
pub enum NotifyNote { None, AppDisabled, DoNotDisturb }

pub fn notify_note(app_enabled: Option<bool>, show_banners: Option<bool>) -> NotifyNote {
    if app_enabled == Some(false) {
        NotifyNote::AppDisabled
    } else if show_banners == Some(false) {
        NotifyNote::DoNotDisturb
    } else {
        NotifyNote::None
    }
}
```

Testler: `shown(90, true) == 194.0`, `shown(40, false) == 40.0`; `stored(194.0, true, 70, 105) == 90`; `stored(250.0, true, 70, 105) == 105`; `stored(33.0, false, 30, 50) == 35`; `notify_note(Some(false), Some(false)) == AppDisabled`, `notify_note(None, Some(false)) == DoNotDisturb`, `notify_note(None, None) == None`.

`helper_install.rs`:

```rust
#[derive(Debug, PartialEq)]
pub enum PkexecOutcome { Done, Cancelled, Failed(String) }

/// pkexec exits 126 when the user dismisses the dialog, 127 when not authorized.
pub fn pkexec_outcome(code: i32, stderr: &str) -> PkexecOutcome {
    match code {
        0 => PkexecOutcome::Done,
        126 => PkexecOutcome::Cancelled,
        127 => PkexecOutcome::Failed(gettext("Not authorized")),
        _ => PkexecOutcome::Failed(stderr.lines().last().unwrap_or_default().trim().to_string()),
    }
}

/// Where the helper binary is: installed system-wide (deb or /usr/local), or the user copy to install.
#[derive(Debug, PartialEq)]
pub enum HelperFiles { Package, Local, UserCopy(PathBuf), Absent }

pub fn locate(exists: impl Fn(&Path) -> bool, home: &Path) -> HelperFiles {
    let user = home.join(".local/libexec/ubikit/ubikit-privileged-helper");
    if exists(Path::new("/usr/libexec/ubikit/ubikit-privileged-helper")) {
        HelperFiles::Package
    } else if exists(Path::new("/usr/local/libexec/ubikit/ubikit-privileged-helper")) {
        HelperFiles::Local
    } else if exists(&user) {
        HelperFiles::UserCopy(user)
    } else {
        HelperFiles::Absent
    }
}
```

Testler: `pkexec_outcome(126, "") == Cancelled`; `(1, "x\nerror: no space\n") == Failed("error: no space")`; `locate` dört durum (kapanış `|p| p == …`).

Run: `cargo test -p ubikit-settings monitor::` → önce FAIL (fonksiyonlar yok), uygulamadan sonra PASS.

- [ ] **Step 2: "Ölçümler" grubu (`readings.rs`)**

Grup `.name("monitor-readings")` başlık `gettext("Readings")`. `ComboRow`'lar: `monitor-interval` "Update Interval" (1 second / 2 seconds / 5 seconds ↔ `bind_u32_choice(MON_INTERVAL, &[1, 2, 5])`), `monitor-temperature-unit` "Temperatures" (°C / °F ↔ `celsius`/`fahrenheit`), `monitor-speed-unit` "Network Speed Unit" (MB/s / Mbps ↔ `bytes`/`bits`), `monitor-memory-metric` "Measure Memory As" (Used memory / App memory ↔ `used`/`app`).

- [ ] **Step 3: "Uyarılar" grubu (`alerts.rs`)**

Grup `.name("monitor-alerts")` başlık `gettext("Alerts")`, açıklama `gettext("Ubikit checks these while the feature runs and sends a GNOME notification. The same alert repeats only after the time below.")`. Altı `adw::ExpanderRow` (`show_enable_switch(true)`; `settings.bind(<uyarı anahtarı>, &row, "enable-expansion")`, şema = ilgili özelliğin şeması `schema_id(..)`):

| row | Başlık | Şema / anahtar | Eşik SpinRow (adım 5) |
|---|---|---|---|
| `monitor-alert-cpu` | `High CPU` | `monitor_cpu` `alert-usage` | "Above (%)" 50–100 `alert-usage-threshold` |
| `monitor-alert-cpu-temperature` | `High CPU Temperature` | `monitor_cpu` `alert-temperature` | "Above" 70–105 °C `alert-temperature-threshold` |
| `monitor-alert-memory` | `Critical Memory Pressure` | `monitor_memory` `alert-critical-pressure` | — |
| `monitor-alert-disk` | `Low Disk Space` | `monitor_disk` `alert-low-space` | "Below (% free)" 5–30 `alert-free-percent` |
| `monitor-alert-battery` | `Low Battery` | `monitor_power` `alert-low-battery` | "At or below (%)" 5–50 `alert-battery-percent` |
| `monitor-alert-battery-temperature` | `High Battery Temperature` | `monitor_power` `alert-battery-temperature` | "Above" 30–50 °C `alert-battery-temperature-threshold` |

Sıcaklık SpinRow'ları doğrudan bağlanmaz: `adjustment` aralığı `shown(min..max, f)`, değer `shown(stored, f)`; `notify::value` → `stored(..)` yazılır; `temperature-unit` değişince değer ve aralık yeniden kurulur; alt yazı "°C"/"°F". Özellik kurulu değilse satır duyarsız + alt yazı `gettext("Feature not installed")`; pil uyarıları `monitor_power` durumunda `battery.present != true` iken duyarsız + `gettext("This computer has no battery")`. `ComboRow` `monitor-alert-repeat` "Repeat the Same Alert After" (2 / 5 / 15 / 30 minutes, 1 hour ↔ `bind_u32_choice(MON_COOLDOWN, &[2, 5, 15, 30, 60])`), hiçbir uyarı açık değilken duyarsız.

**Bildirim izni:** `gio::SettingsSchemaSource::default()?.lookup("org.gnome.desktop.notifications.application", true)` → `gio::Settings::new_full(&schema, None, Some("/org/gnome/desktop/notifications/application/io-github-furkan-ubikit/"))` → `enable`; `org.gnome.desktop.notifications` → `show-banners` (şema yoksa `None`). `notify_note(..)` → grup başında `adw::ActionRow` (`.name("monitor-alert-permission")`): `AppDisabled` → başlık `gettext("Ubikit notifications are off in GNOME Settings, so alerts cannot appear.")`, sonek düğme `gettext("Open Notification Settings")` (`gio::Subprocess::newv(["gnome-control-center", "notifications"], NONE)`); `DoNotDisturb` → `gettext("Do Not Disturb is on; alerts only appear in the notification list.")`, düğmesiz; `None` → satır gizli. İki `Settings`'in `changed` sinyalinde ve bir uyarı anahtarı açılınca `glib::timeout_add_local_once(1 s)` sonrası yeniden denetlenir (GNOME uygulama girdisini ilk bildirimde oluşturur).

- [ ] **Step 4: "Özellikler" grubu ve erişim satırları (`features.rs`, `access.rs`)**

Grup `.name("monitor-features")` başlık `gettext("Features")`. Kurulu her monitör için `adw::ExpanderRow` `.name(&feature_row(id))` (başlık katalog adı, `use_markup(false)` önce): `SwitchRow` "Enabled" (özellik şemasının `enabled`'ı); `ctx.states[id]["access"]` içindeki her anahtar için `row_model` → `adw::ActionRow` (sonek: `Grant` → `gtk::Button` `gettext("Grant Access")` `suggested-action`; `Revoke` → `gtk::Button` `gettext("Revoke Access")`; `Spinner` → `gtk::Spinner` dönen; `None` → yok). Durum değişince yalnız erişim satırları yeniden kurulur. Özelliğe özgü:
- `monitor_network`: `adw::ActionRow` `.name("monitor-speed-test-note")` başlık `gettext("Speed Test")`, alt yazı `gettext("The speed test connects to speed.cloudflare.com only when you start it. Cloudflare sees your IP address; Ubikit sends nothing else and keeps no results.")`.
- `monitor_disk`: `.name("monitor-eject-excluded")` başlık `gettext("Excluded Drives")`, alt yazı `gettext("Drives on this list are never ejected by Eject All.")`; satır başına ad + "Remove" (`user-trash-symbolic`); "Add Drive…" `gtk::MenuButton` (durumun `volumes[]` içinden `ejectable` olanların adları) ve `adw::EntryRow` "Other drive name…" (`gettext("Drive or volume name")`, Enter ile ekle). Yazım `clean_excluded(&liste)` ile `eject-excluded`'a.

**"Grant Access" akışı** (`access.rs`):

```rust
async fn grant(ctx: Rc<Ctx>, feature: &'static str, cap: &'static str, helper: &str) {
    if helper == "missing" || helper == "outdated" {
        match helper_install::install_and_grant(&ctx, cap).await {
            PkexecOutcome::Done => {}
            PkexecOutcome::Cancelled => return toast(&ctx, &gettext("Installation cancelled.")),
            PkexecOutcome::Failed(e) => {
                return toast(&ctx, &gettext("Installation failed: {}").replacen("{}", &e, 1))
            }
        }
        let _ = live::invoke(&ctx.proxy, feature, "refresh_access", json!({"capability": cap})).await;
        return;
    }
    match live::invoke(&ctx.proxy, feature, "grant_access", json!({"capability": cap})).await {
        Ok(_) => {}
        Err(e) => toast(&ctx, &e),
    }
}
```

Reddedilen/iptal edilen `Grant` servis tarafında eski duruma döner ve durumdaki `message` alanını taşır; satır alt yazısının altına `gettext("Permission was not granted.")` gösterilir (durumda `access.<anahtar>.message` varsa). "Revoke Access" → `revoke_access`. Yer tutucular `crate::i18n::fill` varsa onunla, yoksa `replacen("{}", .., 1)`.

- [ ] **Step 5: "Yönetici yardımcısı" grubu ve kurulum (`helper_install.rs`)**

Grup `.name("monitor-helper")` başlık `gettext("Administrator Helper")`, açıklama `gettext("Some readings need administrator permission. Ubikit reads them only after you allow it, through a read-only helper.")`; yalnızca `locate(..) != Absent` **ve** (yardımcı kurulu **veya** herhangi bir `access` `needs_permission`) iken görünür. Durum satırı `.name("monitor-helper-status")`: "Not installed" / "Installed (system package)" / "Installed (/usr/local)" / "Out of date" (`helper` alanı + `locate`). `Local` iken `.name("monitor-helper-remove")` "Remove Administrator Helper" düğmesi → onay `adw::MessageDialog` → `pkexec /usr/local/libexec/ubikit/ubikit-privileged-helper --self-uninstall` → `refresh_access` (her iki özelliğe).

Kurulum iletişim kutusu (`install_and_grant`): `UserCopy(path)` değilse `Failed(gettext("The helper is not installed with this copy of Ubikit."))`. Dosya listesi `path --self-install --dry-run` çıktısından (`gio::Subprocess` `STDOUT_PIPE`, `communicate_utf8_future`). `adw::MessageDialog` başlık `gettext("Install the Administrator Helper?")`, gövde: `gettext("Ubikit only reads; raw energy counters and disk serial numbers never leave the helper. This step needs the same trust as sudo make install.")` + liste (monospace `gtk::Label`, `selectable`), yanıtlar `cancel` `gettext("Cancel")` / `install` `gettext("Install and Grant Access")` (`suggested`). Onayda:

```rust
let proc = gio::Subprocess::newv(
    &[OsStr::new("pkexec"), path.as_os_str(), OsStr::new("--self-install"), OsStr::new("--grant"), OsStr::new(cap)],
    gio::SubprocessFlags::STDERR_PIPE,
)?;
let (_, stderr) = proc.communicate_utf8_future(None).await?;
pkexec_outcome(proc.exit_status(), stderr.as_deref().unwrap_or_default())
```

(`exit_status()` yalnız `if_exited()` iken anlamlı; sinyalle ölürse `Failed`.) **Asla `sudo` çağrılmaz; pkexec yalnız bu iki kullanıcı onaylı düğmeden çalışır.** Bu adımları otomatik testlerde çalıştırma — Görev 19'da elle.

- [ ] **Step 6: Arama kaydı (`search.rs` `ENTRIES`'e ekle, `page: "monitor"`)**

| row | title | subtitle | keywords |
|---|---|---|---|
| `monitor-readings` | `Readings` | `` | `` |
| `monitor-interval` | `Update Interval` | `` | `refresh, frequency, seconds` |
| `monitor-temperature-unit` | `Temperatures` | `` | `celsius, fahrenheit` |
| `monitor-speed-unit` | `Network Speed Unit` | `` | `bits, bytes, Mbps` |
| `monitor-memory-metric` | `Measure Memory As` | `` | `RAM, used, app` |
| `monitor-alerts` | `Alerts` | `Ubikit checks these while the feature runs and sends a GNOME notification. The same alert repeats only after the time below.` | `notification, warning` |
| `monitor-alert-cpu` … `monitor-alert-battery-temperature` (6) | tablodaki başlıklar | `` | `alert` |
| `monitor-alert-repeat` | `Repeat the Same Alert After` | `` | `cooldown` |
| `monitor-features` | `Features` | `` | `enable, access, permission` |
| `monitor-speed-test-note` | `Speed Test` | (yukarıdaki metin) | `cloudflare, privacy` |
| `monitor-eject-excluded` | `Excluded Drives` | `Drives on this list are never ejected by Eject All.` | `eject, disk` |
| `monitor-helper` | `Administrator Helper` | (grup açıklaması) | `root, polkit, pkexec, permission` |

(`monitor-feature-*` satırları Görev 17'nin `items()` kolu ile katalogdan bulunur; `ENTRIES`'e girmez. `monitor-alert-permission`, `monitor-helper-status`, `monitor-helper-remove` koşullu satırlardır, kayda girmez.) `every_entry_matches_its_page_source` her başlığın sayfa kaynağında `gettext("…")` olarak geçtiğini denetler.

- [ ] **Step 7: Doğrulama ve commit**

```bash
cargo fmt --all
cargo clippy -p ubikit-settings --all-targets -- -D warnings
cargo test -p ubikit-settings
git checkout -- po/ 2>/dev/null || true
```

Expected: temiz, bütün testler PASS. Elle duman: `ubikit-settings --page=monitor_power` → sayfa Özellikler'deki "Power" satırına iner ve vurgular; erişim satırı "System power — Grant Access" (yardımcı yoksa); "Grant Access" iletişim kutusunda altı dosya satırı görünür — **"Cancel" ile kapat** (gerçek kurulum Görev 19'da kullanıcı onayıyla). °F seçince sıcaklık eşikleri 194 °F vb. gösterir, `gsettings get io.github.furkan.Ubikit.monitor-cpu alert-temperature-threshold` °C kalır.

```bash
git add crates/ubikit-settings/src/monitor/readings.rs crates/ubikit-settings/src/monitor/alerts.rs \
  crates/ubikit-settings/src/monitor/features.rs crates/ubikit-settings/src/monitor/access.rs \
  crates/ubikit-settings/src/monitor/helper_install.rs crates/ubikit-settings/src/search.rs
git commit -m "feat(settings): add readings, alerts, access and helper install to the System Monitor page

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 19: Çeviriler, README, kabul betikleri ve kabul çalıştırması

Spec §11, §15, §16. **Bütün görevler birleştikten sonra**, tek başına. `po/` ve `README.md` yalnız bu görevindir.

**Files:**
- Modify: `po/POTFILES`, `po/tr.po`, `po/ubikit.pot` (üretilir), `README.md`
- Create: `tests/monitor/fixtures.sh`
- Create (rapor, commit'lenmez): `.superpowers/sdd/phase2-acceptance.md`

- [ ] **Step 1: POTFILES**

`po/POTFILES`'a ekle (Rust blokları yanına, JS'ler JS bloğuna):

```
crates/ubikit-core/src/monitor/format.rs
crates/ubikitd/src/features/monitor_common.rs
crates/ubikitd/src/features/monitor_cpu.rs
crates/ubikitd/src/features/monitor_gpu.rs
crates/ubikitd/src/features/monitor_memory.rs
crates/ubikitd/src/features/monitor_network.rs
crates/ubikitd/src/features/monitor_disk.rs
crates/ubikitd/src/features/monitor_power.rs
crates/ubikitd/src/features/monitor_access.rs
crates/ubikitd/src/features/connected_devices.rs
crates/ubikitd/src/metrics/hub.rs
crates/ubikitd/src/metrics/speed.rs
crates/ubikitd/src/metrics/notify.rs
crates/ubikit-settings/src/monitor/mod.rs
crates/ubikit-settings/src/monitor/topbar.rs
crates/ubikit-settings/src/monitor/preview.rs
crates/ubikit-settings/src/monitor/panel_layout.rs
crates/ubikit-settings/src/monitor/readings.rs
crates/ubikit-settings/src/monitor/alerts.rs
crates/ubikit-settings/src/monitor/features.rs
crates/ubikit-settings/src/monitor/access.rs
crates/ubikit-settings/src/monitor/helper_install.rs
extension/ubikit@furkan.github.io/panel/system.js
extension/ubikit@furkan.github.io/panel/system-widgets.js
extension/ubikit@furkan.github.io/panel/readouts.js
```

Önce `git grep -l 'gettext(\|n_(\|ngettext(\|_(' -- crates extension | sort` ile karşılaştır: `gettext` çağıran ama listede olmayan yeni dosya kalmamalı (ör. bir görev metni başka dosyaya koyduysa onu da ekle). Polkit iletileri `.policy` dosyasında `xml:lang="tr"` ile çevrilidir (Görev 12); POTFILES'a girmez.

- [ ] **Step 2: Türkçe çeviri**

```bash
make check-po      # ilk koşu "po/tr.po is incomplete" ile durur — beklenen
```

`po/tr.po`'daki boş/`fuzzy` girdileri spec §11 sözlüğüyle doldur. Bağlayıcı eşlemeler (sözlükte olmayanlar dahil):
- Biçim kalıpları: `{}%` → `%{}`, `{}d {}h` → `{}g {}sa`, `{}h {}min` → `{}sa {}dk`, `{}min` → `{}dk`, `{}h {}m` → `{}sa {}dk`; `%s used` → `%s kullanılıyor`, `%s available` → `%s kullanılabilir`, `%s max` → `%s maks.`, `Up for %s` → `Çalışma süresi %s`, `Latency: %d ms` → `Gecikme: %d ms`, `%d cycle`/`%d cycles` → `%d döngü` (tr tek çoğul biçim), `%d device connected`/`…devices…` → `%d aygıt bağlı`.
- Uyarı başlık/gövdeleri spec §3.11 tablosundaki Türkçe metinler (yüzde `%{}` sırasıyla).
- Ayarlar başlıkları (Görev 17/18 msgid'leri, başlık büyük harfli): "In the Top Bar" → "Üst Barda", "In the Panel" → "Panelde", "Usage Display" → "Kullanım Gösterimi", "Bar Colors and Thresholds" → "Çubuk Renkleri ve Sınırları", "Combine Usage and Temperature" → "Kullanım ve Sıcaklığı Birleştir", "Separate Readouts" → "Ölçümleri Ayrı Öğelere Ayır", "Top Bar Spacing" → "Üst Bar Aralığı", "Hide the App Icon While Showing Readings" → "Ölçümler Gösterilirken Uygulama Simgesini Gizle", "Graphs" → "Grafikler", "Show Graph Scale" → "Grafik Ölçeğini Göster", "Readings" → "Ölçümler", "Update Interval" → "Güncelleme Sıklığı", "Network Speed Unit" → "Ağ Hızı Birimi", "Measure Memory As" → "Belleği Şöyle Ölç", "Alerts" → "Uyarılar", "Repeat the Same Alert After" → "Aynı Uyarıyı Şu Süre Sonra Yinele", "Features" → "Özellikler" (mevcutsa aynen), "Excluded Drives" → "Hariç Tutulan Sürücüler", "Administrator Helper" → "Yönetici Yardımcısı", "Grant Access" → "Yetki Ver", "Revoke Access" → "Yetkiyi Kaldır", "Install and Grant Access" → "Kur ve Yetki Ver", "Install the Administrator Helper?" → "Yönetici yardımcısı kurulsun mu?", "Remove Administrator Helper" → "Yönetici Yardımcısını Kaldır", "System Monitor" → "Sistem İzleyici", "Feature not installed" → "Özellik kurulu değil", "This computer has no battery" → "Bu bilgisayarda pil yok", "Installation cancelled." → "Kurulum iptal edildi.", "Installation failed: {}" → "Kurulum başarısız: {}", "Permission was not granted." → "Yetki verilmedi.", "Waiting for permission…" → "Yetki bekleniyor…", "Permission granted. Measuring." → "Yetki verildi. Ölçüm çalışıyor.", erişim/not metinleri spec §9.4 ve §10.5 tablolarındaki Türkçeler.
- Gösterge etiketleri (`CPU`, `RAM`, `DSK`, `BAT`, `PWR`, `USB`, `KBD`…) ve birim kısaltmaları çevrilmez (msgid değildirler).

Tekrar `make check-po` → `tr: N translated messages.` (untranslated/fuzzy yok). `po/ubikit.pot`'ta yalnız tarih değiştiyse geri al (genel kısıt).

- [ ] **Step 3: README**

`## Status`'a Aşama 2 satırı: "Phase 2 (System): CPU, GPU, Memory, Network, Disks, Power and Connected Devices monitors — System tab with graphs, top bar readouts, alerts, optional read-only administrator helper." `### Known differences from the macOS app`'e spec §17 "Bilinen farklar" listesinin İngilizce özeti (uygulama başına ağ yok; enerji etkisi CPU+GPU payı; nouveau'da GPU kullanımı yok; prizde sistem gücü yalnız yetkiyle; SMART ek alanları smartmontools + yetki). Yeni bölüm `## Administrator helper (optional)`: ne okuduğu (RAPL ≥ 1 s ortalama watt, `smartctl` özeti), ne okumadığı (ham enerji sayaçları, seri numaraları), kurulum yolları (ayarlardaki "Grant Access" → pkexec, `make install-helper`, .deb), kaldırma (`make uninstall-helper`, ayarlardaki düğme, `uninstall.sh`), polkit eylemleri `io.github.furkan.Ubikit.grant-power-readings` / `io.github.furkan.Ubikit.grant-disk-health` (`data/helper/io.github.furkan.Ubikit.policy`). `## Privacy`: tek ağ bağlantısı kullanıcının başlattığı hız testi (`speed.cloudflare.com:443`).

- [ ] **Step 4: `tests/monitor/fixtures.sh`**

```bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Helpers for the Phase 2 acceptance run (spec §16). Source it:
#   . tests/monitor/fixtures.sh
# ubk_invoke and ubk_state come from the Phase 1 helpers.
. "$(dirname "${BASH_SOURCE[0]}")/../audio/pw-fixtures.sh"

# ubk_burn N SECONDS → N busy processes for SECONDS (one per core to load).
ubk_burn() {
    local i
    for ((i = 0; i < $1; i++)); do timeout "$2" yes >/dev/null & done
    wait
}

# ubk_signals FEATURE SECONDS → FeatureStateChanged signals of FEATURE seen in SECONDS.
ubk_signals() {
    timeout "$2" dbus-monitor --session \
        "type='signal',interface='io.github.furkan.Ubikit1',member='FeatureStateChanged'" 2>/dev/null \
        | grep -A1 'member=FeatureStateChanged' | grep -c "string \"$1\""
}

# ubk_cpu → ubikitd's average CPU % over 30 s (pidstat from sysstat).
ubk_cpu() {
    LC_ALL=C pidstat -p "$(pgrep -x ubikitd)" 30 1 | awk '/Average/ {print $8}'
}
```

`bash -n tests/monitor/fixtures.sh` → hata yok. (`pidstat` yoksa: `sudo apt install sysstat` — kullanıcıya sor, kendin kurma.)

- [ ] **Step 5: Otomatik doğrulama**

```bash
make check                                  # lint + test (D-Bus testleri dahil) + test-extension + check-po
cargo clippy --workspace --all-targets -- -D warnings
./target/release/ubikit-privileged-helper --self-install --dry-run   # altı yol satırı
sed 's|@LIBEXECDIR@|/usr/local/libexec/ubikit|' data/helper/ubikit-helper.service.in > /tmp/claude-1000/ubikit-helper.service \
  && systemd-analyze security --offline=true /tmp/claude-1000/ubikit-helper.service | tail -1   # ≤ 3,0 (beklenen 1.3)
```

Expected: hepsi temiz → kabul 1.

- [ ] **Step 6: Kabul çalıştırması (spec §16, bu makinede)**

Kurallar: **AC fişi asla çekilmez** (bu makinenin pil ölçeri bozuk; pil deşarjı/düşük pil maddeleri yalnız §14.3 D-Bus testleriyle doğrulanır — `dbus_monitor` testleri geçtiyse "otomatik testle doğrulandı" yaz). **Yönetici adımları (pkexec/polkit, `apt install`, `make install-helper`) yalnız kullanıcı oturumunda, kullanıcı parolayı kendisi girerek yapılır** — ajan bu adımları kullanıcıya listeler ve sonucu bekler; parola girmez, `sudo` çalıştırmaz. Gerçek oturumda ayar yazmadan önce mevcut değerleri kaydet (`dconf dump /io/github/furkan/Ubikit/ > /tmp/claude-1000/ubikit-before.dconf`) ve sonunda geri yükle (`dconf load /io/github/furkan/Ubikit/ < …`); GNOME/dconf'a yalıtılmamış bir `dbus-run-session` içinden asla yazma (Görev 15 Step 9 uyarısı).

```bash
make install && systemctl --user restart ubikitd
gnome-extensions disable ubikit@furkan.github.io && gnome-extensions enable ubikit@furkan.github.io
. tests/monitor/fixtures.sh
```

Madde → komut/kontrol (her madde için sonucu rapora "GEÇTİ / KALDI / ELLE (kullanıcı)" olarak yaz):
- **2:** Ayarlar > Özellikler: yedi izleyici "Kur"; `connected_devices` açıklaması Türkçe oturumda "Bağlı harici USB çevre birimlerini sayın."
- **3:** yedisi kurulu, panel kapalı, `readouts=[]`, uyarılar kapalı: `ubk_signals monitor_cpu 60` → `0`; `ubk_cpu` → `< 0.1`; `busctl --system list | grep -c ubikitd` → `0`; `ss -tp | grep ubikitd` → boş.
- **4–8:** paneli aç; `sensors coretemp-isa-0000` / `sensors nouveau-pci-0100` ile ±2 °C; `ubk_burn 9 30 &` + `vmstat 2 5`; `free -b`; `uptime -p`; USB bellek tak/çıkar (kullanıcıdan iste).
- **9–10:** `curl -o /dev/null -w '%{speed_download}\n' 'https://speed.cloudflare.com/__down?bytes=300000000'` (yalnız kabul için; kullanıcıya veri kullanımını söyle); 10 dk `ss -tnp | grep ubikitd` boş; "Speed test" düğmesi.
- **11:** `df -B1 /`; `dd if=/dev/zero of=$HOME/ubikit-dd bs=1M count=1024 oflag=direct && rm $HOME/ubikit-dd`; `udisksctl info -b /dev/sdb` → `Drive:` → `udisksctl info -d <ad>` (değer rapora **yazılmaz**, yalnız eşleşti/eşleşmedi — sürücü yolu seri içerir).
- **12:** `upower -i /org/freedesktop/UPower/devices/battery_BAT0 | grep percentage`.
- **13–16 (ELLE, kullanıcı):** RAPL yetkisi (kurulum iletişim kutusu → polkit), `gdbus introspect --system -d io.github.furkan.UbikitHelper1 -o /io/github/furkan/UbikitHelper`, `ReadPower` iki çağrı, "Revoke Access", `systemd-analyze security ubikit-helper.service`, 60 s sonra `systemctl status ubikit-helper` inactive; `sudo apt install smartmontools` (kullanıcı) + SMART yetkisi; `ReadDiskHealth("../sda")`/`("sdz")` → `InvalidArgs`; yardımcıyı kaldır → `busctl --system list --activatable | grep UbikitHelper` boş.
- **17–18:** göstergeleri aç (`gsettings set io.github.furkan.Ubikit.monitor readouts "['cpu','cpu-temperature','memory','network','disk-usage','connected-devices','battery']"`); bars/ayrı/simge gizle; yalnız `['cpu']` + panel kapalı: `ubk_cpu` < 0.3, `ubk_signals monitor_cpu 20` ≈ 10; `interval-seconds 5` → ≈ 4.
- **19:** `gsettings set io.github.furkan.Ubikit.monitor-cpu alert-usage-threshold 50; gsettings set io.github.furkan.Ubikit.monitor-cpu alert-usage true; gsettings set io.github.furkan.Ubikit.monitor alert-cooldown-minutes 2`; `ubk_burn 9 30` → 12–16 s'de bildirim; `ubk_burn 9 8` → yok; 1 dk sonra yük → yok; 2 dk sonra → var. Panel kapalıyken `ubk_signals monitor_cpu 30` = 0.
- **20:** `interval-seconds` 1/2/5, panel açık: `ubk_signals monitor_cpu 20` ≈ 20/10/4.
- **21 (ELLE, kullanıcı):** `systemctl suspend` + uyandırma; grafiklerde sıçrama yok.
- **22:** panel açıkken `systemctl --user restart ubikitd` → ≤ 3 s toparlanma.
- **23:** yedisini kaldır → madde 3 ölçümleri.
- **24:** `ps -o rss= -p $(pgrep -x ubikitd)` kurulumdan önce/sonra (≤ 4 MB artış); panel açık + CPU uygulamaları açık: `ubk_cpu` < 1.5.
- **25:** `LANGUAGE=tr ubikit-settings` ve `LANGUAGE=tr` oturumda panel metinleri Türkçe; `make check-po` geçer.

Sonunda gerçek ayarları geri yükle, `gsettings reset` ile kabul için değiştirilen `monitor`/özellik anahtarlarını sıfırla (kullanıcının önceki değerleri `ubikit-before.dconf`'ta).

- [ ] **Step 7: Commit**

```bash
git add po/POTFILES po/tr.po po/ubikit.pot README.md tests/monitor/fixtures.sh
git commit -m "docs, i18n: Turkish translation, README and acceptance helpers for Phase 2

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

Kabul raporu `.superpowers/sdd/phase2-acceptance.md`'ye yazılır (commit'lenmez); KALDI maddeleri için ilgili görevin dosyasında düzeltme ayrı commit'le yapılır.

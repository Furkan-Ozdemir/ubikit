# Ubikit — Aşama 2 (Sistem) Tasarımı

- **Tarih:** 2026-10-13
- **Durum:** Onaylandı (kullanıcı önerilen seçimleri önceden onayladı; kararlar §17'de)
- **Önceki aşamalar:** [Aşama 0](2026-10-12-ubikit-asama0-design.md) ve [Aşama 1](2026-10-13-ubikit-asama1-ses-design.md) —
  mimari, kurallar, D-Bus API'si, ayar modeli, sahnelenmiş `ctx.set` yazmaları, `_` önekli iç eylemler ve
  `Testing` nesnesi aynen geçerlidir; bu doküman yalnızca eklemeleri ve değişiklikleri tanımlar.
- **Davranış kaynağı:** [Vorssaint sistem izleyici araştırması](../../research/vorssaint-system-monitor.md)
  (Swift kaynaklarına atıflarla). Bu dokümanda `R§n` o araştırmanın bölüm numarasıdır.
- **Hedef:** Ubuntu 24.04, GNOME Shell 46, Wayland. Kabul kriterlerinin doğrulandığı makine (R§9.1): Dell,
  i7-8750H (12 mantıksal çekirdek, hibrit değil), Intel UHD 630 (`i915`) + GTX 1050 Ti (`nouveau`),
  `BAT0` (ölçeri bozuk: kapasite %2,7, akım 1 mA), UPower, UDisks2, polkit 124, glib-networking 2.80,
  RAPL `package-0` + `psys` (yalnızca root okur), `smartctl` **kurulu değil**.
- **İlke:** Orijinale en yakın sürüm. Vorssaint'in seçenekleri, varsayılanları, aralıkları, örnekleme
  kadansları, biçimleri ve uyarı kuralları korunur; Linux'ta karşılığı olmayan veya ayrıcalık gerektiren her
  sapma §17'de tek satır gerekçeyle kayıtlıdır. Ayrıcalık gerektiren ölçümler yalnızca kullanıcı açıkça
  yetki verirse çalışır (§9).

## 1. Amaç ve kapsam

Aşama 2, katalogdaki yedi izleyici özelliğini kurulabilir hâle getirir:

| Katalog id | Vorssaint id | Ne yapar |
|---|---|---|
| `monitor_cpu` | `monitorCPU` | Toplam ve çekirdek başına kullanım, CPU sıcaklığı, çalışma süresi, uygulama başına CPU, grafik |
| `monitor_gpu` | `monitorGPU` | GPU kullanımı (sürücünün izin verdiği yerde), GPU sıcaklığı, uygulama başına GPU, grafik |
| `monitor_memory` | `monitorMemory` | Kullanılan/uygulama belleği, önbellek, sıkıştırılmış, takas, basınç (PSI), uygulama başına bellek, grafik |
| `monitor_network` | `monitorNetwork` | Canlı indirme/yükleme hızı, oturum toplamları, yerel IPv4, **isteğe bağlı** hız testi, grafik |
| `monitor_disk` | `monitorDisk` | Birim listesi, doluluk, okuma/yazma etkinliği, SMART, çıkarma (Eject / Tümünü çıkar), grafik |
| `monitor_power` | `monitorPower` | Pil şarjı/durumu/sağlığı/kalan süre, güç akışı, sistem gücü, adaptör, **çevre birimi pilleri** (Bluetooth/HID), enerji tüketen uygulamalar, grafikler |
| `connected_devices` | `connectedDevices` | Harici USB çevre birimlerinin sayısı ve listesi (R§0.1, R§3.7) |

Ayrıca bu aşamada: panelin **Sistem** sekmesi (bölüm çubuğu + kartlar + ayrıntı görünümü, 120 örneklik
grafikler), **üst bar göstergeleri** (Vorssaint "menu bar readouts"), **uyarılar** (altı uyarı, GNOME
bildirimleri), **ayrıcalıklı ölçümler** için isteğe bağlı, salt okunur yönetici yardımcısı (§9) ve ayarlar
uygulamasında tek "Sistem İzleyici" sayfası.

### Kapsam dışı (Aşama 2)

- `fan_control` ve her şeyiyle fan: `fan-speed` göstergesi, Fan Control kartı, fan ayrıntı türü (Aşama 9;
  Aşama 9 kendi yazma yetkisi tasarımını yapar, §9'daki yardımcı salt okunur kalır).
- **Uygulama başına ağ** ("Apps using network"): ayrıcalıkla bile çekirdeğe sayaç kuralı/eBPF programı
  eklemeyi gerektirir; salt okunur yardımcı bunu yapmaz (§9.4, D33). Blok ve anahtarı hiç yoktur; ayarlarda
  dürüst bir "kullanılamıyor" notu görünür.
- Dynamic Island izleyici karoları ve düşük pil renklendirmesi (`notchLowBattery*`, R§3.6) → Aşama 10.
- Süreç satırındaki "Zorla kapat" (Kill Process) → Aşama 8. Satıra tıklayınca uygulamayı öne getirme bu aşamadadır.
- Hızlı Geçişler'deki "Tüm diskleri çıkar" kutucuğu → Aşama 6 (disk kartındaki Eject düğmeleri ve hariç
  tutma listesi bu aşamadadır).
- Paneldeki düzenleme modu (sürükle tutamağı + göz düğmesi): sıra ve görünürlük ayarlar uygulamasından
  düzenlenir (Aşama 1 D14 ile aynı gerekçe, D29).
- Grafik geçmişinin kalıcılığı (Vorssaint'te de bellektedir), şarj süresi (time-to-full; Vorssaint göstermez,
  R§0.4), şarj sınırı (`charge_control_end_threshold`), macOS'a özgü kavramlar (purgeable, wired, tagged
  memory, "Maximum Capacity" yumuşatması, Apple çekirdek sınıfları).
- GNOME dışı masaüstleri; root olmayan başka kullanıcıların süreçlerinin PSS belleği (RSS'ye düşülür, §4.14).

## 2. Katalog değişiklikleri

ID'ler değişmez. Ad/açıklamalar Vorssaint'in hub metinlerine (`V/Core/FeatureHubStrings.swift:360-365`,
`ConnectedDevicesStrings.swift:48`) hizalanır:

| id | `support` | Ad (en / tr) | Açıklama (en / tr) | `implemented` |
|---|---|---|---|---|
| `monitor_cpu` | full | CPU / CPU | Processor usage and temperature. / İşlemci kullanımı ve sıcaklığı. | **true** |
| `monitor_gpu` | partial | GPU / GPU | Graphics usage and temperature. / Grafik kullanımı ve sıcaklığı. | **true** |
| `monitor_memory` | full | Memory / Bellek | Memory use and pressure. / Bellek kullanımı ve basıncı. | **true** |
| `monitor_network` | **partial** | Network / Ağ | Network speed and usage. / Ağ hızı ve kullanımı. | **true** |
| `monitor_disk` | full | Disks / Diskler | Disk space and activity. / Disk alanı ve etkinliği. | **true** |
| `monitor_power` | **partial** | Power / Güç | Battery, power and charging. / Pil, güç ve şarj. | **true** |
| `connected_devices` | full | Connected Devices / Bağlı Aygıtlar | Count connected external USB peripherals. / Bağlı harici USB çevre birimlerini sayın. | **true** |
| `fan_control` | partial | (değişmez) | (değişmez) | false |

- `connected_devices`'ın eski açıklaması ("Bluetooth fare, klavye ve kulaklık pil düzeyleri") yanlıştı:
  Vorssaint'te bu özellik USB sayacıdır; Bluetooth/HID pilleri `monitor_power`'ın "Çevre birimi pili"
  satırıdır (R§0.1, D1).
- `monitor_network` partial: uygulama başına ağ yok. `monitor_power` partial: adaptör güç sınıfı yok;
  prizdeyken sistem gücü yalnızca yetki verilirse (§9). `monitor_gpu` partial: `nouveau` ve ayrıcalıksız
  Intel PMU'da kullanım yok (Intel'de fdinfo yolu var, §4.7).
- Hepsi `side = daemon`, `energy = polling`, `panel_tab = system`, izin rozeti yok (ayrıcalık isteğe bağlıdır
  ve özellik başına değil ölçüm başınadır; rozet yerine §10.5 notları).
- Ön ayarlar değişmez: `essential` altı izleyiciyi zaten içerir (`connected_devices` hariç, Vorssaint
  varsayılanı da değil); Aşama 1'in `preset-offered` bandı bunları kullanıcıya önerir.
- Katalog testi `implemented_set_matches_phase_one` → `implemented_set_matches_phase_two`
  (Aşama 1 kümesi + yedi izleyici); `monitor_entries_match_phase_two` (sekme, enerji, destek düzeyleri).

## 3. Vorssaint → Ubikit davranış eşlemesi

"GSettings" sütunu §5'teki anahtarlardır: `M:` = ortak `io.github.furkan.Ubikit.monitor` şeması,
`F:` = özelliğin kendi şeması. Geçersiz/aralık dışı saklanan değer **her yerde** varsayılana döner
(kırpılmaz; Vorssaint `sanitized*` kuralı, R§6).

### 3.1 Ortak: örnekleme, birimler, grafikler (R§1, R§6)

| Vorssaint | Varsayılan / aralık | Ubikit | GSettings |
|---|---|---|---|
| `monitorIntervalSeconds` "Update every" | 2; {1,2,5}, diğeri → 2 | Aynı | `M: interval-seconds (u)` |
| Talep güdümlü örnekleyici, sıfır boşta maliyet | — | Aynı; tüketiciler **kiralamalarla** bildirilir (§6.5) | — |
| Ön plan / arka plan kadans tablosu | R§1.2 | Aynı tablo (§4.1) | — |
| Panel açılışında GPU okumama + 0,9 s sonra ertelenmiş okuma | — | Aynı (900 ms) | — |
| Zamanlayıcı toleransı %15 | — | `glib::timeout_add_seconds` (çekirdek uyanmaları toplu) (D27) | — |
| Taşıma/yumuşatma kuralları | R§1.3 | Aynı (§4.2) | — |
| Geçmiş halkası | 120 örnek, yalnızca taze örnekte | Aynı; yalnızca istenince yayınlanır (§4.3) | — |
| `temperatureUnit` | celsius; celsius\|fahrenheit | Aynı; saklama hep °C | `M: temperature-unit (s)` |
| `networkSpeedUnit` | bytes; yalnızca `bits` bitleri seçer | Aynı; paneldeki `B/s`/`bit/s` düğmesi dahil | `M: network-speed-unit (s)` |
| `monitorMemoryMetric` "Measure memory as" | used; used\|app | Aynı | `M: memory-metric (s)` |
| `monitorGraphScale` "Show graph scale" | true | Aynı | `M: graph-scale (b)` |
| `monitorGraphCPU/GPU/Memory/Network/Disk/Power/Battery` | true | Aynı | `M: graph-cpu … graph-battery (b)` |
| Sayı biçimleri, grafik tavanı | R§1.4 | Aynı (§4.4); ondalık ayırıcı bölge ayarından | — |
| "Open Activity Monitor" | — | "Sistem İzleyicisi'ni aç" (`org.gnome.SystemMonitor`), yoksa gizli | — |

### 3.2 `monitor_cpu` (R§3.1, R§2.6)

| Vorssaint | Varsayılan / kural | Ubikit | GSettings |
|---|---|---|---|
| CPU % = (user+system+nice)/(…+idle) | ilk okuma taban, 12,5 s aralık → değer yok | `/proc/stat`: meşgul = user+nice+system+irq+softirq+steal, toplam = meşgul+idle+iowait (iowait boşta, D13); aynı taban/aralık kuralları | — |
| Çekirdek matrisi | mantıksal çekirdek başına çubuk; sınıf grupları | Aynı; hibrit Intel'de "Performans"/"Verimlilik" (ağırlık 1,25/1,0), aksi tek "CPU" grubu | — |
| Sıcaklık = en sıcak çekirdek | [10,125) dışı yok | hwmon `coretemp` `Core N` en büyüğü → `Package id 0`; `k10temp` Tdie→Tctl; `zenpower`; ARM `cpu_thermal`; son çare `thermal_zone` `x86_pkg_temp` (§4.6) | — |
| Uygulama başına CPU | makine payı, ≥%0,01, sahibine toplanır, toplama ölçeklenir | Aynı formül; gruplama cgroup uygulama birimiyle (§4.14) | — |
| Çalışma süresi "Up for" | `3d 4h` | `/proc/uptime` (uyku dahil, macOS boot time gibi) | — |
| `monitorSysCPU`, `monitorSysCPUCores`, `monitorGraphCPU` | true | Panel gizleme öğeleri `system:cpu`, `system:cpu-cores`; `graph-cpu` | `M: panel-hidden`, `M: graph-cpu` |
| `menuBarCPU`, `menuBarCPUTemperature` | false | Göstergeler `cpu`, `cpu-temperature` | `M: readouts` |
| Uyarılar CPU / CPU sıcaklığı | §3.11 | Aynı | `F: alert-usage*`, `F: alert-temperature*` |

### 3.3 `monitor_gpu` (R§3.2)

| Vorssaint | Kural | Ubikit | GSettings |
|---|---|---|---|
| Kullanım = "Device Utilization %" | 0…1, yumuşatma (yükselişte +0,20 tavan, düşüşte 0,35/0,65) | Kaynak sürücüye göre: `amdgpu` `gpu_busy_percent`; NVIDIA özel sürücü `nvidia-smi` akışı; `i915`/`xe`/diğer fdinfo destekli sürücüler kullanıcının kendi DRM istemcilerinin `drm-engine-*` toplamı; `nouveau` yok (§4.7). Yumuşatma aynı | — |
| Sıcaklık = `Tg*` en büyüğü | (1,125) | GPU hwmon'larının en büyüğü; **uykudaki (runtime-suspended) GPU uyandırılmaz** (D14) | — |
| Uygulama başına GPU | ≥%0,05, tavan 100 | fdinfo istemci başına; aynı toplama/ölçekleme | — |
| Tek GPU satırı | — | Satır kullanımı = birincil GPU (`boot_vga=1`, kullanımı varsa), sıcaklık = en sıcak GPU; ayrıntı görünümü her GPU'yu ayrı listeler (D15) | — |
| `monitorSysGPU`, `monitorGraphGPU`, `menuBarGPU(Temperature)` | true/true/false | `system:gpu`, `graph-gpu`, göstergeler `gpu`, `gpu-temperature` | `M:` |
| GPU uyarısı | yok | Yok | — |

### 3.4 `monitor_memory` (R§3.3)

| Vorssaint | Ubikit (`/proc/meminfo`, kB × 1024) | GSettings |
|---|---|---|
| Used = app + wired + compressed | `MemTotal − MemAvailable` (free/GNOME ile aynı; D16) | — |
| App memory | `AnonPages`, `used`'a kırpılır | — |
| Cached files | `Cached + Buffers + SReclaimable − Shmem` (≥ 0) | — |
| Compressed | zram `mm_stat` 2. alan toplamı + (`zswap` etkinse) `Zswap`; ikisi de yoksa satır gizli | — |
| Swap used | `SwapTotal − SwapFree`; `SwapTotal = 0` → satır gizli | — |
| Pressure 1/2/4 | PSI `/proc/pressure/memory` → Normal/Dikkat/Kritik (§4.8); PSI yoksa `MemAvailable/MemTotal` yedeği | — |
| Uygulama başına bellek (fiziksel ayak izi, 8 s önbellek) | RSS sıralaması → ilk 30 aday için PSS (`smaps_rollup`), başka kullanıcının süreci RSS; 8 s önbellek | — |
| `monitorSysMemory`, `monitorGraphMemory`, `menuBarMemory`, `menuBarMemoryStyle` | `system:memory`, `graph-memory`, gösterge `memory`, `readout-memory-style` | `M:` |
| Uyarı: kritik basınç | §3.11 | `F: alert-critical-pressure` |

### 3.5 `monitor_network` (R§3.4, R§2.2)

| Vorssaint | Kural | Ubikit | GSettings |
|---|---|---|---|
| Arayüz süzgeci (lo, utun, bridge…) | — | Yalnızca `/sys/class/net/<if>/device` bağlantısı olan (fiziksel) arayüzler (D17) | — |
| Hız = Δsayaç/Δt | geri giden sayaç → 0; ilk örnek ve 10 s+ aralık → taban ("Ölçülüyor…") | `/proc/net/dev`; aynı kurallar | — |
| Oturum toplamları | izlemenin başladığı andan; sıfırlama/aralıklarda korunur | Aynı ("oturum" = ubikitd'nin izlemeye başladığı an) | — |
| `nettop` yedeği | macOS'a özgü | Gerekmez | — |
| Yerel IPv4 | UP+RUNNING, sanal olmayan, sözlük sırası, "(Wi-Fi)" etiketi | `getifaddrs`; tür: `wireless/` → "Wi-Fi", ARPHRD_ETHER → "Ethernet", `DEVTYPE=wwan` → "Mobil geniş bant" | — |
| Hız testi | Cloudflare, gecikme ×5 → indirme 5 s → yükleme 5 s; Mbps; hata → "Test başarısız" | Aynı uç noktalar, yalnızca kullanıcı tıklayınca, açıklamalı (§4.10, D5) | — |
| Uygulama başına ağ | panel bloğu | **Yok** (§9.4) | — |
| `monitorNetSpeed/Totals/Addresses/Test`, `monitorGraphNetwork` | true | `network:speed/totals/addresses/test`, `graph-network` | `M:` |
| `menuBarNetwork`, `menuBarNetworkUploadFirst` | false/false | gösterge `network`, `readout-network-upload-first` | `M:` |

### 3.6 `monitor_disk` (R§3.5, R§2.3)

| Vorssaint | Kural | Ubikit | GSettings |
|---|---|---|---|
| Listelenen birimler | yerel, gizli değil, kapasite > 0; dahili önce, `/` önce, sonra ad | `mountinfo` + izinli dosya sistemleri + sistem bağlama noktası süzgeci (§4.11) | — |
| `usedFraction` = (toplam − ham boş)/toplam; "kullanılabilir" | — | `(f_blocks − f_bfree)/f_blocks`; kullanılabilir = `f_bavail × f_frsize` | — |
| Purgeable | ≥500 MB ise | Yok (macOS'a özgü) | — |
| IO = fiziksel disk başına; benzersiz disklerin toplamı | geri giden → 0; 15 s+ aralık → taban | `/proc/diskstats` sektör ×512; bölüm → ana disk, dm/LUKS/LVM → `slaves/` ile fiziksel diskler | — |
| SMART | diskutil; NVMe birimleri | UDisks2 (yetkisiz): durum, sıcaklık, çalışma saati; yetkiyle (§9) `smartctl` özeti: güç döngüsü, toplam okunan/yazılan, sağlık % | — |
| Eject / Eject all + hariç tutulanlar | — | UDisks2 `Filesystem.Unmount` + `Drive.Eject`/`PowerOff`; hariç tutma listesi | `F: eject-excluded (as)` |
| FS etiketi kuralı | R§8 | Aynı (`ext4` → "EXT4", `vfat` → "FAT", `ntfs3`/`fuseblk`(ntfs) → "NTFS") | — |
| Araçlar: Open, Storage | — | "Aç" (dosya yöneticisinde), "Depolama" = Disk Kullanım Çözümleyicisi (`org.gnome.baobab`), yoksa gizli | — |
| `monitorDiskUsage/Activity/SMART/Protection/Tools`, `monitorGraphDisk` | true | `disk:usage/activity/smart/protection/tools`, `graph-disk` | `M:` |
| `menuBarDiskUsage`, `menuBarDiskActivity`, `menuBarDiskStyle` | false/false/percent | `disk-usage`, `disk-activity`, `readout-disk-style` | `M:` |
| Uyarı: düşük disk | §3.11 | Aynı | `F: alert-low-space*` |

### 3.7 `monitor_power` (R§3.6, R§2.4)

| Vorssaint | Kural | Ubikit | GSettings |
|---|---|---|---|
| Pil varlığı | dahili pil yoksa pil blokları yok | UPower `Type=battery ∧ PowerSupply=true` aygıtı | — |
| Şarj % | Current/Max | UPower `DisplayDevice.Percentage`, yuvarlanır | — |
| Durum makinesi | şarj oluyor > harici güç > pilde > yok; şimşek = harici güç | Aynı; harici güç = çevrimiçi herhangi bir `line-power` aygıtı | — |
| Pil akışı W | V×I, işaretli | `EnergyRate` × (şarjda +, deşarjda −); \|W\| < 0,5 → bilinmiyor (D21) | — |
| Sistem gücü | SMC `PSTR`; yoksa pilde −akış | Yetki varsa RAPL `psys` (yoksa `package-0`, "Yalnızca işlemci paketi" notuyla) (§9.3); yoksa pilde −akış; prizde yetkisiz → satır gizli/“Yetki gerekli” | — |
| Adaptör W + "30 W max" | prizde okuma varsa | USB-C PD (`ucsi-source-psy-*`) çevrimiçi ve >0 ise V×I; sınıf `voltage_max × current_max` > 0 ise "%s maks.", yoksa "Takılı"; ACPI adaptörü watt bildirmez | — |
| Kalan süre | yalnızca pilde ve şarj olmuyorken; 1 dk…7 g; aksi "Hesaplanıyor…" | UPower `TimeToEmpty`; aynı kurallar | — |
| Sağlık % + döngü | Maximum Capacity, yedek full/design | `Capacity` (= energy-full/design); [%5, %150] dışı → gizli; 100'e kırpılır; döngü 0/yok → gizli (D21) | — |
| Pil sıcaklığı | SMC `TB*` | UPower `Temperature` (> 0 ise) | — |
| Çevre birimi pili | yalnızca sayısal yüzde; en düşük önce; en çok 5 + `+N` | UPower aygıtları; kaba `BatteryLevel` (Normal/Low…) atlanır (D22); aynı sıralama/sınır | — |
| Enerji tüketen uygulamalar | CPU% + GPU%, ≥2, ilk 15 | Aynı (§4.14); gerçek enerji etkisi yok, dürüst not (§9.4) | — |
| `monitorSysBattery`, `monitorPwr*` | true | `power:charge/temperature/system/adapter/battery/remaining/health/peripherals` | `M: panel-hidden` |
| Çevre birimi bloğu `menuBarPeripheralBattery`'ye bağlı | false | Panel bloğu **kendi** görünürlük öğesine bağlı (`power:peripherals`) (D23) | — |
| `monitorGraphPower/Battery`; göstergeler `power`, `battery`, `batteryTime`, `batteryTemperature`, `peripheralBattery` | true / false | `graph-power`, `graph-battery`; `power`, `battery`, `battery-time`, `battery-temperature`, `peripheral-battery` | `M:` |
| Uyarılar: düşük pil, sıcak pil | §3.11 | Aynı | `F: alert-low-battery*`, `F: alert-battery-temperature*` |

### 3.8 `connected_devices` (R§3.7)

| Vorssaint | Ubikit | GSettings |
|---|---|---|
| Sıfır olmayan vendor/product, yerleşik değil, hub (sınıf 9) ve billboard (0x11) değil; kök denetleyiciler hariç | `/sys/bus/usb/devices/*` (arayüz girdileri `:` içerir, atlanır); yerleşik = `removable == fixed` **veya** `port/connect_type == hardwired`; kök hub = ad `usbN` (D24) | — |
| Kararlı kimlik, ada göre sıralama, ad yoksa "USB Device" | kimlik `vvvv:pppp:<serial>` yoksa `vvvv:pppp@<busnum>-<devpath>`; ad = `product`, üretici = `manufacturer` | — |
| 2 s ön plan, 10 s arka plan | Aynı | — |
| `monitorSysConnectedDevices` (true), `menuBarConnectedDevices` (false) | `system:connected-devices`, gösterge `connected-devices` | `M:` |

Bu makinede yalnızca "USB Receiver · Logitech" sayılır (web kamerası, parmak izi okuyucu ve Bluetooth
denetleyicisi `fixed`, kök hub'lar hariç).

### 3.9 Panel düzeni (R§2)

| Vorssaint | Ubikit | GSettings |
|---|---|---|
| Bölümler `system, network, disk, power`, simgeli sekme çubuğu, bir seferde bir bölüm | Sistem sekmesinin içinde aynı simgeli bölüm çubuğu (D2) | `M: panel-section-order (as)` |
| `monitorShowSystem/Network/Disk/Power` | `section:system` … `section:power` gizleme öğeleri | `M: panel-hidden (as)` |
| Bölüm görünürlük kapısı: system = CPU\|GPU\|Bellek\|Bağlı Aygıtlar; diğerleri kendi özelliği | Aynı | — |
| Blok sıraları `panelSystemOrder` … | Aynı kimlikler kebab-case | `M: panel-system-order` … `panel-power-order (as)` |
| Düzenleme modu (sürükle + göz), "Gizli" satırı, sıfırla | Ayarlar uygulamasında (§10.2) | — |
| Ayrıntı görünümü (MetricDetailView) | Aynı türler (fan hariç), Sistem sekmesinde alt görünüm (§8.6) | — |

### 3.10 Üst bar göstergeleri (R§4)

| Vorssaint | Varsayılan / aralık | Ubikit | GSettings |
|---|---|---|---|
| Sabitlenebilir ölçümler (15) | hepsi kapalı | 14 (fan Aşama 9): `cpu, cpu-temperature, gpu, gpu-temperature, memory, battery, battery-time, battery-temperature, peripheral-battery, network, disk-usage, disk-activity, connected-devices, power` | `M: readouts (as)` = açık olanlar |
| `menuBarMetricOrder` | yukarıdaki sıra; bilinmeyen atılır, eksik sona | Aynı | `M: readout-order (as)` |
| Blok biçimleri (etiket üstte, değer altta) | R§4.2 tablosu | Aynı metinler (§8.7) | — |
| `menuBarMetricAppearance` Values/Bars | values | Aynı | `M: readout-appearance (s)` |
| Çubuk renkleri | `#64D2FF` `#FFD60A` `#FF453A` | Aynı | `M: readout-bar-normal/elevated/critical-color (s)` |
| Eşikler orta/yüksek | 70 / 90; orta 1–99, yüksek 2–100, yüksek ≥ orta+1 | Aynı; ihlalde ikisi de varsayılana | `M: readout-bar-medium/high-threshold (u)` |
| `menuBarCombineTemperatures` | true (yalnızca values) | Aynı | `M: readout-combine-temperatures (b)` |
| `menuBarSeparateMetrics` | false | Her ölçüm ayrı üst bar düğmesi; tıklayınca ayrıntı görünümü | `M: readout-separate (b)` |
| `menuBarMetricSpacing` | compact | Aynı (oturumluk en yüksek hane sayısı) | `M: readout-spacing (s)` |
| `menuBarHideIconWithMetrics` | false | Ubikit simgesini gizle (gösterge yokken simge döner; mikrofon göstergesi bağımsız) | `M: readout-hide-icon (b)` |
| `menuBarMemoryStyle` | percent; dot\|percent\|both | Aynı | `M: readout-memory-style (s)` |
| `menuBarDiskStyle` | percent; percent\|free\|used | Aynı | `M: readout-disk-style (s)` |
| `menuBarNetworkUploadFirst` | false | Aynı | `M: readout-network-upload-first (b)` |
| Ayrı modda 5 boş yenilemeye kadar yer tutma | — | Aynı | — |
| Düşük pil renklendirmesi | ada ayarları, varsayılan kapalı | Aşama 10 | — |

### 3.11 Uyarılar (R§5)

| Uyarı | Anahtarlar (F:) | Varsayılan | Aralık (adım) | Koşul | Başlık / gövde (tr) |
|---|---|---|---|---|---|
| Yüksek CPU | `monitor-cpu`: `alert-usage`, `alert-usage-threshold` | kapalı, 90 | 50–100 (5) | kullanım ≥ eşik, **≥ 12 s sürekli** | "Yüksek CPU" / "CPU birkaç saniye boyunca %{} üzerinde kaldı." |
| Yüksek CPU sıcaklığı | `monitor-cpu`: `alert-temperature`, `alert-temperature-threshold` | kapalı, 90 °C | 70–105 (5) | sıcaklık ≥ eşik, ≥ 12 s | "CPU sıcak" / "CPU {} değerine ulaştı." |
| Kritik bellek basıncı | `monitor-memory`: `alert-critical-pressure` | kapalı | — | basınç = Kritik (tek okuma) | "Kritik bellek" / "Bellek basıncı kritik seviyeye ulaştı." |
| Düşük disk alanı | `monitor-disk`: `alert-low-space`, `alert-free-percent` | kapalı, 10 | 5–30 (5) | toplamı ≥ 10 000 000 000 B olan ilk birimde kullanılabilir/toplam×100 < eşik | "Düşük disk alanı" / "{} diskinde %{} altında boş alan var." |
| Düşük pil | `monitor-power`: `alert-low-battery`, `alert-battery-percent` | kapalı, 15 | 5–50 (5) | pil var, şarj olmuyor, şarj ≤ eşik | "Düşük pil" / "Pil %{} seviyesinde." |
| Yüksek pil sıcaklığı | `monitor-power`: `alert-battery-temperature`, `alert-battery-temperature-threshold` | kapalı, 40 °C | 30–50 (5) | pil sıcaklığı ≥ eşik, ≥ 12 s | "Pil sıcak" / "Pil {} değerine ulaştı." |

Ortak: `M: alert-cooldown-minutes` (15; {2,5,15,30,60}, diğeri → 15) tür başına tekrar sınırı; kurtarma
bildirimi yok; uyarı yalnızca özelliği kurulu+çalışırken sayılır; bildirim GNOME'a
`org.freedesktop.Notifications` ile gider (D4). Panelde uyarı bloğu yoktur (Vorssaint'te de süzülür).

## 4. Davranış kuralları (`ubikit-core::monitor`)

Tüm saf kurallar `ubikit-core::monitor::*` modüllerinde, dosya/D-Bus'tan bağımsız fonksiyonlar olarak
yazılır; girdileri küçük düz yapılar veya ham metin (`&str`, ör. `/proc/stat` içeriği) olur ve Vorssaint
testlerinin karşılıklarıyla birim testine tabidir (§14.1).

### 4.1 Örnekleme planı ve kadans (`monitor::plan`, R§1.1–1.2)

**Aileler** (`Family`): `Cpu, Gpu, Memory, Network, Disk, Power, Usb` (özellik başına bir).
**Türler** (`Kind`) ve hedef aralıklar (saniye; `—` = o modda okunmaz):

| Tür | Okur | Ön plan | Arka plan |
|---|---|---|---|
| `cpu` | `/proc/stat` toplam satırı + `/proc/uptime` | 1 | 1 |
| `cores` | `/proc/stat` `cpuN` satırları | 1 | — |
| `cpu_temp`, `gpu_temp` | hwmon | 1 | 15 |
| `gpu` | sürücüye göre (§4.7) | 1 | 10 |
| `memory` | `/proc/meminfo`, PSI, zram | 1 | 1 |
| `network` | `/proc/net/dev` | 1 | 1 |
| `addresses` | `getifaddrs` | 1 | — |
| `disk_usage` | `mountinfo` + `statvfs` | 1 | 10 |
| `disk_io` | `/proc/diskstats` | 1 | 10 |
| `power` | UPower önbelleği + `ucsi` sysfs | 1 | 15 |
| `system_power` | yardımcı `ReadPower` (§9) | 1 | 1 |
| `peripherals` | UPower önbelleği | 15 | 60 |
| `usb` | `/sys/bus/usb/devices` | 2 | 10 |
| `procs_cpu`, `procs_gpu` | `/proc/<pid>/stat`, fdinfo | 1 | — |
| `procs_mem` | `statm`, `smaps_rollup` (8 s önbellek) | 8 | — |
| `smart` | UDisks2, yardımcı `ReadDiskHealth` | 300 | — |

Bir tür her `stride = ceil(hedef / I)` tikte bir okunur (`I` ∈ {1,2,5}). Zamanlayıcı periyodu =
gerekli stride'ların EBOB'u × `I` saniye (`wake_ticks`). Bir tür, tik sayacı `n % stride == 0` **veya** son
okumasının yaşı ≥ `stride × I` ise vadesi gelmiştir (yeniden eşitlemeden sonra beklemesin diye).

**Plan girdileri:** çalışan aileler; kiralamalar `(aile, istemci, ihtiyaçlar)` (§6.5); uyarı ihtiyaçları;
`I`; yardımcı yetkileri. **Kurallar** (Vorssaint plan testlerinin karşılıkları):

1. Çalışmayan (kurulu değil / kapalı / hata) ailenin hiçbir türü okunmaz — kiralansa, göstergede sabitli
   olsa veya uyarısı açık olsa bile.
2. Sıcaklıklar ebeveyniyle gelir: `cpu_temp` ← `monitor_cpu`, `gpu_temp` ← `monitor_gpu`, pil sıcaklığı
   ← `monitor_power` (`power` türünün parçası).
3. **Ön plan** = `panel`, `detail` veya `settings` istemcili en az bir kiralama var. Ön planda her tür ön
   plan hedefini, yalnızca `topbar` kiralamaları/uyarılar varken arka plan hedefini kullanır.
4. `cores` yalnızca `monitor_cpu`'nun ön plan kiralamasında `cores` ihtiyacı varken okunur (göstergeye
   sabitli veya uyarıyla izlenen CPU asla tüm çekirdekleri okumaz).
5. `procs_*` yalnızca ön plan kiralamalarıyla: `procs_cpu` ← cpu `apps` veya power `energy_apps`;
   `procs_gpu` ← gpu `apps` veya (power `energy_apps` ∧ `monitor_gpu` çalışıyor); `procs_mem` ← memory `apps`.
6. `system_power` yalnızca `power` ihtiyacı (kiralama) veya `power` göstergesi varken **ve** `power`
   yeteneğine yetki verilmişken.
7. `smart` yalnızca disk `smart` ihtiyacıyla.
8. Uyarı ihtiyaçları: CPU kullanımı → `cpu`; CPU sıcaklığı → `cpu_temp`; bellek → `memory`; disk →
   `disk_usage`; iki pil uyarısı → `power`. Uyarılar arka plan hedefini kullanır.
9. Plan değişince (kiralama başladı/bitti, ayar, özellik başladı) **hemen** bir tik çalışır. Bir `panel`
   veya `detail` kiralaması yeni başladığında bu ilk tik `gpu`/`procs_gpu` türlerini atlar; 900 ms'lik tek
   seferlik zamanlayıcı onları ayrıca okur (menü açılış animasyonu yük sanılmasın).
10. Hiçbir tür gerekmiyorsa zamanlayıcı yoktur; UPower/UDisks bağlantıları bırakılır, `nvidia-smi` durur.
11. Hiçbir türün vadesi gelmediyse ya da hepsi aynı değerle döndüyse özelliklere ileti gönderilmez.

UPower `PropertiesChanged` (fiş takıldı/çekildi, yeni süre tahmini) `power` plandaysa **hemen** o türü
okutur (Vorssaint güç kaynağı bildirimi).

### 4.2 Taşıma ve yumuşatma (`monitor::smooth`, R§1.3)

| Değer | Kural |
|---|---|
| CPU % | Okuma başarısızsa önceki değer en çok 3 kaçırılan örnek taşınır, sonra `null`. İki okuma arası > 12,5 s → değer yok, sayaçlar yalnızca yeni taban. |
| Çekirdek % | Sayaç değişmediyse `null` (0 değil); 32 bit sarmaya dayanıklı fark. |
| GPU % | [0,1]'e kırp; yükselişte `min(ham, önceki + 0,20)`, düşüşte `önceki×0,35 + ham×0,65`; ilk örnek ham; kaçırılan okuma 3 örnek taşınır. |
| Sıcaklık | Geçerli: `> 1` ve `< 125` (CPU/GPU ayrıca `≥ 10`). Geçersiz/eksik okumada önbellek en çok 4 kaçırma **ve** `max(12 s, 2,2 × sıcaklık stride'ı)` boyunca kullanılır; önbellek **gerçek okuma zamanını** korur (taşınan değer uyarıya yaşlanamaz). |
| Bellek | Okuma başarısızsa önceki en çok 4 kaçırma / 12 s; basınç yeni okuma bilinmiyorsa son bilinen. |
| Ağ / disk IO | Sayaç geri giderse o tik 0; aralık > 10 s (ağ) / 15 s (disk) → `null` + yeni taban; toplamlar korunur. |
| Güç, disk kullanımı, USB, çevre birimleri | Stride'lar arasında son okuma taşınır. |
| Süreç tabloları | Önceki örnek `max(30 s, 4 × I)`'dan eskiyse taban yeniden kurulur ("Ölçülüyor…"). |

Zaman tabanı `CLOCK_MONOTONIC`'tir (`std::time::Instant`); uykuda durur, böylece uykudan dönüş "aralık"
sayılır ve sıçrama üretmez.

### 4.3 Geçmiş (`monitor::history`, R§1.3)

- `Ring<f32, 120>`; yalnızca **taze** örnekte itilir (taşınan değer itilmez); en eski → en yeni.
- Seriler: `cpu` (0…1), `gpu` (0…1), `memory` ve `memory_app` (kullanılan/toplam, 0…1), `net_down`,
  `net_up` (B/s), `disk_read`, `disk_write` (B/s, benzersiz fiziksel disklerin toplamı), `power` (sistem W),
  `battery` (şarj 0…1).
- Her özellik bir `seq` sayacı tutar: o özelliğin serilerinden en az birine itme olunca +1. Durumdaki
  `point` nesnesi o `seq`'te itilen değerleri taşır (`{"cpu": 0.23}`). Tam geçmiş yalnızca `history`
  eylemiyle alınır (§7). Halkalar özellik durunca silinir; servis yeniden başlayınca boştur.
- Grafik çizimi ≥ 2 nokta ister.

### 4.4 Biçimlendirme (`monitor::format` + `panel/monitor-format.js`, R§1.4)

Aynı kurallar Rust'ta (ayarlar önizlemesi, bildirim metinleri) ve JS'te (panel, göstergeler) uygulanır;
ikisi de `tests/vectors/monitor-format.json` test vektörlerini okur (D11). Ondalık ayırıcı dil değil
**bölge** ayarından gelir: Rust `nl_langinfo(RADIXCHAR)` (servis `setlocale(LC_ALL, "")` yapar), JS
`new Intl.NumberFormat().formatToParts(1.5)`'in `decimal` parçası. Türkçe bölgede `1,5 KB`.

| Biçim | Kural | Örnekler (`.` ayırıcıyla) |
|---|---|---|
| Bayt (bellek, oturum, hız) | 1024 tabanı, `B KB MB GB TB PB`; 10'un altında bir ondalık, üstünde yok; birim yükseltme **yuvarlanmış** sayıda | `1.5 KB`, `10 KB`, `954 MB` (1e9), 1023,6 B/s → `1.0 KB/s`, 1 048 575 → `1.0 MB` |
| Disk boyutu | 1000 tabanı; hassas biçimde TB/PB iki ondalık | `245 GB`, `1.0 TB`, `14.88 TB` |
| Sıkı hız (gösterge) | ≤ 5 karakter | `0B`, `320K`, `1.2M`, `1022B`, 1023,6 → `1.0K`, 9,96K → `10K` |
| Bit modu | 1000 tabanı `bps Kbps Mbps Gbps`; sonlu değil → `0 bps`; sıkı `800b`, `320Kb`, `9.6Mb` | 1500 B/s → `12 Kbps`, 1,2e6 → `9.6 Mbps`, 125e6 → `1.0 Gbps` |
| Yüzde | `round(clamp(f,0,1)×100)`; tr: `%42`, en: `42%` (gettext biçimi `"%d%%"` → tr `"%%%d"`) | |
| Watt | 10'un altında bir ondalık, üstünde yok; sıkı `9W` | `8.5 W`, `23 W` |
| Sıcaklık | °C saklanır; `"%.0f °C"`/`"%.0f °F"` (`c×9/5+32`); sıkı `67°` | `67 °C`, `153 °F` |
| Çalışma süresi | ≥1 g `3g 4sa`; ≥1 sa `5sa 12dk`; aksi `7dk` (en: `3d 4h`, `5h 12min`, `7min`) | |
| Kalan süre | `Int(sn/60)` en az 1 dk; `%dh %dm` → tr `%dsa %ddk`, saat sıfır dolgusuz | `3sa 5dk`, `1sa 0dk`, `0sa 1dk` |
| Mbps (hız testi) | <100 bir ondalık, ≥100 tam | `93.4`, `412` |
| Grafik tavanı | tepe değer **yukarı** 1,2,5,10,20,50,100,200,500 × `step^k`'ye (bayt hızı 1024, watt 1000); CPU/GPU/bellek/pil sabit %100 | 1,3 MB/s → 2 MB/s; 600 KB/s → 1 MB/s; 12,4 W → 20 W; 20 W → 20 W |
| Ağ grafiği bit modunda | tavan bitlerde yuvarlanır, bayt cinsinden çizilir | 2000 B/s → tavan 2500 B/s, etiket `20 Kbps`; bayt modunda 1500 → 2048, `2.0 KB/s` |

### 4.5 CPU (`monitor::cpu`)

- `parse_proc_stat(text) -> CpuTimes { total: Ticks, cores: Vec<Ticks> }`; `Ticks = [user, nice,
  system, idle, iowait, irq, softirq, steal]` (`guest*` zaten user/nice içinde, atlanır).
- `usage(prev, cur) -> Option<f64>` = Δmeşgul / Δtoplam; Δtoplam = 0 → `None`.
- **Topoloji:** `/sys/devices/cpu_core/cpus` ve `/sys/devices/cpu_atom/cpus` varsa (Intel hibrit) iki grup
  "Performans ×N" / "Verimlilik ×M", genişlik ağırlıkları 1,25/1,0; çekirdek listesi `/proc/stat`'la
  uyuşmazsa veya dosyalar yoksa tek grup "CPU ×N". SMT kardeşleri ayrı çubuklardır.
- **Çalışma süresi:** `/proc/uptime` ilk alan, saniye.

### 4.6 Sıcaklık (`monitor::thermal`)

- Kaynak hwmon'dur (`/sys/class/hwmon/hwmon*/name`); numaralar açılıştan açılışa değiştiği için **ada göre**
  çözülür ve okuma hatasında yeniden çözülür. `acpitz`, `pch_*`, `iwlwifi*`, `nvme`, `BAT*` CPU sayılmaz.
- CPU: `coretemp` → etiketi `Core N` olan `temp*_input`'ların en büyüğü, yoksa `Package id 0`;
  `k10temp` → `Tdie`, yoksa `Tctl`; `zenpower` → `Tdie`; `cpu_thermal` (ARM). Hiçbiri yoksa `thermal_zone*`
  `type = x86_pkg_temp`. Değer m°C/1000.
- GPU: hwmon adı ∈ {`amdgpu`, `nouveau`, `i915`, `xe`, `radeon`} ve hwmon'un `device` bağlantısı bir DRM
  kartının PCI aygıtı; birden çok `temp*` varsa en büyüğü (Vorssaint `Tg*` en büyüğü). NVIDIA özel sürücü:
  `nvidia-smi` `temperature.gpu`.
- **GPU uykuda ise okunmaz:** PCI aygıtının `power/runtime_status` = `suspended` iken hwmon dosyası
  açılmaz (açmak dGPU'yu uyandırır); o GPU `asleep: true`, sıcaklığı `null` (D14).

### 4.7 GPU (`monitor::gpu`)

- **Sayım:** `/sys/class/drm/card[0-9]+` (bağlayıcı girdileri `card1-eDP-1` atlanır), `device` → PCI adresi;
  sürücü = `device/driver` bağlantısının adı; ad = `/run/udev/data/+pci:<adres>` içindeki
  `E:ID_MODEL_FROM_DATABASE=`, yoksa "GPU (<sürücü>)". Aynı PCI aygıtı bir kez.
- **Kullanım kaynağı** (`usage_source`):
  - `amdgpu`: `device/gpu_busy_percent` / 100.
  - NVIDIA özel sürücü (`driver = nvidia`): `nvidia-smi --query-gpu=pci.bus_id,utilization.gpu,temperature.gpu
    --format=csv,noheader,nounits -lms <I×1000>` alt süreci GPU türü gerekli olduğu sürece çalışır, satırlar
    önbelleğe yazılır; tür gerekmeyince süreç sonlandırılır; çıkarsa 1, 2, 4 … 60 s geri çekilmeyle yeniden
    başlatılır. `nvidia-smi` yoksa kaynak yok.
  - **fdinfo** (`i915`, `xe`, `msm`, `panfrost`, `v3d`, … `drm-engine-*` yayınlayan her sürücü): kullanıcının
    **kendi** süreçlerinin (`/proc/<pid>` sahibi = `getuid()`) `/dev/dri/(card|renderD)N`'e açık fd'leri
    `readlink` ile bulunur; pid başına fd listesi önbelleklenir, yeni pid'de ve her 10 s'de yenilenir.
    `fdinfo/<fd>`'den `drm-pdev`, `drm-client-id`, `drm-engine-<sınıf>: N ns`, `drm-engine-capacity-<sınıf>: k`
    okunur; `(pdev, client-id)` ile tekilleştirilir. Sınıf meşguliyeti = Σ Δns / (Δt × kapasite); GPU
    kullanımı = sınıfların en büyüğü, [0,1]. İlk örnek taban. Not: başka kullanıcıların (ör. `gdm`) istemcileri
    sayılmaz — bu makinede masaüstünü çizen GNOME Shell kullanıcının kendisidir.
  - `nouveau`: kaynak yok (sürücü bildirmez; yetki de çözmez) → `usage: null`, `access.gpu_usage =
    unavailable/driver` (§9.4).
- **Satır değerleri:** `usage` = birincil GPU'nun kullanımı (birincil: `boot_vga = 1` olan ve kaynağı olan;
  yoksa kaynağı olan ilk GPU); `temperature` = uyanık GPU'ların en sıcağı (D15).
- **Uygulama başına GPU:** fdinfo istemcisi başına `max_sınıf(Δns / (Δt × kapasite)) × 100`, ≥ %0,05, tavan
  100; §4.14 gruplama ve ölçekleme (toplam ≤ GPU kullanımı × 100). NVIDIA özel sürücüde uygulama başına yok.

### 4.8 Bellek ve basınç (`monitor::memory`)

- §3.4 formülleri; `parse_meminfo(text) -> MemInfo` (kB → bayt). Bilinmeyen satırlar yok sayılır;
  `MemAvailable` yoksa (çok eski çekirdek) `MemFree + Cached + Buffers + SReclaimable − Shmem`.
- zram: `/sys/block/zram*/mm_stat` 2. alan (`compr_data_size`); zswap: `/sys/module/zswap/parameters/enabled`
  = `Y` ise `Zswap` satırı. Bu makinede ikisi de yok → "Sıkıştırılmış" gizli.
- **Basınç (PSI)** `parse_psi(text)`: `some avg10`, `full avg10` (yüzde):

  | Düzey | Koşul |
  |---|---|
  | Kritik | `some ≥ 40` **veya** `full ≥ 10` |
  | Dikkat | `some ≥ 10` **veya** `full ≥ 1` |
  | Normal | diğer |

  PSI yoksa (dosya yok/okunamıyor) yedek: `MemAvailable/MemTotal < %2` Kritik, `< %5` Dikkat, aksi Normal.
  Hiçbiri hesaplanamazsa `null` ("–", gri). Histerezis yok (avg10 zaten 10 s'lik üstel ortalamadır; D18).

### 4.9 Ağ (`monitor::network`)

- `parse_net_dev(text)` → arayüz başına `rx_bytes`, `tx_bytes` (64 bit). Sayılanlar: §3.5 süzgeci (sysfs
  `device` bağlantısı). Toplam = sayılanların toplamı.
- `RateMeter`: `update(counters, now) -> Option<(down, up)>`; ilk örnek ve > 10 s aralık → `None`;
  arayüz başına negatif fark → 0 (arayüz kaybolup gelirse sıçrama yok); oturum toplamları yalnızca pozitif
  farkları biriktirir ve `None` dönen tiklerde de korunur.
- Adresler: `getifaddrs`, `AF_INET`, `IFF_UP ∧ IFF_RUNNING`, süzgeçten geçen arayüzler; adres metnine göre
  sıralı; aynı arayüzün birden çok adresi ayrı satır.

### 4.10 Hız testi (`monitor::speedtest`, `monitor::http`)

- **Yalnızca** `speed_test` eylemiyle başlar (kullanıcının "Hız testi" tıklaması). Ubikit başka hiçbir zaman
  ağ bağlantısı açmaz (Aşama 0 kuralı). Uç nokta `speed.cloudflare.com:443` (Vorssaint ile aynı, D5).
  Gönderilen tek şey HTTP istekleridir (`Host`, `User-Agent: Ubikit/<sürüm>`, `Accept: */*`,
  `Connection: keep-alive`); çerez, kimlik, sonuç yüklemesi yoktur. Cloudflare IP adresini görür; bu
  arayüzde ve ayarlarda açıkça yazılır.
- Aşamalar: `latency` → `download` → `upload` → `done` | `failed`; `idle` başlangıç. Durum makinesi
  saftır, taşıma `SpeedTransport` trait'iyle verilir (§6.3); her aşama bir belirteçle (token) çalışır, eski
  belirteçli geri çağrılar yok sayılır.
  1. **Gecikme:** tek TLS bağlantısı kurulur; aynı bağlantıda sırayla 5 × `GET /__down?bytes=0`; her biri için
     istek yazımından yanıtın ilk baytına kadar süre; sonuç = en küçüğü (ms, tam sayı).
  2. **İndirme:** 5 s'lik zaman kutusu boyunca sırayla `GET /__down?bytes=90000000`; yalnızca 2xx yanıt
     **gövde** baytları sayılır; süre dolunca okuma iptal edilir, bağlantı kapanır.
     Mbps = bayt × 8 / geçen süre / 1e6.
  3. **Yükleme:** yeni bağlantıda tek `POST /__up`, `Content-Type: application/octet-stream`,
     `Content-Length: 100000000`; gövde 64 KiB'lık tek sıfır tampondan tekrar tekrar yazılır (bellek ≤ 64 KiB);
     5 s'de kesilir. Gönderilen = yazılan bayt − soketin gönderilmemiş kuyruğu (`ioctl(SIOCOUTQ)`), böylece
     çekirdek tamponu sonucu şişirmez (D6). Tümü 5 s'den önce biterse yanıt 2xx olmalıdır.
- İstek başına zaman aşımı 20 s. 2xx olmayan yanıt, taşıma hatası, TLS sertifika hatası, zaman aşımı → tüm
  test `failed`, kısmi sonuç **yayınlanmaz**; hata gövdesi asla sayılmaz.
- `cancel_speed_test` ve özelliğin durması testi iptal eder → `idle`, sonuç yok. Sonuç yalnızca bellekte
  (servis oturumu boyunca) tutulur.
- **HTTP/1.1 çözümleyici** (`monitor::http`, saf): durum satırı, başlıklar (en çok 16 KiB), `1xx` atlanır,
  çerçeveleme `Content-Length` | `Transfer-Encoding: chunked` (yalnızca veri baytları sayılır) |
  `Connection: close` (EOF'a kadar). Taşıma: GIO `SocketClient` + `set_tls(true)` (sertifika doğrulaması
  glib-networking/sistem CA'ları), GLib ana döngüsünde async; yeni crate yok (D5).

### 4.11 Disk (`monitor::disk`)

- `parse_mountinfo(text)` → `(mount_id, maj:min, root, mount_point, fstype, source, options)`; kaçışlı
  (`\040`) yollar çözülür.
- **İzinli dosya sistemleri:** `ext2/3/4, btrfs, xfs, f2fs, vfat, exfat, ntfs, ntfs3, zfs, bcachefs, hfsplus,
  iso9660, udf` ve kaynağı `/dev/` ile başlayan `fuseblk`. Ağ ve sanal dosya sistemleri (squashfs/snap,
  tmpfs, overlay, efivarfs, nfs, cifs, `fuse.*`) asla.
- **Gizli bağlama noktaları:** `/boot`, `/efi` ve altları; `/snap`, `/var/snap`, `/var/lib/snapd`,
  `/var/lib/docker`, `/run` (yalnızca `/run/media/` hariç), `/proc`, `/sys`, `/dev`, `/tmp`. Salt bağlama
  (bind) ve btrfs alt birimleri **kaynağa** (`/dev/sdb2`) göre tekilleştirilir; en kısa bağlama yolu kalır.
- **Ad:** udev verisi `/run/udev/data/b<maj>:<min>` `E:ID_FS_LABEL=` varsa o; yoksa `/` → "Sistem",
  `/home` → "Ev", aksi bağlama yolunun son bileşeni.
- **Dahili/harici:** ana diskin `/sys/block/<disk>/removable = 1` veya sysfs yolunda `/usb` geçiyorsa
  harici ve `ejectable`. Sıralama: dahili önce, `/` önce, sonra doğal ad sırası.
- `statvfs`: toplam = `f_blocks × f_frsize`, kullanılan = `(f_blocks − f_bfree) × f_frsize`, kullanılabilir =
  `f_bavail × f_frsize`; toplam 0 → atlanır; `EACCES`/`ENOENT` → o tik atlanır.
- **IO:** `parse_diskstats(text)` → ad, okunan sektör (alan 6), yazılan sektör (alan 10), ×512.
  Birimden fiziksel disklere: `/sys/dev/block/<maj:min>`; `partition` dosyası varsa üst dizin ana disktir;
  `slaves/` boş değilse özyinelemeli izlenir (dm-crypt, LVM, md). Birimin hızı/oturum toplamı = fiziksel
  disklerinin toplamı; genel `read`/`write` ve geçmiş = benzersiz fiziksel disklerin toplamı.
  `loop*`, `ram*`, `zram*` asla sayılmaz.
- **SMART (yetkisiz, UDisks2):** `org.freedesktop.UDisks2.Drive.Ata` özellikleri `SmartSupported`,
  `SmartFailing` (durum "Doğrulandı"/"Arızalanıyor"), `SmartTemperature` (K → °C), `SmartPowerOnSeconds`
  (→ saat); NVMe `org.freedesktop.UDisks2.NVMe.Controller` `SmartCriticalWarning` (boş → Doğrulandı),
  `SmartTemperature`, `SmartPowerOnHours`. En çok 5 dakikada bir okunur. Yetki verilmişse yardımcının
  `smartctl` özeti (§9.3) eksik alanları doldurur: güç döngüsü, toplam okunan/yazılan (NVMe veri birimi ×
  512 000 B; ATA'da yalnızca birimi kesin olan öznitelikler), sağlık % (NVMe `100 − percentage_used`, 0…100).
  Kelvin (>150) dönüştürülür, geçersiz atılır (R§8).
- **Çıkarma:** `eject {id}` → birimin bağlı tüm dosya sistemleri `Filesystem.Unmount({})`, sonra
  `Drive.Eject({})`, desteklenmezse `Drive.PowerOff({})`. `eject_all` → `ejectable` olan ve hariç tutma
  listesinde olmayan her birim. Hariç tutma eşleşmesi (büyük/küçük harf duyarsız): ad, FS UUID'si
  (`ID_FS_UUID`) veya bağlama yolu; liste kırpılır ve tekilleştirilir. Polkit kararını UDisks2 verir
  (etkin oturumda çıkarılabilir sürücü için parola istemez).

### 4.12 Güç ve çevre birimi pilleri (`monitor::power`)

- Girdi: UPower aygıt özelliklerinin düz kopyası (`PowerView`): her aygıt için `Type`, `PowerSupply`,
  `Online`, `State`, `Percentage`, `BatteryLevel`, `EnergyRate`, `TimeToEmpty`, `Capacity`, `ChargeCycles`,
  `Temperature`, `Model`, `NativePath`, `IsPresent`; ayrıca `ucsi-source-psy-*` sysfs değerleri.
- **Pil:** `Type = battery(2) ∧ PowerSupply ∧ IsPresent`. Birden çok pilde şarj/durum/süre/akış
  `DisplayDevice`'tan, sağlık/döngü/sıcaklık ilk pilden.
- **Durum** (`BatteryState`): `charging` (State 1) > `external` (çevrimiçi line-power var; tam dolu veya
  sınırda bekliyor) > `battery` (State 2) > `unknown`. Şimşek = `charging ∨ external` (R§3.6 testleri).
  Gösterge pil simgesi kademesi: ≥85 dolu, 60–84, 35–59, 10–34, <10 (§8.7).
- **Akış W:** `EnergyRate` > 0 ise şarjda `+`, deşarjda `−`; `|W| < 0,5` → `null` (bu makinede 0,0152 W).
- **Kalan süre:** yalnızca `battery` durumunda; `TimeToEmpty` ∈ [60 s, 7 g) → saniye, aksi `calculating = true`.
- **Sağlık:** `Capacity` (UPower, %) ∈ [5, 150] → `min(100, round)`; aksi `null` + tek seferlik `info` günlüğü
  (bu makinede %2,7 → gizli). Döngü `ChargeCycles > 0` ise.
- **Sistem gücü** (`system_watts`, öncelik sırası): yardımcıdan `psys` → yardımcıdan `package-0`
  (`system_source = "package"`, panelde "Yalnızca işlemci paketi" alt yazısı) → `battery` durumunda
  `−akış` (`system_source = "battery"`) → `null`. Prizdeyken ve yetki yokken `access.system_power =
  needs_permission` (§9).
- **Adaptör:** §3.7. `adapter.connected` = çevrimiçi line-power.
- **Çevre birimleri:** `PowerSupply = false` ve `Type` ∈ {mouse 5, keyboard 6, tablet 10, gaming-input 12,
  pen 13, touchpad 14, headset 17, speakers 18, headphones 19, other-audio 21, remote-control 22, wearable 26,
  toy 27, bluetooth-generic 28}; `BatteryLevel = None(1)` olmalı (kaba düzeyli aygıtlar sahte yüzde verir,
  atlanır); yüzde sonlu, 0…100 tam sayı; ad (`Model`) boş olmamalı. Tür: keyboard → `keyboard`/"KBD";
  mouse → `mouse`/"MOU"; touchpad/tablet/pen → `trackpad`/"TRK"; headset/headphones/speakers/other-audio →
  `audio`/"AUD"; diğer → `device`/"PER". Kimlik ve `ad|tür` ile tekilleştirme; sıralama yüzde artan, sonra
  tür, sonra ad. UPower BlueZ `Battery1`'i zaten içerir; ayrıca BlueZ'e gidilmez.
- Bu makinede: `BAT0` %23 şarj oluyor, akış/sağlık/döngü/sıcaklık gizli; çevre birimleri "Pebble K380s %100";
  `hidpp_battery_0` (kaba düzey) atlanır.

### 4.13 USB (`monitor::usb`)

§3.8 kuralları; `UsbView { name, vendor, id, class, removable, connect_type }` listesinden saf süzme,
tekilleştirme ve sıralama (büyük/küçük harf duyarsız ad, eşitlikte kimlik). Ad boşsa `name: ""` (arayüz
"USB Aygıtı" yazar).

### 4.14 Süreçler ve uygulama gruplama (`monitor::procs`)

- **CPU:** `/proc/<pid>/stat` alan 14+15 (`utime+stime`, `CLK_TCK` = `sysconf(_SC_CLK_TCK)`);
  pay = Δtik / (Δt × CLK_TCK × çekirdek sayısı) × 100 (tüm makinenin %'si); < %0,01 atılır.
  Dosya her kullanıcıya açıktır; yarışta kaybolan pid sessizce atlanır.
- **Uygulama anahtarı** (`app_of(cgroup_path, comm, ppid)`): `/proc/<pid>/cgroup` (`0::` satırı) yolunun
  **en derindeki** uygulama bileşeni:
  - `app-[<başlatıcı>-]<UygulamaKimliği>-<RASTGELE>.scope`, `app-[<başlatıcı>-]<UygulamaKimliği>@<RASTGELE>.service`,
    `app-[<başlatıcı>-]<UygulamaKimliği>.slice`: kaçışsız `-` ayırıcıdır; `.scope`'ta son parça rastgeledir;
    kalan iki parçaysa ilki başlatıcıdır (`gnome`, `flatpak`, …); `\x2d` → `-`. Örnekler (bu makine):
    `app-gnome-copyq-2904.scope` → `copyq`; `app-com.anthropic.Claude-3196.scope` → `com.anthropic.Claude`;
    `app-gnome-org.gnome.Evolution\x2dalarm\x2dnotify-2442.scope` → `org.gnome.Evolution-alarm-notify`;
    `app-org.gnome.Terminal.slice/vte-spawn-….scope` → `org.gnome.Terminal` (terminalde çalışan komutlar
    terminale toplanır — macOS'taki "sorumlu süreç" karşılığı).
  - `snap.<snap>.<uygulama>-<uuid>.scope` → `<snap>_<uygulama>` (snap masaüstü dosyası adı).
  - Uygulama bileşeni yoksa: çekirdek iş parçacığı (pid 2 veya ppid 2) → `kernel` ("Çekirdek");
    aksi `exe:<comm>` (ad = `comm`).
- **Ad ve simge:** uygulama kimliği için servis `gio::DesktopAppInfo::new("<id>.desktop")` adını kullanır
  (önbellekli); bulunamazsa grubun en büyük sürecinin `comm`'u. Durum `app_id` taşır; simgeyi eklenti
  (`Shell.AppSystem`) ve ayarlar uygulaması çözer.
- **Uzlaştırma:** grup toplamları sıralanır; toplam, ilgili genel kullanımı (CPU % × 100, GPU % × 100) aşarsa
  tüm satırlar `min(1, genel/toplam)` ile ölçeklenir (asla büyütülmez). İlk 15 satır; değer `%.1f`.
- **Bellek:** tüm pid'ler `statm` RSS ile sıralanır; ilk 30 aday için kendi süreçlerinde
  `smaps_rollup` `Pss`, diğerlerinde RSS; gruplanır, ilk 15; 8 s önbellek.
- **Enerji tüketen uygulamalar:** grup başına CPU payı + GPU payı (yalnızca `monitor_gpu` çalışıyorsa);
  ≥ 2 olanlar, azalan, değer tavanı 100, ilk 15; `max(0,5 s, 0,8 × I)` önbellek (R§3.6).
- Satıra tıklama: `app_id` varsa uygulama öne getirilir (§8.4).

### 4.15 Uyarılar (`monitor::alerts`)

- `SustainedGate { held_since, last_read_at }`: `should_alert(reading, threshold, read_at)`:
  okuma `None`, `read_at` `None` veya okuma < eşik → pencere sıfırlanır, `false`; aynı `read_at` (taşınan
  değer) → yok sayılır; ilk sıcak örnek pencereyi açar; `read_at − held_since ≥ 12 s` → `true`.
  Vorssaint testleri birebir: 99 @ t=100 hayır, t=108 hayır, t=112 evet; aynı okuma 60 kez → asla;
  soğuma pencereyi sıfırlar; eksik okuma/zaman → asla.
- `Cooldown`: tür başına son gönderim zamanı (bellekte, servis yeniden başlayınca sıfır); aynı tür
  `dakika × 60` s içinde düşer; türler bağımsız; kayıt gönderim **denendiği** anda yapılır (D28).
- Değerlendirme her taze örnekte, ilgili özelliğin `_metrics` işleminde yapılır; eşikler §3.11; disk
  uyarısının birimi §4.11 sırasıyla ilk uygun birimdir; düşük pil "şarj olmuyor" = durum ≠ `charging`.
- Metinler servis tarafında `gettext` ile, sıcaklık seçili birimle biçimlenir (§4.4).

## 5. GSettings

Tüm yeni anahtarlar `schema_defaults()`'a ve `data/io.github.furkan.Ubikit.gschema.xml`'e eklenir
(`tests/schema_xml.rs` eşleşmeyi denetler). Çekirdeğin `KeyType` kümesi (`b`, `u`, `s`, `as`) değişmez.

### 5.1 Ortak şema `io.github.furkan.Ubikit.monitor` — `/io/github/furkan/Ubikit/monitor/`

Özellik şeması değildir (`enabled` yok); izleyici özelliklerinin hepsinin okuduğu görüntü/panel/gösterge
tercihlerini tutar (D9).

| Anahtar | Tip | Varsayılan | Aralık / seçenekler |
|---|---|---|---|
| `interval-seconds` | `u` | `2` | `<range min="1" max="5"/>`; {1,2,5} dışı → 2 |
| `temperature-unit` | `s` | `'celsius'` | `<choices>` celsius, fahrenheit |
| `network-speed-unit` | `s` | `'bytes'` | bytes, bits |
| `memory-metric` | `s` | `'used'` | used, app |
| `graph-scale` | `b` | `true` | — |
| `graph-cpu`, `graph-gpu`, `graph-memory`, `graph-network`, `graph-disk`, `graph-power`, `graph-battery` | `b` | `true` | — |
| `panel-section-order` | `as` | `['system','network','disk','power']` | temizlenir (§5.3) |
| `panel-system-order` | `as` | `['temps','usage','memory','uptime','connected-devices']` | 〃 |
| `panel-network-order` | `as` | `['speed','totals','addresses','test']` | 〃 |
| `panel-disk-order` | `as` | `['usage','activity','smart','protection','tools']` | 〃 |
| `panel-power-order` | `as` | `['charge','temperature','system','adapter','battery','remaining','health','peripherals']` | 〃 |
| `panel-hidden` | `as` | `[]` | öğeler: `section:<bölüm>`, `<bölüm>:<blok>`, ayrıca `system:cpu`, `system:gpu`, `system:cpu-cores` |
| `readout-order` | `as` | `['cpu','cpu-temperature','gpu','gpu-temperature','memory','battery','battery-time','battery-temperature','peripheral-battery','network','disk-usage','disk-activity','connected-devices','power']` | 〃 |
| `readouts` | `as` | `[]` | açık göstergeler (sırası `readout-order`'dan) |
| `readout-appearance` | `s` | `'values'` | values, bars |
| `readout-bar-normal-color` | `s` | `'#64D2FF'` | `#RRGGBB`; geçersiz → varsayılan |
| `readout-bar-elevated-color` | `s` | `'#FFD60A'` | 〃 |
| `readout-bar-critical-color` | `s` | `'#FF453A'` | 〃 |
| `readout-bar-medium-threshold` | `u` | `70` | 1–99 |
| `readout-bar-high-threshold` | `u` | `90` | 2–100; yüksek < orta+1 → ikisi de varsayılan |
| `readout-combine-temperatures` | `b` | `true` | — |
| `readout-separate` | `b` | `false` | — |
| `readout-spacing` | `s` | `'compact'` | compact, standard |
| `readout-hide-icon` | `b` | `false` | — |
| `readout-memory-style` | `s` | `'percent'` | percent, dot, both |
| `readout-disk-style` | `s` | `'percent'` | percent, free, used |
| `readout-network-upload-first` | `b` | `false` | — |
| `alert-cooldown-minutes` | `u` | `15` | `<range min="2" max="60"/>`; {2,5,15,30,60} dışı → 15 |

### 5.2 Özellik şemaları

| Şema | Anahtar | Tip | Varsayılan | Aralık |
|---|---|---|---|---|
| `…monitor-cpu` | `enabled` | `b` | `true` | — |
| | `alert-usage` | `b` | `false` | — |
| | `alert-usage-threshold` | `u` | `90` | 50–100 |
| | `alert-temperature` | `b` | `false` | — |
| | `alert-temperature-threshold` | `u` | `90` | 70–105 (°C) |
| `…monitor-gpu` | `enabled` | `b` | `true` | — |
| `…monitor-memory` | `enabled` | `b` | `true` | — |
| | `alert-critical-pressure` | `b` | `false` | — |
| `…monitor-network` | `enabled` | `b` | `true` | — |
| `…monitor-disk` | `enabled` | `b` | `true` | — |
| | `alert-low-space` | `b` | `false` | — |
| | `alert-free-percent` | `u` | `10` | 5–30 |
| | `eject-excluded` | `as` | `[]` | ad / UUID / bağlama yolu; kırpılır, tekilleştirilir, en çok 64 |
| `…monitor-power` | `enabled` | `b` | `true` | — |
| | `alert-low-battery` | `b` | `false` | — |
| | `alert-battery-percent` | `u` | `15` | 5–50 |
| | `alert-battery-temperature` | `b` | `false` | — |
| | `alert-battery-temperature-threshold` | `u` | `40` | 30–50 (°C) |
| `…connected-devices` | `enabled` | `b` | `true` | — |

Yollar Aşama 0 kuralıyla `/io/github/furkan/Ubikit/features/<id-kebab>/`.
Yetki durumu GSettings'te **tutulmaz**; yardımcının root'a ait dosyasındadır (§9.2).

### 5.3 Doğrulama ve temizleme

- `settings::u32_range` yeni `u` aralıklarını, yeni `settings::str_choices(schema, key) ->
  Option<&'static [&'static str]>` `s` seçeneklerini döndürür; `MemoryBackend::range_check` ikisini de
  uygular (Gio arka ucu zaten şemadan denetler). İçe aktarma, seçenek dışı `s` değerini ve aralık dışı `u`'yu
  Aşama 0 kuralıyla reddeder.
- `monitor::prefs::MonitorPrefs::read(&dyn SettingsBackend)`: her anahtarı okur ve **temizler**: aralık
  içi ama izinli kümede olmayan (`interval-seconds = 3`, `alert-cooldown-minutes = 7`) → varsayılan; renkler
  `^#[0-9A-Fa-f]{6}$` → büyük harfe; eşik kuralı. Sıra listeleri: bilinmeyen kimlik atılır, tekrar atılır,
  eksikler kanonik sırayla sona eklenir. `panel-hidden`/`readouts` bilinmeyenleri yok sayar (yazmadan).
  Temizleme anahtarı yeniden yazmaz (Aşama 1 kuralı; bir sonraki kullanıcı değişikliğinde düzelir).
- Eşikler: ayarlar uygulaması `Adw.SpinRow` adım 5 ile yazar; daemon okurken aralık dışını varsayılana
  çevirir (Vorssaint: kırpma değil, varsayılan).
- Eklenti ortak şemayı **salt okunur** `Gio.Settings` ile okur (D10); yazmalar D-Bus (`set_speed_unit`) veya
  ayarlar uygulamasıyla yapılır.

## 6. Mimari

### 6.1 Çekirdek (`ubikit-core`) eklemeleri

```
crates/ubikit-core/src/
  catalog.rs     yedi izleyici implemented, ad/açıklama/destek düzeltmeleri
  settings.rs    yeni sabitler, schema_defaults(), u32_range(), str_choices()
  monitor/
    mod.rs        Family, Kind, Client, Needs, ReadoutId, BlockId, SectionId, Access, sabitler
    prefs.rs      MonitorPrefs + özellik uyarı tercihleri: okuma + temizleme
    plan.rs       SamplingPlan::compute(running, leases, alerts, interval, access) (§4.1)
    smooth.rs     Carry<T>, GpuSmoother, TemperatureCache (§4.2)
    history.rs    Ring<f32,120>, HistorySet, seq/point (§4.3)
    format.rs     §4.4 (radix parametresiyle)
    cpu.rs        parse_proc_stat, usage, core_usage, topology_groups (§4.5)
    thermal.rs    hwmon sınıflandırma, cpu/gpu seçimi, geçerlilik (§4.6)
    gpu.rs        parse_fdinfo, FdinfoMeter, parse_nvidia_csv, amd busy, birincil seçimi (§4.7)
    memory.rs     parse_meminfo, MemoryView, parse_psi, pressure_level (§4.8)
    network.rs    parse_net_dev, RateMeter, interface kind (§4.9)
    http.rs       HTTP/1.1 yanıt çözümleyici + chunked + istek kurucu (§4.10)
    speedtest.rs  SpeedTestMachine (aşamalar, zaman kutuları, belirteçler, sonuç) (§4.10)
    disk.rs       parse_mountinfo, volume_filter, fs_label, parse_diskstats, IoMeter, physical_disks (§4.11)
    power.rs      PowerView → BatteryView/peripherals/system_watts, glyph_tier (§4.12)
    usb.rs        filter/dedupe/sort (§4.13)
    procs.rs      parse_pid_stat, app_of(cgroup), ProcessMeter, reconcile, top_n, energy (§4.14)
    alerts.rs     SustainedGate, Cooldown, AlertKind, evaluate_* (§4.15)
    readouts.rs   gösterge blok metinleri/genişlikleri (ayarlar önizlemesi; JS ile ortak vektörler)
    access.rs     Capability, AccessState, metrik → yetenek eşlemesi (§9)
```

### 6.2 Servis (`ubikitd`) modülleri

```
crates/ubikitd/src/
  metrics/
    mod.rs       trait'ler (§6.3), Readings, Sources demeti
    procfs.rs    ProcSource: /proc, /sys, /run/udev okumaları (kök yol ayarlanabilir: testler için fikstür ağacı)
    nvidia.rs    NvidiaSmi akış süreci (gio::Subprocess)
    upower.rs    UPowerSource (zbus, system bus, sinyallerle önbellek)
    udisks.rs    UDisksService (SMART özellikleri, unmount/eject)
    helper.rs    HelperClient: io.github.furkan.UbikitHelper1 vekili (§9)
    http.rs      GioHttpTransport (SocketClient + TLS, SIOCOUTQ)
    notify.rs    FdoNotifier (org.freedesktop.Notifications)
    fake.rs      FakeSystem: yukarıdaki tüm trait'lerin JSON güdümlü sahtesi + sahte saat
    hub.rs       MetricsHub (§6.4)
    leases.rs    kiralama tablosu, TTL
  testing.rs     audio/testing.rs buraya taşınır; ses ve sistem sahtelerini birlikte sürer (§7.9)
  features/
    monitor_common.rs  watch/unwatch/history/grant_access ortak ayrıştırma, durum yardımcıları
    monitor_cpu.rs  monitor_gpu.rs  monitor_memory.rs  monitor_network.rs
    monitor_disk.rs  monitor_power.rs  connected_devices.rs
crates/ubikit-helper/           yeni crate, ayrı ikili (§9.2)
```

Bağımlılıklar: `ubikitd`'ye `libc` (`getifaddrs`, `statvfs`, `sysconf`, `nl_langinfo`, `ioctl(SIOCOUTQ)`,
`getuid`). Başka yeni crate yok; HTTP için GIO + glib-networking, system bus için mevcut zbus.

### 6.3 Kaynak trait'leri

```rust
pub type Mono = std::time::Duration;            // CLOCK_MONOTONIC, Clock::now()

pub trait Clock { fn now(&self) -> Mono; }

/// Senkron, hızlı dosya okumaları (procfs/sysfs). Hepsi ana iş parçacığında çağrılır.
pub trait SystemSource {
    fn proc_stat(&self) -> Result<String, SourceError>;
    fn uptime(&self) -> Option<f64>;
    fn meminfo(&self) -> Result<String, SourceError>;
    fn psi_memory(&self) -> Option<String>;
    fn zram_compressed(&self) -> Option<u64>;            // zram + etkin zswap, bayt
    fn hwmons(&self) -> Vec<HwmonReading>;              // ad, aygıt yolu, etiketli sıcaklıklar; uykudaki GPU'lar okunmadan işaretli
    fn gpus(&self) -> Vec<GpuInfo>;                     // PCI, sürücü, ad, boot_vga, runtime_status, amd busy
    fn nvidia(&self) -> Vec<NvidiaReading>;             // akış önbelleği
    fn set_nvidia_active(&self, on: bool);
    fn drm_clients(&self) -> Vec<DrmClientSample>;      // fdinfo (kendi uid), pid ile
    fn net_dev(&self) -> Result<String, SourceError>;
    fn interfaces(&self) -> Vec<IfaceInfo>;             // ad, fiziksel mi, tür, IPv4'ler
    fn mountinfo(&self) -> Result<String, SourceError>;
    fn statvfs(&self, mount: &str) -> Result<FsStat, SourceError>;
    fn block_devices(&self) -> Vec<BlockInfo>;          // maj:min, ana disk, slaves, removable, usb, etiket, uuid
    fn diskstats(&self) -> Result<String, SourceError>;
    fn processes(&self, want: ProcWant) -> Vec<ProcSample>;  // pid, ppid, uid, comm, stat tikleri, cgroup, rss, pss?
    fn usb_devices(&self) -> Vec<UsbView>;
    fn ucsi_supplies(&self) -> Vec<UcsiReading>;
    fn ncpu(&self) -> usize;
    fn clk_tck(&self) -> u64;
}

#[async_trait(?Send)]
pub trait PowerSource {                                  // UPower
    async fn connect(&self) -> Result<(), SourceError>;  // aygıtları sayar, sinyallere abone olur
    fn disconnect(&self);
    fn snapshot(&self) -> PowerView;
    fn set_listener(&self, on_change: Box<dyn Fn()>);
    fn available(&self) -> bool;
}

#[async_trait(?Send)]
pub trait DiskService {                                  // UDisks2
    async fn smart(&self, disk: &str) -> Result<SmartView, SourceError>;
    async fn eject(&self, volume: &VolumeRef) -> Result<(), SourceError>;
    fn available(&self) -> bool;
}

#[async_trait(?Send)]
pub trait PrivilegedSource {                             // §9 yardımcısı
    async fn status(&self) -> HelperStatus;              // missing | installed{version, caps} | unreachable
    async fn grant(&self, cap: Capability) -> Result<(), GrantError>;   // etkileşimli polkit, 120 s
    async fn revoke(&self, cap: Capability) -> Result<(), SourceError>;
    async fn read_power(&self) -> Result<PowerDomains, SourceError>;
    async fn read_disk_health(&self, disk: &str) -> Result<SmartView, SourceError>;
}

#[async_trait(?Send)]
pub trait SpeedTransport {
    async fn connect(&self, host: &str, port: u16) -> Result<Box<dyn HttpConn>, HttpError>;
}

#[async_trait(?Send)]
pub trait Notifier {
    async fn notify(&self, title: &str, body: &str) -> Result<(), String>;
}
```

- **Gerçek:** `ProcSource::new("/")` (testlerde `ProcSource::new("tests/fixtures/sysroot-dell")`, bu
  makineden alınmış dosya ağacı: `proc/stat`, `proc/meminfo`, `proc/pressure/memory`, `proc/net/dev`,
  `proc/self/mountinfo`, `proc/diskstats`, seçilmiş `proc/<pid>/{stat,cgroup,statm}`, `sys/class/hwmon/*`,
  `sys/class/drm/*`, `sys/bus/usb/devices/*`, `sys/class/net/*`, `sys/block/*`, `run/udev/data/*` — kişisel
  veri içermeyen kopyalar).
- **Sahte:** `FakeSystem` tek nesnede tüm trait'leri uygular; durumu `FakeSnapshot` JSON'udur (§7.9); saati
  elle ilerler; çağrı günlüğü tutar (bildirimler, HTTP istekleri, çıkarmalar, yetki çağrıları).
- **Seçim:** `UBIKIT_SYSTEM_SOURCE=fake` → `FakeSystem` (+ isteğe bağlı `UBIKIT_SYSTEM_FAKE_FIXTURE=<json>`),
  `Testing` nesnesi kaydedilir ve hub'ın GLib zamanlayıcısı **devre dışıdır** (tikler yalnızca `sys_tick`
  ile; deterministik testler). Aksi → gerçek kaynaklar. (Ses sahtesiyle aynı kural: ortam değişkeni güvenlik
  sınırı değildir.)

### 6.4 `MetricsHub`

- `Rc<MetricsHub>` tek örnektir; `features::all()` onu yedi izleyiciye paylaştırır (AudioHub deseni, D25).
- **Yaşam döngüsü:** özelliğin `start()`'ı `hub.attach(family)`, `stop()`'u `hub.detach(family)` çağırır.
  `attach` hiçbir şey okumaz; örnekleme yalnızca plan bir tür gerektirince başlar.
- **API:**

```rust
impl MetricsHub {
    pub fn attach(&self, f: Family);
    pub fn detach(&self, f: Family);                       // kiralamalarını, geçmişini, uyarı ihtiyaçlarını siler
    pub fn watch(&self, f: Family, c: Client, needs: Needs) -> Result<(), InvokeError>;
    pub fn unwatch(&self, f: Family, c: Client);
    pub fn set_alert_needs(&self, f: Family, needs: Needs);
    pub fn set_prefs(&self, p: MonitorPrefs);              // eşitse yok sayılır
    pub fn readings(&self) -> std::cell::Ref<'_, Readings>;// son taze/taşınmış değerler
    pub fn history(&self, f: Family) -> HistoryView;
    pub fn sampling(&self, f: Family) -> Sampling;         // idle | background | foreground
    pub fn ui_active(&self, f: Family) -> bool;            // bu aileyi kiralayan bir UI var mı
    pub fn access(&self) -> AccessView;                    // yardımcı durumu + yetenekler
    pub fn cooldown(&self) -> &RefCell<Cooldown>;
    pub fn tick_now(&self);                                // sys_tick ve plan değişimi
}
```

- **Tik:** vadesi gelen türleri okur (§4.1), sayaç ölçerlerini (`RateMeter`, `IoMeter`, `ProcessMeter`,
  `FdinfoMeter`) ilerletir, taşıma kurallarını uygular, geçmişe iter ve taze verisi olan (veya planı/erişimi
  değişen) her özelliğe tek ileti gönderir:
  `Msg::Internal { feature, action: "_metrics", args: {"fresh": ["cpu","cpu_temp"], "plan": bool} }`.
- **Async kaynaklar:** UPower önbelleği sinyalle güncellenir; `power` plandaysa dinleyici hemen bir
  "yalnızca güç" tiki ister. SMART, yardımcı okumaları, çıkarma ve hız testi `glib::spawn_future_local`
  görevleridir ve sonuçlarını `_smart`, `_power_helper`, `_eject`, `_speed`, `_access` iç eylemleriyle
  bildirir (Aşama 1 `_` deseni; dışarıdan çağrılamaz). Runtime asla uzun bir işlemi `await` etmez (D26).
- **Bağlantılar:** UPower ve UDisks system bus bağlantısı ilk gereksinimde açılır, plan onları
  gerektirmeyince (60 s gecikmeyle, sık aç-kapa olmasın) kapatılır.

### 6.5 Kiralamalar (tüketici bildirimi)

| İstemci | Kim | TTL | Yenileme |
|---|---|---|---|
| `panel` | Eklenti, Sistem sekmesi görünürken | 15 s | 5 s'de bir |
| `detail` | Eklenti, ayrıntı görünümü açıkken | 15 s | 5 s |
| `settings` | Ayarlar uygulaması, Sistem İzleyici sayfası görünürken | 15 s | 5 s |
| `topbar` | Eklenti, en az bir gösterge açıkken | 60 s | 20 s |

- `watch {client, needs}` aynı (aile, istemci) için önceki kiralamayı **değiştirir**; `unwatch {client}`
  hemen bitirir (menü kapanınca). Süresi dolan kiralama tikte veya en erken bitiş için kurulan tek seferlik
  zamanlayıcıda silinir (eklenti/ayarlar çökerse örnekleme ≤ 60 s'de durur).
- İhtiyaç sözlüğü (bilinmeyen ihtiyaç → `InvalidArgs`):

| Özellik | `needs` | Türler |
|---|---|---|
| `monitor_cpu` | `usage`, `temperature`, `cores`, `apps`, `uptime` | `cpu`, `cpu_temp`, `cores`, `procs_cpu`, `cpu` |
| `monitor_gpu` | `usage`, `temperature`, `apps` | `gpu`, `gpu_temp`, `procs_gpu` |
| `monitor_memory` | `usage`, `apps` | `memory`, `procs_mem` |
| `monitor_network` | `rates`, `addresses` | `network`, `addresses` |
| `monitor_disk` | `usage`, `activity`, `smart` | `disk_usage`, `disk_io`, `smart` |
| `monitor_power` | `battery`, `power`, `peripherals`, `energy_apps` | `power`, `power`+`system_power`, `peripherals`, `procs_cpu`(+`procs_gpu`) |
| `connected_devices` | `devices` | `usb` |

- Eklenti/ayarlar, servis sahibi değişince (yeniden başlatma) tüm kiralamaları yeniden gönderir.

### 6.6 Olay akışı ve iş parçacıkları

Her şey servisin ana (GLib) iş parçacığında çalışır; yeni iş parçacığı yoktur (Aşama 0 kuralı, D26).

```
GLib timeout_add_seconds ──► MetricsHub::tick ──(senkron /proc,/sys okumaları)──► Readings + History
UPower/UDisks sinyalleri (zbus) ──► önbellek ──► tick isteği          │
spawn_future_local (hız testi, SMART, çıkarma, yardımcı) ──► Msg::Internal{_speed,_smart,…}
                                                                      ▼
Feature::invoke("_metrics") ◄── Runtime ◄── async_channel ◄── Msg::Internal{feature,"_metrics"}
   │ uyarı değerlendirme → spawn(Notifier::notify)
   └── state() farkı ──► FeatureStateChanged (Aşama 0 mekanizması, `published` farkı)
```

- **UI tüketicisi yoksa durum dondurulur:** yalnızca uyarılar örnekleme yaptırıyorsa `state()` son yayınlanan
  görünümü döndürür (yalnızca `sampling` alanı değişebilir), böylece arka plan uyarı örneklemesi D-Bus
  sinyali ve GNOME Shell uyanması üretmez (D8).
- Bir tikin okuma süresi 15 ms'yi aşarsa `debug` günlüğüne türlere göre süreler yazılır (§13).
- `_metrics` iletisi yedi özelliğe ayrı gider; runtime'ın `published` farkı aynı tikte değişen tüm durumları
  ilk çağrıda yayınlar, sonrakiler yalnızca kendi değişikliklerini yayınlar (yinelenen sinyal yok).

### 6.7 Özelliklerin iç durumu

| Özellik | Bellekte | Ayarda |
|---|---|---|
| `monitor_cpu` | `SustainedGate` ×2, son yayınlanan görünüm, uyarı tercihleri | §5.2 |
| `monitor_gpu` | son yayınlanan görünüm | — |
| `monitor_memory` | uyarı tercihi, görünüm | §5.2 |
| `monitor_network` | `SpeedTestMachine` + görev tutamacı, görünüm | — |
| `monitor_disk` | çıkarma görevi/sonucu, görünüm, uyarı tercihleri | §5.2 |
| `monitor_power` | `SustainedGate`, bekleyen yetki isteği, görünüm | §5.2 |
| `connected_devices` | görünüm | — |

Ölçüm durumu (sayaç tabanları, geçmiş, süreç tabloları) **hub'dadır**, özelliklerde değil.

## 7. D-Bus eylemleri ve durum JSON'u

API sürümü **1** kalır (yalnızca eklemeler). Her eylem güncel durumu döndürür (Aşama 0). Sayılar aralığa
kırpılır; eksik/yanlış tip → `InvalidArgs("Eksik veya geçersiz argüman: {}")`.

**Ortak alanlar** (yedi özellik): `status`, `message?`, `sampling: "idle" | "background" | "foreground"`.
Geçmişi olanlarda `seq` (u64) ve `point` (o `seq`'te itilen değerler). Yetkili/yetkisiz ölçümü olanlarda
`access` ve `helper` (§9.5). Kesirler 3 ondalık, sıcaklık 1 ondalık, watt 1 ondalık, bayt ve B/s tam sayı
— böylece değişmeyen değer gereksiz sinyal üretmez. Bilinmeyen değer `null`.

**Ortak eylemler:**

| Eylem | Argümanlar | Etki |
|---|---|---|
| `watch` | `{"client": "panel"\|"detail"\|"settings"\|"topbar", "needs": [s]}` | Kiralamayı kur/yenile (§6.5) |
| `unwatch` | `{"client": s}` | Kiralamayı bitir |
| `history` | — | `{"seq": u64, "interval": u, "series": {ad: [sayı…]}}` (en çok 120, eskiden yeniye); `connected_devices`'ta yoktur → `UnknownAction` |
| `retry` | — | Aşama 0 |

Eklenti geçmişi şöyle izler: bir durumda `seq == yerel + 1` ise `point` değerlerini kendi halkasına ekler;
`seq` başka bir değerse (ilk açılış, kaçırılan sinyal, servis yeniden başladı) `history` çağırır.

### 7.1 `monitor_cpu`

```json
{
  "status": "running", "sampling": "foreground", "seq": 812, "point": {"cpu": 0.231},
  "usage": 0.231, "temperature": 67.0, "uptime": 273600,
  "cores": { "groups": [ {"name": "CPU", "kind": "cpu", "count": 12} ],
             "usage": [0.12, 0.05, null, 0.9, 0.01, 0.0, 0.3, 0.2, 0.1, 0.0, 0.05, 0.4] },
  "apps": { "measuring": false,
            "items": [ {"key": "app:org.gnome.Terminal", "app_id": "org.gnome.Terminal",
                        "name": "Terminal", "value": 49.8} ] }
}
```

`cores` yalnızca `cores`, `apps` yalnızca `apps` ihtiyacıyla vardır. `groups[].kind`:
`cpu | performance | efficiency`. `apps.items[].value` makine %'si (0–100). `key` biçimleri:
`app:<id>`, `kernel`, `exe:<comm>`; `app_id` yalnızca `app:` anahtarında.

### 7.2 `monitor_gpu`

```json
{
  "status": "running", "sampling": "foreground", "seq": 410, "point": {"gpu": 0.04},
  "usage": 0.04, "temperature": 69.0,
  "gpus": [
    {"id": "0000:00:02.0", "name": "CoffeeLake-H GT2 [UHD Graphics 630]", "driver": "i915",
     "primary": true, "usage": 0.04, "usage_source": "fdinfo", "temperature": null, "asleep": false},
    {"id": "0000:01:00.0", "name": "GP107M [GeForce GTX 1050 Ti Mobile]", "driver": "nouveau",
     "primary": false, "usage": null, "usage_source": null, "temperature": 69.0, "asleep": false}
  ],
  "access": { "gpu_usage": {"state": "unavailable", "reason": "driver", "subject": "0000:01:00.0"} },
  "apps": { "measuring": false, "items": [ … ] }
}
```

`usage_source`: `amdgpu | nvidia_smi | fdinfo | null`.

### 7.3 `monitor_memory`

```json
{
  "status": "running", "sampling": "foreground", "seq": 812,
  "point": {"memory": 0.548, "memory_app": 0.371},
  "total": 16603172864, "used": 9101112320, "app": 6162001920, "cached": 4012345678,
  "compressed": null, "swap_used": 1825361100, "swap_total": 4294963200,
  "pressure": "normal",
  "apps": { "measuring": false, "items": [ {"key": "app:org.chromium.Chromium",
            "app_id": "org.chromium.Chromium", "name": "Chromium", "value": 812345678} ] }
}
```

`pressure`: `normal | caution | critical | null`; `apps` değeri bayt.

### 7.4 `monitor_network`

```json
{
  "status": "running", "sampling": "foreground", "seq": 812,
  "point": {"net_down": 12345, "net_up": 2345},
  "down": 12345, "up": 2345,
  "session": {"down": 1234567890, "up": 345678901},
  "addresses": [ {"address": "192.168.0.19", "interface": "wlp0s20f3", "kind": "wifi"} ],
  "speed_test": { "phase": "idle", "down_mbps": null, "up_mbps": null, "latency_ms": null,
                  "endpoint": "speed.cloudflare.com" },
  "access": { "network_apps": {"state": "unavailable", "reason": "not_supported"} }
}
```

`down`/`up` `null` = "Ölçülüyor…". `addresses` yalnızca `addresses` ihtiyacıyla. `kind`:
`wifi | ethernet | wwan | other`. `speed_test.phase`: `idle | latency | download | upload | done | failed`.

| Eylem | Argümanlar | Etki |
|---|---|---|
| `speed_test` | — | Test sürüyorsa yok sayılır; aksi başlar (§4.10) |
| `cancel_speed_test` | — | `idle`, sonuç yok |
| `set_speed_unit` | `{"unit": "bytes"\|"bits"}` | `M: network-speed-unit` yazar (paneldeki düğme) |

### 7.5 `monitor_disk`

```json
{
  "status": "running", "sampling": "foreground", "seq": 300,
  "point": {"disk_read": 0, "disk_write": 1048576},
  "read": 0, "write": 1048576,
  "volumes": [ {
    "id": "/dev/sdb2", "name": "Sistem", "mount": "/", "fs": "EXT4", "internal": true,
    "ejectable": false, "excluded": false,
    "total": 249792131072, "used": 155998334976, "available": 80885092352,
    "read": 0, "write": 1048576, "session_read": 52428800, "session_written": 1073741824,
    "smart": { "status": "verified", "temperature": 40.0, "power_on_hours": 2785,
               "power_cycles": null, "health": null, "total_read": null, "total_written": null }
  } ],
  "eject": {"busy": false, "last": null},
  "access": { "disk_health": {"state": "unavailable", "reason": "missing_tool"} },
  "helper": "missing"
}
```

- `volumes[].read/write/session_*` yalnızca `activity`, `smart` yalnızca `smart` ihtiyacıyla
  (`smart: null` = "Bu disk için SMART kullanılamıyor"); `smart.status`: `verified | failing | unknown`.
- `eject.last`: `{"id": s, "outcome": "ejected" | "failed", "message": s|null}`.

| Eylem | Argümanlar | Etki |
|---|---|---|
| `eject` | `{"id": s}` | `ejectable` değilse `InvalidArgs`; görev başlar, `eject.busy = true` |
| `eject_all` | — | Hariç tutulmayan tüm çıkarılabilirler; hiç yoksa `Ok`, değişiklik yok |
| `grant_access` / `revoke_access` / `refresh_access` | `{"capability": "disk_health"}` | §9.5 |

### 7.6 `monitor_power`

```json
{
  "status": "running", "sampling": "foreground", "seq": 120,
  "point": {"battery": 0.23},
  "battery": { "present": true, "charge": 0.23, "state": "charging", "external_power": true,
               "flow_watts": null, "time_to_empty": null, "calculating": false,
               "health": null, "cycles": null, "temperature": null },
  "system_watts": null, "system_source": null,
  "adapter": { "connected": true, "watts": null, "max_watts": null },
  "peripherals": [ {"id": "keyboard_dev_DC_E7_5D_58_A7_48", "name": "Pebble K380s",
                    "kind": "keyboard", "percent": 100} ],
  "energy_apps": { "measuring": false, "items": [ … ] },
  "upower": "connected",
  "access": { "system_power": {"state": "needs_permission", "reason": null},
              "energy_impact": {"state": "unavailable", "reason": "not_supported"} },
  "helper": "missing"
}
```

- Pil yoksa `battery: {"present": false}`. `state`: `charging | external | battery | unknown`.
- `system_source`: `psys | package | battery | null`; `point.power` yalnızca `system_watts` tazeyken.
- `peripherals` yalnızca `peripherals`, `energy_apps` yalnızca `energy_apps` ihtiyacıyla.
- `upower`: `connected | unavailable`.

| Eylem | Argümanlar | Etki |
|---|---|---|
| `grant_access` / `revoke_access` / `refresh_access` | `{"capability": "system_power"}` | §9.5 |

### 7.7 `connected_devices`

```json
{ "status": "running", "sampling": "foreground", "count": 1,
  "devices": [ {"id": "046d:c52b@1-2", "name": "USB Receiver", "vendor": "Logitech"} ] }
```

### 7.8 Bildirim

`org.freedesktop.Notifications.Notify("Ubikit", 0, "io.github.furkan.Ubikit", başlık, gövde, [],
{"desktop-entry": <"io.github.furkan.Ubikit">, "urgency": <byte 1>}, -1)` (D4). Eylem düğmesi yok
(Vorssaint gibi); GNOME banner'a tıklamada masaüstü girdisini (ayarlar uygulaması) açar. Hata → `warn`.

### 7.9 Test nesnesi eklemeleri (yalnızca sahte kaynaklarla)

`audio/testing.rs` → `testing.rs`; nesne ses **veya** sistem sahtesi etkinse kaydedilir. `Apply` yeni işlemler:

```
{"op":"sys_set","patch":{…}}          FakeSnapshot'a JSON merge-patch (RFC 7386)
{"op":"sys_advance","ms":N}           sahte monoton saati ilerletir
{"op":"sys_tick"}                     bir örnekleme tikini hemen çalıştırır
{"op":"speed_script","steps":[{"path":"/__down","status":200,"bytes":N,"ms":M} | {"error":"timeout"}…]}
{"op":"notify_fail","times":N}
{"op":"helper","state":{"installed":b,"caps":{"system_power":{"supported":b,"granted":b}}},
                "grant_result":"ok"|"denied"|"cancelled"}
```

`FakeSnapshot` alanları (eksik = yok/okunamıyor): `proc_stat`, `meminfo`, `psi_memory` (metin),
`uptime`, `hwmons`, `gpus`, `drm_clients`, `nvidia`, `net_dev` (metin), `interfaces`, `mountinfo` (metin),
`statvfs` (bağlama → değerler), `block_devices`, `diskstats` (metin), `processes`, `usb`, `upower`
(aygıt listesi), `udisks` (sürücü → SMART), `helper_power`, `helper_smart`. Metin alanları gerçek dosya
biçimindedir, böylece gerçek çözümleyiciler de sınanır. `Calls()` bildirim, HTTP, çıkarma ve yardımcı
çağrılarını da döndürür. Sistem sahtesi yokken `sys_*` işlemleri `InvalidArgs`.

## 8. GNOME Shell eklentisi

### 8.1 Dosyalar

```
extension/ubikit@furkan.github.io/
  panel/indicator.js      Sistem sekmesi SystemView'a; göstergeler ikon kutusuna
  panel/system.js         SystemView: bölüm çubuğu, kartlar, ayrıntı görünümü (artımlı güncelleme)
  panel/system-model.js   saf: durumlar + tercihler → görünüm modeli (gjs testli)
  panel/system-widgets.js UsageRow, CapsuleBar, Pill, Tile, AppList, DiskSelector, KeyValueRow, AccessNote
  panel/graph.js          Sparkline, CoreMatrix (St.DrawingArea + cairo)
  panel/graph-model.js    saf: noktalar → koordinatlar, tavan, ölçek etiketi (gjs testli)
  panel/monitor-format.js saf: §4.4 (ortak vektörler)
  panel/readouts.js       ReadoutStrip (birleşik) + ReadoutButton (ayrı mod)
  panel/readout-model.js  saf: açık göstergeler → bloklar, metinler, genişlik şablonları (gjs testli)
  panel/leases.js         LeaseManager: ihtiyaç hesabı (saf fonksiyon) + yenileme zamanlayıcıları
  icons/ubikit-{cpu,gpu,memory,thermometer,usb}-symbolic.svg   özgün simgeler
  stylesheet.css          .ubikit-system, .ubikit-graph-*, .ubikit-readout-*, .ubikit-pill-* …
```

`ngettext` `resource:///org/gnome/shell/extensions/extension.js`'ten alınır. Ortak şema
`extension.getSettings('io.github.furkan.Ubikit.monitor')` ile **yalnızca okunur**; `changed` sinyali
yeniden çizer, `disable()`'da bağlantı kesilir.

### 8.2 Sistem sekmesi yerleşimi

- Kök: `.ubikit-system { min-width: 24em; }`; içerik `St.ScrollView` içinde, en yüksek boy çalışma alanının
  %70'i (uygulama listeleri açıkken menü ekrandan taşmasın).
- Üstte **bölüm çubuğu**: yalnızca görünür bölümler (§3.9 kapısı + `panel-hidden`), `panel-section-order`
  sırasıyla, simge-yalnız `St.Button`'lar (`ubikit-cpu-symbolic` "Sistem", `network-transmit-receive-symbolic`
  "Ağ", `drive-harddisk-symbolic` "Diskler", `battery-full-charged-symbolic` "Güç"; erişilebilir ad + ipucu
  `accessible_name`). Seçili bölüm oturum boyunca bellekte; tek görünür bölüm varsa çubuk gizli.
- Bölüm altında blokları `panel-<bölüm>-order` sırasıyla, gizli olanlar atlanır, aralarında ince ayraç.
- Özellik `error` ise kartta Aşama 0 iletisi + "Tekrar dene"; durdurulmuşsa (enabled=false) blokları yok.
- Hiçbir bölüm görünmüyorsa "Özellik Merkezi'nden özellik kur" bağlantısı (Aşama 0 boş sekme kuralı).

### 8.3 Kartlar (R§2.1–2.4)

**Sistem**
1. `temps` "Sıcaklıklar": iki eşit karo CPU / GPU (simge + 10 pt etiket, 15 pt yarı kalın değer `67 °C`,
   yoksa `–`; GPU uykudaysa `Uykuda`). Karo yalnızca ilgili özellik çalışırken. İkisi de `null` →
   "Bu bilgisayarda sensörler kullanılamıyor".
2. `usage` "Donanım kullanımı" + sağda "Sistem İzleyicisi'ni aç" simge düğmesi
   (`Shell.AppSystem.lookup_app('org.gnome.SystemMonitor.desktop')`, yoksa gizli). Satırlar CPU, GPU
   (`system:cpu`/`system:gpu` gizlenebilir): `[chevron] [etiket 4em] [CapsuleBar] [%NN 3em sağa yaslı]`;
   çubuk rengi vurgu (<60), sarı (60–85), kırmızı (≥85). Altında, grafiği açıksa ve ≥ 2 nokta varsa 30 px
   grafik (CPU vurgu, GPU camgöbeği). GPU kullanımı `null` ise satır `–` ve çubuksuz; nouveau ipucu §9.4.
   Satıra tıklayınca açılır: CPU'da `system:cpu-cores` açıksa önce **çekirdek matrisi**, sonra açılır
   "CPU kullanan uygulamalar" listesi (varsayılan açık); GPU'da "GPU kullanan uygulamalar". İlk farktan önce
   "Ölçülüyor…".
3. `memory` "Bellek": `[chevron] Basınç [hap: Normal/Dikkat/Kritik, yeşil/sarı/kırmızı; bilinmiyorsa – gri]
   … "kullanılan / toplam"` (değer `memory-metric`'e göre); girintili ikincil satırlar "Sıkıştırılmış",
   "Önbellekteki dosyalar", "Kullanılan takas" (yalnızca biliniyorsa); grafik (nane yeşili, %100 tavan);
   tıklayınca bellek kullanan uygulamalar (bayt).
4. `uptime`: saat simgesi + "Çalışma süresi 3g 4sa".
5. `connected-devices`: `ubikit-usb-symbolic` "Bağlı Aygıtlar … N ›"; tıklayınca ayrıntı görünümü.

**Ağ**
- `speed`: iki sütun `↓ İndirme <hız>` / `↑ Yükleme <hız>` (13,5 pt yarı kalın), ilk farktan önce
  "Ölçülüyor…"; sağda küçük `B/s` / `bit/s` düğmesi (`set_speed_unit`); altında 30 px grafik: indirme dolgulu
  (vurgu), yükleme çizgi (yeşil), **ortak ölçek**, tavan etiketi.
- `totals`: "Bu oturum … ↓ 1,2 GB ↑ 340 MB".
- `addresses`: "Yerel IPv4" ve sağa yaslı çok satırlı `192.168.0.19 (Wi-Fi)`; metin seçilebilir
  (`clutter_text.selectable = true`).
- `test`: "Hız testi" düğmesi (sonuçtan sonra "Tekrar test et"; sürerken döner simge + "Test ediliyor…",
  düğme duyarsız); sağda `↓ 93,4 ↑ 41,2 Mbps`, altında "Gecikme: 12 ms" veya turuncu "Test başarısız".
  Düğmenin altında küçük ikincil metin: "speed.cloudflare.com'a bağlanır".

**Diskler**
- **Disk seçici:** `Clutter.FlowLayout`'lu kutu; düğme başına simge (dahili/harici), ad, "%NN kullanılıyor",
  çıkarılabilirde `media-eject-symbolic`; seçim oturumluk, varsayılan ilk birim. Boş: "Bağlı disk bulunamadı."
- `usage` "Disk kullanımı": başlık (ad, `EXT4` etiketi, "Dahili"/"Harici"), 6 px çubuk (vurgu <75, sarı <90,
  kırmızı ≥90), "%NN kullanılıyor … X GB kullanılabilir", "kullanılan / toplam" (disk boyutu biçimi).
- `activity` "Canlı etkinlik": "Okuma" (vurgu) / "Yazma" (pembe) seçili birimin fiziksel disklerinden;
  grafik tüm disklerin toplamı (okuma dolgu, yazma çizgi); "Bu oturum ↓ okunan ↑ yazılan".
- `smart` "SMART": bilinen satırlar Durum, Toplam yazılan, Toplam okunan, Sıcaklık, Sağlık, Güç döngüleri,
  Çalışma saati; hiçbiri yoksa "Bu disk için SMART kullanılamıyor"; yetki alınabilecekse altında
  `AccessNote` (§9.5).
- `protection` "Harici koruma": "Çıkar" (seçili çıkarılabilir) ve "Tümünü çıkar"; altyazı "Çıkarmadan önce
  güvenle kaldırın." / "Çıkarılmaya hazır harici disk yok."; sürerken "Çıkarılıyor…", sonuç "Çıkarmak güvenli"
  veya "Çıkarılamadı: {}".
- `tools` "Araçlar": "Aç" (`Gio.AppInfo.launch_default_for_uri('file://<mount>')`), "Depolama"
  (`org.gnome.baobab.desktop`, yoksa gizli).

**Güç** (değeri olmayan satır gizlenir; hiçbir şey yoksa "Bu bilgisayarda güç ölçümleri kullanılamıyor")
- `charge`: `[şimşek|pil simgesi] Pil [çubuk: kırmızı <20, sarı <40, yeşil] %NN`; grafik (yeşil, %100);
  açılır "Önemli ölçüde enerji kullanan uygulamalar" (değer `%x,y`; boşsa "Önemli enerji kullanımı yok").
- `temperature` "Pil sıcaklığı"; `system` "Sistem `12 W`" + güç grafiği (tavan watt kuralı), `package`
  kaynağında altyazı "Yalnızca işlemci paketi", yetki gerekiyorsa değer `–` + `AccessNote`;
  `adapter` "Adaptör" (altyazı "%s maks." veya "Takılı"); `battery` "Pil" `|akış| W` ("Şarj oluyor" /
  "Pilde"); `remaining` "Kalan pil süresi" `3sa 5dk` "Sistem tahmini" veya `…` "Hesaplanıyor…";
  `health` "Pil sağlığı %NN" altyazı "N döngü"; `peripherals` "Çevre birimi pili": en çok 5 aygıt, en düşük
  önce, `ad … %NN`, fazlası `+N`; yoksa blok gizli.

### 8.4 Uygulama listeleri

`AppList`: satır = 16 px simge (Aşama 1 §9.2.2 çözümleme: `lookup_app(id + '.desktop')` →
`lookup_heuristic_basename` → `application-x-executable-symbolic`; `kernel` için `ubikit-cpu-symbolic`), ad
(orta kısaltma), sağda değer. `app_id`'li satıra tıklama `app.activate()` + menüyü kapatır. Boş listeler:
CPU/GPU/bellek "Şu anda kayda değer kullanım yok", enerji "Önemli enerji kullanımı yok".

### 8.5 Grafikler (`graph.js`)

- `Sparkline extends St.DrawingArea` (yükseklik 30 px, ayrıntı görünümünde 38 px, `x_expand`).
  `repaint` işleyicisinde `const cr = this.get_context()`; boyut `get_surface_size()`; bitince
  `cr.$dispose()`.
- Renkler temadan: her seri bir stil sınıfının ön plan rengi (`.ubikit-graph-cpu`, `-gpu`, `-memory`,
  `-net-down`, `-net-up`, `-disk-read`, `-disk-write`, `-power`, `-battery`; `this.get_theme_node()
  .get_foreground_color()`), böylece açık/koyu tema ve yüksek karşıtlık CSS'ten yönetilir.
- Geometri `graph-model.js`'te saftır: 120 yuva sabit, x adımı = genişlik/119, noktalar **sağa yaslı**
  (en yeni sağda); y = yükseklik × (1 − değer/tavan), [0, yükseklik]'e kırpılır; birincil seri: sıfır taban
  çizgisine kapanan dolgu (alfa 0,25) + 1,5 px çizgi; ikincil seri yalnızca çizgi.
- `graph-scale` açıksa en üstte 1 px kesik çizgi (`cr.setDash([3,3],0)`) ve sol üstte 8 pt ölçek etiketi
  (`%100`, `2 MB/s`, `20 W`) — `PangoCairo.create_layout(cr)` ile. Tavan §4.4.
- Yeni nokta gelince yalnızca o grafik `queue_repaint()` eder ve yalnızca `mapped` iken; menü kapalıyken
  çizim yok.
- `CoreMatrix extends St.DrawingArea`: mantıksal çekirdek başına 14 px genişlik, 4 px aralık, 60 px yükseklik
  dikey çubuk; doluluk = kullanım; `null` → kesik `–`; grup araları 12 px, grup başlığı "CPU ×12"; satır başına
  en çok 12 çubuk, dengeli bölme. Erişilebilirlik: başlık "Mantıksal CPU çekirdekleri", ipucu "Her çubuk bir
  mantıksal çekirdektir. Doluluk yüksekliği kullanımı gösterir, kalan performansı değil."

### 8.6 Ayrıntı görünümü (R§2.5)

Ayrı modda bir göstergeye tıklanınca (veya Bağlı Aygıtlar satırından) Ubikit menüsü Sistem sekmesinde
ayrıntı görünümüyle açılır: üstte "‹ Geri" satırı; **özet kartı** (simge, 28 pt birincil değer, 10,5 pt
ikincil değer, 38 px grafik); **ayrıntı satırları** (R§2.5 türleri: cpu = Kullanım, Sıcaklıklar, Çalışma
süresi; gpu = her GPU için ad + kullanım + sıcaklık; memory = kullanılan/toplam, Basınç, Sıkıştırılmış,
Önbellekteki dosyalar, Kullanılan takas; network = İndirme, Yükleme, Bu oturum + hız testi kartı; disk = ad
%kullanım, Kullanılabilir, Okuma, Yazma; battery = Şarj, Pil akışı, Sıcaklık, Sağlık, Döngü, Çevre birimi
pili; power = Sistem, Adaptör, Pil, kalan süre; connected-devices = aygıt başına `ad · üretici` veya "Bağlı
harici aygıt yok"); **süreç kartı** (cpu, gpu, memory, power). Görünüm açıkken `detail` kiralaması verilir.

### 8.7 Üst bar göstergeleri (`readouts.js`, R§4)

- **Birleşik mod (varsayılan):** Ubikit `PanelMenu.Button`'ının kutusunda, Ubikit simgesinin **solunda**
  `ReadoutStrip` (St.BoxLayout). Tıklama Ubikit menüsünü normal açar. `readout-hide-icon` açık ve en az bir
  blok çiziliyorsa simge gizlenir.
- **Ayrı mod** (`readout-separate`): her blok kendi `PanelMenu.Button`'ı (`dontCreateMenu = true`),
  `Main.panel.addToStatusArea('<uuid>-readout-<id>', btn, idx, 'right')` ile Ubikit düğmesinin hemen soluna;
  tıklama Ubikit menüsünü o ölçümün ayrıntı görünümüyle açar. Değeri kaybolan blok 5 boş yenilemeye kadar
  yerini tutar (titreme olmasın).
- **Blok (values):** dikey kutu: üstte etiket (`.ubikit-readout-label`, 7 pt, harf aralığı 0,05em, ikincil
  renk), altta değer (`.ubikit-readout-value`, 10 pt kalın, `font-feature-settings: "tnum"`). İki satırlı
  bloklar (ağ, disk etkinliği) iki 8 pt değer satırıdır.

| Gösterge | Etiket | Değer | Yer ayırma şablonu |
|---|---|---|---|
| `cpu`, `gpu` | `CPU`, `GPU` | `42%` (tr `%42`) | `100%` |
| `cpu-temperature`, `gpu-temperature` | `CPU°C` / `GPU°F` | `67°` | `999°` |
| birleşik kullanım+sıcaklık (values ∧ `readout-combine-temperatures` ∧ ikisi açık) | `CPU` | `42% 67°` | `100% 999°` |
| `memory` | `RAM` | `61%`; `dot` yalnızca basınç noktası, `both` nokta + yüzde; bilinmiyorsa `--%` | `100%` |
| `network` | — | `↓1.2M` / `↑320K` (bit modunda `Kb`); `readout-network-upload-first` sırayı çevirir | 5 karakter/satır |
| `disk-usage` | `DSK` | `percent` `63%`, `free` `245 GB`, `used` | `100%` / `1000 GB` |
| `disk-activity` | — | `R1.2M` / `W320K` | 5 karakter |
| `battery` | pil simgesi | `23%`; simge `battery-level-{100,70,50,20,0}[-charging]-symbolic` (kademe §4.12) | `100%` |
| `battery-time` | `BAT` | `3sa 5dk` veya `…`; prizde/şarjda gizli | `99sa 59dk` |
| `battery-temperature` | `BAT°C` | `31°` | `999°` |
| `peripheral-battery` | en düşük aygıtın `KBD/MOU/TRK/AUD/PER` | `100%` + `+K` (K = min(9, diğerleri)) | `100%+9` |
| `connected-devices` | `USB` | `3` | `99` |
| `power` | `PWR` | `9W` | `99W` |

- **Bars modu:** CPU, GPU, bellek ve disk (`percent` stilinde) için 10×20 px dikey gösterge
  (`St.DrawingArea`), solunda dikey üç harf (`C P U`, `G P U`, `R A M`, `D S K`; 6 pt); doluluk 17 piksel
  adıma nicemlenir; değer yoksa kesik orta çizgi; renk eşiklere göre normal/orta/yüksek (§5.1); bellek
  noktası stili açıksa çubuğun yanında nokta. Diğer göstergeler sayısal kalır.
- **Aralık:** `standard` şablonun tam genişliğini ayırır; `compact` oturumluk en yüksek hane sayısına göre
  (en az 2 hane) ayırır. Genişlik `clutter_text.get_layout().get_pixel_size()` ile ölçülüp `min_width` olarak
  verilir; yalnızca metin değişince güncellenir.
- Gösterge ancak özelliği çalışıyorsa, değer `null` değilse ve donanım destekliyorsa çizilir (pil
  göstergeleri pil ister). Bloklar `readout-order` sırasıyla.
- `LeaseManager`, açık göstergelerden `topbar` ihtiyaçlarını türetir (ör. `cpu-temperature` →
  `monitor_cpu: temperature`; `power` → `monitor_power: power`).

### 8.8 Canlı güncelleme

`SystemView`, Aşama 1 `MixerView` gibi yapı değişmedikçe değerleri yerinde günceller (etiket metinleri,
çubuk kesirleri, grafik halkaları). Yapı = görünür bölüm/blok kümesi + satır kümeleri (uygulama anahtarları,
birimler, aygıtlar). Eklenti tarafında geçmiş halkası özellik başına tutulur (§7 kuralı).

## 9. Ayrıcalıklı ölçümler (yönetici yardımcısı)

### 9.1 İlkeler

1. **Hiçbir ayrıcalıklı kod örtük çalışmaz.** Her yetenek ayrı ayrı, kullanıcının "Yetki ver" tıklamasıyla
   açılır ve "Yetkiyi kaldır" ile geri alınır.
2. Kimlik doğrulaması **yalnızca** GNOME'un standart polkit iletişim kutusuyla yapılır; Ubikit parola
   görmez, saklamaz, iletmez.
3. Yardımcı **salt okunur**dur: dosya yazmaz (kendi yetki dosyası hariç), çekirdek durumu değiştirmez, ağ
   kullanmaz, keyfi yol/argüman kabul etmez, yalnızca özetlenmiş değer döndürür.
4. Yardımcı olmadan her şey çalışır; yetkiler yalnızca §9.3'teki eksik ölçümleri tamamlar.

### 9.2 Mekanizma: system bus'ta D-Bus ile etkinleşen yardımcı (D30)

- **İkili:** `ubikit-privileged-helper` (`crates/ubikit-helper`, `#![forbid(unsafe_code)]`, bağımlılıklar
  `zbus`, `serde`, `serde_json`; ~1 MB). root olarak çalışır.
- **Bus adı / arayüz:** `io.github.furkan.UbikitHelper1`, nesne `/io/github/furkan/UbikitHelper`.

```
Methods
  GetStatus()                 → s   {"version":1,"caps":{"system_power":{"supported":b,"granted":b,"reason":s|null},
                                                       "disk_health":{"supported":b,"granted":b,"reason":s|null}}}
                                    — yalnızca çağıranın uid'si için
  Grant(s capability)               polkit CheckAuthorization (etkileşimli) → çağıranın uid'sine yetki yazar
  Revoke(s capability)              kimlik doğrulamasız; yalnızca çağıranın kendi yetkisini siler
  ReadPower()                 → s   {"domains":[{"name":"psys","watts":18.4},{"name":"package-0","watts":7.9}],
                                     "window_ms":2000}   — yetki gerekir
  ReadDiskHealth(s disk)      → s   SMART özeti (§4.11 alanları) — yetki gerekir
Properties
  Version u (=1)
Errors  io.github.furkan.UbikitHelper1.Error.{NotAuthorized,Unsupported,InvalidArgs,Failed,Cancelled}
```

- **Polkit eylemleri** (yetenek başına, iletişim kutusu neye izin verildiğini söylesin diye):
  `io.github.furkan.Ubikit.grant-power-readings` ("Ubikit'in sistem güç tüketimini okumasına izin vermek
  için kimlik doğrulaması gerekiyor"), `io.github.furkan.Ubikit.grant-disk-health` ("Ubikit'in disk
  sağlık verilerini okumasına izin vermek için…"); `allow_any = no`, `allow_inactive = no`,
  `allow_active = auth_admin_keep`. Yardımcı konuyu `system-bus-name` (çağıran ubikitd) olarak verir; polkit
  124, kullanıcı yöneticisindeki süreçleri kullanıcının ekran oturumuna bağlar.
- **Yetkiler kalıcıdır:** `/var/lib/ubikit-helper/grants.json` (root, 0600) `{"version":1,"grants":
  {"1000":["system_power"]}}`; atomik yazma. Okuma yöntemleri çağıranın uid'sini
  (`GetConnectionUnixUser`) bu dosyada arar; yoksa `NotAuthorized`. Polkit yalnızca **verme** anında sorulur
  (sürekli örnekleme her 5 dakikada parola istemesin diye).
- **systemd birimi** `ubikit-helper.service` (`Type=dbus`, `BusName=io.github.furkan.UbikitHelper1`):
  `NoNewPrivileges=yes`, `CapabilityBoundingSet=CAP_SYS_RAWIO CAP_SYS_ADMIN` (yalnızca `smartctl`'ın
  SG_IO/NVMe yönetici komutları için; RAPL dosyası sahip izniyle okunur), `ProtectSystem=strict`,
  `StateDirectory=ubikit-helper`, `ProtectHome=yes`, `PrivateTmp=yes`, `PrivateNetwork=yes`,
  `IPAddressDeny=any`, `RestrictAddressFamilies=AF_UNIX`, `ProtectKernelModules=yes`,
  `ProtectKernelTunables=yes`, `ProtectControlGroups=yes`, `ProtectClock=yes`, `ProtectHostname=yes`,
  `LockPersonality=yes`, `MemoryDenyWriteExecute=yes`, `RestrictRealtime=yes`, `RestrictSUIDSGID=yes`,
  `SystemCallArchitectures=native`, `SystemCallFilter=@system-service`, `DevicePolicy=closed`,
  `DeviceAllow=block-sd r`, `DeviceAllow=block-blkext r`, `DeviceAllow=char-nvme r`. 60 s boşta kalınca
  çıkar; bir sonraki çağrıda D-Bus yeniden etkinleştirir.
- **D-Bus politikası** (`io.github.furkan.UbikitHelper1.conf`): adı yalnızca root sahiplenir; herkes bu
  arayüze ve `Properties`/`Introspectable`'a ileti gönderebilir (yetki yöntem içinde denetlenir).
- **Neden bu yol (D30):** udev/tmpfiles kuralıyla `energy_uj`'u kullanıcıya açmak ham sayaçları kullanıcının
  **tüm** süreçlerine açar (PLATYPUS yan kanalı, CVE-2020-8694/8695) ve SMART için `disk` grubu bütün diske ham
  okuma erişimi verirdi; yardımcıda ham değer root'tan çıkmaz, erişim uid'e ve yeteneğe göre ayrıdır ve geri
  alınabilir.

### 9.3 Yetenekler

**`system_power` (RAPL, `monitor_power`):**
- `/sys/class/powercap/intel-rapl:*` (AMD Zen de bu arayüzü kullanır) içinde adı `psys` ve `package-*` olan
  üst düzey alanlar; alt alanlar (`core`, `uncore`, `dram`) ve `intel-rapl-mmio` kopyaları okunmaz.
- **PLATYPUS azaltımı:** ham `energy_uj` asla döndürülmez. Yardımcı her uid için son `(enerji, zaman)` çiftini
  saklar; `ReadPower` ortalama watt = Δenerji/Δt döndürür, pencere **en az 1 s** (daha erken çağrı önbellekteki
  son değeri alır), sonuç **0,1 W**'a yuvarlanır; sarma `max_energy_range_uj` ile; ilk çağrı `null`
  (taban). Böylece milisaniye ölçeğinde enerji izi dışarı çıkmaz. Bu, ayarlardaki notta yazar.
- Bu makinede `psys` vardır → prizdeyken de "Sistem" satırı tüm platform gücünü gösterir.
- Desteklenmiyor (`reason: "hardware"`): RAPL alanı yok.

**`disk_health` (`smartctl`, `monitor_disk`):**
- `ReadDiskHealth(disk)`: `disk` `^(sd[a-z]+|nvme[0-9]+n[0-9]+|vd[a-z]+|hd[a-z]+)$` ile eşleşmeli ve
  `/sys/block/<disk>` var olmalı; aksi `InvalidArgs`. `/usr/sbin/smartctl --json=c -i -H -A /dev/<disk>`
  (kabuk yok, sabit argümanlar, 10 s zaman aşımı, aygıt başına 5 dk önbellek). Çıktıdan yalnızca §4.11 özet
  alanları döner; seri numarası ve model **döndürülmez**.
- `smartctl` yoksa `supported: false, reason: "missing_tool"` → ayarlarda "Bu ölçüm için smartmontools paketi
  gerekir (`sudo apt install smartmontools`)." Ubikit paket kurmaz.

### 9.4 Yetkiyle de çözülemeyenler (dürüst notlar, düğme yok)

| Metrik (`access` anahtarı) | Özellik | `reason` | Not (tr) |
|---|---|---|---|
| `gpu_usage` | `monitor_gpu` | `driver` | "Bu sürücü (nouveau) GPU kullanımını bildirmiyor. Sıcaklık gösterilir." |
| `network_apps` | `monitor_network` | `not_supported` | "Uygulama başına ağ kullanımı, çekirdeğe sayaç kuralları veya eBPF programı eklemeyi gerektirir; Ubikit'in salt okunur yardımcısı bunu yapmaz." |
| `energy_impact` | `monitor_power` | `not_supported` | "Linux uygulama başına enerji ölçmez; liste CPU ve GPU payının toplamıdır (Vorssaint ile aynı yaklaşım)." |

Değerlendirildi ve **gerekmediği** için eklenmedi: Intel GPU kullanımı (fdinfo yetkisiz yeterli, §4.7);
başka kullanıcıların süreç CPU'su (`/proc/<pid>/stat` herkese açık); başka kullanıcıların belleği (RSS
yeterli, §4.14). Adaptör güç sınıfı ACPI'de hiç yoktur (yetki çözmez; satır "Takılı" yazar).

### 9.5 Durum, eylemler ve akış

- `access` girdisi: `{"state": "granted" | "needs_permission" | "pending" | "unavailable", "reason": s|null}`.
  `reason` (unavailable için): `driver | hardware | missing_tool | not_supported`. `pending` = yetki iletişim
  kutusu açık. `helper`: `missing | installed | outdated | unreachable` (aynı özellik durumunda).
- `system_power` ve `disk_health` girdileri yalnızca ilgili özellik çalışırken belirlenir. Yardımcı kuruluysa
  `GetStatus`'a göre: desteklenmiyor → `unavailable`, yetkili → `granted`, aksi `needs_permission`.
  Yardımcı **yoksa** servis desteği kendisi ön denetler (yetki gerektirmeyen bilgiler): RAPL için
  `/sys/class/powercap/*/name` içinde `psys`/`package-*` var mı (ad dosyaları herkese açıktır), SMART için
  `/usr/sbin/smartctl` var mı; yoksa `unavailable` (`hardware` / `missing_tool`), varsa `needs_permission`
  (kurulum + yetki tek adım, §9.6). Böylece kurulamayacak bir yardımcı için asla "Yetki ver" gösterilmez.
- `Grant` çağrısı zbus'ta `ALLOW_INTERACTIVE_AUTHORIZATION` bayrağı ve 120 s zaman aşımıyla yapılır.
- **Eylemler** (`monitor_power`: `system_power`; `monitor_disk`: `disk_health`):

| Eylem | Etki |
|---|---|
| `grant_access {capability}` | Yardımcı yoksa `Failed("Yönetici yardımcısı kurulu değil")` (ayarlar önce kurulumu yapar). Aksi `pending` + görev: `Grant` (etkileşimli, 120 s) → `_access` → `granted` ya da (iptal/ret) eski durum + `message`; ilk ölçüm hemen başlar |
| `revoke_access {capability}` | `Revoke` → `needs_permission`; ilgili tür plandan düşer |
| `refresh_access {capability?}` | `GetStatus` yeniden sorulur (kurulumdan sonra ayarlar çağırır) |

- Yetki verildikten sonra plan değişir (§4.1 kural 6), hub hemen tik atar, `FeatureStateChanged` panel,
  göstergeler ve ayarlara yeni değeri taşır. `ReadPower`/`ReadDiskHealth` `NotAuthorized` dönerse
  (başka yerden kaldırıldı) erişim `needs_permission`'a döner.
- **Panelde:** değeri yalnızca yetkiyle gelebilecek satır (prizdeyken "Sistem", SMART'ın eksik alanları)
  `–` ve altında tıklanabilir küçük "Yetki gerekli · Ayarlar…" (`OpenSettings("monitor_power")`/
  `("monitor_disk")`) gösterir; `unavailable` notları yalnızca ayarlarda ve ayrıntı görünümünde.

### 9.6 Kurulum

- **.deb:** yardımcı ve dosyaları `/usr` altında gelir: `/usr/libexec/ubikit/ubikit-privileged-helper`,
  `/usr/share/dbus-1/system-services/io.github.furkan.UbikitHelper1.service`,
  `/usr/share/dbus-1/system.d/io.github.furkan.UbikitHelper1.conf`,
  `/usr/lib/systemd/system/ubikit-helper.service`, `/usr/share/polkit-1/actions/io.github.furkan.Ubikit.policy`.
  "Yetki ver" yalnızca `Grant`'tır. `postrm purge` → `/var/lib/ubikit-helper` silinir.
- **Kullanıcı düzeyi kurulum** (`make install`, sudo yok): ikili kullanıcıya ait olarak
  `~/.local/libexec/ubikit/ubikit-privileged-helper`'a kopyalanır **ama kurulmaz**. İlk "Yetki ver"de ayarlar
  uygulaması bir iletişim kutusu gösterir: "Yönetici yardımcısı kurulacak" + kurulacak dosyaların tam listesi
  (aşağıda) + "Ubikit yalnızca okuma yapar; ham enerji sayaçları ve disk seri numaraları yardımcıdan çıkmaz.
  Bu adım `sudo make install` ile aynı güveni gerektirir." + "Kur ve yetki ver" / "Vazgeç". Liste
  `ubikit-privileged-helper --self-install --dry-run`'ın çıktısıdır. Onayda:
  `pkexec ~/.local/libexec/ubikit/ubikit-privileged-helper --self-install --grant <yetenek>` çalıştırılır
  (polkit `org.freedesktop.policykit.exec` iletişim kutusu, tek parola). İkili gömülü (`include_str!`)
  dosyaları yazar:
  - `/usr/local/libexec/ubikit/ubikit-privileged-helper` (kendi kopyası, root:root 0755)
  - `/usr/local/share/dbus-1/system-services/io.github.furkan.UbikitHelper1.service` (`User=root`,
    `SystemdService=ubikit-helper.service`)
  - `/etc/dbus-1/system.d/io.github.furkan.UbikitHelper1.conf`
  - `/usr/local/lib/systemd/system/ubikit-helper.service` (`ExecStart=/usr/local/libexec/…`)
  - `/usr/share/polkit-1/actions/io.github.furkan.Ubikit.policy` (polkit `/usr/local`'ı okumaz; tek istisna)
  - `/var/lib/ubikit-helper/grants.json` (`PKEXEC_UID` için istenen yetenek)

  ardından `systemctl daemon-reload` ve `org.freedesktop.DBus.ReloadConfig`. Kurulumdan sonra kurulu kopya
  root'a aittir; kullanıcı alanındaki kopya bir daha çalıştırılmaz (kaldırma hariç). Ayarlar sonra
  `refresh_access` çağırır.
- **Kaldırma:** ayarlarda "Yönetici yardımcısını kaldır" (yalnızca `/usr/local` kurulumunda) →
  `pkexec /usr/local/libexec/ubikit/ubikit-privileged-helper --self-uninstall` (dosyalar + yetki dosyası +
  `daemon-reload` + `ReloadConfig`). `packaging/uninstall.sh` yardımcı kuruluysa aynı komutu çalıştırır
  (kullanıcıya bildirerek); `--purge` yetki dosyasını da kaldırır. `make install-helper` /
  `make uninstall-helper` aynı alt komutları `sudo` ile çalıştırır.
- **Sürüm:** `Version ≠ 1` → `helper: "outdated"`; ayarlar "Yardımcıyı güncelle" (aynı kurulum akışı) sunar.

## 10. Ayarlar uygulaması

### 10.1 Yönlendirme

`client::has_page` yedi izleyici için `true` döner; `window::sidebar_entries` bunları **tek** kenar çubuğu
girdisine, "Sistem İzleyici" (`monitor`) sayfasına toplar (en az biri kuruluysa görünür). `--page=monitor_cpu`
→ `monitor` sayfası açılır ve "Özellikler"deki ilgili satıra kaydırılır (D31). Sayfa görünürken kurulu
izleyiciler için `watch {client: "settings"}` (5 s yenileme; önizleme ve erişim durumları için) verilir,
gizlenince `unwatch`.

### 10.2 "Sistem İzleyici" sayfası (`monitor/mod.rs`, `Adw.PreferencesPage`)

Açıklama: "Üst barın ve panelin bilgisayarınız hakkında ne gösterdiği ve ne zaman uyarılacağınız."
Gruplar, Vorssaint ayar sayfası sırasıyla:

1. **Üst barda** — "Ubikit simgesinin yanında görünecekleri seçin."
   - Üstte sabit **canlı önizleme** (`preview.rs`: GTK etiketleriyle üst bar taklidi, `monitor::readouts` +
     `monitor::format` ile; bars modunda `gtk::DrawingArea`).
   - Sıralanabilir liste (Aşama 1 `device_list.rs`: sürükle-bırak + "Yukarı/Aşağı taşı"): her gösterge bir
     satır, `gtk::CheckButton` (`readouts`), sıra `readout-order`; çalışmayan özelliğin satırı duyarsız +
     "Özellik kurulu değil". Satır seçenekleri: bellek "Basınç noktası" (`readout-memory-style` percent↔both),
     ağ "Yüklemeyi üstte göster", disk "Gösterim" (Kullanım yüzdesi / Kullanılabilir alan / Kullanılan alan).
   - Stil: "Kullanım gösterimi" Değerler/Çubuklar (`Adw.ComboRow`) + açıklama "Çubuklar CPU, GPU, bellek ve
     disk kullanımına uygulanır. Diğer okumalar sayısal kalır."; "Çubuk renkleri ve sınırları"
     `Adw.ExpanderRow`: üç `gtk::ColorDialogButton` (Normal/Orta/Yüksek renk), "Orta başlangıcı"/"Yüksek
     başlangıcı" `Adw.SpinRow`; "Kullanım ve sıcaklığı birleştir"; "Ölçümleri ayrı öğelere ayır"; "Üst bar
     aralığı" Sıkı/Standart; "Ölçümler gösterilirken uygulama simgesini gizle".
2. **Panelde** — "Bölümleri sürükleyerek sıralayın, gözle gösterin veya gizleyin."
   - Bölüm listesi (sürükle + göz düğmesi `panel-hidden` `section:*`); her bölüm `Adw.ExpanderRow` içinde
     blok listesi (sürükle + göz), Sistem'de ayrıca "CPU", "GPU", "Çekirdek başına" göz satırları; gizliler
     "Gizli" etiketiyle kalır. "Sıfırla" düğmesi: sıralar varsayılana, `panel-hidden = []`.
   - "Grafikler" grubu: yedi `Adw.SwitchRow` (`graph-*`) + "Grafik ölçeğini göster".
3. **Ölçümler ve uyarılar**
   - "Güncelleme sıklığı" 1 saniye / 2 saniye / 5 saniye; "Sıcaklıklar" °C/°F; "Ağ hızı birimi" MB/s | Mbps;
     "Belleği şöyle ölç" Kullanılan bellek / Uygulama belleği.
   - "Uyarılar": altı `Adw.ExpanderRow` (başlık §3.11 adları, anahtar `enable-expansion` bağlı uyarı
     anahtarına), içinde eşik `Adw.SpinRow` (adım 5, aralık §5.2; sıcaklıklar seçili birimde gösterilir, °C
     saklanır), ilgili özellik kurulu değilse duyarsız + "Özellik kurulu değil"; pil uyarıları pil yoksa
     duyarsız + "Bu bilgisayarda pil yok". "Aynı uyarıyı şu süre sonra yinele" (2/5/15/30 dakika, 1 saat),
     hiçbir uyarı açık değilken duyarsız. Açıklama metni (Vorssaint caption, tr).
   - **Bildirim izni:** ilişkilendirilmiş `org.gnome.desktop.notifications.application` şeması
     (`/org/gnome/desktop/notifications/application/io-github-furkan-ubikit/`) `enable = false` ise grup
     üstünde uyarı: "GNOME Ayarlar'da Ubikit bildirimleri kapalı, bu yüzden uyarılar görünemez." + "Bildirim
     ayarlarını aç" (`gnome-control-center notifications`); `org.gnome.desktop.notifications show-banners =
     false` ise bilgi: "Rahatsız Etmeyin açık; uyarılar yalnızca bildirim listesinde görünür." Bir uyarı açılıp
     kapandıktan ~1 s sonra ve şema `changed` olunca yeniden denetlenir.
4. **Özellikler** — kurulu her izleyici için `Adw.ExpanderRow`: "Etkin" (`enabled`), ilgili **erişim
   satırları** (§10.5) ve özelliğe özgü:
   - Ağ: "Hız testi" açıklaması: "Hız testi yalnızca siz başlattığınızda speed.cloudflare.com'a bağlanır.
     Cloudflare IP adresinizi görür; Ubikit başka hiçbir veri göndermez ve sonuçları saklamaz."
   - Diskler: "Hariç tutulan sürücüler" (`eject-excluded`): satır başına "Kaldır", "Sürücü ekle…" menüsü
     (bağlı çıkarılabilir birimler) ve "Başka sürücü adı…" girişi (yer tutucu "Sürücü veya birim adı");
     açıklama "Bu listedeki sürücüler Tümünü çıkar kullanıldığında asla çıkarılmaz."
5. **Yönetici yardımcısı** — yalnızca yardımcı kuruluysa veya bir erişim `needs_permission` ise: durum
   ("Kurulu değil" / "Kurulu (sistem paketi)" / "Kurulu (/usr/local)" / "Güncel değil"), açıklama "Bazı
   ölçümler yönetici yetkisi gerektirir. Ubikit bunları yalnızca siz yetki verdiğinizde, salt okunur bir
   yardımcıyla okur.", `/usr/local` kurulumunda "Yönetici yardımcısını kaldır".

### 10.3 Ortak bileşenler

`live.rs` (durum aboneliği + kiralama yenileme zamanlayıcısı), `device_list.rs` (sıralanabilir liste,
göz düğmesi eklenir), `monitor/{preview,readouts,panel_layout,readings,alerts,features,access,helper_install}.rs`.
Tüm düz `b`/`u`/`s`/`as` seçenekleri GSettings'e doğrudan bağlanır (Aşama 1 deseni); sıra/gizleme listeleri
çekirdeğin `monitor::prefs` temizleme fonksiyonlarıyla yazılır.

### 10.4 Hata/bant durumları

Özellik `error` → Aşama 1'deki `Adw.Banner` + "Tekrar dene". Servis yok → Aşama 0 sayfası.

### 10.5 Erişim satırları (§9)

Her `access` girdisi için `Adw.ActionRow`:

| Durum | Başlık / alt yazı | Sonek |
|---|---|---|
| `needs_permission` (`system_power`) | "Sistem gücü" / "Bu ölçüm yönetici yetkisi gerektirir. Ubikit yalnızca en az 1 saniyelik ortalama watt değerini okur; ham enerji sayaçları yardımcıdan çıkmaz." | "Yetki ver" |
| `needs_permission` (`disk_health`) | "Disk sağlığı (SMART ayrıntıları)" / "Bu ölçüm yönetici yetkisi gerektirir. Güç döngüsü, toplam okunan/yazılan ve sağlık yüzdesi eklenir; seri numarası okunmaz." | "Yetki ver" |
| `pending` | aynı / "Yetki bekleniyor…" | döner simge |
| `granted` | aynı / "Yetki verildi. Ölçüm çalışıyor." | "Yetkiyi kaldır" |
| `unavailable` | §9.4 notu veya "Bu donanımda kullanılamıyor." / "Bu ölçüm için smartmontools paketi gerekir (sudo apt install smartmontools)." | yok |

"Yetki ver": `helper == missing|outdated` → kurulum iletişim kutusu (§9.6) → `pkexec …` → `refresh_access`;
aksi `grant_access`. Ret/iptal → satır eski durumuna döner, altta "Yetki verilmedi."; pkexec hata kodu
126/127 → "Kurulum iptal edildi." / "Kurulum başarısız: {}".

## 11. Dil desteği

- Yeni metinler İngilizce kaynaklı; Rust `gettext`/`ngettext` (+ `fill`), JS `_()`/`ngettext()`. Yeni dosyalar
  `po/POTFILES`'a; polkit eylem iletileri `.policy` dosyasında `xml:lang="tr"` ile; `make check-po` Türkçe
  çevirinin eksiksizliğini zorlar.
- Vorssaint'in Türkçe metinleri olduğu yerde onlar kullanılır (R§7; uyarılar `FeatureStrings.swift:2793-2826`),
  yüzde biçimi Türkçe kuralına (`%90`) uyarlanır.
- Terim sözlüğü (bağlayıcı):

| İngilizce | Türkçe |
|---|---|
| System / Network / Disks / Power / System Monitor | Sistem / Ağ / Diskler / Güç / Sistem İzleyici |
| Temperatures / Hardware usage / Memory / Pressure | Sıcaklıklar / Donanım kullanımı / Bellek / Basınç |
| Normal / Caution / Critical | Normal / Dikkat / Kritik |
| Compressed / Cached files / Swap used | Sıkıştırılmış / Önbellekteki dosyalar / Kullanılan takas |
| Up for %s / Measuring… / Asleep | Çalışma süresi %s / Ölçülüyor… / Uykuda |
| Sensors unavailable on this computer | Bu bilgisayarda sensörler kullanılamıyor |
| Open System Monitor | Sistem İzleyicisi'ni aç |
| Apps using CPU / GPU / memory / significant energy | CPU kullanan uygulamalar / GPU kullanan uygulamalar / Bellek kullanan uygulamalar / Önemli ölçüde enerji kullanan uygulamalar |
| No significant use right now / No significant energy use | Şu anda kayda değer kullanım yok / Önemli enerji kullanımı yok |
| Logical CPU cores / Per core / Core %d / Performance / Efficiency / Kernel | Mantıksal CPU çekirdekleri / Çekirdek başına / Çekirdek %d / Performans / Verimlilik / Çekirdek |
| Download / Upload / This session / Local IPv4 | İndirme / Yükleme / Bu oturum / Yerel IPv4 |
| Wi-Fi / Ethernet / Mobile broadband | Wi-Fi / Ethernet / Mobil geniş bant |
| Speed test / Test again / Testing… / Test failed / Latency: %d ms | Hız testi / Tekrar test et / Test ediliyor… / Test başarısız / Gecikme: %d ms |
| Connects to speed.cloudflare.com | speed.cloudflare.com'a bağlanır |
| Network speed unit | Ağ hızı birimi |
| Select disk / Disk usage / Live activity / Read / Write / used / available | Disk seç / Disk kullanımı / Canlı etkinlik / Okuma / Yazma / kullanılıyor / kullanılabilir |
| Internal / External / No mounted disks found. | Dahili / Harici / Bağlı disk bulunamadı. |
| Status / Verified / Failing / Total read / Total written / Health / Power cycles / Power on hours | Durum / Doğrulandı / Arızalanıyor / Toplam okunan / Toplam yazılan / Sağlık / Güç döngüleri / Çalışma saati |
| SMART unavailable for this disk | Bu disk için SMART kullanılamıyor |
| External protection / Eject / Eject all / Ejecting… / Safe to remove / Could not eject: %s | Harici koruma / Çıkar / Tümünü çıkar / Çıkarılıyor… / Çıkarmak güvenli / Çıkarılamadı: %s |
| Eject before unplugging. / No external disk ready to eject. | Çıkarmadan önce güvenle kaldırın. / Çıkarılmaya hazır harici disk yok. |
| Excluded drives / Add drive… / Other drive name… / Remove | Hariç tutulan sürücüler / Sürücü ekle… / Başka sürücü adı… / Kaldır |
| Open / Storage / Tools | Aç / Depolama / Araçlar |
| Battery / Charging / On battery / Plugged in / %s max / Adapter | Pil / Şarj oluyor / Pilde / Takılı / %s maks. / Adaptör |
| Battery time remaining / System estimate / Calculating… | Kalan pil süresi / Sistem tahmini / Hesaplanıyor… |
| Battery health / %d cycles / Battery temperature / Peripheral battery | Pil sağlığı / %d döngü / Pil sıcaklığı / Çevre birimi pili |
| CPU package only | Yalnızca işlemci paketi |
| Power metrics unavailable on this computer | Bu bilgisayarda güç ölçümleri kullanılamıyor |
| Connected Devices / No external devices connected / USB Device / %d device connected | Bağlı Aygıtlar / Bağlı harici aygıt yok / USB Aygıtı / %d aygıt bağlı (ngettext) |
| In the top bar / In the panel / Readings and alerts / Update every | Üst barda / Panelde / Ölçümler ve uyarılar / Güncelleme sıklığı |
| Usage display / Values / Bars / Show graph scale / Graphs / Hidden | Kullanım gösterimi / Değerler / Çubuklar / Grafik ölçeğini göster / Grafikler / Gizli |
| Alerts / Repeat the same alert after | Uyarılar / Aynı uyarıyı şu süre sonra yinele |
| High CPU / High CPU temperature / Critical memory pressure / Low disk space / Low battery / High battery temperature | Yüksek CPU / Yüksek CPU sıcaklığı / Kritik bellek basıncı / Düşük disk alanı / Düşük pil / Yüksek pil sıcaklığı |
| CPU above / Temperature above / Free space below / Battery below | CPU şu değerin üstünde / Sıcaklık şu değerin üstünde / Boş alan şu değerin altında / Pil şu değerin altında |
| This measurement needs administrator access | Bu ölçüm yönetici yetkisi gerektirir |
| Grant access / Remove access / Access granted / Waiting for access… / Access needed · Settings… | Yetki ver / Yetkiyi kaldır / Yetki verildi / Yetki bekleniyor… / Yetki gerekli · Ayarlar… |
| Administrator helper / Remove administrator helper / Install and grant | Yönetici yardımcısı / Yönetici yardımcısını kaldır / Kur ve yetki ver |
| Back | Geri |

Birim kısaltmaları (`KB`, `MB`, `GB`, `W`, `°C`, `Mbps`) çevrilmez; süre birimleri çevrilir (`g`, `sa`, `dk`).
Gösterge etiketleri (`CPU`, `RAM`, `DSK`, `BAT`, `PWR`, `USB`, `KBD`…) Vorssaint gibi çevrilmez.

## 12. Hata yönetimi

| Durum | Davranış |
|---|---|
| `/proc/pressure/memory` yok | §4.8 yedeği |
| hwmon yok / okuma hatası | sıcaklık `null` → `–`; ada göre yeniden çözme; ikisi de yok → "sensörler kullanılamıyor" |
| Başka kullanıcının `/proc/<pid>/*` (EACCES) | `stat` herkese açık; `smaps_rollup`/fd'ler atlanır (RSS'ye düşülür; fdinfo yalnızca kendi süreçler) |
| Yarışta kaybolan pid / birim / arayüz | sessizce atlanır |
| `statvfs` EACCES/ENOENT | o birim o tik atlanır |
| `nvidia-smi` yok / çöktü | kaynak yok / 1…60 s geri çekilmeyle yeniden başlatma; arada `usage: null` |
| UPower yok | `upower: "unavailable"`, pil blokları ve pil uyarıları yok; 30 s'de bir yeniden deneme (power gerekiyorsa) |
| UDisks2 yok | SMART `null`, Eject blokları "kullanılamıyor"; `eject` → `Failed("Disk hizmetine ulaşılamadı")` |
| Çıkarma reddi/meşgul | `eject.last = {outcome: "failed", message}` (UDisks hata metni) |
| Hız testi hatası | `failed`, kısmi sonuç yok; günlüğe neden (`debug`) |
| Bildirim hizmeti yok/hata | `warn` (tür başına saatte bir); bekleme süresi yine kaydedilir |
| Yardımcı yok / ulaşılamıyor / eski | `helper` alanı; erişim `needs_permission`; okuma hataları `warn` bir kez |
| `NotAuthorized` (yetki dışarıdan kaldırıldı) | erişim `needs_permission`, tür plandan düşer |
| Polkit reddi/iptali | erişim eski durum, `message` "Yetki verilmedi." |
| Sayaç geri gitti / uyku aralığı | §4.2 kuralları (0 veya taban, sıçrama yok) |
| Geçersiz ayar değeri | §5.3 temizleme + `warn` bir kez |
| Dışarıdan `_` önekli eylem | `InvalidArgs("Bilinmeyen eylem: {}")` (Aşama 1) |
| Bilinmeyen `needs` / `client` | `InvalidArgs` |

Günlük: tik süreleri ve kaynak hataları `debug`/`warn` (`journalctl --user -u ubikitd`); yardımcı
`journalctl -u ubikit-helper`.

## 13. Performans bütçesi

Bu makinede `pidstat -p <pid> 60 1` ve `ps -o rss` ile ölçülür:

| Senaryo | ubikitd %CPU (60 s ort.) | Not |
|---|---|---|
| Yedi izleyici kurulu, tüketici yok | < 0,1 | zamanlayıcı yok, system bus bağlantısı yok, sinyal yok |
| Yalnızca CPU göstergesi, `I = 2` | < 0,3 | 2 s'de bir uyanma, tek `FeatureStateChanged` |
| Yalnızca uyarılar (altısı), `I = 2` | < 0,3 | sinyal **yok** (D8) |
| Panel açık, Sistem bölümü, CPU uygulamaları açık, `I = 2` | < 1,5 | süreç taraması ≤ 5 ms/tik |
| Panel açık, aynı, `I = 1` | < 3 | |
| Hız testi sırasında | ölçülür, sınır yok | TLS çözme maliyeti |

- **RSS:** yedi izleyici kurulu ve panel açıkken Aşama 1 temeline göre ≤ +4 MB (halkalar ~10 KB, süreç
  tablosu ~80 KB, fd önbelleği).
- **Tik süresi:** her şey açıkken ≤ 15 ms (aşılırsa `debug` günlüğü); süreç taraması ~360 süreçte ≤ 5 ms,
  fdinfo fd listesi yenilemesi (10 s'de bir) ≤ 10 ms.
- **D-Bus:** tik başına en çok yedi `FeatureStateChanged`, her biri ≤ 2 KB (uygulama listeleri ≤ 15 satır);
  geçmiş yalnızca `history` ile.
- **GNOME Shell:** grafikler yalnızca görünürken ve yeni noktada yeniden çizilir; gösterge etiketleri yalnızca
  metin değişince güncellenir; menü kapalıyken yalnızca göstergeler çalışır.
- **Yardımcı:** yalnızca yetki verilmiş okuma varken etkin, 60 s boşta çıkar; `ReadPower` en çok saniyede bir
  dosya okur.

## 14. Test stratejisi

### 14.1 `ubikit-core` birim testleri

Vorssaint testlerinin karşılıkları (R§8) ve bu makinenin fikstürleri:

- `format`: R§1.4 ve §4.4 tablolarının tamamı (`tests/vectors/monitor-format.json`): bayt yükseltmesi
  yuvarlanmış sayıda, disk 1000 tabanı, sıkı hız 0,1 B/s…1e14 B/s taramasında ≤ 5 karakter (iki birimde),
  bit modu, sonlu olmayan → `0 bps`, `,` ayırıcı ile `1,5 KB` ama `21 °C`, tavanlar (1,3 MB/s → 2 MB/s,
  600 KB/s → 1 MB/s, 12,4 W → 20 W, 20 W → 20 W, bit modunda 2000 → 2500), süre biçimleri.
- `plan`: USB yalnızca bir yüzey gösterirken; çekirdekler yalnızca panel + CPU satırı + Çekirdek başına +
  özellik kurulu iken; kurulu olmayan özellik ayarlar önizlemesi için bile okunmaz; arka planda çevre birimi
  pili dakikada bir, sıcaklık 15 s, disk ≤ 10 s; uyanma = stride EBOB'u; ön planda her tik; panel açılışında
  GPU atlanır + 900 ms; `system_power` yalnızca yetkiyle; uyarılar arka plan kadansıyla.
- `smooth`: CPU 3 kaçırma taşıma ve 12,5 s/60 s aralık kuralı (`SystemMonitorCPUTests`); GPU yumuşatma
  formülü; sıcaklık geçerlilik aralıkları, 4 kaçırma ve `2,2 × stride`, taşınan değerin okuma zamanını
  koruması; bellek 4 kaçırma/12 s.
- `cpu`: fikstür `/proc/stat` çözümleme; iowait boşta; hibrit topoloji gruplama ve uyuşmazlıkta tek grup;
  değişmeyen çekirdek sayacı → `None`.
- `thermal`: fikstür hwmon ağacı → CPU = en sıcak `Core N`, `acpitz`/`pch` asla; k10temp Tdie>Tctl; uykudaki
  GPU okunmaz.
- `gpu`: fikstür fdinfo (gnome-shell'in `i915` girdileri) çözümleme ve `(pdev, client-id)` tekilleştirme;
  kapasiteli sınıf hesabı; NVIDIA CSV; birincil seçimi; nouveau → kaynak yok.
- `memory`: formüller (kullanılan, uygulama ≤ kullanılan, önbellek ≥ 0, sıkıştırılmış yalnızca etkinse,
  takas); PSI eşik tablosu ve yedek; `MemAvailable` eksikliği.
- `network`: R§3.4 test beklentileri (`NetworkFeatureTests`): `None` sayaçlar → `None` hız, toplamlar
  korunur; 14 s+ aralık → `None` sonra devam; sıfırlanan sayaç → 0, toplamlar sürer; fiziksel arayüz süzgeci.
- `http`/`speedtest` (`SpeedTestTests` karşılıkları): uç duruma ulaşılır; gecikme/indirme/yükleme aşamasında
  503 → `failed`; hata gövdesi sayılmaz; eski zaman kutusu geri çağrısı yok sayılır; iptal zaman kutularını
  iptal eder; chunked çözme; `1xx` atlama; Mbps biçimi; `SIOCOUTQ` düzeltmesi.
- `disk`: fikstür mountinfo → yalnızca `/` (snap'ler, `/boot/efi` yok); btrfs alt birim/bind tekilleştirme;
  ad kuralları; FS etiketi kuralı (R§8 listesi); diskstats sayaç sıfırlama → 0, 15 s aralık; dm `slaves/`
  çözümü; hariç tutma eşleşmesi; NVMe veri birimi × 512 000, Kelvin dönüşümü, sağlık = 100 − kullanılan.
- `power`: durum makinesi (sınırda bekleyen ve prizde tam dolu şimşekli, pilde asla); \|W\| < 0,5;
  sağlık %2,7 → gizli, %95 → 95, %120 → 100; süre sınırları (0, 59 s, 7 g); sistem gücü öncelik sırası ve
  prizde adaptörü yansıtmama; çevre birimi süzgeci (kaba düzey atlanır, 1e308/NaN/negatif reddedilir),
  sıralama, tür etiketleri, `+K`; pil kademe eşikleri.
- `usb`: fikstür → yalnızca Logitech alıcısı; hub/billboard/kök/`fixed`/`hardwired` hariç; tekilleştirme.
- `procs`: cgroup adı çözümleme örnekleri (§4.14 dahil, `\x2d`, snap, flatpak, `vte-spawn` derinlik kuralı);
  CPU payı formülü; < %0,01 atma; uzlaştırma ölçeği asla > 1; taban yeniden kurma; bellek aday sıralaması;
  enerji ≥ 2 ve tavan 100.
- `alerts`: `SustainedGate` tüm Vorssaint vektörleri (`MetricsFeatureTests:797-837`); bekleme süresi tür başına
  bağımsız, {2,5,15,30,60} dışı → 15; aralık dışı eşik → varsayılan.
- `prefs`: tüm temizleme kuralları; sıra listeleri; renkler; eşik değişmezi.
- `settings`/`transfer`: yeni anahtarlar `schema_defaults` ↔ XML; `str_choices` içe aktarma reddi.
- `catalog`: `implemented_set_matches_phase_two`, izleyici destek düzeyleri, `connected_devices` açıklaması.

### 14.2 `ubikitd` birim testleri (sahteler)

`Runtime<MemoryBackend>` + `FakeSystem` + `ManualTimer` + sahte saat: kurulum tüketici olmadan hiçbir okuma
yapmaz; `watch` hemen tik + durum alanları; kiralama süresi dolunca örnekleme durur; `topbar` arka plan
kadansı; uyarı-yalnız modda durum değişmez (sinyal yok) ama bildirim gider; 12 s kapısı + bekleme süresi;
`detach` geçmişi siler; `history` ve `seq`/`point` tutarlılığı; GPU ertelenmiş okuma; UPower değişimi anında
güç tiki; hız testi aşamaları (`speed_script`), iptal ve özellik durunca iptal; çıkarma görevi ve hariç
tutma; `grant_access` akışı (`pending` → `granted`; `denied` → eski durum), `NotAuthorized` → geri düşme;
`system_power` önceliği; yardımcı `missing` iken `Failed`.

`ProcSource` fikstür ağacıyla (`tests/fixtures/sysroot-dell`) uçtan uca okuma testleri.

### 14.3 D-Bus entegrasyon testleri (özel bus)

Mevcut `dbus_api.rs` düzeni; servis `UBIKIT_SYSTEM_SOURCE=fake`, `UBIKIT_SYSTEM_FAKE_FIXTURE`,
`GSETTINGS_BACKEND=memory` ile:

1. Yedi özelliği kur → her durumun §7 alanları; tüketici yokken `sampling = "idle"`.
2. `watch panel` + `sys_set`/`sys_advance`/`sys_tick` → CPU kullanımı ve `seq` artışı; `history` 120'de
   kırpılır.
3. `unwatch` / TTL → `idle`; `FeatureStateChanged` kesilir.
4. CPU uyarısı: eşik 50, %99 okumalar 4 s arayla → 12. saniyede tam bir `notify` çağrısı (başlık/gövde tr),
   bekleme süresinde ikinci yok; uyarı-yalnız modda bu sürede sinyal yok.
5. Disk, bellek, düşük pil, pil sıcaklığı uyarıları (fikstürle).
6. Hız testi başarı/503/zaman aşımı/iptal; testten önce hiç `http` çağrısı yok.
7. `eject` / `eject_all` hariç tutmayla; `ejectable` olmayana `InvalidArgs`.
8. Erişim: `helper` sahtesi `missing` → `grant_access` `Failed`; `installed` + `grant_result: ok` →
   `pending` sonra `granted` ve `system_watts` dolu; `revoke_access` → `needs_permission`.
9. `_metrics` dışarıdan → `InvalidArgs`; bilinmeyen `needs` → `InvalidArgs`.
10. `ExportSettings` ortak şemayı içerir; seçenek dışı `temperature-unit` içe aktarımı reddedilir.

### 14.4 Yardımcı testleri (`crates/ubikit-helper`)

Yardımcı test modunda `UBIKIT_HELPER_BUS=<adres>` (özel bus), `UBIKIT_HELPER_ROOT=<fikstür>` (powercap ve
`/sys/block`), sahte polkit (`org.freedesktop.PolicyKit1` test içinde zbus ile) ve sahte `smartctl` yolu
ile çalışır: yetkisiz okuma `NotAuthorized`; polkit evet/hayır/iptal; yetki dosyası atomik ve uid'e özel;
`ReadPower` 1 s'den sık çağrıda önbellek, 0,1 W yuvarlama, sarma, ilk çağrı `null`, ham değer yok;
`ReadDiskHealth` geçersiz ad/var olmayan aygıt `InvalidArgs`, çıktıda seri/model yok; `--self-install
--dry-run` dosya listesi; `GetStatus` desteklenmeyen yetenek nedenleri.

### 14.5 Eklenti testleri (`gjs -m tests/extension/run.js`)

`monitor-format.js` (ortak vektörler); `system-model.js` (bölüm kapıları, gizleme/sıra, renk eşikleri,
"Ölçülüyor…", uyku/`–`, erişim notları, boş durumlar); `graph-model.js` (sağa yaslama, kırpma, tavan,
ölçek etiketi); `readout-model.js` (14 gösterge metni, birleşik/ayrı, bars nicemleme, compact/standard
şablonlar, `+K`, gizlenme kuralları); `leases.js` ihtiyaç hesabı (görünür bölüm/açık satırlar/göstergeler);
`seq` boşluğunda `history` isteme kararı. Lint: `eslint`.

### 14.6 Ayarlar uygulaması

`sidebar_entries` toplaması ve `--page` yönlendirmesi; bildirim izni algılama yardımcısı; erişim satırı
durum → metin/düğme eşlemesi; kurulum iletişim kutusu dosya listesi ayrıştırması; sıra listesi yazma.

`make check` = Aşama 1 tanımı + yeni testler + `cargo test -p ubikit-helper`.

## 15. Paketleme

- `make install`: Aşama 1'e ek olarak yeni şema anahtarları, simgeler ve
  `~/.local/libexec/ubikit/ubikit-privileged-helper` (kurulmadan, §9.6). `make install-helper` /
  `uninstall-helper` (sudo).
- `.deb`: `depends` += `glib-networking`; `recommends` = `upower, udisks2, policykit-1 | polkitd`;
  `suggests` = `smartmontools`; yardımcı dosyaları §9.6 `/usr` yollarında; `postinst` →
  `systemctl daemon-reload`, `ReloadConfig`; `postrm purge` → `/var/lib/ubikit-helper`.
- `packaging/uninstall.sh`: `/usr/local` yardımcısı varsa `pkexec … --self-uninstall` (bildirerek);
  `--purge` ek olarak `dconf reset -f /io/github/furkan/Ubikit/` zaten ortak şemayı kapsar.

## 16. Kabul kriterleri (Aşama 2 tamam)

Bu makinede doğrulanır. Yardımcı betik `tests/monitor/fixtures.sh`: `ubk_invoke`, `ubk_state`
(Aşama 1'den), `ubk_burn N SANİYE` (`N` adet `timeout S yes >/dev/null`), `ubk_signals FEATURE SANİYE`
(`dbus-monitor --session` ile sinyal sayısı), `ubk_cpu PID` (`pidstat`). **Pil deşarjı ve düşük pil
senaryoları gerçek makinede denenmez** (bu makinenin pili ölçer bozukluğu nedeniyle fiş çekilince
kapanabilir); onlar §14.3 ile doğrulanır.

1. `make check` temiz.
2. `make install` + oturum yenileme: Özellik Merkezi'nde yedi izleyici kurulabilir; `connected_devices`
   açıklaması "Bağlı harici USB çevre birimlerini sayın."; `fan_control` "Yakında · Aşama 9"; `essential`
   kullanıcısına bant altı izleyiciyi önerir.
3. **Boşta sıfır maliyet:** yedisi kurulu, panel kapalı, gösterge/uyarı yok: `ubk_signals monitor_cpu 60` = 0,
   `pidstat` ubikitd < %0,1, `busctl --system list | grep -c ubikitd` = 0, `ss -tp | grep ubikitd` boş.
4. Sistem sekmesi bölüm çubuğu dört simge gösterir. CPU sıcaklığı `sensors coretemp-isa-0000`'daki en sıcak
   `Core N` ile ±2 °C; GPU karosu `sensors nouveau-pci-0100` sıcaklığıyla ±2 °C.
5. `ubk_burn 9 30` (bir GNOME Terminal'de): CPU satırı `vmstat 2`'nin `us+sy+st`'si ±8 puan (≈%75, sarı
   çubuk); çekirdek matrisi "CPU ×12" ve 12 çubuk; CPU satırı açılınca "Ölçülüyor…" sonra listede
   "Terminal" ≈ %75 (±10). Grafikte 10 s içinde ≥ 5 nokta; "Grafik ölçeğini göster" kapalıyken kesik çizgi yok.
6. GPU: Genel Bakış'ı birkaç kez açıp kapatınca GPU satırı > %0 (Intel, fdinfo); GPU ayrıntı görünümü iki
   GPU'yu listeler: UHD Graphics 630 (kullanım var, sıcaklık –) ve GTX 1050 Ti (kullanım –, sıcaklık var);
   ayarlarda nouveau notu, düğme yok.
7. Bellek: "kullanılan / toplam" `free -b`'deki `total − available` ile ±%2; "Kullanılan takas" `free`'nin
   takas kullanılanıyla ±%2; Basınç "Normal"; "Sıkıştırılmış" satırı yok; "Önbellekteki dosyalar"
   `/proc/meminfo`'dan `Cached+Buffers+SReclaimable−Shmem` ile ±%2; "Belleği şöyle ölç: Uygulama belleği"
   metni ve grafiği değiştirir. "Çalışma süresi" `uptime -p` ile aynı (dakika yuvarlaması).
8. Bağlı Aygıtlar: sayı 1, ayrıntıda "USB Receiver · Logitech"; panel açıkken bir USB bellek takılınca ≤ 2 s
   içinde 2, çıkarınca 1.
9. Ağ: panel açıkken `curl -o /dev/null -w '%{speed_download}' https://speed.cloudflare.com/__down?bytes=300000000`
   → İndirme, curl'ün ortalamasıyla ±%20; "Bu oturum ↓" ≈ 300 MB artar (±%5); "Yerel IPv4: 192.168.0.19
   (Wi-Fi)"; `B/s`/`bit/s` düğmesi panelde, göstergede ve ayarlarda birimi birlikte değiştirir.
10. Hız testi: kurulumdan sonra 10 dk boyunca ve düğmeye basmadan `ss -tnp | grep ubikitd` boş; "Hız testi" →
    "Test ediliyor…" → `↓ X ↑ Y Mbps` + "Gecikme: N ms" (değerler sıfırdan büyük); test sırasında `ss` 443'e
    tek bağlantı gösterir, sonra yoktur. Wi-Fi kapalıyken test → "Test başarısız".
11. Diskler: tek birim "Sistem" (`/`, EXT4, Dahili), toplam "250 GB", kullanılabilir `df -B1 /` ile ±%0,5;
    `/boot/efi` ve snap'ler yok. `dd if=/dev/zero of=~/ubikit-dd bs=1M count=1024 oflag=direct` sırasında
    Yazma, dd'nin hızıyla ±%25; "Bu oturum ↑" ≈ 1,07 GB artar. SMART: Durum "Doğrulandı", Sıcaklık ve Çalışma
    saati kök diskin sürücü nesnesiyle aynı (`udisksctl info -b /dev/sdb` çıktısındaki `Drive:` adı →
    `udisksctl info -d <ad>`: `SmartTemperature` − 273,15, `SmartPowerOnSeconds`/3600).
    USB bellek takılıyken "Çıkar" → `findmnt` girdisi kaybolur, "Çıkarmak güvenli"; hariç tutma listesine
    eklenince "Tümünü çıkar" ona dokunmaz.
12. Güç (prizde): Pil %23 (= `upower -i …BAT0` yüzdesi), şimşek simgesi; Pil akışı, kalan süre, sağlık,
    döngü, pil sıcaklığı satırları **gizli**; "Çevre birimi pili: Pebble K380s %100", Logitech fare listede
    yok; "Önemli ölçüde enerji kullanan uygulamalar" `ubk_burn` sırasında "Terminal"ı en üstte gösterir.
    Yetki yokken "Sistem –" + "Yetki gerekli · Ayarlar…".
13. **Yetki (RAPL):** Ayarlar > Sistem İzleyici > Özellikler > Güç: "Sistem gücü — Bu ölçüm yönetici yetkisi
    gerektirir…" + "Yetki ver". Tıklayınca (yardımcı yok) dosya listeli iletişim kutusu; "Kur ve yetki ver" →
    tek polkit iletişim kutusu → ≤ 3 s içinde satır "Yetki verildi", panelde "Sistem NN W" (5–80 W arası,
    `psys`), `power` göstergesi `PWR NNW` gösterir. `gdbus introspect --system -d io.github.furkan.UbikitHelper1
    -o /io/github/furkan/UbikitHelper` ham enerji döndüren yöntem göstermez; `gdbus call --system … ReadPower`
    art arda iki kez (< 1 s) aynı değeri döndürür. "Yetkiyi kaldır" → ≤ 2 s içinde panel "Yetki gerekli"e
    döner ve aynı `gdbus call` `NotAuthorized` verir. `systemd-analyze security ubikit-helper.service`
    toplam puanı ≤ 3,0. Boşta 60 s sonra `systemctl status ubikit-helper` "inactive".
14. **Yetki (SMART):** `smartctl` yokken disk satırı "Bu ölçüm için smartmontools paketi gerekir…" (düğme yok).
    `sudo apt install smartmontools` sonrası `refresh_access` (sayfa yeniden açılınca) → "Yetki ver" → polkit →
    SMART bloğunda "Güç döngüleri" ve "Toplam okunan/yazılan" görünür; `ReadDiskHealth("../sda")` ve
    `ReadDiskHealth("sdz")` `InvalidArgs`.
15. Ayarlarda "Uygulama başına ağ" ve "Uygulama başına enerji" için dürüst notlar, düğme yok.
16. Yardımcıyı kaldır → pkexec → `/usr/local/libexec/ubikit`, polkit eylem dosyası, system bus hizmet/politika
    dosyaları ve `/var/lib/ubikit-helper` yok; `busctl --system list --activatable | grep UbikitHelper` boş;
    Güç satırı yeniden "Yetki gerekli".
17. **Göstergeler:** CPU, CPU sıcaklığı, bellek (basınç noktası), ağ, disk kullanımı, Bağlı Aygıtlar ve pil
    açılınca üst barda `readout-order` sırasıyla görünür; CPU+sıcaklık birleşik blok `CPU %42 67°`;
    "Çubuklar" modu CPU/RAM/DSK için dikey gösterge ve eşik renkleri; "Ayrı öğeler" modunda her blok ayrı
    düğme, tıklayınca ayrıntı görünümü; "Uygulama simgesini gizle" simgeyi gizler, göstergeler kapanınca simge
    döner. Compact modda değer 9→10'a geçince genişlik oturum boyunca büyük kalır.
18. Yalnızca CPU göstergesi, panel kapalı, `I = 2`: `pidstat` ubikitd < %0,3; `ubk_signals monitor_cpu 20` ≈ 10;
    diğer izleyicilerden sinyal yok. `I = 5` yapılınca ≈ 4.
19. **Uyarılar:** Yüksek CPU eşik 50, bekleme 2 dk: `ubk_burn 9 30` → başlangıçtan 12–16 s sonra GNOME
    bildirimi "Yüksek CPU — CPU birkaç saniye boyunca %50 üzerinde kaldı."; `ubk_burn 9 8` → bildirim yok;
    ilkinden 1 dk sonra yeniden 30 s yük → bildirim yok; 2 dk sonra → yeniden bildirim. CPU sıcaklığı eşik 70
    ile aynı yük → "CPU sıcak — CPU NN °C değerine ulaştı." (°F seçiliyken °F). Uyarılar açık, panel kapalıyken
    `ubk_signals monitor_cpu 30` = 0. GNOME Ayarlar'da Ubikit bildirimleri kapatılınca ayarlar sayfası ≤ 1 s
    içinde uyarı bandını gösterir.
20. Güncelleme sıklığı 1/2/5 s: panel açıkken `ubk_signals monitor_cpu 20` ≈ 20/10/4.
21. Uyku/uyanma (`systemctl suspend`, 30 s sonra uyandır): ağ, disk ve CPU grafiklerinde uyanmadan sonra
    sıçrama yok (ilk nokta taban).
22. `systemctl --user restart ubikitd` panel açıkken → ≤ 3 s içinde panel toparlanır, grafikler boş başlar ve
    dolar; göstergeler geri gelir.
23. Yedi izleyici kaldırılınca veya hepsinin "Etkin"i kapatılınca örnekleme, UPower/UDisks bağlantıları ve
    yardımcı çağrıları durur (madde 3 ölçümleri).
24. Performans: panel açık, Sistem bölümü, CPU uygulamaları açık, `I = 2`: `pidstat` ubikitd < %1,5; RSS artışı
    ≤ 4 MB (`ps -o rss` kurulumdan önce/sonra).
25. `LANGUAGE=tr` ile panel, göstergeler, bildirimler, ayarlar sayfası ve polkit iletileri Türkçe; `make
    check-po` geçer.

## 17. Karar günlüğü

| # | Karar | Gerekçe |
|---|---|---|
| D1 | `connected_devices` = USB sayısı/listesi (Vorssaint birebir); Bluetooth/HID pilleri `monitor_power`'da; katalog açıklaması düzeltildi | Vorssaint'te ikisi ayrı özellik; eski açıklama ikisini karıştırıyordu |
| D2 | Tek Sistem sekmesi içinde simgeli bölüm çubuğu (bir seferde bir bölüm) | Vorssaint panel düzeni; dört kartı alt alta koymak menüyü ekrandan taşırırdı |
| D3 | Göstergeler Ubikit düğmesinin içinde (simgenin solunda); ayrı mod ayrı `PanelMenu.Button`'lar | Vorssaint varsayılanı "simgenin yanında"; ayrı öğe seçeneği birebir korunur |
| D4 | Bildirimler servisten `org.freedesktop.Notifications` + `desktop-entry` ipucu | Eklenti kapalıyken de çalışır; GNOME'un uygulama başına bildirim anahtarı Vorssaint'teki bildirim izninin karşılığıdır ve ayarlardan denetlenebilir |
| D5 | Hız testi `speed.cloudflare.com`, yalnızca tıklamayla, açıklamalı; HTTP/1.1 GIO TLS üzerinde, yeni crate yok | Vorssaint'le aynı ölçüm; sonuç yüklemesi yok; libsoup-dev/rustls bağımlılığı ve iş parçacığı gerektirmez |
| D6 | Yükleme baytı `SIOCOUTQ` ile düzeltilir | Çekirdek gönderim tamponu düşük hızlarda sonucu birkaç MB şişirirdi |
| D7 | Geçmiş servis halkasında; durumda yalnızca `seq` + `point`; tam geçmiş `history` eylemiyle | Durum yükü küçük kalır (sinyal başına ≤ 2 KB); eklenti boşlukta yeniden eşitler |
| D8 | UI kiralaması yokken durum dondurulur | Uyarı-yalnız örnekleme GNOME Shell'i her tikte uyandırmasın |
| D9 | Ortak `…monitor` şeması (görüntü/panel/gösterge/bekleme), özellik şemalarında `enabled` + uyarılar + çıkarma listesi | Vorssaint'te bunlar ortak tercihler; uyarılar ise özelliğe bağlı sayılır |
| D10 | Eklenti ortak şemayı salt okunur `Gio.Settings` ile okur (ikinci belgelenmiş istisna) | Görüntü tercihlerini her 1–2 s'lik durum sinyalinde yedi kez kopyalamamak; yazma kuralı (tek yazar) korunur |
| D11 | Biçimlendirme Rust ve JS'te ortak test vektörleriyle | Panel/gösterge JS'te, önizleme ve bildirimler Rust'ta; Aşama 1 `parsePercent` deseni |
| D12 | Kiralamalar (`watch`/`unwatch`, TTL 15/60 s) tüketici bildirimi | Vorssaint'in talep güdümlü planı; çöken istemci örneklemeyi sonsuza dek açık bırakamaz |
| D13 | CPU meşguliyetinde iowait boşta sayılır | htop/GNOME Sistem İzleyicisi ile tutarlı; macOS'ta iowait kavramı yok |
| D14 | Runtime-suspended GPU okunmaz ("Uykuda") | hwmon okuması dGPU'yu uyandırır ve izleme enerji tüketir |
| D15 | Satır kullanımı = birincil GPU, sıcaklık = en sıcak GPU; ayrıntıda GPU başına | Vorssaint tek GPU satırı ve `Tg*` en büyüğü; çift GPU'lu dizüstünde dürüstlük için ayrıntı |
| D16 | Kullanılan bellek = `MemTotal − MemAvailable`, uygulama = `AnonPages` | Linux'ta wired/compressed yok; GNOME ve `free` ile aynı sayı |
| D17 | Ağda yalnızca `device` bağlantılı (fiziksel) arayüzler | Vorssaint'in sanal/VPN dışlamasının sağlam karşılığı; çift sayımı önler |
| D18 | PSI eşikleri (Dikkat some≥10/full≥1, Kritik some≥40/full≥10), yedek MemAvailable %5/%2; uyarı tek okuma | macOS çekirdek düzeyinin en yakın karşılığı; avg10 zaten yumuşatılmış |
| D19 | Uygulama gruplama cgroup uygulama birimleriyle, en derin bileşen; çekirdek iş parçacıkları "Çekirdek" | GNOME her uygulamayı XDG adlı birime koyar; terminal komutları terminale toplanır (macOS sorumlu süreç) |
| D20 | Uygulama belleği: RSS sıralaması + ilk 30'a PSS, 8 s önbellek | Vorssaint `ps -m` + ayak izi deseni; PSS paylaşılan sayfaları adil böler ve pahalıdır |
| D21 | Pil makullük kuralları (\|W\|<0,5, sağlık [%5,%150] dışı, döngü 0 → gizli) | Bu makinenin bozuk ölçeri sahte değerler veriyor; Vorssaint de değeri olmayan satırı gizler |
| D22 | Kaba `BatteryLevel`li çevre birimleri atlanır | Vorssaint yalnızca sayısal yüzde kabul eder; UPower kaba düzeyden sahte %55 üretir |
| D23 | Çevre birimi panel bloğu kendi görünürlük öğesine bağlı (Vorssaint'te gösterge anahtarına bağlı) | Vorssaint bağlantısı pahalı HID yoklaması içindi; UPower sinyal güdümlü, maliyet yok |
| D24 | USB yerleşik = `removable=fixed` ∨ `connect_type=hardwired` | Bu makinede web kamerası, parmak izi ve BT denetleyicisini doğru ayırır; Vorssaint "Built-In" karşılığı |
| D25 | Tek paylaşılan `MetricsHub` | AudioHub deseni; ortak sayaç tabanları ve tek zamanlayıcı |
| D26 | Yeni iş parçacığı yok; uzun işler `spawn_future_local` + `_` iç eylemleri | Aşama 0 tek iş parçacığı kuralı; runtime uzun `await` ile kilitlenmez |
| D27 | `timeout_add_seconds` zamanlayıcısı | Çekirdek uyanmalarını toplar (Vorssaint %15 tolerans karşılığı) |
| D28 | Uyarı bekleme süresi bellekte, gönderim denendiğinde kaydedilir | Vorssaint de kalıcı tutmaz; başarısız bildirim döngüsü olmasın |
| D29 | Panel sırası/görünürlüğü yalnızca ayarlar uygulamasında düzenlenir | GNOME Shell menüsünde sürükle-bırak kırılgan (Aşama 1 D14) |
| D30 | Ayrıcalık: system bus'ta D-Bus ile etkinleşen, salt okunur, sertleştirilmiş yardımcı; yetenek başına polkit eylemi (`auth_admin_keep`), uid başına kalıcı yetki; udev/tmpfiles kuralı reddedildi | Ham RAPL sayaçları (PLATYPUS) ve ham disk erişimi kullanıcıya açılmaz; yetki ayrı, geri alınabilir, parolayı yalnızca polkit görür |
| D31 | Ayarlarda tek "Sistem İzleyici" sayfası; özellik sayfaları ona yönlenir | Vorssaint'te tek Monitor ayar sayfası; yedi boş sayfa yerine |
| D32 | RAPL yalnızca ≥ 1 s ortalama, 0,1 W çözünürlükte, ham sayaç asla | PLATYPUS yan kanalı ms ölçeğinde iz ister; kaba ortalama bunu kapatır, kullanıcıya notla söylenir |
| D33 | Uygulama başına ağ bu aşamada yok (yetkiyle bile) | eBPF/nftables sayaç kuralı çekirdek durumunu değiştirir; salt okunur yardımcı ilkesiyle çelişir; TCP-yalnız inet_diag QUIC'i kaçırıp yanıltırdı |
| D34 | SMART yetkisiz UDisks2 + yetkiyle `smartctl` özeti; Ubikit paket kurmaz | UDisks bu makinede yetkisiz SMART veriyor; ek alanlar ham erişim ister |
| D35 | Kullanıcı düzeyi kurulumda yardımcı ilk "Yetki ver"de `pkexec --self-install --grant` ile tek parolayla kurulur; .deb `/usr` altında taşır | Kullanıcı düzeyi kurulum `/usr`'a yazamaz; dosya listesi önceden gösterilir; kurulu kopya root'a aittir |
| D36 | Panelde düzenleme modu yok, uyarı bloğu yok, fan yok | Vorssaint panelde uyarıyı zaten süzer; fan Aşama 9 |
| D37 | Satır tıklaması uygulamayı öne getirir; "Zorla kapat" Aşama 8 | Kill Process özelliği Aşama 8'de |
| D38 | Ayarlar sayfası ön plan tüketicisidir (canlı önizleme) | Vorssaint ayar sayfası "tam izleme yüzeyi" sayılır |
| D39 | `UBIKIT_SYSTEM_SOURCE=fake` + `Testing` `sys_*` işlemleri; sahte modda zamanlayıcı yok | Deterministik uçtan uca testler; gerçek kurulumda nesne yok |
| D40 | Katalogda `monitor_network` ve `monitor_power` partial | Uygulama başına ağ yok; adaptör sınıfı ve yetkisiz prizde sistem gücü yok |

### Bilinen farklar (Vorssaint'le birebir eşlenemeyenler)

- **Uygulama başına ağ** yok (D33).
- **Gerçek enerji etkisi** yok; liste CPU+GPU payıdır (Vorssaint'te de böyle).
- **GPU kullanımı** `nouveau`'da yok; Intel'de yalnızca kullanıcının kendi süreçlerinin GPU işi sayılır
  (fdinfo); NVIDIA özel sürücüde uygulama başına GPU yok.
- **Sistem gücü prizdeyken** yalnızca yetkiyle (RAPL `psys`; yoksa yalnızca işlemci paketi); **adaptör güç
  sınıfı** ("30 W maks.") yalnızca USB-C PD bildiriyorsa.
- **Pil sağlığı** macOS'un yumuşatılmış "Maksimum Kapasite"si değil, ham `energy-full/design`; makul olmayan
  değer gizlenir.
- **Bellek:** wired/purgeable/tagged yok; sıkıştırılmış yalnızca zram/zswap varsa; basınç PSI'dan türetilir.
- **SMART** ek alanları yalnızca yetki + smartmontools ile.
- **Çekirdek sınıfları** yalnızca Intel hibrit'te (Performans/Verimlilik); "Super" yok.
- **Hız testi yükleme** baytları gönderim kuyruğu düzeltmesiyle hesaplanır (Vorssaint `countOfBytesSent`).
- **Düşük pil gösterge rengi**, Dynamic Island karoları → Aşama 10; fan → Aşama 9.

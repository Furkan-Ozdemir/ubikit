# Vorssaint Uygulama yönetimi: Ubikit Aşama 8 için davranış şartnamesi

Kaynak: `/home/furkan/claude-projects-new/vorssaint-ref`. Yol önekleri: `V/` = `Sources/Vorssaint/`. Satır numaraları bu
dosyalara aittir. Alıntılanan dizeler `enUS` olanlardır; Türkçe karşılıkların çoğu Vorssaint'te zaten var (bölüm 9).
Biçim `vorssaint-daily-tools.md` ile aynıdır.

Kapsam: yol haritası Aşama 8 "Uygulama yönetimi" (`docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md:72`:
"Güncellemeler, temizleyici, mesajlaşma indirmeleri, kaldırıcı, paket yöneticisi, port yöneticisi, süreç sonlandırma").
Katalogdaki (`crates/ubikit-core/src/catalog.rs`) Aşama 8 girdileri **tam olarak altı** tanedir; hepsi `phase: 8`,
grup `TO` (Tools), taraf `DAEMON`, destek `FULL`:

| Ubikit id (catalog.rs satırı) | Vorssaint id | Katalog adı / açıklaması | Enerji | İzin | panel_tab |
|---|---|---|---|---|---|
| `cleaner` (:767) | `cleaner` | Cleaner — "Remove caches, logs and leftovers manually or on a schedule." | IDLE | POLKIT | Tools |
| `uninstaller` (:779) | `uninstaller` | Uninstaller — "Remove apps and review their leftover files before deleting." | IDLE | POLKIT | Tools |
| `package_manager` (:791) | `homebrew` | Package Manager — "Search, install and remove apt, Snap and Flatpak packages." | IDLE | POLKIT | Tools |
| `app_updates` (:803) | `appUpdates` | App Updates — "Check apt, Snap and Flatpak updates in one list." | POLLING | POLKIT | Tools |
| `kill_process` (:900) | `killProcess` | Kill Process — "Find and stop unresponsive or heavy processes." | IDLE | NO_PERM | – |
| `port_manager` (:912) | `portManager` | Port Manager — "Find processes listening on network ports and stop them." | IDLE | NO_PERM | Tools |

Yol haritasındaki **"mesajlaşma indirmeleri"** ayrı bir katalog girdisi değildir: Vorssaint'te `cleaner`'ın içindeki
"WhatsApp downloads" alt aracıdır (bölüm 2.6, 10.3).

## 0. Öne çıkan bulgular (önce bunu okuyun)

1. **Vorssaint'in tamamı "önce gözden geçir, sonra Çöp'e taşı" modelidir.** Temizleyici, kaldırıcı ve WhatsApp
   indirmeleri hiçbir şeyi yerinde silmez; her satır yolu ve boyutuyla gösterilir, emin olunmayanlar işaretsiz başlar,
   silme anında dosya kimliği (aygıt:inode) yeniden doğrulanır. Tek kalıcı işlem Çöp'ü boşaltmaktır
   (`V/Services/Cleaner/JunkCleaner.swift:14-28, 195-201`). Ubikit'te `gio trash` (Aşama 6 `desktop/trash.rs`) bunun
   birebir karşılığıdır.
2. **Ubikit'in yönetici yardımcısı tasarım gereği salt okunurdur** (Aşama 2 spec'i §9.1 madde 3; birim dosyası
   `ProtectHome=yes`, `ProtectProc=invisible`). Kök gerektiren her şey (apt önbelleği, sistem günlükleri, başka
   kullanıcının süreçleri) için yeni yazma yetkili bir yardımcı gerekirdi. **Gerekmiyor**: paket işlemleri PackageKit
   ve snapd'nin kendi polkit eylemleriyle, sistem servisleri systemd'nin `StopUnit`'iyle, başka kullanıcının süreci
   GNOME Sistem İzleyicisi'nin `gsm-kill`'iyle zaten yapılabiliyor. Ubikit'e yeni polkit eylemi eklemek gerekmez
   (bölüm 10.1).
3. **Tek listede güncellemeler gerçekten değer katıyor**: bu makinede `pkcon get-updates` (parolasız) "There are no
   updates available at this time." derken snapd'nin `GET /v2/find?select=refresh` çağrısı (parolasız) aynı anda
   **5 bekleyen snap** gösterdi. Ubuntu'nun Yazılım Güncelleyicisi apt'yi, Uygulama Merkezi snap'i ayrı ayrı gösteriyor.
4. **"Yanıt vermeyen süreç" algılaması Vorssaint'te yok.** `kill_process` yalnızca `ps` listesi + sonlandırma
   eylemleridir (`V/Services/KillProcess/*`, "not responding" araması boş). GNOME zaten "“%s” is not responding." /
   "Force Quit" / "Wait" iletişimini gösteriyor (`/org/gnome/shell/ui/closeDialog.js`, `ALIVE_TIMEOUT = 5000`). Eklenti
   `Meta.Window`'un `is-alive` özelliğini izleyerek bunu bir rozet olarak gösterebilir, ama katalog açıklamasındaki
   "unresponsive" Vorssaint'ten fazlasını vaat ediyor (bölüm 10.7, karar 11.3/3).
5. **WhatsApp indirmeleri Linux'ta güvenilir biçimde tanınamaz.** Vorssaint dosyayı macOS'un karantina etiketindeki
   `LSQuarantineAgentName == "WhatsApp"` ile tanır (`WhatsAppDownloadManager.swift:299-302`). Linux'ta resmî WhatsApp
   masaüstü istemcisi yok; bu makinede `~/Downloads`'taki 108 dosyanın **hiçbirinde** `user.xdg.*` köken etiketi yok.
   Geriye yalnızca dosya adı tahmini kalıyor; bu da temizleyicinin "asla tahmin etme" ilkesine aykırı (karar 11.3/1).
6. **Linux'ta "kalıntı" adları serbesttir.** macOS'ta `~/Library/*` girdileri ters DNS paket kimliği taşır ve
   Vorssaint yalnızca buna güvenir (`CleanerSupport.swift:73-89`). Bu makinede `~/.config`'te 59 girdi var, hemen hiçbiri
   ters DNS değil (`google-chrome`, `BraveSoftware`, `Windsurf`…). Sonuç: genel temizleyicide yalnızca **kesin işaretli**
   kalıntılar (silinmiş snap'in `~/snap/<ad>`'ı, silinmiş Flatpak'in `~/.var/app/<id>`'si, hedefi kaybolmuş başlatıcı /
   otomatik başlatma girdileri), ad tahminli eşleşmeler yalnızca seçili uygulamada (kaldırıcı) ve işaretsiz.
7. **En büyük Linux kazançları Vorssaint'te olmayan yerlerde**: bu makinede snapd'nin sakladığı **14 eski snap
   sürümü ≈ 3,0 GiB** (`GET /v2/snaps?select=all`, `status != active`), `/var/cache/apt/archives` 680 MB, sistem
   günlükleri 471 MB, geliştirici önbellekleri (`~/.npm/_cacache` 10 GB, `~/.gradle/caches` 5,1 GB,
   `~/.local/share/pnpm/store` 3,6 GB). Eski snap sürümleri snapd'nin polkit'iyle kaldırılabilir; apt önbelleği ve
   günlükler kök ister ve PackageKit'te karşılığı yoktur.
8. **Flatpak bu makinede kurulu değil** (Ubuntu 24.04 varsayılanı). Flatpak desteği koşullu olmalı ve yerelde
   sınanamaz; ancak `~/.local/share/flatpak` (12 KB) kalıntısı var — kalıntı taramasının tipik örneği.
9. **Vorssaint'te `kill_process` beta ve varsayılan kurulu değil, `port_manager` de varsayılan kurulu değil**
   (`V/Core/FeatureCatalog.swift:217, 485-488`). Port yöneticisinin "Sonlandır" düğmesi yalnızca Kill Process kuruluysa
   çalışır (`PortManagerService.swift:38-46`).
10. **Komut çubuğu entegrasyonları düşer**: Vorssaint kaldırıcıyı ve süreç listesini Komut Çubuğu'na koyar
    (`uninstallerCommandBarEnabled`, `killProcessCommandBarEnabled`, `V/Core/Defaults.swift:304-305`); Ubikit'te
    `command_bar` yapılmayacak (karar 2026-10-28, Aşama 0 spec'i :79).

---

## 1. Ortak altyapı (Vorssaint)

- **Kurulum ve izinler** (`V/Core/FeatureCatalog.swift`): `cleaner`, `uninstaller`, `homebrew`, `appUpdates`
  varsayılan kurulu; `killProcess` (beta, :217) ve `portManager` değil (:469-488). İzinler (:376-379): cleaner
  [Tam Disk Erişimi, Dosyalar ve Klasörler, Bildirimler], uninstaller [Tam Disk Erişimi, Finder otomasyonu], homebrew
  [Terminal otomasyonu, Uygulama Yönetimi], appUpdates [Bildirimler, Uygulama Yönetimi]; kill/port izin istemez.
  Onboarding'de hiçbiri izin istemez, izinler bağlamsaldır (:394-404).
- **Panelde barındırma**: menü panelinde "yardımcı" satırları (`panelUtilityCleaner`, `panelUtilityUninstaller`,
  `panelUtilityHomebrew`, `panelUtilityAppUpdates`, `panelUtilityPortManager`; hepsi varsayılan `true`,
  `Defaults.swift:1526, 1532-1535, 1820`). Hızlı panelde cleaner, homebrew, uninstaller **panelin içinde** açılır.
  Ubikit `quick_launcher` bunu zaten bekliyor: `cleaner`, `package_manager`, `uninstaller` `ItemKind::Hosted`
  (`crates/ubikit-core/src/quick_launcher.rs:13-30, 49-53`). `kill_process` yalnızca Ayarlar sayfasıdır.
- **Durum makinesi deseni**: `idle → scanning → results → cleaning/removing → done(freed, failed)`; tarama iptal
  edilebilir, eski taramanın sonucu belirteçle (`scanToken`) atılır (`JunkCleaner.swift:32-38, 79-168`).
- **Kimlik doğrulama**: dosyalar için `lstat` aygıt:inode (`UninstallerSupport.swift:163-167`), süreçler için
  pid + çekirdek başlangıç zamanı (`KillProcessService.swift:22-24, 412-431`). Onaylanmış eski bir satır asla başka bir
  nesneye uygulanmaz.
- **Zamanlayıcılar**: tek atımlık `Timer`, uyanma + saat dilimi/saat değişimi gözlemcileri, kaçırılan çalışma ~2-3 dk
  sonra, kullanıcı o sırada inceliyorsa 600 s ertele; özellik kapalıyken hiçbir şey yaşamaz
  (`CleanerScheduler.swift:7-118`, `AppUpdatesService.swift:84-133`, `WhatsAppDownloadScheduler.swift:7-145`).
- **Bildirim**: uygulamanın ortak `Notifier`'ı; macOS bildirimleri kapalıysa sessizce düşer, Ayarlar'da "Vorssaint
  notifications are turned off in the system." + "Open Notification Settings…" (`CleanerView.swift:611-625`).
- **Yönetici yükseltmesi**: temizleyici/kaldırıcıda Finder üzerinden (tek toplu yönetici istemi), süreçlerde
  `AdminShell` (tek istem, kabuk komutunda başlangıç zamanı yeniden doğrulanır, `KillProcessService.swift:234-270`).
  Gözetimsiz (zamanlanmış) geçişler **asla** yükseltmez (`JunkCleaner.swift:172-175, 229-233`).

## 2. `cleaner` (Temizleyici)

### 2.1 Kullanıcının gördüğü (`V/Services/Cleaner/*`, `V/UI/Cleaner/CleanerView.swift`)

- Giriş: "Clean up your Mac" / "Scans for leftovers from uninstalled apps, caches, logs and the Trash. You review
  everything first and removed items go to the Trash." + "Scan" düğmesi (`CleanerView.swift:253-261`). Ayarlar
  sayfasının üstünde Cleaner / WhatsApp downloads seçicisi (:31-34, yalnız WhatsApp etkinse).
- Tarama: "Scanning…" + o an taranan grubun adı (:115, :158-162). Kategoriler sırayla taranır; bulunanlar geldikçe
  listeye eklenir (`JunkCleaner.swift:134-160`).
- Sonuç: başlıkta toplam boyut ("%@ found"), iki bölüm (`CleanerView.swift:802-803`):
  - **"Safe cleanup"** (işaretli): Orphaned startup items, Caches, Logs, Developer junk.
  - **"Optional, review first"** (işaretsiz): Leftovers from uninstalled apps, Other caches, iPhone backups,
    Forgotten screenshots, Trash.
  Her grupta onay kutusu (grubun hepsi), toplam boyut, açılabilir satırlar (ad, ayrıntı satırı, boyut, "Reveal in
  Finder"). Alt çubuk: "%d of %d selected", "Cancel", "Clean %@" (seçili boyut; seçim yoksa devre dışı)
  (:900-917).
- Bitti: "Done!", "%@ removed", "Items went to the Trash and can be recovered from there.", başarısız varsa "Some
  items couldn’t be moved to the Trash.", "Scan again" (:925-942). Hiçbir şey yoksa "Nothing to clean. Your Mac is
  tidy." (:770-776).
- Panel sürümü (`PanelCleanerView`, :986+) aynı görünüm, küçük düzen.

### 2.2 Kategoriler ve ön işaretleme (`CleanerSupport.swift:17-18`, `CleanerPolicy.swift`, `CleanerView.swift:167-205`)

| Kategori | Nereden | Ön işaret | Not |
|---|---|---|---|
| leftovers | `~/Library` ve `/Library` altında 27 kök (Application Support, Caches, Preferences, Containers, …) **doğrudan çocukları** (`JunkCleaner.swift:387-415`) | hayır (`precheckLeftovers=false`) | Adı paket kimliği biçiminde, sahibi kurulu/çalışan/Apple/ortak altyapı değil (bölüm 2.3) |
| loginItems | `~/Library/LaunchAgents`, `/Library/LaunchAgents`, `/Library/LaunchDaemons` (:499-530) | **evet** | İki sinyal: tüm çalıştırılabilirler yok **ve** etiketin canlı sahibi yok; `/Volumes/` altındaki eksik ikili "var" sayılır |
| caches | `~/Library/Caches` girdileri (:532-548) | bundle-ID biçiminde ve Apple değilse evet; düz adlarda yalnız `homebrew, pip, node-gyp, yarn, npm, google, electron, cypress, typescript, puppeteer` (`CleanerPolicy.swift:94-112`) | Gizli önekler hiç görünmez (`com.vorssaint`, CloudKit, coreaudio, systempreferences, Finder, Dock, FontRegistry, AuthKit, eklenti lisansları, `com.spotify.client`; :62-73); `ms-playwright` görünür ama işaretsiz (:78-80) |
| logs | `~/Library/Logs` girdileri + `DiagnosticReports` (:550-574) | evet | |
| developer | Xcode DerivedData, DocumentationCache, CoreSimulator/Caches, iOS/watchOS/tvOS DeviceSupport (`CleanerPolicy.swift:31-38`) | evet | |
| trash | `~/.Trash` (yalnız görünen girdiler; .DS_Store sayılmaz, :711-727) | hayır | **Kalıcı**: "Emptying the Trash is permanent." |
| deviceBackups | MobileSync/Backup (:596-619) | hayır | Ayrıntı: cihaz adı + tarih |
| screenshots | macOS'un ekran görüntüsü klasörü + Vorssaint'in kendi klasörü (yalnız üst düzey) (:621-691) | hayır | `kMDItemIsScreenCapture` xattr'ı **ve** varsayılan adı korunmuş **ve** son açılma/değişme N gün önce; N ∈ {7,14,30,60,90}, varsayılan 30, 0 = kapalı (`CleanerPolicy.swift:51-56`) |

- Bir yol bir kez görünür: kalıntı taramasının aldığı yol önbellek/günlükte tekrar çıkmaz (`JunkCleaner.swift:131-142`).
- Her kategori boyuta göre azalan sıralı (:731-733); boyut "ayrılmış boyut" (`totalFileAllocatedSize`), sembolik
  bağlar sayılmaz (:735-758).

### 2.3 Güvenlik kuralları

- **Kalıntı sahipliği** (`CleanerSupport.swift:43-71, 102-143, 206-236`): girdi adından paket kimliği çıkarılır
  (uzantı, `group.`, takım öneki, ByHost UUID atılır); kimlik Apple/Vorssaint/ortak altyapı (`org.sparkle-project`,
  `io.sentry`, `com.google.keystone`, …) ise korunur; kurulu kimliklerden biriyle nokta sınırında aile eşleşmesi
  (iki yönlü önek) ya da aynı satıcı ad alanı (ilk iki bileşen; github/gitlab vb. hariç) varsa "canlı sahip" sayılır;
  son olarak Launch Services'e sorulur (`JunkCleaner.swift:372-380`). "Kurulu" kümesi: `/Applications`,
  `/System/Applications`, `~/Applications` 3 düzey + çalışan uygulamalar + gömülü LoginItems (:332-370).
- **Silmeden hemen önce** (`mayRemove`, :257-284): kritik kökler kümesi (`/`, `/usr`, `~`, `~/Documents`, …)
  asla; `.localized` asla; kimlik değişmişse, sembolik bağsa ya da gerçek yol farklıysa asla; kalıntı yeniden doğrulanır;
  ekran görüntüsü yeniden doğrulanır; derinlik ≥ 4.
- **Sıra**: Çöp önce boşaltılır (yoksa bu temizliğin Çöp'e attıkları da gider, :195-201); başlangıç öğesi önce
  `launchctl bootout` ile durdurulur (:208-216, 307-324); izin verilmeyenler tek toplu Finder istemiyle (:225-244).

### 2.4 Otomatik temizlik (`CleanerScheduler.swift`, `CleanerSchedule.swift`)

- Sıklık "Off / Daily / Weekly" (varsayılan Off), saat 09:00, haftalıkta gün 2 = Pazartesi, "Notify when done"
  açık (`Defaults.swift:1346-1354`). Seçici 12/24 saat yerel ayara uyar (`CleanerSchedule.swift:43-54`).
- Yalnızca **güvenli kısmı** temizler: manuel taramanın ön işaretlediği seçim aynen alınır, `escalate: false`
  (`CleanerScheduler.swift:120-159`); ekran görüntüsü araması gözetimsiz geçişte yapılmaz (`JunkCleaner.swift:115-126`).
- Kaçırılan çalışma (bilgisayar kapalı/uykudayken): 120 s sonra; ilk etkinleştirmede telafi yok
  (`CleanerSchedule.swift:56-73`, `CleanerScheduler.swift:80-105`). Kullanıcı o sırada manuel oturumdaysa 600 s
  ertele (:122-129). Zamanlayıcı toleransı 5 s (:112-114).
- Sonuç bildirimi: "%@ freed and sent to the Trash." (+ başarısızsa "Some items couldn’t be moved to the Trash.");
  hiçbir şey bulunmasa da gönderilir (yaşam belirtisi) (:172-191). Ayarlar'da "Next cleanup %@.", "The last automatic
  cleanup freed %@." (`Localization.swift:3387-3390`).

### 2.5 Ayar anahtarları

`cleanerScheduleFrequency|Hour|Minute|Weekday|Notify`, `cleanerLastAutoRun|Freed|Failed`, `cleanerScreenshotAgeDays`
(`Defaults.swift:250-258`).

### 2.6 "WhatsApp downloads" alt aracı (= yol haritasındaki "mesajlaşma indirmeleri")

- **Yeri**: `cleaner`'ın içinde, ayrı katalog girdisi yok. Varsayılan **kapalı**; eskiden herkeste açıktı, geçiş
  yalnızca otomatik temizliği/düzenleyiciyi kullananlarda açık bırakır (`Defaults.swift:2154-2167`). Açıksa hub
  açıklamasına "Keeps WhatsApp files in Downloads under control" eklenir (`FeatureHubSettings.swift:1144-1150`).
- **Tanıma** (`WhatsAppDownloadManager.swift:278-330`): yalnız `~/Downloads` üst düzeyi; düzenli dosya (paket/bağ/
  takma ad/gizli değil); yarım uzantılar (`download, part, partial, crdownload, tmp`) hariç; karantina özelliğinde
  `LSQuarantineAgentName == "WhatsApp"`; indirme zamanı `LSQuarantineTimeStamp`. Dosya içeriği okunmaz.
- **Kategoriler**: image, video, audio, document, archive, other; varsayılan image+video+audio
  (`WhatsAppDownloadSupport.swift:9-13, 34-47`). Saklama 1/2/7/14/30 gün, varsayılan 7 (:31, :53-55). "Yeterince
  eski" = indirme **ve** son değişiklik ikisi de sınırın ötesinde (:167-178) — yerinde düzenlenen belge korunur.
- **Otomatik**: günde bir, 09:00, kaçırılan çalışma telafisi (:210-226); `includeExisting=false` iken yalnız
  otomasyon açıldıktan sonra inenler (:191-208); kullanıcı inceleme ekranını açtıysa 600 s ertele
  (`WhatsAppDownloadScheduler.swift:100-145`). Hariç tutulanlar aygıt:inode listesi (`whatsAppDownloadsExclusions`).
- **Deneysel düzenleyici**: Downloads üst düzeyini izler, dosya 1/5/15/60 dk (varsayılan 5) kararlı kalınca seçilen
  klasöre taşır; düzen flat/category/month; SHA-256 ile birebir kopya tespiti, kopyada trashNew/keepBoth/
  replaceExisting; son çalışmayı 7 gün geri alma (`WhatsAppDownloadSupport.swift:15-34, 97-148`,
  `WhatsAppDownloadOrganizer.swift:9-30`).
- Anahtarlar `Defaults.swift:259-287`, varsayılanlar :1355-1381. Dizeler `V/Core/WhatsAppDownloadStrings.swift:71-74`
  (TR :282-284: "WhatsApp indirmeleri", "İndirilenler’deki WhatsApp dosyalarını kontrol altında tutar").

## 3. `uninstaller` (Kaldırıcı)

### 3.1 Kullanıcının gördüğü (`V/Services/Uninstall/*`, `V/UI/Uninstall/UninstallerView.swift`, `V/UI/MenuPanel/PanelUninstallerView.swift`)

- Boş durum: "Drag an app here" / "or choose one to scan", "Choose app…" (arama kutulu seçici: "Search apps", "No apps
  found"), "Nothing is removed without your confirmation." (`Localization.swift:2712-2719`).
- Tarama: "Scanning files…"; sonuç kategorileri Application, Support, Caches, Preferences, Containers, Logs, Saved
  state, Other (`AppUninstaller.swift:35-38`, :2737-2744). Satırda ad, boyut, "Reveal in Finder"; ilişkili
  (tahmini) satırlarda "Optional, review first" simgesi (`PanelUninstallerView.swift:267-285`).
- Alt çubuk "%d of %d selected", "Cancel", "Move to Trash" (Homebrew paketiyse "Uninstall"). Bitti: "Done!",
  "%@ removed", "Uninstall another"; başarısızlar listelenir ("and %d more").
- Seçim kuralları: sistem uygulamaları, Vorssaint'in kendisi, sembolik bağlar, doğrulanmamış paket kimliği reddedilir;
  seçicide yalnız kabul edilecek uygulamalar listelenir (`UninstallerSupport.swift:128-160`).

### 3.2 Eşleşme ve kaldırma

- Güven düzeyi (`UninstallerSupport.swift:40-46, 290-356`): **exact** (imzalı grup kimliği, sahip olunan paket
  kimliği, ByHost tercih, takım öneki) → işaretli; **related** (kimlik + `.` öneki, ≥3 karakterlik ad belirteci,
  ≥5 karakterlik ad öneki, takım kimliği) → işaretsiz. Ters DNS biçimli bir ad asla görünen ad parçasıyla
  sahiplenilmez (:336-346).
- Arama kökleri: Library klasörleri (kullanıcı + sistem), **`~/.config`, `~/.cache`, `~/.local/share`** (yalnız
  kimlik eşleşmesi, ad eşleşmesi kapalı), Darwin önbellek/geçici dizinleri, `/private/var/db/receipts`, Spotlight
  (`UninstallerSupport.swift:451-500`, `AppUninstaller.swift:530-536`). Son savunma: kök dışı hiçbir yol listeye giremez
  (:545-555).
- Kaldırma (`AppUninstaller.swift:233-388`): önce uygulama ve gömülü yardımcıları `terminate()`; 0,3 s sonra her
  satır için sahiplik yeniden doğrulanır (paylaşılan grup verisi yalnızca hâlâ özelse), kimlik ve yol yeniden
  doğrulanır, Çöp'e taşınır; yetki yetmeyenler tek Finder istemiyle; "zaten yok" yalnızca `ENOENT` ile başarı sayılır.
- **Paket yöneticisine devir** (`:390-455`): uygulama bir Homebrew cask'ıysa uyarı "Uninstall with Homebrew?" /
  "Homebrew will uninstall %@. Configuration files may remain on the system."; önce `brew uninstall`, sonra kalan
  seçili satırlar Çöp'e. Onay ekranı açıkken seçim değiştiyse "This confirmation is no longer valid. Review the current
  items and confirm again." (`Localization.swift:2730`).

## 4. `package_manager` (Vorssaint: `homebrew`)

`V/Services/Homebrew/*`, `V/UI/MenuPanel/PanelHomebrewView.swift`, `V/UI/Settings/HomebrewSettings.swift`.

- Kurulu liste (`brew info --json=v2 --installed`), güncellemeler (`brew outdated --json=v2`), tür seçimli arama
  ("All / Formulae / Casks", `brew search --formula|--cask`), paket ayrıntısı (sürüm, en son, tür, web sitesi,
  popülerlik), eylemler Install / Uninstall / Update / Update all / Update Homebrew, iptal, akan günlük
  (`HomebrewSupport.swift:305-396`, `HomebrewManager.swift:130-460`).
- Her eylem onaylıdır: "Install with Homebrew?" / "Homebrew will download and install %@. Dependencies may also be
  installed." vb. (`Localization.swift:2819-2828`). İlerleme evreleri preparing, downloading, installing,
  uninstalling, upgrading, finalizing, refreshing (`HomebrewSupport.swift:248-262`); "Installing files…", "Removing
  files…", "Refreshing list…" (:2846-2850).
- **Bağımlılık gruplama** (varsayılan açık, `homebrewGroupDependencies`): kökler altında bağımlılıkları; hiçbir kökün
  gerekmediği bağımlılıklar "No longer needed" — "Installed as dependencies, but no installed package needs them any
  more." (`HomebrewSupport.swift:128-185`, :2794-2795). Linux karşılığı `apt autoremove` adaylarıdır.
- Popülerlik `formulae.brew.sh/api/analytics/<tür>/<gün>d.json`'dan (ağ, 6/8 s zaman aşımı;
  `HomebrewSupport.swift:479-481`, `HomebrewManager.swift:49-54`).
- Çıktıda `sudo:` / parola isteği görülürse "Terminal'de aç" geri düşüşü (`HomebrewSupport.swift:399-404`); güvenilmeyen
  tap için tek tık "Trust and continue". Bitmiş işlem durumu 8 s (başarı) / 6 s (iptal) / 20 s (hata) sonra temizlenir
  (`HomebrewManager.swift:605-640`).
- Homebrew yoksa "Homebrew not found" + resmî kurucuyu Terminal'de açma (:2769-2772).

## 5. `app_updates` (Uygulama güncellemeleri)

`V/Services/AppUpdates/*`, `V/UI/AppUpdates/AppUpdatesListView.swift`, `V/Core/AppUpdateStrings.swift:82-129`.

- **Kaynaklar** (`AppUpdatesSupport.swift:17-28`): packageManager (Homebrew cask; burada güncellenir), appStore
  (`itunes.apple.com/lookup`; yalnız mağazayı açar), onlineCatalog (Sparkle `SUFeedURL`, GitHub
  `latest-mac.yml`, `formulae.brew.sh/api/cask.json`; yalnız uygulamayı açar — "Opens the app so its own updater can
  finish") (`AppUpdateFeedSupport.swift:56-76`, `AppUpdatesSupport.swift:329-341, 440`). Her kaynak Ayarlar'da
  ayrı açılır (hepsi varsayılan açık, `Defaults.swift:1539-1541`).
- **Liste**: yeni bulgular işaretli gelir ("Update %d"), "Select all" / "Clear", satır bağlam menüsü "Skip version %@"
  ve "Don’t check this app" (`AppUpdatesListView.swift:307-313, 356-358`). Kurallar paket kimliğine bağlı JSON:
  sürüm atlama yeni sürüme izin verir; uygulama dışlama kural silinene kadar sürer (`AppUpdatesSupport.swift:85-123`).
  Çevrimiçi kaynak başarısızsa "Check incomplete" / "The online check could not be completed. Other results are still
  shown."
- **Arka plan**: "Check in the background" Off / Every day / Every week (varsayılan Off); kaçırılan kontrol 180 s
  sonra; zamanlayıcı toleransı 60 s; bir yüzey açılınca son kontrol 10 dk'dan eskiyse yeniden tarar
  (`AppUpdatesSupport.swift:685-734`, `AppUpdatesService.swift:84-133, 701-736`).
- **Bildirim**: yalnız arka plan geçişi ve yalnız daha önce duyurulmamış bulgular; duyurulanlar yeniden başlatmalara
  dayanır (`appUpdatesNotifiedIDs`); "One app has a newer version." / "%@ apps have a newer version."
  (`AppUpdatesService.swift:238-312`). Varsayılan açık ama sıklık kapalı olduğu için fiilen sessiz.

## 6. `kill_process` (Süreç sonlandır) — beta, varsayılan kurulu değil

`V/Services/KillProcess/*`, `V/UI/KillProcess/KillProcessView.swift`, `V/Core/KillProcessStrings.swift:66-95`.

- Liste: `ps -eo pid,ppid,pcpu,rss,comm`; sütunlar Process / CPU / Memory / PID, başlığa tıklayınca sıralama
  (CPU/bellek/PID büyükten küçüğe, ad A-Z; varsayılan CPU azalan, `Defaults.swift:1529-1531`); "Filter by name" (ad ya
  da tam PID); "Processes: %d". **"Group related processes"** varsayılan açık: yardımcı süreçler sorumlu uygulamanın
  altında toplanır, CPU/bellek toplanır (`KillProcessService.swift:486-510`).
- Yenileme: önbellek 3 s; görünüm yalnız sayfa açık **ve** pencere odaktayken 3 s'de bir (`KillProcessView.swift:285-305`).
  Başarısız `ps` iyi listeyi silmez (:160-172).
- Eylemler (satır menüsü, :208-227): Kill (SIGTERM / normal uygulamada `terminate()`), Force Kill (SIGKILL),
  Kill All "%@" (aynı adlı hepsi), Kill Process Tree (önce en derin torunlar, en çok 4096; `KillProcessSupport.swift:28-51`),
  Restart (yalnız paketli uygulama: kapat, gerçek sonlanma bildirimini bekle, yeniden aç; 10 s zaman aşımı,
  `KillProcessService.swift:332-389`), Copy PID / Copy Path. Yıkıcı her eylem onaylı: "Kill %@?", "Force Kill %@?",
  "Kill all “%@” processes?", "Kill %@ and all its child processes?".
- Güvenlik: pid ≤ 1, kendi pid'i, `kernel_task`, `launchd`, `WindowServer`, `loginwindow`, Vorssaint korumalı
  (`KillProcessSupport.swift:61-76`); başlangıç zamanı okunamayan süreç korumalı (`KillProcessService.swift:465-466`). `EPERM` → tek yönetici
  istemi: "Vorssaint needs administrator access to end “%@”." (:234-270). Hata: "Couldn’t Kill Process" / "The process
  may have already exited or require additional privileges."
- Öldürülen satırlar hemen listeden düşer, 0,5 s sonra gerçek anlık görüntüyle uzlaşılır (:292-305).

## 7. `port_manager` (Port yöneticisi) — varsayılan kurulu değil

`V/Services/PortManager/*`, `V/UI/PortManager/PortManagerView.swift`, `V/UI/MenuPanel/PanelPortManagerView.swift`,
`V/Core/PortManagerStrings.swift:63`.

- Kaynak: `lsof -nP +c0 -iTCP -sTCP:LISTEN -F pcnPT` — **yalnız TCP LISTEN**, kullanıcı düzeyi (macOS'ta yalnız kendi
  süreçleri: başlık "Your listening ports") (`PortManagerService.swift:62-84`). Port'a, sonra ada göre sıralı
  (`PortManagerSupport.swift:79`). Filtre "Filter by port, process, or PID"; "%d open".
- Tüm arayüzlerde dinleyen (`*`, `0.0.0.0`, `::`) satırda "All interfaces" rozeti: "Listening on every network
  interface, so other devices on the network may be able to connect." (`PortManagerSupport.swift:36-47`).
- Satır menüsü: Copy port, Copy PID, Copy address:port, TCP ise "Open in browser" (`*`→localhost, `0.0.0.0`→127.0.0.1,
  `::`→[::1]) (`PortManagerSupport.swift:17-34`, `PortManagerView.swift:154-160`); Kill / Force Kill (onay "Terminate
  %@?" / "This closes port %d by terminating PID %d."). Sonlandırma yalnız Kill Process kuruluysa ve pid'in başlangıç
  zamanı tüm liste boyunca aynıysa (`PortManagerService.swift:38-79`).
- Yenileme yalnız görünüm açılınca ve "Refresh" ile; zamanlayıcı yok.

## 8. Katalog meta verisi (Vorssaint)

| Vorssaint id | SF simgesi | Varsayılan kurulu | Beta | İzinler | Hub açıklaması (enUS) |
|---|---|---|---|---|---|
| cleaner | sparkles | evet | – | FDA, Dosyalar, Bildirim | "Clear caches and junk files" |
| uninstaller | trash | evet | – | FDA, Finder | "Remove apps and their leftovers" |
| homebrew | shippingbox | evet | – | Terminal, Uygulama Yönetimi | "Keep Homebrew packages up to date" |
| appUpdates | arrow.down.app | evet | – | Bildirim, Uygulama Yönetimi | "Find and install updates for the apps you have" |
| killProcess | xmark.octagon | hayır | **evet** | – | "Search running processes and force quit, restart, or kill process trees" |
| portManager | network | hayır | – | – | "View active listening ports and, with Kill Process installed, terminate the processes using them" |

Kaynak: `FeatureCatalog.swift:178-203, 217, 376-379, 469-488`; `FeatureHubStrings.swift:357-359`;
`AppUpdateStrings.swift:83`; `KillProcessStrings.swift:68`; `PortManagerStrings.swift:63`.

## 9. Yeniden kullanılabilir dizeler (enUS → Vorssaint'in mevcut Türkçesi)

| enUS | Vorssaint TR | Kaynak |
|---|---|---|
| Cleaner | Temizlik | `Strings+Turkish.swift:950` |
| Safe cleanup / Optional, review first | Güvenli temizlik / İsteğe bağlı, önce gözden geçir | :977-978 |
| Leftovers from uninstalled apps | Kaldırılmış uygulama kalıntıları | :956 |
| Caches / Logs / Trash | Önbellekler / Günlükler / Çöp Sepeti | :958-961 |
| Automatic cleanup | Otomatik temizlik | :987 |
| Cleans only the safe part on its own … | Seçilen saatte yalnızca güvenli kısmı kendiliğinden temizler ve her şeyi Çöp Sepetine gönderir. | :991 |
| Uninstaller | Kaldırıcı | :312 |
| Drag an app here | Buraya bir uygulama sürükle | :318 |
| Nothing is removed without your confirmation. | Onayın olmadan hiçbir şey kaldırılmaz. | :324 |
| Move to Trash | Çöp Sepeti’ne Taşı | :333 |
| App updates | Uygulama güncellemeleri | `AppUpdateStrings.swift:184` |
| Kill Process | İşlemi Sonlandır | `KillProcessStrings.swift:132` |
| Port Manager / All interfaces | Port Yöneticisi / Tüm arayüzler | `PortManagerStrings.swift:65` |
| WhatsApp downloads | WhatsApp indirmeleri | `WhatsAppDownloadStrings.swift:282` |

Ubuntu/GNOME terimleri: Ubuntu "Çöp", "Uygulama Merkezi", "Yazılım Güncelleyici" der; Vorssaint'in "Çöp Sepeti"si
macOS terimidir — Ubikit "Çöp" kullanmalı (Aşama 6 `quick_toggles` ile aynı). "İşlemi Sonlandır" yerine GNOME Sistem
İzleyicisi "Süreç" der; Ubikit katalog adı "Kill Process" için TR "Süreç sonlandır" tutarlı olur.

---

## 10. Linux / Ubuntu 24.04 fizibilitesi

Bütün denetimler bu makinede **salt okunur** yapıldı (sudo/pkexec yok, polkit iletişimi tetiklenmedi, değiştiren
PackageKit/snapd çağrısı yok).

### 10.1 Ortak API'ler ve yetki haritası

**PackageKit** (1.2.8, arka uç `apt` — `pkcon backend-details`; arayüzler
`/usr/share/dbus-1/interfaces/org.freedesktop.PackageKit{,.Transaction}.xml`):

- Akış Aşama 5'teki gibi: `CreateTransaction` → `SetHints(["interactive=true","locale=…"])` → yöntem →
  `Package`/`Details`/`ErrorCode`/`Finished` sinyalleri (`crates/ubikitd/src/desktop/packagekit.rs:1-80`).
- Okuma yöntemleri (polkit yok): `GetUpdates(filter)`, `GetUpdateDetail(ids)`, `SearchNames/SearchDetails(filter,
  terms)`, `Resolve`, `GetPackages(filter)`, `GetDetails`, `GetFiles`, `DependsOn`, `RequiredBy`,
  `GetTimeSinceAction(role)`. `pkcon --noninteractive get-updates` parolasız çalıştı.
- Yazma yöntemleri ve polkit (`org.freedesktop.packagekit.policy`, `allow_active`):

  | Yöntem | Eylem | Etkin oturumda |
  |---|---|---|
  | `InstallPackages` | package-install | `auth_admin_keep` |
  | (imzasız) | package-install-untrusted | `auth_admin` |
  | `RemovePackages` | package-remove | **`auth_admin`** (her seferinde parola) |
  | `UpdatePackages` | system-update | `auth_admin_keep` |
  | `RefreshCache` | system-sources-refresh | **`yes`** (parolasız) |
  | `UpgradeSystem` | upgrade-system | `auth_admin`; Ubuntu kuralı `sudo` grubuna YES |
  | offline update tetikleme | trigger-offline-update | `yes`; Ubuntu kuralı `sudo` grubuna YES |

  Ubuntu kuralı: `/usr/share/polkit-1/rules.d/org.freedesktop.packagekit.rules`.
- İşlem bayrakları (bit alanı `1 << n`; sıra `libpackagekit-glib2.so.18` dizelerinden: none, only-trusted, simulate,
  only-download, allow-reinstall, just-reinstall, allow-downgrade): **ONLY_TRUSTED = 0x2, SIMULATE = 0x4,
  ONLY_DOWNLOAD = 0x8**. Aşama 5 `InstallFiles`'ta bayrak 0 kullanır (yerel .deb imzasız). Depodan kurma/güncelleme
  `ONLY_TRUSTED` ile yapılmalı. `SIMULATE` ile önce "bununla birlikte kurulacak/kaldırılacaklar" gösterilebilir;
  PackageKit simülasyonda yetki istemez (**doğrulanmalı**, kaynak okunmadı).
- Süzgeçler (`installed`, `~installed`, `gui`, `application`, `newest`, `arch`, `basename`, `~devel`, …) D-Bus'ta
  `u64` bit alanıdır; sayısal değerler upstream `pk-enum.h`'den alınmalı ve sahte PackageKit testleriyle sabitlenmeli
  (yerelde başlık yok).
- `RemovePackages(flags, ids, allow_deps, autoremove)`: `allow_deps=false` bağımlı paket varsa hata verir;
  `autoremove=true` birlikte gelen artık bağımlılıkları da kaldırır. apt arka ucunun "purge" yapıp yapmadığı
  **doğrulanmadı** (yapmıyorsa kalıntı `rc` durumunda kalır; bu makinede 105 `rc` paket var).

**snapd** (2.78; `/run/snapd.socket` `srw-rw-rw-`, herkes bağlanabilir):

- Okuma (parolasız, yerelde denendi): `GET /v2/snaps` (17 kurulu; `apps[].desktop-file`), `GET /v2/snaps?select=all`
  (31 revizyon, 14'ü devre dışı ≈ 3,0 GiB), `GET /v2/snaps/<ad>` (`installed-size`, `tracking-channel`, `hold`,
  `refresh-inhibit`), `GET /v2/find?q=gimp` (mağaza araması, ağ), `GET /v2/find?select=refresh` (bekleyen
  yenilemeler: 5).
- Yazma: `POST /v2/snaps/<ad>` `{"action":"install"|"remove"|"refresh", "channel", "classic", "revision", "purge"}`
  ya da toplu `POST /v2/snaps {"action":"refresh","snaps":[…]}`; uzun işlem `change` kimliği döner, `GET
  /v2/changes/<id>` ile izlenir. Polkit `io.snapcraft.snapd.manage` (`auth_admin_keep`); etkileşimli istem için
  istekte `X-Allow-Interaction: true` başlığı gerekir (snapd REST belgesi; yerelde denenmedi). `snap get system`
  bile normal kullanıcıya "access denied".
- Kaldırmada snapd kullanıcı verisini (`~/snap/<ad>`) kendisi siler ve otomatik anlık görüntü alır (`purge:true`
  almaz) — **doğrulanmalı**; bu makinede `~/snap/*`'ın hepsi kurulu snap'lere ait.
- snapd kendi kendini günde 4 kez yeniler (`snap refresh --time`: `00:00~24:00/4`); çalışan uygulamanın yenilemesi
  ertelenir ve `snapd-desktop-integration` bildirir.

**Flatpak** (bu makinede **yok**; yalnız belge bilgisi): kullanıcı kurulumu `~/.local/share/flatpak` (yetki yok),
sistem kurulumu `/var/lib/flatpak` (`org.freedesktop.Flatpak.*` polkit eylemleri, flatpak-system-helper üzerinden).
`flatpak list --app --columns=application,version,origin,installation`, `flatpak remote-ls --updates`,
`flatpak search`, `flatpak install/uninstall/update --noninteractive`. Uygulama verisi `~/.var/app/<id>`
(`uninstall --delete-data` siler). Dışa aktarılan masaüstü dosyaları `…/flatpak/exports/share/applications/<id>.desktop`
(`X-Flatpak=<id>`). Ubikit'te CLI ile, ikili yoksa gizli; yerelde sınanamaz, sahte CLI ile test edilmeli.

**systemd**: oturum veri yolundaki kullanıcı yöneticisi `KillUnit(ad, "all", sinyal)` / `StopUnit` polkit istemez —
bir uygulamanın tüm `app-*.scope`'unu öldürmenin temiz yolu. Sistem servisleri (`/proc/<pid>/cgroup` →
`system.slice/…service`, ör. bu makinede `postgresql@16-main.service`) sistem veri yolunda `StopUnit` ile durdurulur:
`org.freedesktop.systemd1.manage-units` `auth_admin_keep`.

**GNOME Sistem İzleyicisi**: başka kullanıcının sürecini `pkexec /usr/libexec/gnome-system-monitor/gsm-kill` ile
öldürür (`org.gnome.gnome-system-monitor.kill`, `auth_admin_keep`). Ubikit bunu kullanmamalı (başka uygulamanın
yardımcısı); gerekirse "Sistem İzleyicisi'nde aç" devri.

**Masaüstü uygulaması → paket eşlemesi** (yerelde denendi):

| Kaynak | Nasıl | Örnek |
|---|---|---|
| snap | `/var/lib/snapd/desktop/applications/<snap>_<app>.desktop`, `X-SnapInstanceName=` | `firefox_firefox.desktop` → `firefox` |
| deb | `dpkg -S <masaüstü dosyası>`; olmazsa `dpkg -S <Exec ikilisi>` | `org.gnome.TextEditor.desktop` → `gnome-text-editor` |
| flatpak | exports yolu + `X-Flatpak=` | (yerelde yok) |
| Ubikit AppImage | `~/.local/share/applications/ubikit-appimage-*.desktop` + `~/Applications/*.AppImage` + `~/.local/share/icons/ubikit-appimage/` (`appimage_install.rs:441-512`) | – |
| sahipsiz | `/usr/share/applications`'ta 2 dosya hiçbir pakete ait değil, ikilileri de değil (kendi kurucusuyla kurulmuş); `~/.local/share/applications`'ta 5 kullanıcı başlatıcısı (biri `~/Downloads` altındaki bir IDE'ye işaret ediyor) | "kaynağı bilinmiyor" |

Ubikit'in Aşama 2 süreç gruplaması uygulama kimliğini cgroup'tan zaten çıkarıyor: `app-[gnome-]<AppId>-<rastgele>.scope`,
`snap.<snap>.<app>.scope` (`crates/ubikit-core/src/monitor/procs.rs:141-195`).

### 10.2 `cleaner` → **partial** (kök gerektirenler PackageKit/snapd'ye ya da bilgi satırına düşer), taraf **daemon** (+ panel görünümü)

Vorssaint kategorilerinin Linux karşılıkları (boyutlar bu geliştirme makinesinde ölçüldü):

| Vorssaint | Linux karşılığı | Ön işaret önerisi | Yetki |
|---|---|---|---|
| caches (güvenli) | `~/.cache/<girdi>`: bilinen yeniden üretilebilirler — `thumbnails`, `mesa_shader_cache`, `fontconfig`, `gstreamer-1.0`, `pip`, `node-gyp`, `yarn`, `go-build`, `typescript`, `electron`, tarayıcı önbellekleri (`google-chrome`, `BraveSoftware`, `mozilla` vb. — yalnızca `Cache`/`Code Cache` gibi alt dizinler değil tüm girdi önbellektir) | evet | yok |
| caches (diğer) | `~/.cache`'in geri kalanı; **asla gösterilmeyecekler**: `ubikit*`, `tracker3` (yeniden indeksleme), `evolution` (çevrimdışı posta), `spotify`/çevrimdışı medya, `gnome-software`; görünür ama işaretsiz: `ms-playwright`, `JetBrains` (indeksler) | hayır | yok |
| developer | `~/.npm/_cacache` (10 GB), `~/.gradle/caches` (5,1 GB), `~/.local/share/pnpm/store` (3,6 GB), `~/.bun/install/cache`, `~/.cargo/registry/cache`, `~/.cache/go-build`, `~/go/pkg/mod/cache`, `~/.m2/repository` | evet; **pnpm deposu hayır** (bağımlılıklar sert bağlantılı: silmek yer açmaz, `st_nlink > 1` dosyalar boyuta sayılmamalı) | yok |
| logs | kullanıcıya ait günlük az: `~/.xsession-errors` (yalnız X), `~/.local/state/*/…log`; `/var/crash/*.crash` (kullanıcıya ait olanlar silinebilir; dizin sticky) | evet | yok |
| logs (sistem) | systemd günlüğü (`journalctl --disk-usage` 471 MB, kullanıcınınki 158 MB) | – | **kök**: journald kendi sınırını uygular; yalnızca bilgi satırı |
| loginItems | `~/.config/autostart/*.desktop` ve `~/.config/systemd/user/*.service` — `Exec`/`TryExec`/`ExecStart` ikilisi yok **ve** aynı kimlikte kurulu masaüstü uygulaması yok (iki sinyal) | evet | yok |
| leftovers | kesin sinyaller: `~/snap/<ad>` (snap kurulu değil), `~/.var/app/<id>` (Flatpak kurulu değil), Ubikit AppImage girdisi/simgesi (AppImage dosyası yok), `~/.local/share/applications/*.desktop` (`Exec` hedefi yok), `~/.local/share/flatpak` (Flatpak hiç kurulu değil) | hayır (Vorssaint gibi) | yok |
| trash | Aşama 6 `quick_toggles`'ın `GioTrash::empty` (`desktop/trash.rs`) | hayır, kalıcı | yok |
| screenshots | GNOME 46 `~/Pictures/Screenshots` (Ubikit Aşama 7 ekran görüntüsü klasörü de); "ekran görüntüsü" kanıtı xattr yok → klasör + GNOME'un varsayılan adı ("Screenshot From …", yerelleştirilmiş biçim **doğrulanmalı**) + yeniden adlandırılmamış + `atime`/`mtime` N gün önce (`relatime` atime'ı günde bir güncel tutar) | hayır | yok |
| deviceBackups | karşılığı yok → düşer | – | – |
| (yeni) eski snap sürümleri | `GET /v2/snaps?select=all` devre dışı revizyonlar → `POST /v2/snaps/<ad>` `{"action":"remove","revision":"N"}` | hayır (yetki ister) | snapd polkit `manage` |
| (yeni) apt | `/var/cache/apt/archives` (680 MB) — PackageKit'te "clean" rolü yok | – | kök; yalnızca bilgi satırı |
| (yeni) artık bağımlılıklar | `apt-get -s autoremove` (kullanıcı çalıştırabilir; bu makinede 0) → PackageKit `RemovePackages(autoremove)` | hayır | PackageKit `package-remove` |

- **Güvenlik modeli aynen taşınır**: sabit kökler, yalnız doğrudan çocuklar, sembolik bağ asla, aygıt:inode yeniden
  doğrulama, kritik kök listesi (`/`, `~`, `~/Documents`, `~/Desktop`, `~/Downloads`, `~/Pictures`, `~/Music`,
  `~/Videos`, `~/.config`, `~/.local/share`, `~/.cache` köklerinin kendisi), hepsi `gio trash` ile. Çöp, Linux'ta
  aynı dosya sisteminde ad değiştirmedir; `~/.cache` ev dizinindeyse anlıktır.
- **GNOME'un zaten yaptığı**: `gsd-housekeeping` küçük resim önbelleğini budar
  (`org.gnome.desktop.thumbnail-cache maximum-age=180`, `maximum-size=512` MB); Ayarlar → Gizlilik → "Dosya Geçmişi ve
  Çöp" eski çöp ve geçici dosyaları N günde siler (`org.gnome.desktop.privacy remove-old-trash-files=false`,
  `remove-old-temp-files=false`, `old-files-age=30`). Disk Kullanım Çözümleyicisi (baobab) kurulu.
- **Çalışan uygulamanın önbelleği**: Linux'ta açık dosyayı silmek mümkün ama tarayıcı çalışırken önbelleğini Çöp'e
  taşımak profil bozabilir; uygulaması çalışan girdiler (`/proc/*/cmdline` + cgroup uygulama kimliği) işaretsiz ve
  "Uygulama açık" notlu olmalı.
- **Zamanlama**: daemon'da tek atımlık zamanlayıcı (`features/timer.rs` deseni), `logind` `PrepareForSleep(false)`
  ile uyanınca yeniden hesap (Aşama 6 `desktop/logind.rs`), saat dilimi değişimi `org.freedesktop.timedate1`
  `Timezone` özellik değişimi. Gözetimsiz geçiş yetki istemez (snap/apt satırlarını atlar). Bildirim mevcut
  `metrics/notify.rs` yoluyla.
- Risk: orta. En riskli: `~/.cache` ad listesinin isabeti (hatalı ön işaret kullanıcı verisi kaybettirmez — Çöp'te —
  ama oturum/çevrimdışı içerik kaybı yaşatır); büyük dizinlerin boyut ölçümü süresi (10 GB npm önbelleği yüz binlerce
  dosya → arka plan iş parçacığı, iptal edilebilir).

### 10.3 "Mesajlaşma indirmeleri" (WhatsApp downloads) → **none/partial**

- Linux'ta resmî WhatsApp masaüstü istemcisi yok; kullanıcılar WhatsApp Web (tarayıcı) ya da gayriresmî sarmalayıcılar
  kullanır. macOS'un `LSQuarantineAgentName` karşılığı yok.
- Chromium ailesi indirmelere `user.xdg.origin.url` / `user.xdg.referrer.url` yazabilir (WhatsApp Web için kaynak
  `blob:https://web.whatsapp.com/…` olurdu); Firefox varsayılan olarak yazmaz. **Bu makinede `~/Downloads`'taki 108
  dosyanın hiçbirinde `user.xdg.*` özelliği yok** (Python `os.listxattr`, yalnız ana makine adları sayıldı). Yani
  köken etiketi pratikte güvenilmez.
- Kalan sinyal dosya adı: WhatsApp Web/telefon dışa aktarımı "WhatsApp Image <tarih> at <saat>.jpeg", "WhatsApp Video …"
  benzeri adlar verir (yerelleştirilmiş biçimler **doğrulanmalı**). Ad tahmini Vorssaint'in "hiçbir şey adından
  tahmin edilmez" ilkesiyle çelişir; yalnızca **manuel inceleme + işaretsiz** olarak sunulabilir, otomatik temizlik
  bununla yapılmamalı.
- Telegram Desktop (snap/flatpak/deb) kendi alt klasörüne indirir (`~/Downloads/Telegram Desktop/`): klasör tabanlı
  sinyal güçlüdür ama yol haritası "WhatsApp" davranışını taşır, Telegram yeni kapsamdır.
- Düzenleyici (izle + taşı + SHA-256 + geri al) teknik olarak tamamen yapılabilir (GIO `FileMonitor`, Aşama 5
  `downloads.rs` kararlılık deseni) ama kaynağı tanıyamayınca anlamı yok.
- Öneri: Aşama 8'de **yapılmaz** (Vorssaint'te de varsayılan kapalı); karar 11.3/1.

### 10.4 `uninstaller` → **full** (paketli + Ubikit AppImage), **partial** (sahipsiz uygulamalar), taraf **daemon** (+ panel görünümü)

- Hedef listesi: Shell'in uygulama listesi ya da daemon'da `Gio.AppInfo` tüm masaüstü uygulamaları → kaynak eşlemesi
  (10.1 tablosu). Sürükle-bırak: `.desktop` dosyası ya da AppImage. Arama kutulu seçici.
- **Reddedilecekler** (Vorssaint'in "sistem uygulaması" karşılığı): `Essential: yes` ya da `Priority: required|important`
  paketler (`dpkg-query -W -f='${Essential} ${Priority}'`), masaüstünün çekirdeği (`gnome-shell`, `gnome-session`,
  `nautilus`, `gnome-control-center`, `snapd`, `ubuntu-desktop*` meta paketleri), `base`/`snapd`/`core*` türü snap'ler,
  Ubikit'in kendisi. `SIMULATE` ile kaldırma ön izlemesinde meta paket ya da 10'dan fazla ek paket kaldırılacaksa açık
  uyarı.
- **Kaldırma yolu kaynağa göre**:
  - deb → PackageKit `RemovePackages(ONLY_TRUSTED, ids, allow_deps=false, autoremove=true)`; bağımlılık hatasında
    `SIMULATE` + `allow_deps=true` ile "bunlar da kaldırılacak" listesi ve ikinci onay. Her seferinde parola
    (`package-remove` = `auth_admin`). Vorssaint'in "Configuration files may remain on the system." uyarısı aynen doğru.
  - snap → snapd `remove` (polkit `manage`); `~/snap/<ad>`'ı snapd siler — satır "snapd tarafından kaldırılır" olarak
    gösterilir, Ubikit Çöp'e taşımaz.
  - flatpak → `flatpak uninstall --noninteractive <id>` (veri silmeden), sonra `~/.var/app/<id>` Ubikit tarafından Çöp'e.
  - Ubikit AppImage → `~/Applications/<ad>.AppImage` + masaüstü girdisi + simge Çöp'e (yetki yok, tam kesin).
  - sahipsiz → yalnız kullanıcıya ait başlatıcı (`~/.local/share/applications/*.desktop`) ve, `Exec` ev dizinindeyse, onu
    içeren uygulama klasörü (işaretsiz); `/usr` altındaki sahipsiz dosyalara dokunulmaz ("kaynağı bilinmiyor; kendi
    kaldırıcısıyla kaldırın").
- **Kalıntı taraması** (seçili uygulama için): adaylar = uygulama kimliği (`org.gnome.TextEditor`), masaüstü dosyası
  adı, paket adı, `Exec` taban adı, `StartupWMClass`, snap adı, flatpak kimliği, `Name` (normalize, ≥4 karakter).
  Kökler `~/.config`, `~/.local/share`, `~/.local/state`, `~/.cache`, `~/.config/autostart`; **exact** = kimlik/paket/
  snap/flatpak adına birebir eşit (işaretli), **related** = ad belirteci (işaretsiz). Bu makinede `~/.local/share`'de
  hem ters DNS (`org.gnome.TextEditor`, `com.vercel.cli`) hem serbest adlar var — eşleşme listesi yalnız seçili
  uygulamaya karşı yapıldığı için güvenli.
- dconf ayarları (`/org/gnome/<uygulama>/`) dosya değil; Çöp'e taşınamaz → Aşama 8'de yalnızca gösterilmez/dokunulmaz
  (geri alınamaz `dconf reset -f` riskli).
- Uygulama açıksa önce kapatma: `org.freedesktop.Application` `quit` eylemi (Aşama 6 `AppActivator::quit`), yoksa
  kullanıcı oturum yöneticisinde scope'a `SIGTERM` (`KillUnit`).
- Risk: orta-yüksek. En riskli: deb kaldırmanın zincirleme etkisi (meta paket), sahipsiz uygulamaların beklentisi,
  her kaldırmada parola.

### 10.5 `package_manager` → **full** (apt + snap), **partial** (Flatpak koşullu), taraf **daemon** (+ panel görünümü)

- Kurulu liste: apt `GetPackages(installed)` binlerce paket (bu makinede 2.481 otomatik işaretli) → Vorssaint'in
  "kökler + bağımlılıklar" gruplamasının karşılığı **elle kurulanlar** (`apt-mark showmanual`, ya da PackageKit'te
  `application` süzgeci) + "No longer needed" = `apt-get -s autoremove` adayları. snap: `GET /v2/snaps` (taban/çekirdek
  snap'ler gruplanır), Flatpak: `flatpak list --app` (+ runtime'lar gruplanmış).
- Arama: tür seçici "Tümü / apt / Snap / Flatpak" (Vorssaint "All / Formulae / Casks"). apt `SearchNames` yerel önbellek
  (hızlı, ağ yok) ama kütüphaneler dahil binlerce sonuç → varsayılan `application;newest;arch` süzgeci + "Tüm paketler"
  anahtarı (karar 11.3/5); snap `/v2/find?q=` (ağ); Flatpak `flatpak search` (yerel appstream önbelleği).
- Ayrıntı: apt `GetDetails` (özet, lisans, boyut, URL), snap `/v2/find?name=` (yayıncı + doğrulama rozeti,
  `confinement` — **classic** snap kurulumu ayrı uyarı ister), Flatpak `flatpak remote-info`.
- Eylemler onaylı (Vorssaint dizeleri uyarlanır: "Install with apt?" … "Dependencies may also be installed."):
  apt `InstallPackages(ONLY_TRUSTED)` (önce `SIMULATE` ile ek paketler), snap `install` (`channel: stable`),
  Flatpak `install --noninteractive <remote> <id>`. İlerleme: PackageKit `Percentage`/`Status`, snapd `change`
  görevlerinin `progress`'i, Flatpak CLI çıktısı.
- Popülerlik: karşılığı yok (snap mağazası herkese açık indirme sayısı vermiyor) → düşer.
- Ubuntu'nun zaten yaptığı: **Uygulama Merkezi** (`snap-store`, kurulu; deb desteği PackageKit üzerinden) arama/kurma/
  kaldırma yapıyor. Ubikit'e özgü değer: apt + snap + Flatpak tek listede, artık bağımlılıklar, panelden hızlı erişim.
- Risk: orta. En riskli: üç arka ucun ilerleme/hata modellerini tek duruma indirmek; snapd'nin etkileşimli polkit
  başlığı; apt kilidi (`cannot-get-lock`, Aşama 5 hata adı var) apt-daily çalışırken.

### 10.6 `app_updates` → **full**, taraf **daemon** (+ panel görünümü)

- Kaynaklar (Vorssaint'in packageManager/appStore/onlineCatalog üçlüsünün yerine):
  - **apt**: `GetUpdates(none)` → her satır güncelleme türüyle (`security`, `important`, `normal`, `low`, `blocked`);
    yüzlerce kütüphane olabilir → **tek "Sistem güncellemeleri (N, M güvenlik)" satırı**, açılınca paketler
    (Ubikit'e özgü; Vorssaint uygulama başına listeler). `GetUpdateDetail` sürüm notu/CVE. Kontrol öncesi
    `RefreshCache(false)` parolasızdır ama ağ kullanır; `GetTimeSinceAction(refresh-cache)` bu makinede -1 döndü
    (bilinmiyor) — apt-daily zaten günde iki kez yeniliyor (`apt-daily.timer`), Ubikit yalnız "Şimdi denetle"de yenilemeli.
  - **snap**: `GET /v2/find?select=refresh` (uygulama başına satır; `hold`'daki snap'ler "bekletildi" notlu).
  - **Flatpak**: `flatpak remote-ls --updates --app` (ağ), varsa.
- Güncelleme: apt `UpdatePackages(ONLY_TRUSTED, ids)` (system-update `auth_admin_keep`; tek parola), snap toplu
  `refresh` (manage `auth_admin_keep`; çalışan uygulamada snapd ertelemesi → "Uygulamayı kapatınca güncellenecek"
  notu), Flatpak `update --noninteractive` (kullanıcı kurulumunda yetki yok). Yeni bulgular işaretli gelir.
- Kurallar: "Bu sürümü atla" / "Bu uygulamayı denetleme" — kimlik `apt:<paket>`, `snap:<ad>`, `flatpak:<id>`. apt
  güvenlik güncellemelerinin atlanması önerilmez (uyarı).
- Arka plan: Off / Her gün / Her hafta (varsayılan Off), kaçırılan 180 s, 10 dk bayatlık — Vorssaint birebir.
  Katalogdaki `POLLING` enerji sınıfı yalnız zamanlama açıkken doğrudur.
- **Ubuntu'nun zaten yaptığı**: `unattended-upgrades` güvenlik güncellemelerini kendisi kuruyor
  (`/etc/apt/apt.conf.d/20auto-upgrades`: `Update-Package-Lists "1"`, `Unattended-Upgrade "1"`), `update-notifier`
  apt güncellemelerini bildiriyor, Yazılım Güncelleyici (`update-manager`) ve Uygulama Merkezi'nin "Güncellemeler"i
  (`snap-store_show-updates.desktop`) var, snapd kendi kendini yeniliyor. Ubikit bildirimi bu yüzden yalnızca snap/
  Flatpak ve apt'nin otomatik kurulmayan kısmı için anlamlı; çift bildirim riski var.
- Risk: düşük-orta. En riskli: apt güncellemesinin oturum ortasında uzun sürmesi/yeniden başlatma gerektirmesi
  (`RequireRestart` sinyali → "Yeniden başlatma gerekli" satırı), unattended-upgrades ile kilit çakışması.

### 10.7 `kill_process` → **full** (kendi süreçleri), **partial** (başkalarınınki salt okunur), taraf **daemon** (+ "yanıt vermiyor" için shell)

- Liste: `/proc` (Aşama 2 `metrics/procfs.rs` okuyucusu + `ubikit-core/src/monitor/procs.rs` `ProcSample`: pid, ppid,
  uid, comm, ticks, cgroup, rss). `/proc` `hidepid` olmadan bağlı (yerelde: `rw,nosuid,nodev,noexec,relatime`) →
  başka kullanıcıların süreçleri de görünür (ad, CPU, RSS), ama `exe`/`fd` okunamaz.
- Kimlik: pid + `stat` alan 22 başlangıç zamanı (`PidStat.start` zaten ayrıştırılıyor, `procs.rs:36-58`); sonlandırmadan
  hemen önce yeniden okunur (Vorssaint deseni). Linux'ta `pidfd_open` + `pidfd_send_signal` yarış koşulunu tamamen
  kapatır (pid yeniden kullanımı).
- Gruplama: Vorssaint "sorumlu süreç" → Ubikit cgroup uygulama anahtarı (`app_of`, `procs.rs:183-195`). Uyarı: Terminal
  sekmelerinin kabukları `app-org.gnome.Terminal.slice/vte-spawn-*.scope` altında aynı gruba düşer — grubu öldürmek
  tüm sekmeleri öldürür; onay metni grup boyutunu söylemeli.
- Eylemler: Sonlandır (SIGTERM), Zorla (SIGKILL), aynı adlıların hepsi, ağaç (ppid tablosundan, en derin önce, 4096
  sınırı), **uygulamanın tamamı** = kullanıcı systemd yöneticisinde scope'a `KillUnit(scope,"all",15)` (yetki yok;
  Vorssaint'te yok, Linux'ta en temiz "ağaç"), Yeniden başlat = kapat → `UnitRemoved` ya da süreç çıkışını bekle (10 s)
  → `Gio.DesktopAppInfo` ile aç (Aşama 5 `launch_desktop_file`).
- Korumalılar (Linux karşılığı): pid 1, çekirdek iş parçacıkları (ppid 2 / `kthreadd`), `systemd --user`,
  `gnome-shell` (Wayland'de oturumu bitirir), `Xwayland`, `gnome-session-binary`, `dbus-daemon`/`dbus-broker`,
  `pipewire`/`wireplumber` (sesi keser — uyarılı), `gdm*`, `ubikitd`'nin kendisi.
- Başka kullanıcının süreci: `kill(2)` → `EPERM`. Yeni yazma yardımcısı olmadan: satır salt okunur; süreç bir sistem
  servisindeyse "Servisi durdur" (systemd `StopUnit`, `manage-units` `auth_admin_keep`) ya da "Sistem İzleyicisi'nde
  aç" devri (karar 11.3/6).
- **"Yanıt vermiyor"**: mutter her pencereye ping atar; `org.gnome.mutter check-alive-timeout` = 5000 ms (0 = kapalı);
  yanıt gelmezse Shell `CloseDialog`'u açar ("“%s” is not responding." / "Force Quit" / "Wait",
  `/org/gnome/shell/ui/closeDialog.js`, `windowManager.js:541, 1927-1928`). `Meta.Window` `is-alive` özelliği ve
  `check_alive()` / `kill()` yöntemleri `Meta-14.typelib`'de var → Ubikit eklentisi `notify::is-alive` dinleyip
  `get_pid()` ile daemon'a "yanıt vermiyor" pid'lerini bildirebilir, listede rozet + başa sıralama. Ping yalnızca
  odak/kapatma gibi etkileşimlerde atılıyorsa `is-alive` gecikmeli değişir (**doğrulanmalı**). Bu, katalog tarafını
  `DAEMON` → `BOTH` yapar.
- Yenileme: yalnız sayfa açıkken 3 s (Vorssaint birebir), boşta sıfır maliyet (`IDLE` doğru).
- **GNOME'un zaten yaptığı**: Sistem İzleyicisi süreç listesi, Sonlandır/Öldür/Durdur, "Tüm süreçler", başkalarınınki
  için polkit'li `gsm-kill`; donan pencere için Force Quit iletişimi. Ubikit'e özgü değer: uygulama gruplaması +
  scope öldürme + yeniden başlatma + panelden hızlı erişim.
- Risk: düşük-orta. En riskli: korumalı liste eksikliği (gnome-shell'i öldürmek oturumu kaybettirir), grup öldürmenin
  geniş etkisi.

### 10.8 `port_manager` → **full** (kendi süreçleri), **partial** (başkalarınınki: port + sahip kullanıcı), taraf **daemon** (+ panel görünümü)

- Normal kullanıcıyla `ss -ltnup` (yerelde): 13 dinleyen soketten **yalnız 1'inde** süreç bilgisi (kendi süreci);
  diğerleri boş. Neden: başka kullanıcının `/proc/<pid>/fd`'si okunamaz.
- `ss`'e kabuk açmak yerine doğrudan `/proc/net/tcp{,6}` (durum `0A` = LISTEN) ve `/proc/net/udp{,6}` okunur: yerel
  adres, port, **sahip uid** (sütun 8) ve soket inode'u. Kendi süreçleri için `/proc/<pid>/fd/*` → `socket:[inode]`
  eşlemesiyle pid bulunur. Başkalarınınki için sahip kullanıcı adı gösterilir (yerelde: `root` → 80, 631; `postgres` →
  5432; `systemd-resolve` (991) → 53) — Vorssaint'ten bilgilendirici.
- Systemd soket etkinleştirmeli servisler `systemctl list-sockets` ile adlandırılabilir (ör. `cups.socket`) — isteğe
  bağlı zenginleştirme.
- Eylemler: kendi süreçlerinde Sonlandır/Zorla (paylaşılan sonlandırma çekirdeği, `ubikit-core`'da); Vorssaint'in
  "Kill Process kuruluysa" bağımlılığı Ubikit'te gereksiz (o bağımlılık beta olmasından doğuyor) — `port_manager`
  kendi başına sonlandırabilir. Başkalarınınki salt okunur (10.7 ile aynı karar).
- Rozet "Tüm arayüzler" (`0.0.0.0`, `::`, `*`); "Tarayıcıda aç" (`xdg-open http://127.0.0.1:<port>`). UDP: Vorssaint
  yalnız TCP; Linux'ta UDP "dinleme" bağlantısız soketlerdir (mDNS 5353, DNS 53) — gürültülü, varsayılan kapalı
  anahtar olabilir.
- Yenileme: açılınca + "Yenile" (zamanlayıcısız; `IDLE` doğru).
- Risk: düşük.

### 10.9 Özet tablo

| Ubikit id | Destek | Taraf | GNOME/Ubuntu zaten yapıyor mu? | Yetki yolu | En riskli kısım |
|---|---|---|---|---|---|
| `cleaner` | partial (sistem önbellek/günlükleri yalnız bilgi) | daemon (+ panel) | **Kısmen**: küçük resim budama, eski çöp/geçici silme ayarı, baobab | yok; eski snap sürümleri snapd polkit, autoremove PackageKit | `~/.cache` ad listesi, büyük dizin ölçümü |
| (mesajlaşma indirmeleri) | none/partial (yalnız ad tahmini) | – | Hayır | yok | Güvenilir kaynak sinyali yok |
| `uninstaller` | full (paketli + AppImage), partial (sahipsiz) | daemon (+ panel) | **Kısmen**: Uygulama Merkezi kaldırır ama kalıntı göstermez | PackageKit `package-remove` (her seferinde parola), snapd `manage`, Flatpak | deb zincirleme kaldırma |
| `package_manager` | full (apt+snap), partial (Flatpak koşullu) | daemon (+ panel) | **Büyük ölçüde**: Uygulama Merkezi | PackageKit install, snapd `manage` | Üç arka ucu tek modele indirmek |
| `app_updates` | full | daemon (+ panel) | **Büyük ölçüde**: unattended-upgrades, update-notifier, Yazılım Güncelleyici, snapd otomatik | PackageKit `system-update`, snapd `manage` | Çift bildirim; uzun apt güncellemesi |
| `kill_process` | full (kendi), partial (başkaları) | daemon (+ shell, "yanıt vermiyor" istenirse) | **Büyük ölçüde**: Sistem İzleyicisi, Force Quit iletişimi | yok; başkaları için systemd `StopUnit` ya da devir | Korumalı liste; grup öldürme |
| `port_manager` | full (kendi), partial (başkaları: port+kullanıcı) | daemon (+ panel) | Hayır (GUI yok; `ss` var) | yok | – |

---

## 11. Öneri

### 11.1 Kapsam ve görev bölümü (Aşama 8)

Sıra "küçük, yetkisiz, ortak altyapı" önce:

1. **8.0 Ortak çekirdek** (`ubikit-core`, saf + testli): süreç kimliği (pid + başlangıç zamanı), korumalı süreç listesi,
   ağaç çıkarma; `/proc/net/*` ayrıştırıcı; "gözden geçir → Çöp" öğe modeli (aygıt:inode, kritik kök listesi, derinlik ve
   doğrudan çocuk korumaları); masaüstü dosyası → kaynak eşlemesi; zamanlama matematiği (Vorssaint `CleanerSchedule`
   birebir: off/daily/weekly, kaçırılan çalışma, ilk etkinleştirmede telafi yok).
2. **8.1 `port_manager`** (en küçük dikey dilim, sıfır yetki): `/proc/net` + kendi pid eşlemesi + sahip kullanıcı,
   sonlandırma, rozet, tarayıcıda aç; panel görünümü.
3. **8.2 `kill_process`**: `/proc` listesi (Aşama 2 okuyucusu), uygulama gruplaması, eylemler, scope öldürme, yeniden
   başlatma; Ayarlar sayfası (panel sekmesi yok). İsteğe bağlı eklenti "yanıt vermiyor" rozeti (karar 11.3/3).
4. **8.3 Paket arka uçları** (`ubikitd/src/desktop/`): PackageKit istemcisini Aşama 5'ten genişlet (GetUpdates,
   SearchNames, Resolve, GetDetails, InstallPackages, RemovePackages, UpdatePackages, SIMULATE); snapd REST istemcisi
   (Unix soketi üzerinde HTTP/1.1, `X-Allow-Interaction`, change izleme); Flatpak CLI sarmalayıcısı. Hepsi sahte
   sunucularla (Aşama 5'teki özel D-Bus deseni; snapd için sahte Unix soketi) test edilir — **gerçek PackageKit/snapd
   değiştiren çağrısı testlerde asla yok**.
5. **8.4 `app_updates`**: tek liste (apt grubu + snap + Flatpak), kurallar, arka plan zamanlaması, bildirim.
6. **8.5 `package_manager`**: kurulu/arama/ayrıntı/kur/kaldır, artık bağımlılıklar.
7. **8.6 `uninstaller`**: hedef seçici, kaynağa göre kaldırma yolu, kalıntı taraması, onay geçerliliği (seçim değişirse
   "This confirmation is no longer valid…"), AppImage tam kaldırma.
8. **8.7 `cleaner`**: kategoriler (10.2 tablosu), güvenli/isteğe bağlı bölümler, Çöp boşaltma (Aşama 6 kodu), eski snap
   sürümleri, bilgi satırları (apt önbelleği, günlükler), otomatik temizlik + bildirim.
9. **Katalog düzeltmeleri**: `cleaner` `support` → `Partial`; `kill_process` açıklamasından "unresponsive" ya çıkar ya da
   taraf `BOTH` (karar 11.3/3); `package_manager`/`app_updates` açıklamalarındaki "Flatpak" koşullu destek notuyla
   kalabilir; `kill_process` ve `port_manager` için izin `NO_PERM` doğru (yalnız kendi süreçleri). Hızlı panel öğeleri
   (`cleaner`, `package_manager`, `uninstaller` Hosted) için panel görünümleri gerekir.

### 11.2 GNOME/Ubuntu'nun büyük ölçüde zaten karşıladıkları (atlanabilir adaylar)

- **`app_updates`**: unattended-upgrades (güvenlik güncellemeleri kendiliğinden), update-notifier + Yazılım
  Güncelleyici (apt), Uygulama Merkezi "Güncellemeler" + snapd otomatik yenileme (snap). Ubikit'e özgü: tek liste,
  sürüm atlama kuralları, panelden erişim.
- **`package_manager`**: Uygulama Merkezi (snap + deb). Ubikit'e özgü: apt/snap/Flatpak tek arama, artık bağımlılıklar.
- **`kill_process`**: GNOME Sistem İzleyicisi + Force Quit iletişimi. Ubikit'e özgü: uygulama grubu/scope öldürme,
  yeniden başlatma, hızlı erişim.
- **`cleaner`'ın bir kısmı**: küçük resim önbelleği budaması, eski çöp/geçici dosya otomatik silme (Ayarlar → Gizlilik),
  journald boyut sınırı, apt'nin kendi önbellek yönetimi.

### 11.3 Kullanıcıya açık sorular (ürün kararları)

1. **Mesajlaşma indirmeleri**: Linux'ta kaynak sinyali yok (108 indirmenin hiçbirinde köken etiketi yok). Önerilen:
   **Aşama 8'de yapılmasın** (Vorssaint'te de varsayılan kapalı; ad tahmini temizleyicinin "tahmin etme" ilkesini bozar).
   Alternatif: yalnız manuel, işaretsiz, ada dayalı "WhatsApp dosyaları" grubu.
2. **Kök gerektiren temizlik** (apt önbelleği 680 MB, sistem günlükleri, `rc` kalıntı paketler): önerilen **yeni yazma
   yardımcısı yok**; bunlar boyutuyla bilgi satırı olur, yapılabilenler mevcut servislerin polkit'iyle (eski snap
   sürümleri → snapd, artık bağımlılıklar → PackageKit). Neden: yardımcı Aşama 2'de bilerek salt okunur tasarlandı ve
   en büyük kazanç (≈3 GiB eski snap) zaten yardımcısız alınabiliyor.
3. **"Yanıt vermeyen süreç"**: önerilen **katalog açıklamasından "unresponsive" çıksın, eklenti rozeti yapılmasın**.
   Neden: Vorssaint'te yok, GNOME zaten Force Quit iletişimini gösteriyor ve rozet `kill_process`'i `BOTH` taraflı yapar.
4. **Flatpak**: önerilen **koşullu destek** (ikili varsa görünür, yoksa gizli; sahte CLI ile test). Neden: katalog
   açıklamaları Flatpak vaat ediyor ama Ubuntu varsayılanında yok ve bu makinede sınanamıyor.
5. **Paket arama kapsamı**: önerilen varsayılan **yalnız uygulamalar** (`application;newest;arch` süzgeci) + "Tüm
   paketler" anahtarı. Neden: apt araması kütüphanelerle binlerce satır döndürür, Vorssaint'in cask/formula ayrımının
   karşılığı budur.
6. **Başka kullanıcının/sistemin süreçleri ve portları**: önerilen **görünür ama salt okunur**; süreç bir sistem
   servisindeyse "Servisi durdur" (systemd'nin kendi polkit'i) — ya da daha da sade: yalnız "Sistem İzleyicisi'nde aç".
   Neden: yeni yardımcı gerektirmez; Vorssaint'in yönetici istemli öldürmesinin güvenli karşılığı.
7. **Kaldırıcının kapsamı**: önerilen **deb + snap + (Flatpak) + Ubikit AppImage** tam; sahipsiz uygulamalarda yalnız
   kullanıcı başlatıcısı + ev dizinindeki klasör (işaretsiz), `/usr` altına dokunulmaz. Neden: paket yöneticisi olmayan
   dosyaları kök olmadan ve güvenle silmenin yolu yok.
8. **apt güncellemelerinin gösterimi**: önerilen **tek "Sistem güncellemeleri (N)" satırı** (açılınca paketler; güvenlik
   sayısı ayrı), snap/Flatpak uygulama başına. Neden: apt yüzlerce kütüphane satırı üretir; Vorssaint uygulama düzeyinde
   düşünür.
9. **Güncelleme bildirimi**: önerilen arka plan kontrolü **varsayılan kapalı** (Vorssaint gibi), açılınca yalnız
   snap/Flatpak ve otomatik kurulmayan apt güncellemelerini duyursun. Neden: update-notifier apt için zaten bildiriyor;
   çift bildirim olmasın.
10. **Port yöneticisinin sonlandırması**: önerilen `kill_process` kurulu olmadan da çalışsın. Neden: Vorssaint'teki
    bağımlılık yalnızca Kill Process'in beta olmasından geliyor; Ubikit'te ortak çekirdek `ubikit-core`'da.

---

Yerel doğrulamalar (hepsi salt okunur): `pkcon backend-details`, `pkcon --noninteractive get-updates`,
`pkcon get-time refresh-cache`; `/usr/share/dbus-1/interfaces/org.freedesktop.PackageKit*.xml`;
`/usr/share/polkit-1/actions/{org.freedesktop.packagekit,io.snapcraft.snapd,org.freedesktop.systemd1,org.gnome.gnome-system-monitor}.policy`,
`/usr/share/polkit-1/rules.d/{org.freedesktop.packagekit,com.ubuntu.desktop}.rules`; `strings libpackagekit-glib2.so.18`;
`curl --unix-socket /run/snapd.socket` ile `GET /v2/snaps`, `/v2/snaps?select=all`, `/v2/snaps/firefox`,
`/v2/find?q=…`, `/v2/find?select=refresh`; `snap version`, `snap refresh --time`; `dpkg -S`, `dpkg -l`,
`apt list --upgradable`, `apt-get -s autoremove`; `/etc/apt/apt.conf.d/20auto-upgrades`, `systemctl list-timers`;
`du`/`ls` (`~/.cache`, geliştirici önbellekleri, `~/snap`, `/var/cache/apt/archives`, `/var/crash`),
`journalctl [--user] --disk-usage`; `gsettings` (`org.gnome.desktop.privacy`, `org.gnome.desktop.thumbnail-cache`,
`org.gnome.mutter check-alive-timeout`); `gresource extract /usr/lib/gnome-shell/libshell-14.so`
(`ui/closeDialog.js`, `ui/windowManager.js`), `strings Meta-14.typelib`; `mount` (`/proc`), `ss -ltnup`,
`/proc/net/tcp{,6}`, `/proc/net/udp{,6}`, `/proc/<pid>/cgroup`; `os.listxattr` (`~/Downloads`, yalnız sayım).
Flatpak bu makinede kurulu olmadığından Flatpak ayrıntıları belge bilgisidir ve uygulamada doğrulanmalıdır.

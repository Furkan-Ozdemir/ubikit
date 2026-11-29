# Ubikit — Aşama 8 (Uygulama yönetimi) Tasarımı

- **Tarih:** 2026-11-28
- **Durum:** Onaylandı (kapsam ve ürün kararları kullanıcı tarafından 2026-11-28'de verildi; koordinatör kararları
  aynı gün; hepsi §27'de)
- **Önceki aşamalar:** [Aşama 0](2026-10-12-ubikit-asama0-design.md), [Aşama 1](2026-10-13-ubikit-asama1-ses-design.md),
  [Aşama 2](2026-10-13-ubikit-asama2-sistem-design.md), [Aşama 5](2026-10-14-ubikit-asama5-pano-dosyalar-design.md),
  [Aşama 6](2026-10-28-ubikit-asama6-gunluk-araclar-design.md) — mimari, tek yazar kuralı, D-Bus API'si
  (`Invoke`/`GetState`, `FeatureStateChanged`, `OpenSettings`), sahnelenmiş `ctx.set` yazmaları, `_` önekli iç
  eylemler, `Testing` nesnesi ve `desk_*` işlemleri, `desktop/` portları + `FakeDesktop`, `launcher::spawn_scoped`,
  Aşama 5 PackageKit istemcisi (`desktop/packagekit.rs`) ve bildirim eylemleri (`ActionNotifier`), Aşama 2 süreç
  okuyucusu (`metrics/procfs.rs`, `ubikit_core::monitor::procs`), Aşama 6 Çöp portu (`desktop/trash.rs`),
  gizli girdi kuralları (Aşama 6 §2), Araçlar sekmesi kart sözleşmesi (`registerToolCard`), hızlı panelde barındırılan
  görünüm (Aşama 6 §7.6), `plain::row`, ayar arama dizini (`search.rs`), dil seçeneği (Aşama 6 §27) ve `make check-po`
  aynen geçerlidir; bu doküman yalnızca eklemeleri ve değişiklikleri tanımlar.
- **Davranış kaynağı:** [Vorssaint uygulama yönetimi araştırması](../../research/vorssaint-app-management.md) (Swift
  kaynaklarına atıflarla ve bu makinedeki salt okunur Ubuntu denetimleriyle). Bu dokümanda `R§n` o araştırmanın bölüm
  numarasıdır (ör. `R§10.4`, karar soruları `R§11.3/n`).
- **Hedef:** Ubuntu 24.04, GNOME Shell 46, GTK 4.14, libadwaita 1.5, Wayland. Kabul makinesinde doğrulananlar (salt
  okunur, R§10.1 ve bu doküman yazılırken): PackageKit 1.2.8, arka uç `apt`; snapd 2.78 (`/run/snapd.socket`
  `srw-rw-rw-`); **Flatpak kurulu değil**; `gnome-system-monitor -p` ("Show the Processes tab") var;
  `apt-get -s …` normal kullanıcıyla çalışıyor; `apt-config dump` normal kullanıcıyla okunuyor
  (`APT::Periodic::Unattended-Upgrade "1"`, `Unattended-Upgrade::Allowed-Origins` `${distro_id}:${distro_codename}`,
  `…-security`, ESM kökenleri); `/usr/share/swcatalog/yaml/` (DEP-11 uygulama kataloğu) var; GNOME 46 ekran görüntüsü
  adı `ui/screenshot.js`'te `_('Screenshots')` klasörü + `_('Screenshot from %s')` + `%Y-%m-%d %H-%M-%S` + çakışmada
  `-N` + `.png`; `gnome-shell.mo`'nun Türkçesi bu makinede kurulu değil.
- **İlke:** Orijinale en yakın sürüm. Vorssaint'in akışları ("önce gözden geçir, sonra Çöp'e taşı"), varsayılanları,
  sınırları ve metinleri korunur; kullanıcının ve koordinatörün bilinçli kararları ve Linux'ta karşılığı olmayan her
  sapma §27'de tek satır gerekçeyle kayıtlıdır. **Ayrıcalık ilkesi (D11):** yönetici yetkisi gereken her işlem
  PackageKit, snapd, systemd ya da Flatpak'ın **kendi** polkit yetkilendirmesinden geçer; Ubikit `sudo`/`pkexec`
  çalıştırmaz, parola görmez ve saklamaz, `ubikit-helper` salt okunur kalır.

## 1. Amaç ve kapsam

Aşama 8, `tools` grubundaki altı özelliği kurulabilir hâle getirir (kullanıcı kararı, D1):

| Katalog id | Vorssaint id | Ne yapar |
|---|---|---|
| `port_manager` | `portManager` | TCP portlarını dinleyen süreçleri (isteğe bağlı UDP) listeler; kendi süreçlerinde sonlandırma, kopyalama, "Tarayıcıda aç"; başkalarınınki salt okunur (sahip kullanıcı, varsa systemd soket birimi) |
| `kill_process` | `killProcess` | Tüm süreçlerin listesi (uygulamaya göre gruplu, CPU/bellek/PID sıralı, ad ya da PID süzgeci); kendi süreçlerinde Sonlandır (SIGTERM → süre sonunda SIGKILL), Zorla sonlandır, aynı adlıların hepsi, süreç ağacı, uygulamanın tamamı, Yeniden başlat; sistem servislerinde "Servisi durdur" (systemd'nin kendi istemi), "Sistem İzleyicisi'nde aç" |
| `app_updates` | `appUpdates` | apt (tek açılır "Sistem güncellemeleri (N, M güvenlik)" satırı), snap ve (kuruluysa) Flatpak güncellemelerini tek listede gösterir ve kurar; "Bu sürümü atla" / "Bu uygulamayı denetleme"; isteğe bağlı arka plan denetimi ve bildirim |
| `package_manager` | `homebrew` | apt + snap + (kuruluysa) Flatpak için kurulu liste, arama (varsayılan yalnız uygulamalar + "Tüm paketler"), ayrıntı, kurma/kaldırma (önizlemeli onay), artık gerekmeyen paketler |
| `uninstaller` | `uninstaller` | Bir uygulamayı seçip (arama, sürükle-bırak) kaynağına göre kaldırır — deb (PackageKit), snap (snapd), Flatpak, Ubikit'in kurduğu AppImage — ve ev dizinindeki kalıntılarını gözden geçirtip Çöp'e taşır; elle kurulmuş uygulamalarda yalnız kullanıcı başlatıcısı ve ev dizini kalıntıları (işaretsiz) |
| `cleaner` | `cleaner` | Önbellek, günlük, geliştirici önbellekleri, sahipsiz başlangıç öğeleri, kaldırılmış uygulama kalıntıları, eski snap sürümleri, artık gerekmeyen paketler, unutulmuş ekran görüntüleri ve Çöp'ü tarar; önizleme listesi + açık onayla Çöp'e taşır; kök gerektirenler (apt önbelleği, sistem günlükleri, ayarı kalmış paketler, çökme raporları) yalnızca boyut/sayı bilgi satırıdır; isteğe bağlı otomatik temizlik (yalnız güvenli kısım) |

Ayrıca bu aşamada: ortak **8.0 çekirdeği** (süreç kimliği ve sonlandırma kuralları, `/proc/net` ayrıştırıcısı,
"gözden geçir → Çöp" öğe modeli, masaüstü dosyası → kaynak eşlemesi, zamanlama matematiği; §5.3), PackageKit
istemcisinin genişletilmesi + yeni **snapd REST istemcisi** + **Flatpak CLI sarmalayıcısı** + **systemd birim portu**
(§6), dört **prototip kapısı** (§4), katalog düzeltmeleri (§2), Araçlar sekmesine beş kart ve hızlı panelde üç
barındırılan görünüm (§16), ayarlar uygulamasında altı sayfa (§17).

### Kapsam dışı (Aşama 8)

- **Mesajlaşma indirmeleri / "WhatsApp downloads" alt aracı ve düzenleyicisi:** kullanıcı kararıyla yapılmaz (D2).
  Linux'ta güvenilir kaynak sinyali yok (R§0.5, R§10.3: `~/Downloads`'taki 108 dosyanın hiçbirinde `user.xdg.*` köken
  etiketi yok; resmî masaüstü istemcisi yok); ad tahmini temizleyicinin "asla tahmin etme" ilkesini bozar. Yol
  haritasının (Aşama 0 §3) "mesajlaşma indirmeleri" maddesine uygulama planının ilk görevinde tek satırlık "yapılmadı,
  D2" notu eklenir. Bir katalog girdisi olmadığı için gizlenecek kimlik yoktur.
- **Yeni yazma yetkili ayrıcalıklı yardımcı** ve kök gerektiren temizlik eylemleri (apt önbelleği, sistem günlükleri,
  ayarı kalmış `rc` paketlerin arındırılması, `/var/crash`): kullanıcı kararıyla yapılmaz (D3); bunlar boyut/sayı
  bilgi satırıdır, komut yalnızca kopyalanmak üzere gösterilir (§12.6).
- **"Yanıt vermeyen süreç" algılaması** ve eklentide `Meta.Window` `is-alive` rozeti: koordinatör kararıyla yapılmaz
  (D5); GNOME kendi "“%s” yanıt vermiyor" iletişimini zaten gösterir (R§0.4, R§10.7).
- Başka kullanıcının **süreçlerini sinyalle öldürmek** (yönetici istemli `gsm-kill` ya da benzeri): yapılmaz; satır salt
  okunurdur, yalnız sistem birimleri systemd'nin kendi istemiyle durdurulabilir (D7).
- `/usr` altındaki ya da `$HOME` dışındaki hiçbir dosyayı Ubikit'in kendisinin silmesi/taşıması: paket yöneticisi
  (PackageKit/snapd/Flatpak) dışında yoktur (D8, D22).
- Vorssaint'in Homebrew'a özgü parçaları (tap güveni, "Update Homebrew", popülerlik verisi, `brew` günlüğü akışı ve
  "Terminal'de aç" geri düşüşü), App Store / Sparkle / GitHub çevrimiçi güncelleme kaynakları; AppImage
  güncellemeleri (zsync); Flatpak uzak depo yönetimi; snap kanal değiştirme ve sürüme dönme (`revert`); PPA/depo
  yönetimi; sürüm yükseltme (`UpgradeSystem`) ve çevrimdışı güncelleme tetiklemesi.
- Uygulamaların dconf ayarlarını (`/org/gnome/<uygulama>/`) silmek (dosya değildir, Çöp'e gidemez, `dconf reset -f`
  geri alınamaz; R§10.4).
- Komut Çubuğu entegrasyonları (`uninstallerCommandBarEnabled`, `killProcessCommandBarEnabled`): `command_bar`
  yapılmıyor (Aşama 6 §2, R§0.10).
- iPhone yedekleri (`deviceBackups`), Xcode önbellekleri ve macOS'a özgü kalıntı kökleri (`~/Library`); Telegram
  indirme klasörü.
- GNOME dışı masaüstleri; X11 oturumu (en iyi çaba, test edilmez).

## 2. Katalog ve görünürlük

ID'ler değişmez (Aşama 0 §4). Altı girdi `implemented = true` olur; hepsi zaten görünürdür (Aşama 6 §2: planlı ve
`support ≠ none`), dolayısıyla gizli girdi listesi (27 kimlik) ve görünür girdi sayısı (37) **değişmez**.

| id | `side` | `energy` | `permissions` | `support` | `panel_tab` | Ad (en / tr) | Açıklama (en / tr) |
|---|---|---|---|---|---|---|---|
| `cleaner` | **both** (daemon idi) | idle | polkit | **partial** (full idi) | tools | Cleaner / Temizleyici | Remove caches, logs and leftovers manually or on a schedule. / Önbellekleri, günlükleri ve artıkları elle ya da zamanlanmış olarak temizleyin. (değişmez) |
| `uninstaller` | **both** | idle | polkit | **partial** | tools | Uninstaller / Kaldırıcı | değişmez |
| `package_manager` | **both** | idle | polkit | full | tools | Package Manager / Paket Yöneticisi | değişmez ("…apt, Snap and Flatpak packages.") |
| `app_updates` | **both** | **idle** (polling idi) | polkit | full | tools | App Updates / Uygulama Güncellemeleri | değişmez |
| `kill_process` | daemon | idle | — | **partial** | — | Kill Process / **Süreç Sonlandır** (İşlemi Sonlandır idi) | **Search running processes, then stop, force quit or restart them.** / **Çalışan süreçleri arayın; sonlandırın, zorla kapatın ya da yeniden başlatın.** |
| `port_manager` | **both** | idle | — | full | tools | Port Manager / **Port Yöneticisi** (Bağlantı Noktası Yöneticisi idi) | değişmez / **Ağ portlarını dinleyen süreçleri bulun ve durdurun.** |

- **`side = both`** beş özellikte: Araçlar sekmesi kartı (ve üçünde hızlı panelde barındırılan görünüm) Shell'dedir,
  tercih ve veri daemon'dadır (Aşama 6 D2). `kill_process` yalnızca ayarlar sayfasıdır (Vorssaint'te de panel yok,
  R§1) → `daemon`, `panel_tab` yok.
- **`support = partial`** (D20): `cleaner` (kök gerektiren kategoriler yalnız bilgi), `uninstaller` (elle kurulmuş
  sistem geneli uygulamalar kaldırılamaz, yalnız ev dizini kalıntıları), `kill_process` (başkasının süreci sinyalle
  öldürülemez). `port_manager` `full`dur: Vorssaint yalnız kendi portlarını gösterir, Ubikit fazlasını gösterir.
- **`app_updates` `energy = idle`** (D20): arka plan denetimi varsayılan kapalıdır; açıkken günde/haftada bir tek atımlık
  zamanlayıcıdır, yoklama değildir — `cleaner`'ın otomatik temizliğiyle aynı sınıf.
- **İzinler:** `polkit` rozeti dört paket/temizlik özelliğinde kalır (PackageKit/snapd istemleri). `kill_process` ve
  `port_manager` izin rozeti almaz: kendi süreçleri yetki istemez; "Servisi durdur" isteğe bağlı bir ek yoldur.
- **Açıklamalar:** `kill_process`'in "unresponsive" vaadi kaldırılır (D5). `package_manager`/`app_updates`
  açıklamalarındaki "Flatpak" kalır: Flatpak kuruluysa tam desteklenir; kurulu değilken ilgili hiçbir **satır,
  seçenek ya da rozet** gösterilmez (D4, D19) — "Flatpak kurulu değil" gibi bir rozet de yoktur (Aşama 6 §2 gizli girdi
  ilkesinin özellik içi uzantısı).
- TR adlar (D21): GNOME Sistem İzleyicisi'nin terimi "süreç"tir; Vorssaint TR "Port Yöneticisi" kısadır ve bu kitle
  için yerleşiktir. `po/tr.po`'daki eski karşılıklar güncellenir.
- **Ön ayarlar değişmez:** altı özellik hiçbir ön ayara eklenmez; kullanıcı açıkça kurar (Aşama 6 D22).
- Katalog testleri: `implemented_set_matches_phase_six` → `implemented_set_matches_phase_eight` (Aşama 6 kümesi + altı
  özellik); `tools_entries_match_phase_eight` (yukarıdaki tablo: taraf, enerji, sekme, destek, izin, `visible()`);
  `hidden_entries_are_reserved` değişmeden geçer (27 / 37).
- Hızlı panel (`ubikit_core::quick_launcher::ITEMS`) değişmez: `cleaner`, `package_manager`, `uninstaller` zaten
  `ItemKind::Hosted`'dır; eklentinin `launcher-model.js::RUN` tablosuna üç satır eklenince görünürler (§16.3).

## 3. Ortak ilkeler

### 3.1 Yetki haritası (R§10.1)

| İşlem | Kim yapar | Polkit eylemi (etkin oturum) | Ubikit'in rolü |
|---|---|---|---|
| apt kurma / güncelleme | PackageKit `InstallPackages` / `UpdatePackages` (`ONLY_TRUSTED`) | `package-install` / `system-update`: `auth_admin_keep` | `SetHints(interactive=true)`; istem polkit ajanında (gnome-shell) |
| apt kaldırma | PackageKit `RemovePackages` | `package-remove`: **`auth_admin`** (her seferinde) | aynı |
| apt önbellek yenileme | PackageKit `RefreshCache(false)` | `system-sources-refresh`: `yes` | yalnız "Şimdi denetle" |
| apt önizleme | PackageKit `SIMULATE` ya da `apt-get -s` (G2) | yok | — |
| snap kurma / kaldırma / yenileme / eski sürüm silme | snapd `POST /v2/snaps[/<ad>]` | `io.snapcraft.snapd.manage`: `auth_admin_keep` | `X-Allow-Interaction: true` (G3) |
| Flatpak (kullanıcı kurulumu) | `flatpak … --user` | yok | CLI |
| Flatpak (sistem kurulumu) | `flatpak … --system` → flatpak-system-helper | `org.freedesktop.Flatpak.*` | CLI; istem polkit ajanında |
| Kendi süreçleri / uygulama scope'u | `pidfd_send_signal`, kullanıcı systemd `KillUnit` | yok | doğrudan |
| Sistem servisi durdurma | sistem systemd `StopUnit` (`ALLOW_INTERACTIVE_AUTHORIZATION`) | `org.freedesktop.systemd1.manage-units`: `auth_admin_keep` | doğrudan çağrı |
| Kendi dosyaları | `gio::File::trash` | yok | doğrudan |

- Hiçbir Ubikit süreci `sudo`, `pkexec`, `gsm-kill` ya da başka bir uygulamanın ayrıcalıklı yardımcısını çalıştırmaz;
  `ubikit-helper` bu aşamada değişmez (Aşama 2 §9.1, birim dosyası `ProtectHome=yes`). Gözetimsiz geçişler (otomatik
  temizlik, arka plan güncelleme denetimi) **asla** yetki istemez: yetki isteyen grupları atlar (R§1).
- Polkit reddi/iptali tek tip metindir: "Yetki verilmedi; hiçbir şey değişmedi." (Aşama 5 metni). Ubikit isteğin
  sonucunu yalnızca arka ucun yanıtından bilir; parolayla hiçbir zaman temas etmez.

### 3.2 "Gözden geçir → Çöp" öğe modeli (`ubikit_core::review`, R§0.1, R§2.3)

Temizleyici ve kaldırıcının ortak modeli; Vorssaint `mayRemove` kurallarının Linux karşılığı:

- **Öğe:** `{id, group, kind, path?, dev, ino, bytes, files, checked, note?, detail?}`. `kind`: `trash` (Ubikit
  `gio::File::trash` ile Çöp'e taşır), `trash_empty` (Çöp'ü boşaltır, kalıcı), `snap_revision` (snapd siler,
  kalıcı), `package` (PackageKit/snapd/Flatpak kaldırır), `info` (eylem yok). `id` tarama başına benzersizdir.
- **Sabit kökler, yalnız doğrudan çocuklar:** her kategori yalnızca kendi sabit köklerinin doğrudan çocuklarını
  (ya da tabloda adı yazılı tam yolları) öğe yapar; kök kendisi asla öğe olmaz.
- **Kritik kökler asla öğe olmaz** (`CRITICAL`): `/`, `$HOME`, XDG kullanıcı dizinleri (Masaüstü, Belgeler,
  İndirilenler, Müzik, Resimler, Videolar, Şablonlar, Ortak), `~/.config`, `~/.local`, `~/.local/share`,
  `~/.local/state`, `~/.cache`, `~/snap`, `~/.var`, `~/.var/app`, `~/Applications`, `~/.ssh`, `~/.gnupg`, `~/.pki`,
  `~/.local/share/keyrings`, `~/.mozilla` ve `~/.config/google-chrome` gibi **profil** kökleri (önbellekleri
  `~/.cache` altındadır), `~/.local/share/Trash`, Ubikit'in kendi dizinleri (`~/.local/share/ubikit`,
  `~/.local/state/ubikit`, `~/.cache/ubikit*`).
- **Sembolik bağ asla izlenmez, asla öğe olmaz:** tarama `symlink_metadata` kullanır; bağ olan girdi atlanır (boyuta
  da sayılmaz). Derin yürüyüşte bağlar izlenmez ve **dosya sistemi sınırı geçilmez** (`st_dev` kökünkiyle aynı
  olmalı; bağlama noktası altındakiler sayılmaz, öğe olmaz).
- **Boyut:** ayrılmış blok (`st_blocks × 512`); `(dev, ino)` tarama boyunca bir kez sayılır (sert bağlar); pnpm deposunda
  yalnız `st_nlink == 1` dosyalar sayılır (R§10.2).
- **Taşımadan hemen önce yeniden doğrulama** (`review::may_trash`, saf; girdi: o anki `symlink_metadata` ve
  `canonicalize(üst)`): yol hâlâ var; `(dev, ino)` taramadakiyle aynı; bağ değil; üst dizinin kanonik yolu kayıtlı üst
  yolla aynı (bağlı ata yok); kayıtlı köklerden birinin doğrudan çocuğu (ya da tabloda yazılı tam yol); `CRITICAL`
  değil; kategori kuralı yeniden sağlanıyor (kalıntının sahibi hâlâ kurulu değil, ekran görüntüsü hâlâ varsayılan adlı
  ve yeterince eski, uygulama hâlâ kapalı). Biri tutmazsa öğe **atlanır** ve "değişti" olarak başarısız sayılır.
- **Çöp yoksa silinmez:** `gio::File::trash` başarısızsa (ör. Çöp'ü olmayan dosya sistemi) öğe başarısız sayılır;
  Ubikit asla kalıcı silmeye düşmez. Kalıcı olan yalnızca `trash_empty`, `snap_revision` ve `package` türleridir ve
  arayüzde her biri "kalıcı" diye işaretlidir (§12.4).
- **"Zaten yok" yalnız `ENOENT` ile başarıdır** (R§3.2).
- **Seçim daemon'dadır ve sürümlüdür** (D17): her sonuç/seçim değişikliğinde `rev` artar; onay eylemi gösterdiği `rev`'i
  taşır; uyuşmazsa `Failed("This confirmation is no longer valid. Review the current items and confirm again.")`
  (Vorssaint metni, R§3.2).

### 3.3 Süreç kimliği ve sonlandırma (`ubikit_core::procs_kill`, R§6, R§10.7)

- **Kimlik:** `(pid, start)`; `start` = `/proc/<pid>/stat` alan 22 (`PidStat.start`, zaten ayrıştırılıyor). Liste ve her
  eylem bu çifti taşır; başlangıç zamanı okunamayan süreç **korumalıdır** (R§6).
- **Gönderim:** `pidfd_open(pid)` → `/proc/<pid>/stat` yeniden okunur, `start` aynı değilse `Gone` → `pidfd_send_signal`.
  pidfd açıldıktan sonra pid yeniden kullanılamaz; yarış kapanır. `ENOSYS` (çok eski çekirdek) → yeniden okuma +
  `kill(2)` yedeği (dar yarış, bilinen). `ESRCH` → `Gone` (başarı sayılır: süreç zaten çıkmış). `EPERM` → `NotOwned`.
- **Sonlandır = SIGTERM, süre sonunda SIGKILL** (koordinatör kararı, D14): SIGTERM gönderilir; `KILL_GRACE_MS = 5000`
  sonra aynı kimlik hâlâ yaşıyorsa (pidfd `poll` okunabilir değil) SIGKILL. Satır arada "Kapanması bekleniyor…",
  yükseltmede "Zorla sonlandırıldı" gösterir. **Zorla sonlandır** doğrudan SIGKILL'dir.
- **Onay:** Ubikit'in kendi süreçleri dışındaki her sonlandırma onaylıdır (D14). Ubikit'in pencereleri
  (`ubikit-scratchpad`, `ubikit-shelf`, `ubikit-settings`) sinyalle değil `AppActivator::quit` ile kapatılır (kaydederek;
  Aşama 6 §27) ve onay istemez; `ubikitd` korumalıdır.
- **Korumalı süreçler** (`PROTECTED`, D28): pid ≤ 1; çekirdek iş parçacıkları (pid 2 ya da ppid 2); `ubikitd`'nin
  kendisi; kullanıcı `systemd` yöneticisi; `gnome-shell` (Wayland'de oturumu bitirir), `Xwayland`,
  `gnome-session-binary`/`gnome-session-ctl`/`gnome-session-init-worker`, `dbus-daemon`/`dbus-broker`/`dbus-broker-launch`,
  `gdm*`, `systemd-*`; başlangıç zamanı okunamayanlar. Korumalı satırın eylemleri yoktur, ipucu "Bu süreç oturumun
  çalışması için gerekli." **Uyarılı ama izinli:** `pipewire`, `pipewire-pulse`, `wireplumber` ("Ses birkaç saniye
  kesilir."), `gsd-*` ("GNOME bu hizmeti kendisi yeniden başlatır."), `xdg-desktop-portal*`.
- **Ağaç:** ppid tablosundan en derin torunlar önce, en çok `TREE_LIMIT = 4096` süreç (Vorssaint birebir); ağaçta korumalı
  bir süreç varsa ağaç eylemi kapalıdır.
- **Uygulamanın tamamı:** süreçlerin cgroup'u `app-…-<rastgele>.scope` ya da `snap.<snap>.<app>.scope` ise kullanıcı
  systemd yöneticisinde `KillUnit(scope, "all", SIGTERM)` (yetki yok), 5 s sonra hâlâ varsa `KillUnit(scope, "all",
  SIGKILL)`. Onay metni gruptaki süreç sayısını söyler (Terminal sekmeleri `vte-spawn-*.scope` gibi aynı uygulamanın
  ayrı scope'larıdır; uygulamanın tüm scope'ları hedeflenir ve sayı metinde görünür, R§10.7).
- **Sistem servisi:** cgroup `/system.slice/<ad>.service` (ya da `…/<ad>@<örnek>.service`) olan, sahibi başka kullanıcı
  ya da kök olan süreçte "Servisi durdur" → sistem veri yolunda `StopUnit(<ad>, "replace")`, ileti bayrağı
  `ALLOW_INTERACTIVE_AUTHORIZATION` (systemd'nin kendi polkit istemi). Korumalı birimler (`PROTECTED_UNITS`, D28):
  `dbus*.service`, `systemd-*.service`, `gdm*.service`, `display-manager.service`, `polkit.service`,
  `user@*.service`, `user-runtime-dir@*.service`, `getty@*.service`, `accounts-daemon.service`, `ubikit*`.
- **"Sistem İzleyicisi'nde aç":** `gnome-system-monitor -p` (kuruluysa; `launcher::spawn_scoped`, oturumun dili ile).

### 3.4 Paket işleri (`features/pkg_job.rs`, R§4, R§10.5)

- Özellik başına **tek iş** (D18); ikincisi `Failed("Başka bir paket işlemi sürüyor.")`. Özellikler arası kuyruk yoktur:
  PackageKit işlemleri kendisi sıralar (`waiting-for-lock` durumu "Başka bir paket işleminin bitmesi bekleniyor…"
  olarak gösterilir), snapd çakışmayı `snap-change-conflict` ile reddeder (metne çevrilir, §20).
- Ortak iş durumu (`job`): `{id, backend: "apt"|"snap"|"flatpak", action: "install"|"remove"|"update"|"refresh"|
  "autoremove"|"remove_revision", names: [s], phase, percent: u|null, message: s|null, cancellable: b, log_lines: u}`.
  `phase`: `preparing` → (`simulating`) → `authorizing` → `downloading` → `installing`|`removing`|`updating` →
  `finishing` → `done`|`failed`|`cancelled`. Bitmiş iş durumda 8 s (başarı), 6 s (iptal), 20 s (hata) kalır, sonra
  `job: null` (Vorssaint birebir, R§4; tek atımlık `Scheduler` belirteci).
- **Günlük:** işin arka uç iletileri (PackageKit `Package`/`Status`, snapd görev özetleri, Flatpak CLI satırları) bellekte
  en çok 200 satır tutulur; yalnızca `job_log {id}` yanıtında döner, diske ve günlüğe (journal) yazılmaz (D40).
- **İptal:** PackageKit `Cancel()` (`preparing`/`authorizing`/`downloading`'de; kurulum başladıysa PackageKit
  reddedebilir — o zaman "Bu aşamada iptal edilemez."), snapd `POST /v2/changes/<id> {"action":"abort"}` (yalnız
  `Do`/`Doing` görevleri iptal olur), Flatpak alt sürecine SIGTERM (yalnız indirme sırasında).
- Gözetimsiz geçişler iş başlatmaz (§3.1).

### 3.5 Büyük listeler ve durum sinyalleri (D16)

`FeatureStateChanged` oturum veri yolundaki her dinleyiciye gider (Aşama 6 §16). Bu yüzden süreç listeleri, port
listeleri, arama sonuçları, temizlik öğeleri, kalıntılar ve güncelleme satırları **durumda yer almaz**: durum yalnızca
özet sayılar, aşama, `rev`/kimlikler ve iş durumu taşır; listeler açık sorgu eylemlerinin (`list`, `items`, `results`,
`installed`, `details`) **yanıtında** döner. Böylece sinyaller küçük kalır (≤ 2 KB) ve dosya yolu, paket adı ya da
süreç adı yayınlamaz.

### 3.6 Zamanlama (`ubikit_core::schedule`, R§1, R§2.4, R§5)

- Tek atımlık zamanlayıcı (`features/timer.rs::Scheduler`, belirteçli); özellik kapalıyken ya da sıklık `off` iken hiçbir
  şey yaşamaz. Yeniden hesap: özellik başlarken, ayar değişince, `logind` `PrepareForSleep(false)` (Aşama 6
  `desktop/logind.rs`) ve `/etc/localtime` değişimi (`gio::FileMonitor`, bağın kendisi; saat dilimi). Boşta yoklama
  yoktur (D26).
- Zamanlayıcı ateşlenince duvar saati hedefle karşılaştırılır; erken ise (saat geri alındı) yeniden kurulur. Saat ileri
  alındıysa çalışma, monotonik süre dolunca (geç) olur — bilinen fark.
- Kaçırılan çalışma (makine kapalı/uykudaydı): temizlikte 120 s, güncelleme denetiminde 180 s sonra; **ilk
  etkinleştirmede telafi yok** (Vorssaint birebir). Kullanıcı o sırada elle bir oturumdaysa (tarama sürüyor ya da sonuçlar
  açık) 600 s ertelenir.

## 4. Prototip kapıları

Yalnızca davranışı belirleyen gerçek bilinmeyenler kapıyla kapatılır; Aşama 5/6'da kanıtlanmış desenler (PackageKit
akışı, `gio trash`, bildirim eylemleri, D-Bus etkinleştirmeli uygulama çıkışı, `gio::AppInfo::all`) kapı değildir.
**Hiçbir kapı gerçek makinede yıkıcı bir şey çalıştırmaz** (koordinatör kararı, D12): yalnız salt okunur çağrılar,
`SIMULATE` bayrağı + `interactive=false`, var olmayan nesneye yöneltilmiş yetkili istek ve sahte arka uçlar
kullanılır. Prototipler `tools/proto/` altında kalır, `make install`'a ve `make check`'e girmez. Her kapı önce
değişmezlik kanıtı alır (`sha256sum /var/lib/dpkg/status`, `ls -l --time-style=full-iso /var/lib/apt/lists
/var/cache/apt/archives`, `GET /v2/snaps?select=all` gövdesinin özeti, `GET /v2/changes?select=all` sayısı) ve
sonda aynısının değişmediğini gösterir. Sonuç kapı görevinin commit'inde bu bölüme ve §27'ye tek satırla yazılır
("G1 sonucu: başarılı/başarısız — kanıt: …"). Kapılar uygulama sırasındaki ilgili dalganın **ilk görevidir** (§24).

### 4.1 G1 — PackageKit salt okunur sondası (8.3'ün ilk görevi)

Prototip `tools/proto/pk-probe.py` (`python3 -I`, `gi.repository.Gio`, sistem veri yolu). Her işlemde
`SetHints(["interactive=false", "locale=C"])`; çağrılanlar yalnızca: Manager `BackendName`, `Roles`, `Filters`
özellikleri, `GetPackages`, `SearchNames`, `Resolve`, `GetDetails`, `GetUpdates`, `GetUpdateDetail`,
`GetTimeSinceAction`. `RefreshCache` **çağrılmaz** (sistem durumunu değiştirir).

**Ölçütler (hepsi kaydedilir; 1–3 geçmeli):**

1. Süzgeç ve bilgi sabitleri (`pk-enum.h`): `installed` = `1<<2`, `~installed` = `1<<3`, `~devel` = `1<<5`, `gui` =
   `1<<6`, `newest` = `1<<16`, `arch` = `1<<18`, `application` = `1<<24`; bilgi `installed` = 1, `available` = 2,
   `low` = 3, `enhancement` = 4, `normal` = 5, `bugfix` = 6, `important` = 7, `security` = 8, `blocked` = 9. Gerçek
   PackageKit'te `SearchNames(installed, ["bash"])` yalnız `info = installed`, `~installed` yalnız `available` döndürür;
   `newest|arch` ile ad başına tek satır.
2. Manager `Filters` bit alanı `application`'ı (ve `gui`'yi) içeriyor mu; içeriyorsa `SearchNames(application|newest|arch,
   ["gimp"])` / `["inkscape"]` / `["vlc"]` uygulama paketlerini döndürür ve `lib*`, `*-dev`, `*-common`, `*-data`
   paketlerini döndürmez (sayılar süzgeçli/süzgeçsiz kaydedilir).
3. Paket kimliğinin `data` alanı: kurulu paketlerde ve kurulu olmayanlarda biçimi (ör. `installed:<köken>` /
   `<köken>`); kökenin `o=`/`a=` (Origin/Suite) çıkarmaya yetip yetmediği kaydedilir. `GetUpdates(none)` bu makinede
   boş olabilir; boşsa biçim yalnız `GetPackages(~installed|newest)` ile görülür ve güncelleme yolu sahte ile sınanır.
4. `GetTimeSinceAction(refresh-cache)` değeri (R§10.6'da −1) ve rol sayısal değeri kaydedilir.
5. Değişmezlik kanıtı (§4 girişi) ve hiçbir polkit isteminin görünmemesi (göz).

**Sonuçlar** (`ubikit_core::packages::pk` sabitleri; Rust testleri sabitleri bu sonuçla sabitler):

| Sonuç | Uygulama |
|---|---|
| 2 geçti | "Yalnız uygulamalar" araması = PackageKit `application\|newest\|arch` süzgeci (`APPS_FILTER = Pk`) |
| 2 başarısız (süzgeç yok ya da kütüphaneleri döndürüyor) | **Yedek:** uygulama kümesi DEP-11 kataloğundan (`/usr/share/swcatalog/yaml/*.yml.gz`, `gio::ZlibDecompressor`; `Type: desktop-application` belgelerinin `Package:` adları) çıkarılır, `SearchNames(newest\|arch)` sonucu bu kümeyle süzülür (`APPS_FILTER = Dep11`); küme ilk aramada bir kez okunur, dosyaların `mtime`'ı değişince yenilenir |
| 3: köken `data`'da var | apt güncellemesinin kökeni paket kimliğinden okunur (`ORIGIN = PkData`) |
| 3: köken yok | **Yedek:** güncellenecek paketler için tek bir `apt-cache policy <p…>` (LC_ALL=C) çağrısı, aday sürümün `release o=…,a=…` satırları (`ORIGIN = AptPolicy`) |
| 1 başarısız | Sabitler gerçek değerlere düzeltilir ve testler yeniden sabitlenir (kapı görevi sürer) |

### 4.2 G2 — PackageKit `SIMULATE` yetkisiz mi? (G1'den hemen sonra)

Aynı prototip, `SetHints(["interactive=false", …])` ile: (a) `InstallPackages(ONLY_TRUSTED|SIMULATE, [kurulu olmayan
küçük bir paket, ör. hello])`; (b) `RemovePackages(ONLY_TRUSTED|SIMULATE, [kurulu bir uç paket], allow_deps=true,
autoremove=true)`; (c) güncelleme varsa `UpdatePackages(ONLY_TRUSTED|SIMULATE, [ilk güncelleme])`.

**Geçme ölçütleri:** her çağrı `Package` sinyalleri (bilgi `installing`/`removing`/`updating`…) ve `Finished(success)`
üretir; `ErrorCode(not-authorized)` yok; `interactive=false` olduğu için istem açılamaz, yetki gerekseydi çağrı
`not-authorized` ile biterdi; değişmezlik kanıtı aynı (`/var/cache/apt/archives` dahil: simülasyon indirmez).

**Sonuçlar:** Geçti → önizlemeler PackageKit `SIMULATE` ile (`PREVIEW = PkSimulate`). Başarısız (`not-authorized`
ya da arka uç simülasyonu desteklemiyor) → **yedek:** önizlemeler `apt-get -s -q -o Debug::NoLocking=1
install|remove --autoremove|install --only-upgrade <paketler>` (LC_ALL=C; `Inst`/`Remv`/`Conf` satırları) ile
(`PREVIEW = AptGetSimulate`); kullanıcıya görünen akış aynıdır. Her iki yolda da önizleme kurulumdan önce zorunludur
(§10.4, §11.3).

### 4.3 G3 — snapd etkileşimli yetkisi (8.3 snap şeridinin ilk görevi; **(elle)**)

Prototip `tools/proto/snapd-auth.py` (`/run/snapd.socket` üzerinde HTTP/1.1). Tek yazma isteği **var olmayan** bir
snap'e yöneltilir; hiçbir koşulda bir şey değişmez:

1. `POST /v2/snaps/ubikit-nonexistent-probe {"action":"remove"}` başlıksız → hemen 401/403 (durum ve `result.kind`
   kaydedilir), istem yok.
2. Aynısı `X-Allow-Interaction: true` ile → polkit istemi görünür (göz); **(elle)** kullanıcı "İptal"e basar → 401/403,
   `kind` kaydedilir (`auth-cancelled` beklenir).
3. **(elle, isteğe bağlı)** 2 tekrarlanır, kullanıcı kimliğini doğrular → 404 `snap-not-found`; `GET /v2/snaps` ve
   `GET /v2/changes?select=all` öncekiyle aynı (yeni değişiklik yok).
4. Salt okunur: `GET /v2/snaps?select=all` devre dışı revizyonları (`status != "active"`, `revision`, `installed-size`)
   ve `GET /v2/find?select=refresh` biçimi kaydedilir (R§10.1 bunları zaten gördü; biçim sahte sunucunun fikstürü olur).

**Sonuçlar:** 2 (ve varsa 3) geçti → snap yazmaları `X-Allow-Interaction: true` + snapd'nin polkit'iyle
(`SNAP_WRITES = Interactive`). 2 başarısız (istem görünmüyor, başlık yok sayılıyor) → **yedek:** Ubikit snap yazma
eylemi sunmaz; snap satırlarında kur/kaldır/güncelle yerine "Uygulama Merkezi'nde aç" (`snap://<ad>`,
`snap-store`) görünür, temizleyicinin eski snap sürümleri grubu bilgi satırına döner ve kopyalanacak komut
`sudo snap remove --revision=<N> <ad>` gösterilir (`SNAP_WRITES = AppCenter`). Ayar sayfalarındaki metinler sabitle
seçilir.

### 4.4 G4 — GNOME ekran görüntüsü klasörü ve adları (8.7'nin ilk görevi)

Salt okunur: `gresource extract /usr/lib/gnome-shell/libshell-14.so /org/gnome/shell/ui/screenshot.js` →
`_('Screenshots')`, `_('Screenshot from %s')`, `time.format('%Y-%m-%d %H-%M-%S')`, `suffixes()` (`''`, `-1`, `-2`, …),
`.png` doğrulanır (bu doküman yazılırken görüldü). Shell'in ileti yerel ayarı `/proc/<gnome-shell pid>/environ`'dan
(`LANGUAGE` → `LC_ALL` → `LC_MESSAGES` → `LANG`; kendi kullanıcımızın süreci, okunabilir) bulunur;
`gnome-shell.mo` `/usr/share/locale-langpack/<dil>/LC_MESSAGES/` ve `/usr/share/locale/<dil>/LC_MESSAGES/`'te aranır
(Aşama 6 §27'nin saf `.mo` okuyucusunun Rust karşılığı `ubikit_core::mo`, yalnızca iki msgid için).

**Geçme ölçütleri:** (1) beş öğe kaynakla aynı; (2) yerel ayar ve `.mo` arama algoritması bu makinede `("Screenshots",
"Screenshot from ")` verir (Türkçe `.mo` kurulu değil → İngilizce msgid); (3) `~/Pictures/Screenshots`'taki
dosyalardan desene uyanların **sayısı** kaydedilir (adlar yazılmaz; kullanıcı verisi) ve kullanıcının yeniden
adlandırdığı dosyalar desene uymaz; (4) **(elle, isteğe bağlı)** PrtSc ile alınan yeni bir ekran görüntüsü desene uyar.

**Sonuçlar:** Geçti → "Unutulmuş ekran görüntüleri" kategorisi (§12.2) çalışma zamanında hesaplanan
`(klasör, önek)` çiftleriyle (o anki Shell dili + her zaman İngilizce msgid) (`SCREENSHOTS = true`); vektör
`tests/vectors/screenshot-names.json` (en + kapıda doğrulanabilen diller). Başarısız (biçim farklı ya da klasör
belirlenemiyor) → kategori hiç gösterilmez (`SCREENSHOTS = false`; ayar satırı `screenshot-age-days` da gizlenir).
Aşama 7'nin ekran görüntüsü özelliği kendi klasörünü tanımlayınca o aşamada aynı kurala eklenir (D44).

G4 sonucu: başarılı — kanıt: beş öğe (+ `-${i}` son eki) kaynakla aynı; yerel ayar `LANG=en_US.UTF-8` (`LANGUAGE`,
`LC_ALL`, `LC_MESSAGES` boş); .mo yok (`en_US`, `en`; langpack ve `/usr/share/locale`) → `("Screenshots", "Screenshot
from ")`; desene uyan 74, uymayan 5; klasör + dconf parmak izi önce/sonra aynı; ölçüt 4 (elle, isteğe bağlı)
kullanıcıda bekliyor; `SCREENSHOTS = true`.

Yerel ayar adayları bilerek geniştir: `shell_locales` gettext'in seçtiği tek yerel ayarı değil, `LANGUAGE` listesini
ve `LC_ALL`, `LC_MESSAGES`, `LANG`'ın hepsini verir; her ek (klasör, önek) çifti yine o dilin klasöründe GNOME'un
birebir adını ister, Görev 36 listeyi daraltmaz.

### 4.5 Kapı olmayan açık noktalar: güvenli varsayılanlar

| Araştırmada "doğrulanmalı" | Karar | Neden kapı değil |
|---|---|---|
| apt arka ucunun `RemovePackages`'ta yapılandırma dosyalarını arındırıp arındırmadığı (R§10.1) | Her deb kaldırma onayında Vorssaint metni "Configuration files may remain on the system." → "Yapılandırma dosyaları sistemde kalabilir."; ayarı kalmış (`rc`) paketler temizleyicide sayı bilgi satırı (§12.6) | Metin iki durumda da doğru; davranışı değiştirmez. Kabulde gözlenir (§25/17) |
| snapd'nin kaldırmada `~/snap/<ad>`'ı silmesi (R§10.1) | Kaldırma bitince `~/snap/<ad>` **yeniden denetlenir**: hâlâ varsa kaldırıcı onu işaretli bir kalıntı satırı olarak sunar (yeni onay, Çöp'e); yoksa "snapd kullanıcı verisini kaldırdı (anlık görüntüsü snapd'de 31 gün saklanır)" notu | Çalışma zamanı denetimi iki durumu da güvenle karşılar; çift silme olmaz |
| `Meta.Window` `is-alive` zamanlaması (R§10.7) | Yapılmaz (D5) | Özellik kapsam dışı |
| Flatpak CLI çıktı biçimleri (R§10.1, yerelde yok) | `--columns=` ile sütun seçimi ve sekme ayrımlı çıktı; sahte CLI fikstürleri belge biçimini taşır; Flatpak kuruluysa kabulde isteğe bağlı doğrulama (§25/23) | Yerelde sınanamaz (kullanıcı kararı: sahte CLI ile test, D4) |
| snapd `remove` + `revision`'ın yalnız o revizyonu silmesi | İstekten hemen önce `GET /v2/snaps/<ad>` ile revizyonun etkin (`revision` alanı) **olmadığı** doğrulanır; etkinse istek gönderilmez | Ek ön koşul güvenli; snapd etkin revizyonu zaten reddeder |
| systemd `StopUnit`'in etkileşimli istemi | `ALLOW_INTERACTIVE_AUTHORIZATION` bayrağı (systemctl'in yolu); kabulde istem açılır, kullanıcı "İptal"e basar (§25/9) | Kanıtlanmış desen (systemctl) |

## 5. Mimari

### 5.1 Bölünme

```
┌──────────────────────────── gnome-shell (eklenti, GJS) ─────────────────────────────┐
│ panel/cleaner-card.js     tara · özet · "Gözden geçir…" (ayarlar sayfasına)          │
│ panel/uninstaller-card.js uygulama ara · seç → ayarlar sayfasında tara               │
│ panel/packages-card.js    paket ara · sonuç → ayarlar sayfasında ayrıntı             │
│ panel/updates-card.js     güncelleme özeti · "Şimdi denetle" · "Göster…"             │
│ panel/ports-card.js       kendi portları · satır içi onaylı "Sonlandır"              │
│ launcher/launcher-model.js RUN += cleaner, package_manager, uninstaller (barındırılan)│
└─────────┬───────────────────────────────────────────────────────▲─────────────────┘
          │ Invoke / GetState / OpenSettings (session bus)        │ FeatureStateChanged (özet)
┌─────────▼───────────────────────────────────────────────────────┴─────────────────┐
│ ubikitd (Rust)                                                                     │
│  port_manager · kill_process ── desktop/signals.rs (pidfd), desktop/units.rs       │
│  app_updates · package_manager · uninstaller · cleaner ── features/pkg_job.rs      │
│        │                    │                    │                                │
│  desktop/packagekit.rs   desktop/snapd.rs     desktop/flatpak.rs   desktop/trash.rs │
│  (system bus)            (/run/snapd.socket)  (flatpak CLI)        (gio trash)     │
│  metrics/procfs.rs (süreçler, /proc/net, kendi fd'leri) · desktop/logind.rs         │
└───▲────────────────────────────────────────────────────────────────────────────────┘
    │ Invoke/GetState (liste sorguları yanıtta)
┌───┴──────────────────────────────────────────────┐
│ ubikit-settings: 6 sayfa (§17), ColumnView'li     │
│ süreç/port listeleri, temizlik/kaldırma inceleme │
└──────────────────────────────────────────────────┘
```

İlkeler:

- **Arayüz Shell'de ve ayarlar uygulamasında, tercih/veri/seçim daemon'da** (Aşama 6 D2). Eklenti ayar okumaz/yazmaz
  (yalnızca Aşama 6'daki üç salt okunur istisna); her değişiklik D-Bus eylemiyle daemon'un `ctx.set`'inden geçer.
- **Silme, kaldırma ve paket değişikliği onayı yalnızca ayarlar penceresinde** verilir; orada her öğe yoluyla/adıyla
  listelidir (D15). Shell kartları tarar, özetler ve ilgili ayarlar sayfasını açar (`OpenSettings(<id>)`); tek istisna
  port kartında **tek bir kendi sürecini** satır içi onayla sonlandırmaktır (Vorssaint panel görünümü, düşük risk).
- **Olay güdümlü, yoklama yok:** süreç listesi yalnız sayfa görünür ve pencere odaktayken 3 s'de bir istenir (istemci
  ister, daemon 3 s önbellekler); port listesi yalnız açılışta ve "Yenile"de; temizleme ve güncelleme zamanlayıcıları
  tek atımlıktır (§3.6).
- **Büyük listeler yanıtta, sinyalde değil** (§3.5).

### 5.2 Veri akışları

**Port yöneticisi:** sayfa/kart açılınca `Invoke(port_manager, list)` → daemon `/proc/net/tcp{,6}` (+ `udp{,6}`)
okur, kendi süreçlerinin `/proc/<pid>/fd` bağlarını `socket:[inode]` → pid eşler, soket birimlerini systemd'den sorar
→ yanıtta satırlar. "Sonlandır" → onay → `kill {pid, start, inode, signal: "term"}` → §3.3 akışı → `_killed` →
yanıt/yeniden liste.

**Süreç sonlandır:** sayfa görünür ∧ odakta → 3 s'de bir `list` → daemon `SystemSource::processes(cpu+memory)` +
`ProcessMeter` (CPU payı iki örnek arasından) + `app_of` grupları → yanıt. Eylem → onay → `kill`/`kill_tree`/
`kill_name`/`kill_app`/`restart`/`stop_service` → sonuç `_killed`; satırlar istemcide hemen düşer, 0,5 s sonra gerçek
listeyle uzlaşılır (R§6).

**Uygulama güncellemeleri:** "Şimdi denetle" → `check {refresh: true}` → apt `RefreshCache(false)` → `GetUpdates`
(+ köken, G1) ∥ snapd `GET /v2/find?select=refresh` ∥ (Flatpak) `flatpak remote-ls --updates --app` → `_checked`
→ durumda sayılar; sayfa `list` ile satırları alır → seçim → `update {ids, rev, confirmed: true}` → arka uç başına sırayla
iş (apt `UpdatePackages`, snap toplu `refresh`, Flatpak `update`) → `_job` olayları → bitince yeniden denetim.

**Paket yöneticisi:** arama alanı (300 ms debounce, ≥ 2 karakter) → `search {query, kind, all_packages}` → `{search_id}`
→ arka uçlar paralel → `_search` → durumda `search: {id, phase: "done", count}` → `results {search_id}`. Kur/kaldır →
`preview {ref, action}` → (G2 yolu / snapd ayrıntısı) → `_preview` → onay penceresi ek paketleri gösterir →
`install|remove {ref, preview_id, confirmed: true}` → iş.

**Kaldırıcı:** uygulama seçimi (arama, sürükle-bırak, Shell kartı) → `select {ref}` → kaynak çözümü + kalıntı taraması +
(deb) kaldırma önizlemesi → `_scanned` → `items` → seçim → `remove {rev, confirmed: true, warning_ack?}` → uygulama açıksa
kapat → paket arka ucu / AppImage dosyaları Çöp'e → kalıntılar yeniden doğrulanıp Çöp'e → `done`.

**Temizleyici:** `scan` → kategoriler sırayla iş parçacığı havuzunda (`gio::spawn_blocking`, iptal bayrağı) → her
kategori bitince `_scan_progress` (durumda grup toplamları) → `results` → seçim (`set_checked`/`set_group`) →
`clean {rev, confirmed: true}` → Çöp boşaltma (seçiliyse, önce) → başlangıç öğelerinin durdurulması → Çöp'e taşımalar
→ eski snap sürümleri / artık paketler (iş) → `done`. Otomatik temizlik aynı yolu yalnız güvenli ön seçimle ve
yetkisiz çalıştırır.

### 5.3 Çekirdek (`ubikit-core`) eklemeleri (8.0, hepsi saf ve birim testli)

```
crates/ubikit-core/src/
  catalog.rs          altı girdi implemented; side/energy/support/ad/açıklama düzeltmeleri (§2)
  settings.rs         yeni sabitler + schema_defaults(), u32_range(), str_choices() (§13)
  schedule.rs         Frequency {Off, Daily, Weekly}; next_run(now, freq, hour, minute, weekday, tz) ;
                      missed_run(last, now, freq) → Option<delay>; ilk etkinleştirmede telafi yok;
                      interval_due(last_check, now, every) (güncellemeler); Vorssaint CleanerSchedule birebir
  procs_kill.rs       Identity {pid, start}; PROTECTED / protected_reason(sample); warn_reason();
                      tree(pid, ppid_table) → en derin önce, TREE_LIMIT = 4096; same_name(name);
                      KILL_GRACE_MS = 5000; RECONCILE_MS = 500; LIST_CACHE_MS = 3000; RESTART_WAIT_MS = 10000;
                      service_unit(cgroup) → Option<String>; PROTECTED_UNITS; app_scopes(cgroups, app_key)
  procs_list.rs       Row/Group modeli; group(rows) (`monitor::procs::app_of` ile), sort(rows, column),
                      filter(rows, query: ad ya da tam PID); passwd satırı ayrıştırıcı (uid → ad)
  sockets.rs          /proc/net/tcp|tcp6|udp|udp6 ayrıştırıcısı → Listener {proto, addr, port, uid, inode};
                      LISTEN = 0A (tcp), bağlantısız 07 (udp); hex adres (LE, IPv4-mapped IPv6);
                      all_interfaces(addr); browser_url(addr, port) (`*`/0.0.0.0 → 127.0.0.1, :: → [::1]);
                      fd_target_inode("socket:[N]")
  review.rs           Item/Kind, CRITICAL, may_trash(kayıt, şimdiki meta) (§3.2), seçim + rev, toplamlar
  apps/
    desktop.rs        .desktop ayrıştırma (glib::KeyFile değil, saf satır ayrıştırıcı: Exec/TryExec/Icon/Name/
                      NoDisplay/Hidden/StartupWMClass/X-SnapInstanceName/X-Flatpak/X-Ubikit-AppImage);
                      exec_program(Exec) (env atamaları ve alan kodları atılır; mutlak yol ya da ad)
    source.rs         Source {Deb{package}, Snap{name}, Flatpak{id, installation}, UbikitAppImage{path}, User,
                      Unknown}; classify(desktop_path, keys, dpkg_owner) (R§10.1 tablosu)
    leftovers.rs      kimlik adayları (uygulama kimliği, masaüstü dosyası adı, paket, Exec taban adı,
                      StartupWMClass, snap adı, Flatpak kimliği, normalize Name ≥ 4); match(name) → Exact|Related|None;
                      GENERIC_TOKENS; claimed_by_other(name, diğer_kurulu_kimlikler)
    protect.rs        reddedilecek uygulamalar/paketler (§11.2)
  packages/
    pk.rs             PackageKit sabitleri (bayraklar, süzgeçler, bilgi, durum, hata adları; G1), paket kimliği
                      "ad;sürüm;mimari;data" ayrıştırıcı, APPS_FILTER, ORIGIN, PREVIEW (G1/G2 sonuçları)
    apt_text.rs       apt-get -s çıktısı (Inst/Remv/Conf), apt-cache policy release satırı, apt-config dump
                      (Allowed-Origins, Origins-Pattern, Package-Blacklist, Periodic), extended_states, dpkg-query
                      -S / -W çıktıları — hepsi LC_ALL=C metni
    unattended.rs     auto_installed(origin, config, os_release) (§9.2, D34)
    dep11.rs          DEP-11 YAML belgelerinden desktop-application paket adları (satır tarayıcı)
    model.rs          Ref ("apt:<ad>", "snap:<ad>", "flatpak:<kurulum>:<kimlik>"), Pkg {ref, name, summary, version,
                      installed_version, backend, kind: App|Runtime|Package|Base}, UpdateRow, Rules (atla/denetleme)
    snapd.rs          snapd JSON yanıt türleri (serde) + hata `kind` → metin
    flatpak.rs        flatpak CLI sekme ayrımlı çıktıları
  cleaner/
    policy.rs         güvenli/diğer önbellek ad listeleri, gizli önekler, geliştirici önbellek yolları,
                      çalışan uygulama ↔ önbellek adı eşlemesi (§12.2)
    screenshots.rs    (klasör, önek) desenleri, default_name(name, önek) (G4), yaş kuralı
    startup.rs        autostart .desktop ve kullanıcı .service öksüzlük kuralı (iki sinyal)
  mo.rs               iki msgid için en küçük .mo okuyucusu (G4)
```

- `ubikit_core::monitor::procs::ProcSample`'a `start: Option<u64>` alanı eklenir (`#[serde(default)]`; aynı `stat`
  okumasından, ek maliyet yok); Aşama 2 tüketicileri etkilenmez.
- Türkçe/ad içeren her saf fonksiyon UTF-8 güvenlidir; yol karşılaştırmaları bayt düzeyindedir (`OsStr`), ekranda
  `display()` kayıplı gösterimdir.

### 5.4 Servis (`ubikitd`) modülleri

```
crates/ubikitd/src/
  desktop/
    mod.rs          Desktop'a yeni portlar: Apt (PackageKit genişletmesi), Snaps, Flatpaks, Units, Signals;
                    mevcut: Trash, DesktopLauncher (trash, launch_desktop_file), ActionNotifier, SessionEvents,
                    AppActivator
    packagekit.rs   §6.1: genel işlem koşucusu (CreateTransaction → SetHints → yöntem → sinyal akışı) ve
                    okuma/yazma yöntemleri; Aşama 5 InstallFiles yolu bu koşucuya geçer, davranışı aynı
    snapd.rs        §6.2: Unix soketi üzerinde HTTP/1.1 (gio::SocketClient + UnixSocketAddress), JSON, change izleme
    flatpak.rs      §6.3: gio::Subprocess sarmalayıcısı, ikili keşfi
    units.rs        §6.5: kullanıcı ve sistem systemd yöneticisi (KillUnit, StopUnit, GetUnit, soket birimleri)
    signals.rs      §3.3: pidfd_open / pidfd_send_signal / poll (libc), kill(2) yedeği
    fake.rs         FakeDesktop'a: sahte apt/snap/Flatpak/systemd/sinyal betikleri ve çağrı kaydı (§15.8)
  metrics/procfs.rs SystemSource'a proc_net(kind) ve own_socket_inodes() eklenir; processes() start doldurur
  features/
    pkg_job.rs      §3.4 ortak iş durumu/günlüğü/iptali (özellik başına bir örnek)
    proc_actions.rs §3.3 sonlandırma akışı (TERM → süre → KILL, uzlaşma) — port_manager ve kill_process ortak,
                    kill_process kurulu olmasa da çalışır (D10)
    app_index.rs    §6.4 masaüstü uygulaması dizini (XDG dizinleri, dpkg-query -S toplu, snap/Flatpak/AppImage)
    port_manager.rs  kill_process.rs  app_updates.rs  package_manager.rs  uninstaller.rs  cleaner.rs
```

- Uzun işler `glib::spawn_future_local` + zaman uyumsuz D-Bus/gio; disk yürüyüşleri ve büyük metin ayrıştırma
  `gio::spawn_blocking` ile glib iş parçacığı havuzunda (D23; yeni sürekli iş parçacığı yok), sonuçlar `_` önekli iç
  eylemlerle döner (Aşama 2 D26).
- Alt süreçler (`apt-get -s`, `apt-cache policy`, `apt-config dump`, `dpkg-query`, `flatpak`) `gio::Subprocess` ile,
  ortam `LC_ALL=C`, `LANGUAGE=` (ayrıştırma için; D42), zaman aşımı 30 s (`flatpak install/update`'te yok; iptal
  edilebilir), stdout en çok 16 MiB. Hiçbiri kabuk üzerinden çalışmaz; argümanlar dizi olarak verilir; paket adları
  önce `^[a-z0-9][a-z0-9+.-]*$` (apt), snap adı `^[a-z0-9-]{1,40}$`, Flatpak kimliği ters DNS deseniyle doğrulanır.
- Gerçek/sahte seçimi: `UBIKIT_DESKTOP_FAKE=1` → `FakeDesktop` (tüm yeni portlar); birim testleri için ayrıca
  `UBIKIT_PK_BUS` (özel veri yolunda sahte PackageKit), `UBIKIT_SNAPD_SOCKET` (sahte snapd soketi), `UBIKIT_FLATPAK`
  (sahte CLI yolu) — yalnızca `cfg(test)` ve D-Bus entegrasyon testlerinin başlatıcısı ayarlar (§21).

### 5.5 Eklenti dosyaları

```
extension/ubikit@furkan.github.io/
  panel/
    cleaner-card.js  uninstaller-card.js  packages-card.js  updates-card.js  ports-card.js   (registerToolCard)
    app-mgmt-model.js   saf: kart metinleri, boyut biçimi (GLib.format_size eşdeğeri), satır içi onay durum makinesi,
                        arama debounce, port satırı biçimi
    tools-model.js      TOOL_CARDS += 'cleaner', 'uninstaller', 'packages', 'updates', 'ports'
  launcher/launcher-model.js   RUN += cleaner, package_manager, uninstaller (hosted)
  launcher/hosted.js           üç kartın barındırılan sürümleri (aynı sınıflar, closeMenu = paneli kapat)
  icons/ ubikit-cleaner-symbolic.svg  ubikit-uninstaller-symbolic.svg  ubikit-packages-symbolic.svg
         ubikit-updates-symbolic.svg  ubikit-ports-symbolic.svg
  stylesheet.css      .ubikit-appmgmt-*
```

### 5.6 Ayarlar uygulaması bileşenleri

```
crates/ubikit-settings/src/
  port_manager.rs  kill_process.rs  app_updates.rs  package_manager.rs  uninstaller.rs  cleaner.rs   (§17)
  app_mgmt/
    columns.rs      gtk::ColumnView + gio::ListStore yardımcıları (süreç ve port tabloları, sıralayıcılar)
    confirm.rs      adw::AlertDialog tabanlı onaylar (body-use-markup = false), ikinci onay
    review_list.rs  temizlik/kalıntı grupları: adw::ExpanderRow + onay kutulu satırlar, > 200 öğede gtk::ListView
    job_banner.rs   ortak iş şeridi (aşama, yüzde, İptal, "Ayrıntılar" günlüğü)
    size.rs         glib::format_size
```

## 6. Paket arka uçları ve sistem portları

### 6.1 PackageKit (`desktop/packagekit.rs` genişlemesi, R§10.1)

- **Koşucu:** Aşama 5 `run`'ı genelleşir: `transaction(method, args, hints, events) -> Result<(), String>`; sinyal
  aboneliği yöntem çağrısından önce (mevcut desen), `PropertiesChanged` (`Percentage`, `Status`), `Package(info, id,
  summary)`, `Details(map)`, `UpdateDetail(…)`, `ItemProgress(id, status, percent)`, `RequireRestart(type, id)`,
  `ErrorCode`, `Finished`. Olaylar `PkEvent`'e eklenir: `Package{info, id, summary}`, `Details{…}`,
  `UpdateDetail{…}`, `RequireRestart{kind}`, `Status(u32)`.
- **İpuçları:** `interactive=true` yalnızca kullanıcı eyleminden doğan yazma işlemlerinde; okuma ve gözetimsiz
  işlemlerde `interactive=false` (istem asla açılmaz; yetki gerekseydi `not-authorized`). `locale=`: Ubikit dili `tr`
  ise `tr_TR.UTF-8`, `en` ise `en_US.UTF-8`, `system` ise oturumun `LANG`'ı (Aşama 6 §27 ile tutarlı;
  `ubikit_core::language`).
- **Okuma yöntemleri** (yetki yok): `GetPackages(filter)`, `SearchNames(filter, terms)`, `Resolve(filter, names)`,
  `GetDetails(ids)`, `GetUpdates(filter)`, `GetUpdateDetail(ids)`, `GetTimeSinceAction(role)`.
- **Yazma yöntemleri:** `InstallPackages(ONLY_TRUSTED, ids)`, `RemovePackages(ONLY_TRUSTED, ids, allow_deps, autoremove)`,
  `UpdatePackages(ONLY_TRUSTED, ids)`, `RefreshCache(false)`; önizlemeler aynı yöntemlerin `| SIMULATE` sürümleri
  (G2). İmzasız depo paketi (`package-install-untrusted`) bu aşamada kurulmaz: `ONLY_TRUSTED` dışı çağrı yoktur.
- **Hata adları** (`error_name`, Aşama 5 tablosuna ek): `no-network`, `package-not-installed`, `dep-resolution-failed`,
  `package-not-found`, `transaction-error`, `no-space-on-device`, `cannot-remove-system-package`,
  `package-download-failed`, `cancelled-priority`, `not-supported`. Sayısal değerler `pk-enum.h`'den alınır ve G1'de
  gerçek PackageKit'e karşı değil (yazma yöntemi çağrılmaz) sahte PackageKit testleriyle sabitlenir; bilinmeyen
  numara `error-<n>` kalır (Aşama 5 kuralı) ve kullanıcıya PackageKit'in `details` metni "Tamamlanamadı: {}" ile
  gösterilir (çevrilmez).
- **PackageKit yoksa** (`org.freedesktop.PackageKit` sistem veri yolunda etkinleştirilebilir adlar arasında yok): apt
  arka ucu **gizli** (D19); etkinleştirme hatası ya da çağrı hatası ise satırda ileti "PackageKit yanıt vermiyor: {}".

### 6.2 snapd (`desktop/snapd.rs`, R§10.1)

- Bağlantı: `gio::SocketClient` → `gio::UnixSocketAddress("/run/snapd.socket")` (testte `UBIKIT_SNAPD_SOCKET`),
  istek başına yeni bağlantı, `Connection: close`, HTTP/1.1, yanıt `Content-Length` ya da `chunked`; gövde en çok
  16 MiB; zaman aşımı okumada 10 s, mağaza çağrılarında (`/v2/find`) 8 s.
- **Okuma:** `GET /v2/snaps` (kurulu; `apps[].desktop-file`, `type`, `version`, `revision`, `publisher`,
  `tracking-channel`, `hold`, `installed-size`), `GET /v2/snaps?select=all` (devre dışı revizyonlar), `GET /v2/snaps/<ad>`,
  `GET /v2/find?q=<s>` (mağaza araması, ağ), `GET /v2/find?name=<ad>` (ayrıntı: `confinement`, `publisher.validation`,
  `channels`, `download-size`), `GET /v2/find?select=refresh` (bekleyen yenilemeler), `GET /v2/changes/<id>`.
- **Yazma** (G3'e bağlı; `X-Allow-Interaction: true`): `POST /v2/snaps/<ad>` `{"action":"install","channel":"stable"
  [,"classic":true]}`, `{"action":"remove"}`, `{"action":"remove","revision":"<N>"}`; `POST /v2/snaps`
  `{"action":"refresh","snaps":[…]}`; `POST /v2/changes/<id>` `{"action":"abort"}`. 202 yanıtının `change` kimliği
  1 s aralıkla `GET /v2/changes/<id>` ile izlenir (`status`: `Do|Doing|Done|Error|Abort|Hold|Undone`, görevlerin
  `progress.done/total` toplamı → yüzde, `summary` → ileti/günlük). İzleme yalnız iş sürerken yaşar.
- **Hata `kind` → metin** (`packages::snapd`): `snap-not-found`, `snap-change-conflict` ("Bu snap için başka bir
  işlem sürüyor."), `snap-needs-classic` (classic onayı olmadan kurulamaz), `auth-cancelled`/`login-required` →
  "Yetki verilmedi; hiçbir şey değişmedi.", `snap-refresh-inhibited`/`app-busy` ("Uygulama açık; kapatınca
  güncellenecek."), ağ hataları ("Snap Store'a ulaşılamadı."); diğerleri snapd'nin `message`'ı "Tamamlanamadı: {}".
- **snapd yoksa** (soket yok ya da bağlantı reddi `ENOENT`/`ECONNREFUSED`): snap arka ucu gizli (D19).

### 6.3 Flatpak (`desktop/flatpak.rs`, R§10.1, D4)

- **Keşif:** `glib::find_program_in_path("flatpak")` (testte `UBIKIT_FLATPAK`); özellik başlarken ve `refresh_env`'de.
  Yoksa Flatpak **hiçbir yüzeyde yoktur** (tür seçicisinde seçenek, rozet, satır, arama anahtar sözcüğü yok); kalıntı
  taraması `~/.var/app/*`'ı ve `~/.local/share/flatpak`'ı "Flatpak kurulu değil" kesin sinyaliyle değerlendirir
  (§12.2).
- **Okuma:** `flatpak list --app --columns=application,name,version,branch,origin,installation,size`,
  `flatpak list --runtime --columns=…` (gruplu gösterim), `flatpak remote-ls --updates --app --columns=application,
  version,branch,origin` (`--user` ve `--system` ayrı), `flatpak search --columns=application,name,description,version,
  remotes <s>`, `flatpak remote-info <uzak> <kimlik>`, `flatpak info --show-location <kimlik>` (kaldırıcı).
- **Yazma:** `flatpak install --noninteractive --<kurulum> <uzak> <kimlik>`, `flatpak uninstall --noninteractive
  --<kurulum> <kimlik>` (veri silmeden; `~/.var/app/<kimlik>` kaldırıcıda Ubikit tarafından gözden geçirilip Çöp'e),
  `flatpak update --noninteractive --<kurulum> <kimlik…>`. Sistem kurulumunda yetkiyi flatpak-system-helper polkit'le
  ister (istem oturumun polkit ajanında); kullanıcı kurulumunda yetki yoktur. İlerleme stdout satırlarından (yüzde
  deseni bulunursa), yoksa belirsiz.
- Sahte CLI (`tests/fakes/flatpak`, sh betiği): `UBIKIT_FAKE_FLATPAK_FIXTURE` JSON'undan yanıt verir, yazma
  komutlarını yalnız `UBIKIT_FAKE_FLATPAK_LOG`'a kaydeder; hiçbir şey kurmaz (§21).

### 6.4 Masaüstü uygulaması dizini (`features/app_index.rs`, `ubikit_core::apps`, R§10.1)

- XDG kuralıyla `applications/` dizinleri: `$XDG_DATA_HOME` (`~/.local/share`), sonra `$XDG_DATA_DIRS` sırası
  (Ubuntu'da `/usr/share/ubuntu`, `/usr/local/share`, `/usr/share`, `/var/lib/snapd/desktop`, varsa
  `~/.local/share/flatpak/exports/share` ve `/var/lib/flatpak/exports/share`). Aynı masaüstü kimliğinde ilk bulunan
  kazanır; `Hidden=true` gizler; `NoDisplay=true` olanlar listeye girmez (ama kalıntı adayı kimliklerinde kullanılır).
- Kaynak: `X-SnapInstanceName` → snap; `X-Flatpak` ya da Flatpak `exports` yolu → Flatpak; `X-Ubikit-AppImage` ya da
  `ubikit-appimage-*.desktop` (Aşama 5 §12.5) → Ubikit AppImage; `/usr/…` altındakiler için tek toplu
  `dpkg-query -S <yol…>` (LC_ALL=C; bulunamayan yol için ayrıca `Exec` programının yolu sorulur) → deb; bulunamayan
  `/usr` dosyası → `Unknown` ("Kaynağı bilinmiyor"); `~/.local/share/applications` altındaki diğerleri → `User`.
- Dizin isteğe bağlı kurulur (kaldırıcı listesi, temizleyici kalıntı taraması, kill_process uygulama adları), 60 s
  önbelleklenir, `applications/` dizinleri değişirse (yalnız kurulan dizinlere `FileMonitor`, özellik çalışırken)
  geçersizlenir.

### 6.5 systemd (`desktop/units.rs`)

- Kullanıcı yöneticisi (oturum veri yolu, `org.freedesktop.systemd1`, `NO_AUTO_START`): `KillUnit(ad, "all", sinyal)`,
  `GetUnit`/`Unit.ActiveState`, `Unit.ControlGroup`, `ListUnitsByPatterns([], ["app-*.scope", "snap.*.scope"])`,
  `DisableUnitFiles([ad], false)` + `Reload` (temizleyicinin öksüz kullanıcı servisleri, §12.2), `StopUnit`.
- Sistem yöneticisi (sistem veri yolu): `GetUnit(ad)` → `Unit.Id`, `Description`, `ActiveState`; soket birimleri
  `ListUnitsByPatterns(["active"], ["*.socket"])` → her biri için `Socket.Listen` (`a(ss)`: tür, adres) ve
  `Unit.Triggers`; `StopUnit(ad, "replace")` `ALLOW_INTERACTIVE_AUTHORIZATION` bayrağıyla. Okumalar yetki istemez.
- Sonuç `job` yolu `JobRemoved` sinyaliyle beklenir (en çok 30 s); `result` `done` dışındaysa ileti.

## 7. `port_manager` (Port yöneticisi)

### 7.1 Vorssaint → Ubikit eşlemesi (R§7, R§10.8)

| Vorssaint | Varsayılan | Ubikit | GSettings (`io.github.furkan.Ubikit.port-manager`) |
|---|---|---|---|
| `lsof -iTCP -sTCP:LISTEN` (yalnız kendi süreçleri, "Your listening ports") | — | `/proc/net/tcp{,6}` `0A` + kendi `/proc/<pid>/fd` eşlemesi; **başkalarınınki de görünür** (sahip kullanıcı, varsa soket birimi), salt okunur (D7) | — |
| Yalnız TCP | — | TCP; UDP isteğe bağlı anahtar (bağlantısız `07` soketler; mDNS/DNS gürültüsü) | `show-udp (b)` false |
| Port'a, sonra ada göre sıralı; "Filter by port, process, or PID"; "%d open" | — | Aynı (+ kullanıcı adına) | — |
| "All interfaces" rozeti + ipucu | — | Aynı (`0.0.0.0`, `::`, `*`) | — |
| Copy port / PID / address:port; TCP'de "Open in browser" | — | Aynı (`browser_url`; oturumun dili ve başlatma bağlamıyla açılır) | — |
| Kill / Force Kill, yalnız Kill Process kuruluysa | — | Sonlandır (TERM → 5 s → KILL) / Zorla sonlandır, **`kill_process` olmadan da** (D10) | — |
| Başlangıç zamanı liste boyunca aynı olmalı | — | `(pid, start)` + soket inode'unun hâlâ o süreçte olması | — |
| Yenileme açılışta ve "Refresh" ile | — | Aynı (zamanlayıcı yok) | — |
| `panelUtilityPortManager` true | — | Araçlar sekmesi kartı | `show-in-panel (b)` true |
| Varsayılan kurulu değil | — | Kurulum isteğe bağlı (Ubikit kuralı) | — |

### 7.2 Liste (`list`)

1. `SystemSource::proc_net("tcp"|"tcp6"[, "udp"|"udp6"])` → `sockets::parse` → dinleyenler (TCP `0A`; UDP `07` ve
   uzak adres sıfır). Aynı `(proto, addr, port, inode)` bir kez.
2. Kendi süreçleri: `SystemSource::own_socket_inodes()` — uid'i bizimki olan her `/proc/<pid>/fd/*` bağı okunur,
   `socket:[N]` → `inode → (pid, start, comm)`; çok süreçli paylaşımda (fork sonrası) en küçük pid "sahip", diğer pid'ler
   `also` listesinde.
3. Başkalarınınki: `uid` → kullanıcı adı (`/etc/passwd`, `procs_list::passwd`; yoksa "uid N"); sistem soket
   birimlerinin `Listen` adresleri port/adresle eşleşirse `unit` (ör. `cups.socket`).
4. Satır: `{proto, address, port, all_interfaces, inode, uid, user, own, pid?, start?, name?, also?, unit?, service?}`
   (`service` = soketin `Triggers` birimi). Sıra: port, sonra ad.
5. Hiçbir satır yokken: "Dinleyen port yok." Okuma hatası (izin, `/proc` yok) → `Failed` metni, eski liste istemcide
   kalır (R§6: başarısız okuma iyi listeyi silmez).

### 7.3 Eylemler

- **Sonlandır / Zorla sonlandır** (yalnız `own`): onay başlığı "“%s” sonlandırılsın mı?" (Vorssaint "Terminate %@?"),
  gövde "Bu, PID %2$d sonlandırılarak %1$d portunu kapatır." (Vorssaint "This closes port %d by terminating PID %d."),
  düğmeler "İptal" / "Sonlandır" (yıkıcı). `kill {pid, start, inode, signal, confirmed: true}`: daemon kimliği ve
  inode'un hâlâ o süreçte olduğunu yeniden doğrular (yoksa `Failed("Port artık bu sürece ait değil.")`), sonra
  `proc_actions` akışı (§3.3). Ubikit'in kendi süreci portu tutuyorsa (normalde yok) korumalı kuralı geçerlidir.
- **Başkasının portu:** eylem yok; `unit` biliniyorsa "Servisi durdur" → onay "“%s” durdurulsun mu?" + "Bu portu
  kapatmak için systemd servisi ve soketi durdurulur. Yönetici parolanız istenebilir." → `stop_service {unit,
  confirmed: true}` → önce `service` (varsa) sonra soket birimi `StopUnit` (tek istem: `auth_admin_keep`).
  `PROTECTED_UNITS` için düğme yok. "Sistem İzleyicisi'nde aç" her başkası satırında (pid bilinmese de).
- **Kopyala:** port, PID, `adres:port` (IPv6 köşeli parantezle) — istemci tarafında, daemon'a gitmez.
- **Tarayıcıda aç** (yalnız TCP): `http://<browser_url>/`; istemci açar (ayarlar `language::launch::open_uri`,
  eklenti `Gio.AppInfo.launch_default_for_uri` + `global.create_app_launch_context`).

### 7.4 Yüzeyler

Ayarlar sayfası (§17.2) ve Araçlar sekmesi kartı (§16.2: en çok 6 kendi portu + satır içi onaylı Sonlandır, "Tümünü
göster…"). Hızlı panelde yoktur (Vorssaint hızlı araçlarında yok, `ITEMS`'te yok).

## 8. `kill_process` (Süreç sonlandır)

### 8.1 Vorssaint → Ubikit eşlemesi (R§6, R§10.7)

| Vorssaint | Varsayılan | Ubikit | GSettings (`io.github.furkan.Ubikit.kill-process`) |
|---|---|---|---|
| `ps -eo pid,ppid,pcpu,rss,comm` | — | `/proc` (Aşama 2 `ProcSource::processes`, `start` dahil); tüm kullanıcılar | — |
| Sütunlar Process / CPU / Memory / PID; başlığa tıklayınca sıralama; varsayılan CPU azalan | CPU ↓ | Aynı; ek "Kullanıcı" sütunu (başkasının süreci) | `sort-column (s)` `cpu` |
| "Filter by name" (ad ya da tam PID); "Processes: %d" | — | Aynı | — |
| "Group related processes" | açık | Aynı; sorumlu uygulama = cgroup uygulama anahtarı (`app_of`); grup CPU/bellek toplamı | `group-related (b)` true |
| — | — | "Yalnızca benim süreçlerim" (GNOME Sistem İzleyicisi'nin varsayılanıyla aynı kavram; Vorssaint hepsini gösterir) | `only-mine (b)` false (D30) |
| 3 s önbellek; yalnız sayfa açık ∧ pencere odakta 3 s'de bir | — | Aynı (`LIST_CACHE_MS`, istemci zamanlayıcısı yalnız görünür ∧ odakta) | — |
| Kill (SIGTERM / `terminate()`), Force Kill (SIGKILL) | — | Sonlandır = SIGTERM → 5 s → SIGKILL (D14, D27); Zorla sonlandır = SIGKILL | — |
| Kill All "%@", Kill Process Tree (en derin önce, 4096) | — | Aynı | — |
| — | — | **Uygulamayı sonlandır** (tüm scope'lar, kullanıcı systemd `KillUnit`) | — |
| Restart (yalnız paketli uygulama; 10 s) | — | Yalnız masaüstü dosyası bilinen uygulama grubu: kapat → çıkışı bekle (≤ 10 s) → masaüstü dosyasıyla aç | — |
| Copy PID / Copy Path | — | Aynı (yol yalnız kendi süreçlerinde, `/proc/<pid>/exe`) | — |
| Korumalılar (kernel_task, launchd, WindowServer…) | — | §3.3 `PROTECTED` (D28) | — |
| `EPERM` → tek yönetici istemi | — | Başkasının süreci salt okunur; sistem servisinde "Servisi durdur" (systemd istemi), her başkası satırında "Sistem İzleyicisi'nde aç" (D7) | — |
| Komut Çubuğu entegrasyonu | — | Yok (§1) | — |
| Beta, varsayılan kurulu değil | — | Kurulum isteğe bağlı | — |

### 8.2 Liste (`list`)

- `SystemSource::processes(ProcWant{cpu: true, memory: true})` (Aşama 2 okuyucusu; RSS; PSS yalnız Aşama 2'nin kendi
  ilk 30'u için, burada kullanılmaz) → `ProcessMeter::update` (CPU payı; ilk çağrıda ya da 30 s'den eski örnekte
  `cpu: null` → "Ölçülüyor…", Aşama 2 kuralı).
- Satır: `{pid, start, ppid, uid, user, name, cpu, rss, app_key, app_name, own, ubikit, protected, warn, service}`.
  `name` = `comm` (15 karakter); kendi süreçlerinde `/proc/<pid>/cmdline`'ın ilk öğesinin taban adı daha uzunsa o
  (ör. `gnome-text-editor`). `app_name` Aşama 2 `MetricsHub::app_name` yolu (`gio::AppInfo::all`, önbellekli).
  `service` = `procs_kill::service_unit(cgroup)` (yalnız `system.slice` altı).
- Gruplar (`procs_list::group`): anahtar `app:<kimlik>` olanlar bir grup; `exe:`/`kernel` gruplanmaz (tek satır).
  Grup satırı CPU/bellek toplamı, süreç sayısı; açılınca süreçler.
- Yanıt `{measured, count, rows, groups}`; sıralama ve süzgeç istemcide (`ubikit_core::procs_list`, ayarlar crate'i de
  çekirdeği kullanır). Satırlar en çok 5 000 (aşılırsa CPU'ya göre ilk 5 000 + "ve %d süreç daha").
- Yenileme: istemci 3 s'de bir `list` çağırır yalnızca sayfa görünür ∧ pencere `is-active`; daemon 3 s içinde gelen ikinci
  çağrıya önbellekten yanıt verir. Sayfa kapanınca/odağı kaybedince çağrı yok → daemon `release_processes()` (Aşama 2).

### 8.3 Eylemler ve onaylar (R§6)

| Eylem | Koşul | Onay (başlık / gövde) | Daemon |
|---|---|---|---|
| Sonlandır | `own ∧ ¬protected` | "“%s” sonlandırılsın mı?" / "Kaydedilmemiş değişiklikler kaybolabilir. Süreç 5 saniye içinde kapanmazsa zorla sonlandırılır." | `kill {pid, start, signal: "term"}` |
| Zorla sonlandır | aynı | "“%s” zorla sonlandırılsın mı?" / "Süreç kendini kapatma fırsatı bulamaz; kaydedilmemiş değişiklikler kaybolur." | `kill {…, signal: "kill"}` |
| “%s” süreçlerinin hepsini sonlandır | aynı adda ≥ 2 kendi süreci | "Tüm “%s” süreçleri sonlandırılsın mı?" / "%d süreç sonlandırılacak." | `kill_name {name, pids: [[pid, start]…]}` |
| Süreç ağacını sonlandır | çocuğu var ∧ ağaçta korumalı yok | "%s ve tüm alt süreçleri sonlandırılsın mı?" / "%d süreç sonlandırılacak." | `kill_tree {pid, start}` |
| Uygulamayı sonlandır | grup `app:` ∧ scope bulundu | "“%s” uygulaması tamamen kapatılsın mı?" / "Bu uygulamanın %d süreci (tüm pencereleri ve sekmeleri) kapanacak." | `kill_app {app_key}` |
| Yeniden başlat | grup `app:` ∧ masaüstü dosyası var ∧ ¬protected | "“%s” yeniden başlatılsın mı?" / "Uygulama kapatılıp yeniden açılır; kaydedilmemiş değişiklikler kaybolabilir." | `restart {app_key}` |
| Servisi durdur | `service` var ∧ birim korumalı değil | "“%s” servisi durdurulsun mu?" / "Servisi durdurmak ona bağlı programları da etkileyebilir. Yönetici parolanız istenebilir." | `stop_service {unit}` |
| Sistem İzleyicisi'nde aç | `¬own` ∧ `gnome-system-monitor` var | — | `open_system_monitor {}` |
| PID'i kopyala / Yolu kopyala | her satır / `own` | — | istemci |

- Tüm yıkıcı eylemler `confirmed: true` ister (yoksa `InvalidArgs`); Ubikit'in kendi pencereleri (`ubikit: true`)
  onaysızdır ve `AppActivator::quit` ile kapanır (§3.3).
- `warn` olan satırların onay gövdesine uyarı cümlesi eklenir (ör. "Ses birkaç saniye kesilir.").
- **Yeniden başlat:** uygulama GApplication ise `AppActivator::quit(app_id)` (kaydederek); değilse ya da 10 s'de
  çıkmazsa `KillUnit(scope, "all", SIGTERM)`; tüm scope'lar `UnitRemoved` (ya da süreçler yok) olunca en çok
  `RESTART_WAIT_MS = 10000` içinde `DesktopLauncher::launch_desktop_file(<masaüstü dosyası>)` (Aşama 5; oturumun dili).
  Süre dolarsa açma yapılmaz, `Failed("“%s” 10 saniye içinde kapanmadı; yeniden açılmadı.")`.
- Sonuçlar `_killed {action, done: [[pid, start]], gone, failed: [{pid, reason}]}` ile; istemci başarılı satırları hemen
  düşürür ve `RECONCILE_MS = 500` sonra listeyi yeniden ister. Hata: "Süreç sonlandırılamadı" / "Süreç zaten çıkmış
  olabilir ya da ek yetki gerektiriyor." (Vorssaint "Couldn’t Kill Process").

### 8.4 Yüzeyler

Yalnız ayarlar sayfası (§17.3). Kart, hızlı panel öğesi ve kısayol yoktur (Vorssaint). Ayarlar penceresi kapalıyken
özelliğin hiçbir maliyeti yoktur (`energy = idle`).

## 9. `app_updates` (Uygulama güncellemeleri)

### 9.1 Vorssaint → Ubikit eşlemesi (R§5, R§10.6)

| Vorssaint | Varsayılan | Ubikit | GSettings (`io.github.furkan.Ubikit.app-updates`) |
|---|---|---|---|
| Kaynaklar: Homebrew cask / App Store / çevrimiçi katalog; her biri ayrı açılır | hepsi açık | Kaynaklar: **apt** (PackageKit), **snap** (snapd), **Flatpak** (kuruluysa); arka uç yoksa gizli; ayrı açma anahtarı yok (D19) | — |
| Uygulama başına satır | — | apt **tek açılır satır** "Sistem güncellemeleri (N, M güvenlik)"; snap ve Flatpak uygulama başına (D9) | — |
| Yeni bulgular işaretli; "Update %d"; "Select all"/"Clear" | — | Aynı (apt satırı tek seçim birimidir) | — |
| "Skip version %@" / "Don’t check this app" (paket kimliğine bağlı JSON kurallar) | — | snap/Flatpak satırlarında aynı; kimlik `snap:<ad>`, `flatpak:<kimlik>`; apt'de kural yok (D32) | `skipped-versions (as)`, `ignored (as)` |
| "Check incomplete" — "The online check could not be completed. Other results are still shown." | — | Arka uç başına aynı ileti ("Denetim tamamlanamadı" + hangi kaynak) | — |
| "Check in the background" Off / Every day / Every week | Off | Aynı (D9) | `background-check (s)` `off` |
| Kaçırılan denetim 180 s; bir yüzey açılınca son denetim 10 dk'dan eskiyse yeniden | — | Aynı (yüzey açılışında yeniden denetim yalnız okuma: apt önbelleği yenilenmez) | — |
| Bildirim: yalnız arka plan, yalnız duyurulmamış; "One app has a newer version." / "%@ apps have a newer version." | açık | Aynı; yalnız snap/Flatpak ve unattended-upgrades'in kurmayacağı apt güncellemeleri (D9, D34); duyurulanlar durum dosyasında (D33) | `notify (b)` true |
| `panelUtilityAppUpdates` | true | Araçlar sekmesi kartı | `show-in-panel (b)` true |

### 9.2 Denetim

- **apt:** "Şimdi denetle" → `RefreshCache(false)` (yetki yok, ağ; `interactive=true` gerekmez) → `GetUpdates(none)`.
  Arka plan ve yüzey açılışı denetimi `RefreshCache` **çağırmaz** (apt-daily günde iki kez yeniler, R§10.6). Her satır:
  `{name, from, to, kind: security|important|normal|bugfix|enhancement|low|blocked, origin}`. `blocked` (aşamalı
  dağıtım ya da tutulan paket) satırları "Bekletiliyor" notlu, güncellemeye katılmaz. Grup başlığı: "Sistem
  güncellemeleri (%d, %d güvenlik)" (`ngettext`; güvenlik 0 ise "Sistem güncellemeleri (%d)"); açılınca paketler (ad,
  eski → yeni sürüm, tür rozeti), yalnız bilgi.
- **unattended-upgrades sınıflandırması** (`packages::unattended::auto_installed`, D34): `apt-config dump` (LC_ALL=C,
  denetim başına bir kez) → `APT::Periodic::Unattended-Upgrade` ≠ "0" ise u-u etkin; `Unattended-Upgrade::Allowed-Origins`
  (`<köken>:<arşiv>`; `${distro_id}`/`${distro_codename}` `/etc/os-release` `ID` (büyük harfli, `Ubuntu`) ve
  `VERSION_CODENAME` ile açılır) ve `Origins-Pattern` (`o=…,a=…,n=…,l=…,c=…` alt kümesi) ile güncellemenin kökeni (G1:
  paket kimliği ya da `apt-cache policy`) eşleşirse ve paket `Package-Blacklist`'te (tam ad) değilse "otomatik
  kurulacak". Köken belirlenemezse güvenli yedek: yalnız `kind = security` otomatik sayılır. u-u etkin değilse hiçbiri
  otomatik değildir. Sayfada otomatik olanlar "Ubuntu bunu kendisi kuracak" rozetiyle gösterilir; yine de elle
  güncellenebilir.
- **snap:** `GET /v2/find?select=refresh` → `{name, from: kurulu sürüm, to, revision, publisher, held: (snaps
  listesinde `hold`), running: (uygulama scope'u var)}`; `held` → "Bekletildi" notu, seçili gelmez.
- **Flatpak:** `remote-ls --updates --app` (`--user` ve `--system`), `{id, name, from, to, installation}`.
- Kaynaklar paralel; her biri kendi `error`'unu taşır; biri başarısızsa diğerleri gösterilir. `last_check` yalnız en az
  bir kaynak başarılıysa güncellenir.
- **Kurallar:** `skipped-versions` öğesi `<kimlik>=<sürüm>` (o sürüm atlanır, daha yenisi yine çıkar);
  `ignored` öğesi `<kimlik>` (kural silinene kadar denetlenmez). En çok 256 öğe; geçersiz/yinelenen okurken atılır
  (Aşama 2 §5.3 kuralı). apt satırına kural uygulanmaz; güvenlik güncellemesini atlama seçeneği yoktur.

### 9.3 Güncelleme

- `update {ids, rev, confirmed: true}`: `ids` ⊆ son listenin kimlikleri (`apt` tek kimliktir); `rev` uyuşmazsa
  Vorssaint geçersiz onay iletisi. Sıra: apt → snap → Flatpak, sırayla tek iş (§3.4).
  - apt: `UpdatePackages(ONLY_TRUSTED, bekletilmeyen tüm güncelleme kimlikleri)`; önce önizleme (G2) — ek kurulacak/
    kaldırılacak paket varsa onay penceresinde listelenir ve bir paket kaldırılacaksa ikinci onay. Polkit
    `system-update` (`auth_admin_keep`, tek parola).
  - snap: toplu `POST /v2/snaps {"action":"refresh","snaps":[…]}`; çalışan uygulamada snapd yenilemeyi ertelerse satır
    "Uygulamayı kapatınca güncellenecek" (R§10.6).
  - Flatpak: `flatpak update --noninteractive --<kurulum> <kimlik…>`.
- Onay (ayarlar): başlık "%d güncelleme kurulsun mu?" (`ngettext`), gövde seçili kaynakların özeti + "Sistem
  güncellemeleri için yönetici parolanız istenebilir."; düğmeler "İptal" / "Güncelle".
- `RequireRestart` (PackageKit) ya da `/var/run/reboot-required` (Ubuntu bayrağı, herkes okuyabilir) → durumda
  `reboot_required: true`; sayfada bilgi satırı "Güncellemeleri tamamlamak için yeniden başlatın." + "Yeniden
  başlat…" → `gnome-session-quit --reboot` (GNOME'un kendi onay iletişimi; Ubikit yeniden başlatmaz, D47).
- Bitince kaynaklar yeniden denetlenir (apt önbelleği yenilenmeden).

### 9.4 Arka plan denetimi ve bildirim

- `background-check = daily|weekly` iken tek atımlık zamanlayıcı: `last_check + 1 gün|7 gün`; geçmişse (kaçırılan)
  180 s sonra; ilk etkinleştirmede telafi yok (`schedule::interval_due`). Kapalıyken zamanlayıcı yok.
- Arka plan geçişi yalnız okur (`RefreshCache` yok, yetki yok). Yeni bulgular = `{kimlik@hedef sürüm}` kümesinden
  `notified` (durum dosyası, §14) dışında kalanlar; apt'den yalnız **otomatik kurulmayacak** olanlar sayılır (snap ve
  Flatpak hepsi). `notify` açık ∧ yeni bulgu > 0 → bildirim: başlık "Uygulama güncellemeleri", gövde "Bir uygulamanın
  yeni sürümü var." / "%d uygulamanın yeni sürümü var." (Vorssaint), eylem `show` → "Göster" (ayarlar sayfası).
  Duyurulanlar `notified`'a eklenir (en çok 512; artık listede olmayanlar budanır).
- Çift bildirim önleme notu (sayfada bilgi satırı): "Ubuntu güvenlik güncellemelerini kendisi kurar; Yazılım
  Güncelleyici apt güncellemelerini ayrıca bildirir. Ubikit yalnızca bunların dışında kalanları duyurur."
- Bir yüzey (ayarlar sayfası ya da kart) açıldığında `last_check` 10 dk'dan eskiyse okuma denetimi (`check {refresh:
  false}`).

## 10. `package_manager` (Paket yöneticisi)

### 10.1 Vorssaint → Ubikit eşlemesi (R§4, R§10.5)

| Vorssaint (`homebrew`) | Varsayılan | Ubikit | GSettings (`io.github.furkan.Ubikit.package-manager`) |
|---|---|---|---|
| Kurulu liste (`brew info --installed`) | — | apt + snap + (Flatpak) kurulu listeleri (§10.2) | — |
| "Group dependencies": kökler + "No longer needed" | açık | Kökler = elle kurulanlar; "Artık gerekmeyenler" = `apt-get -s autoremove` adayları; snap tabanları ve Flatpak runtime'ları ayrı gruplar | — |
| Tür seçimli arama "All / Formulae / Casks" | All | "Tümü / apt / Snap / Flatpak" (Flatpak yalnız kuruluysa) | `search-kind (s)` `all` |
| — | — | apt'de varsayılan **yalnız uygulamalar** + "Tüm paketler" anahtarı (koordinatör kararı, D6; G1) | `all-packages (b)` false |
| Ayrıntı: sürüm, en son, tür, web sitesi, popülerlik | — | apt `GetDetails` (özet, açıklama, lisans, boyut, URL); snap yayıncı + doğrulama rozeti, `confinement`, kanal, indirme boyutu; Flatpak `remote-info`. Popülerlik yok | — |
| Install / Uninstall / Update / Update all / Update Homebrew | — | Kur / Kaldır; güncellemeler `app_updates`'te (paket satırında "Güncelleme var" bağlantısı, `app_updates` kuruluysa) | — |
| Her eylem onaylı ("Install with Homebrew?" …) | — | Aynı; onayda önizleme (ek paketler) | — |
| İlerleme evreleri, iptal, akan günlük | — | §3.4 iş modeli ("Ayrıntılar" altında son 200 satır) | — |
| `sudo` çıktısında "Terminal'de aç" | — | Yok: yetki her zaman arka ucun polkit'i (D11) | — |
| Homebrew yoksa kurucu | — | Arka uç yoksa gizli (D19) | — |
| `panelUtilityHomebrew` | true | Araçlar sekmesi kartı + hızlı panelde barındırılan görünüm | `show-in-panel (b)` true |

### 10.2 Kurulu liste (`installed {backend}`)

- **apt:** `GetPackages(installed|newest|arch)`; elle kurulanlar = kurulu ∧ `/var/lib/apt/extended_states`'te
  `Auto-Installed: 1` olmayanlar (herkes okuyabilir; `packages::apt_text::auto_installed_set`). Görünüm: "Uygulamalar"
  (elle kurulan ∧ uygulama kümesinde — G1'in `APPS_FILTER` kuralı) ve "Tüm paketler" açıkken "Diğer elle kurulanlar".
  Otomatik kurulanlar listelenmez (binlerce; R§10.5).
- **Artık gerekmeyenler:** `apt-get -s autoremove` (LC_ALL=C) `Remv` satırları; başlık "Artık gerekmeyenler", alt
  yazı "Bağımlılık olarak kuruldular ama artık hiçbir kurulu paket onlara ihtiyaç duymuyor." (Vorssaint); "Hepsini
  kaldır…" → önizleme → onay → `RemovePackages(ONLY_TRUSTED, ids, allow_deps=false, autoremove=false)`.
- **snap:** `GET /v2/snaps`; `type ∈ {base, core, snapd, os, kernel, gadget}` → "Çekirdek ve tabanlar" grubu (kaldırma
  eylemi yok), diğerleri `app`.
- **Flatpak:** `flatpak list --app`; runtime'lar "Çalışma zamanları" grubunda yalnız bilgi.
- Satır: ad, özet, sürüm, arka uç rozeti ("apt", "Snap", "Flatpak"), varsa "Güncelleme var".

### 10.3 Arama (`search`)

- İstemci 300 ms debounce eder; sorgu en az 2 karakter, en çok 64; daemon yeni aramada eskisini bırakır (yalnız son
  `search_id`'nin sonucu tutulur, eski arka uç yanıtları atılır; Vorssaint `scanToken` deseni).
- apt: `SearchNames(<süzgeç>, [terimler])` — `all_packages = false` → G1 sonucu (`application|newest|arch` ya da
  `newest|arch` + DEP-11 kümesi); `true` → `newest|arch`. Yerel önbellek, ağ yok. Sonuç en çok 200.
- snap: `GET /v2/find?q=<sorgu>` (ağ, 8 s). Sayfada kalıcı not: "Snap araması Snap Store'a gönderilir." (D41).
- Flatpak: `flatpak search` (yerel appstream önbelleği).
- Birleşik sıralama: tam ad eşleşmesi önce, sonra ad öneki, sonra diğerleri; arka uç sırası apt, Snap, Flatpak. Arka
  uç hatası diğerlerini engellemez ("Snap araması tamamlanamadı.").

### 10.4 Kurma ve kaldırma

1. `preview {ref, action: "install"|"remove"}` → `{preview_id}`; sonuç `_preview` → durumda `preview: {id, phase,
   extra_install: [ad], extra_remove: [ad], download_bytes, install_bytes, warning: null|"meta"|"many"|"classic"|
   "essential"}`:
   - apt kur: G2 yolu (`InstallPackages(ONLY_TRUSTED|SIMULATE)` ya da `apt-get -s install`); ek kurulacaklar ve
     (nadiren) kaldırılacaklar.
   - apt kaldır: `RemovePackages(ONLY_TRUSTED|SIMULATE, ids, allow_deps=true, autoremove=true)` ya da `apt-get -s
     remove --autoremove`; kaldırılacaklar arasında meta paket (`Section: metapackages` ya da `ubuntu-desktop*`) varsa
     `meta`, 10'dan fazla ek paket varsa `many`, `Essential: yes`/`Priority: required|important` varsa `essential`
     (bu durumda kaldırma **reddedilir**, §11.2 listesiyle aynı).
   - snap kur: `GET /v2/find?name=` → `confinement = classic` ise `classic`.
   - Flatpak: önizleme yok (runtime ihtiyacı CLI çıktısında görünür).
2. Onay penceresi (`app_mgmt/confirm.rs`): başlık "apt ile kurulsun mu?" / "Snap ile kurulsun mu?" / "Flatpak ile
   kurulsun mu?" (Vorssaint "Install with Homebrew?"), gövde "{ad} indirilip kurulacak. Bağımlılıklar da kurulabilir."
   + ek paket listesi (açılır) + boyut; kaldırmada "apt ile kaldırılsın mı?" + "{ad} kaldırılacak. Yapılandırma
   dosyaları sistemde kalabilir." + kaldırılacaklar listesi. `warning` varsa ek uyarı ve **ikinci onay** ("Yine de
   kaldır"): `meta` "Bu, masaüstünün parçası olan bir meta paketi kaldırır; başka bileşenler de gidebilir.", `many`
   "Bu işlem %d paketi daha kaldırır.", `classic` "Bu snap kısıtsız (classic) kipte çalışır ve sisteminize tam erişebilir."
   Her apt işleminde "Yönetici parolanız istenecek." notu.
3. `install|remove {ref, preview_id, confirmed: true, warning_ack?: true}` → iş (§3.4). `preview_id` son önizleme değilse
   ya da önizleme 10 dk'dan eskiyse `Failed("Bu onay artık geçerli değil. Lütfen yeniden deneyin.")`.
   apt `InstallPackages(ONLY_TRUSTED, [id])` / `RemovePackages(ONLY_TRUSTED, [id], allow_deps=true, autoremove=true)`
   (önizlemede gösterilenle aynı bağımlılık davranışı); snap `install` (`channel: "stable"`, `classic` yalnız
   `warning_ack` ile) / `remove`; Flatpak `install <uzak> <kimlik>` (ilk uygun uzak; varsa `flathub`) / `uninstall`.
4. Bitince ilgili kurulu liste ve arama sonucunun "kurulu" bayrağı yenilenir.

## 11. `uninstaller` (Kaldırıcı)

### 11.1 Vorssaint → Ubikit eşlemesi (R§3, R§10.4)

| Vorssaint | Ubikit |
|---|---|
| "Drag an app here" / "or choose one to scan" / "Choose app…" (aramalı seçici) | Aynı: ayarlar sayfasına `.desktop` ya da `.AppImage` sürükle-bırak (`gtk::DropTarget`, `gdk::FileList`), "Uygulama seç…" (aramalı liste), Shell kartında arama |
| "Nothing is removed without your confirmation." | Aynı |
| Sistem uygulamaları, Vorssaint'in kendisi reddedilir; seçicide yalnız kabul edilecekler | §11.2 koruma listesi; seçicide korumalılar listelenmez |
| Kategoriler Application, Support, Caches, Preferences, Containers, Logs, Saved state, Other | Uygulama (paket/dosyalar), Ayarlar (`~/.config`), Veriler (`~/.local/share`, `~/.var/app`, `~/snap`), Durum (`~/.local/state`), Önbellekler (`~/.cache`), Başlangıç (`~/.config/autostart`), Başlatıcı (`~/.local/share/applications`) |
| exact → işaretli, related → işaretsiz ("Optional, review first") | Aynı (§11.4); elle kurulmuş uygulamada hepsi işaretsiz (D8) |
| Önce uygulamayı kapat, 0,3 s sonra yeniden doğrula | Uygulama açıksa onaylı kapatma (§11.5), sonra yeniden doğrulama (§3.2) |
| Homebrew cask'a devir: "Uninstall with Homebrew?" + "Configuration files may remain on the system." | Kaynağa göre devir (§11.3): PackageKit / snapd / Flatpak; aynı uyarı deb için |
| "This confirmation is no longer valid. Review the current items and confirm again." | Aynı (`rev`, D17) |
| "Move to Trash" / "Uninstall"; "Done!", "%@ removed", "Uninstall another", başarısızlar ("and %d more") | "Çöp'e taşı" (yalnız dosya) / "Kaldır" (paket varsa); "Bitti!", "%s kaldırıldı", "Başka bir uygulama kaldır", ilk 5 başarısız + "ve %d tane daha" |
| `panelUtilityUninstaller` true; hızlı panelde barındırılan | Araçlar sekmesi kartı + hızlı panelde barındırılan görünüm (`show-in-panel`) |

### 11.2 Hedefler ve koruma (`apps::protect`)

- Liste: §6.4 dizinindeki görünür uygulamalar (ad, simge, kaynak rozeti) + Ubikit AppImage'ları
  (`~/Applications/*.AppImage` ∧ `X-Ubikit-AppImage` girdisi).
- **Reddedilenler** (seçicide yok; sürükle-bırakta "Bu uygulama sistemin parçası; kaldırılamaz." ya da gerekçesi):
  deb paketinde `Essential: yes` ya da `Priority: required|important` (`dpkg-query -W -f='${Essential}\t${Priority}'`);
  masaüstünün çekirdeği: `gnome-shell`, `gnome-session*`, `nautilus`, `gnome-control-center`, `gdm3`, `snapd`,
  `ubuntu-desktop*`, `ubuntu-session`, `yaru-theme-*`, `packagekit`, `policykit-1`/`polkitd`, `network-manager`,
  `pipewire*`, `wireplumber`, `systemd*`, `apt`, `dpkg`, `xdg-desktop-portal*`; snap `type ∈ {base, core, snapd, os,
  kernel, gadget}` ve `snapd-desktop-integration`; Flatpak runtime'ları; Ubikit'in kendisi (`ubikit` paketi, Ubikit
  pencereleri). `Unknown` kaynaklı `/usr` uygulamaları reddedilmez ama yalnız ev dizini kalıntıları sunulur (§11.3).

### 11.3 Kaynağa göre kaldırma yolu (koordinatör kararı, D8)

| Kaynak | Uygulama satırı | Yol | Kalıntılar |
|---|---|---|---|
| deb | "{paket} {sürüm} (apt)" + önizleme listesi (§10.4) | PackageKit `RemovePackages(ONLY_TRUSTED, ids, allow_deps=true, autoremove=true)`; her seferinde parola | §11.4, exact işaretli |
| snap | "{ad} (Snap)" | snapd `remove` | `~/snap/<ad>`: "snapd kaldırır" notlu, Ubikit taşımaz; kaldırmadan sonra hâlâ varsa yeni bir onaylı kalıntı satırı (§4.5) |
| Flatpak | "{kimlik} (Flatpak)" | `flatpak uninstall --noninteractive` (veri silmeden) | `~/.var/app/<kimlik>` exact, işaretli, Çöp'e |
| Ubikit AppImage | `~/Applications/<ad>.AppImage` + `ubikit-appimage-<slug>.desktop` + `~/.local/share/icons/ubikit-appimage/<slug>.*` | Üçü de Çöp'e (yetki yok); hepsi exact, işaretli | §11.4 |
| Kullanıcı başlatıcısı (`User`) | `~/.local/share/applications/<x>.desktop` **işaretsiz** | Çöp'e | §11.4, **hepsi işaretsiz**; `Exec` programı `$HOME` altındaysa uygulama klasörü adayı (aşağıda), işaretsiz |
| `Unknown` (`/usr`, paketsiz) | "Kaynağı bilinmiyor; kendi kaldırıcısıyla kaldırın." — paket eylemi yok | yok | §11.4, **hepsi işaretsiz** |

- **Uygulama klasörü adayı** (yalnız `User`/`Unknown`): `exec_program` mutlak yolu `$HOME` altında ise, yolun
  `$HOME`, `~/Applications`, `~/Downloads`, `~/opt`, `~/.local/opt` köklerinden birinin **doğrudan çocuğu** olan atası
  `A`; `A` `CRITICAL` değil, ad belirteci uygulama adı ya da `Exec` taban adıyla related eşleşiyor (§11.4) ve içinde
  bağ izlemeden ölçülen boyut gösterilir. Koşullar tutmazsa yalnız `Exec` dosyasının kendisi (normal dosyaysa) işaretsiz
  aday olur. `$HOME` dışındaki hiçbir şey aday olmaz.
- Ubikit `/usr` altında ya da `$HOME` dışında yalnızca PackageKit/snapd/Flatpak aracılığıyla değişiklik yapar.

### 11.4 Kalıntı taraması (`apps::leftovers`, R§3.2, R§10.4)

- **Kökler** (doğrudan çocuklar): `~/.config`, `~/.local/share`, `~/.local/state`, `~/.cache`, `~/.config/autostart`
  (yalnız `.desktop`), `~/.local/share/applications` (yalnız `.desktop`); kaynağa özgü tam yollar `~/snap/<ad>`,
  `~/.var/app/<kimlik>`.
- **Adaylar:** uygulama kimliği (`org.gnome.TextEditor`), masaüstü dosyası adı (uzantısız), paket adı, snap adı, Flatpak
  kimliği, `Exec` taban adı, `StartupWMClass`, normalize `Name` (küçük harf, boşluk → `-`/boş, ≥ 4 karakter).
- **Exact** (işaretli; `User`/`Unknown`'da işaretsiz): girdi adı (uzantısız, büyük-küçük harf duyarsız) bir adaya
  birebir eşit. Autostart/başlatıcı `.desktop` girdisinde ayrıca `Exec` programı uygulamanınkiyle aynıysa exact.
- **Related** (işaretsiz): girdi adının `-`/`_`/`.`/boşlukla ayrılmış bir belirteci (≥ 4 karakter, `GENERIC_TOKENS`
  dışında) bir adayın belirteciyle eşit; ters DNS biçimli girdi adları yalnız tam kimlikle eşleşir (görünen ad parçasıyla
  sahiplenilmez, Vorssaint kuralı).
- `GENERIC_TOKENS`: `gnome`, `org`, `com`, `io`, `net`, `github`, `gitlab`, `desktop`, `app`, `apps`, `linux`,
  `ubuntu`, `snap`, `flatpak`, `config`, `data`, `cache`, `share`, `local`, `state`, `user`, `files`, `settings`,
  `client`, `editor`, `viewer`, `player`, `tools`, `manager`, `browser`, `electron`, `mozilla`.
- **Başka uygulamanın hakkı:** girdi başka bir kurulu uygulamanın (dizindeki tüm uygulamalar + kurulu snap/Flatpak
  adları) adaylarından biriyle **exact** eşleşiyorsa listeye girmez; related eşleşiyorsa işaretsiz kalır ve "Başka bir
  uygulama da kullanıyor olabilir" notu alır.
- `CRITICAL` (§3.2) ve Ubikit dizinleri asla.
- Satır: göreli yol (`~/.config/foo`), boyut, "Dosyalar'da göster" (Nautilus `ShowItems`, Aşama 5 yolu), related ise
  "İsteğe bağlı, önce gözden geçirin" simgesi.

### 11.5 Kaldırma (`remove {rev, confirmed: true, warning_ack?}`)

1. Geçerlilik: `rev` aynı (değilse Vorssaint metni); deb önizlemesinde `warning` varsa `warning_ack` şart (ikinci onay
   penceresinde "Yine de kaldır").
2. **Uygulama açıksa** (dizindeki uygulama kimliği bir scope'ta, ya da `Exec` programı çalışan bir kendi sürecinin
   `exe`'si): onay penceresi önceden "“%s” açık; kaldırmadan önce kapatılacak. Kaydedilmemiş değişiklikler
   kaybolabilir." satırını gösterir. Akış: `AppActivator::quit(app_id)` (GApplication ise) → 5 s → hâlâ varsa
   `KillUnit(scope, "all", SIGTERM)` → 5 s → `SIGKILL`.
3. Paket yolu (§11.3) bir iş olarak (§3.4); başarısızsa (yetki reddi dahil) **hiçbir kalıntı taşınmaz**, durum
   `failed`.
4. Seçili kalıntılar ve dosya satırları: `review::may_trash` + kalıntının sahibinin hâlâ kurulu olmadığı (paket yolu
   başarılıysa) yeniden doğrulanır → `DesktopLauncher::trash`. Snap için §4.5 yeniden denetimi.
5. Sonuç `done: {package_removed, trashed, trashed_bytes, failed, failures: [{path, reason}] (ilk 5)}`; "Bitti!",
   "%s kaldırıldı" (paket adı ya da toplam boyut), başarısızlar listelenir; "Başka bir uygulama kaldır".

## 12. `cleaner` (Temizleyici)

### 12.1 Vorssaint → Ubikit eşlemesi (R§2, R§10.2)

| Vorssaint | Varsayılan | Ubikit | GSettings (`io.github.furkan.Ubikit.cleaner`) |
|---|---|---|---|
| "Clean up your Mac" + "Scan"; "Scanning…" + taranan grup | — | "Bilgisayarınızı temizleyin" + "Tara"; "Taranıyor…" + grup adı | — |
| Kategoriler sırayla, bulunanlar geldikçe | — | Aynı (§12.2 sırası) | — |
| "Safe cleanup" (işaretli) / "Optional, review first" (işaretsiz) | — | Aynı + üçüncü bölüm "Yalnızca bilgi" (kök gerektirenler, eylemsiz, D3) | — |
| Grup onay kutusu, açılır satırlar, "Reveal in Finder" | — | Aynı ("Dosyalar'da göster") | — |
| "%d of %d selected", "Cancel", "Clean %@" | — | Aynı | — |
| "Done!", "%@ removed", "Items went to the Trash and can be recovered from there." | — | "Bitti!", "%s Çöp'e taşındı", "Öğeler Çöp'e gitti, oradan geri alınabilir. Yer, Çöp boşaltılınca açılır." (D24) | — |
| "Nothing to clean. Your Mac is tidy." | — | "Temizlenecek bir şey yok. Bilgisayarınız derli toplu." | — |
| Otomatik temizlik Off / Daily / Weekly, 09:00, Pazartesi, "Notify when done" | Off | Aynı; hafta günü ISO (1 = Pazartesi, D25) | `schedule (s)` `off`, `schedule-hour (u)` 9, `schedule-minute (u)` 0, `schedule-weekday (u)` 1, `notify-when-done (b)` true |
| Ekran görüntüsü yaşı 7/14/30/60/90, 0 = kapalı | 30 | Aynı (G4'e bağlı) | `screenshot-age-days (u)` 30 |
| Hub açıklamasına WhatsApp eki | — | Yok (D2) | — |
| Panelde barındırılan | — | Araçlar sekmesi kartı + hızlı panelde barındırılan görünüm | `show-in-panel (b)` true |

### 12.2 Kategoriler (sıra = tarama sırası; R§10.2 tablosu)

| # | Grup id (ad) | Bölüm / ön işaret | Nereden | Tür |
|---|---|---|---|---|
| 1 | `startup` (Sahipsiz başlangıç öğeleri) | güvenli, **işaretli** | `~/.config/autostart/*.desktop`: `Exec`/`TryExec` programı yok **ve** aynı kimlikte kurulu masaüstü uygulaması yok (iki sinyal); `~/.config/systemd/user/*.service`: `ExecStart` programı yok **ve** birim etkin değil | trash (servislerde önce kullanıcı yöneticisinde `StopUnit` + `DisableUnitFiles`) |
| 2 | `caches` (Önbellekler) | güvenli, **işaretli** | `~/.cache/<girdi>`, `policy::SAFE_CACHES`: `thumbnails`, `mesa_shader_cache`, `mesa_shader_cache_db`, `nvidia`, `fontconfig`, `gstreamer-1.0`, `pip`, `node-gyp`, `yarn`, `typescript`, `electron`, `electron-builder`, `puppeteer`, `cypress`, `google-chrome`, `chromium`, `BraveSoftware`, `mozilla`, `microsoft-edge`, `vivaldi`, `opera` | trash |
| 3 | `logs` (Günlükler) | güvenli, **işaretli** | `~/.xsession-errors`, `~/.xsession-errors.old`; `~/.local/state/<uygulama>/` doğrudan çocukları içinde `*.log`, `*.log.<n>`, `*.log.gz` (derinlik tam 2) | trash |
| 4 | `developer` (Geliştirici önbellekleri) | güvenli, **işaretli** | tam yollar: `~/.npm/_cacache`, `~/.gradle/caches`, `~/.bun/install/cache`, `~/.cargo/registry/cache`, `~/.cache/go-build`, `~/go/pkg/mod/cache`, `~/.m2/repository` | trash |
| 5 | `leftovers` (Kaldırılmış uygulama kalıntıları) | isteğe bağlı, işaretsiz | yalnız **kesin işaretli**: `~/snap/<ad>` (snap kurulu değil; snapd yoksa hiçbiri), `~/.var/app/<kimlik>` (Flatpak'te kurulu değil; Flatpak hiç yoksa hepsi), `~/.local/share/flatpak` (Flatpak hiç yok), Ubikit AppImage girdisi/simgesi (AppImage dosyası yok), `~/.local/share/applications/*.desktop` (`Exec` mutlak programı yok) | trash |
| 6 | `other_caches` (Diğer önbellekler) | isteğe bağlı, işaretsiz | `~/.cache`'in geri kalanı; `policy::NEVER_SHOWN` (`ubikit*`, `tracker3`, `evolution`, `spotify`, `gnome-software`, `snap-store`, `flatpak`, `keyring-*`, `gnome-control-center`, `ibus`, `fwupd`) hiç görünmez; `ms-playwright`, `JetBrains`, `huggingface`, `torch` görünür ama işaretsiz kalır (her zaman) | trash |
| 7 | `pnpm` (pnpm deposu) | isteğe bağlı, işaretsiz | `~/.local/share/pnpm/store` (boyut yalnız `st_nlink == 1`) | trash |
| 8 | `old_snaps` (Eski snap sürümleri) | isteğe bağlı, işaretsiz, **kalıcı** | `GET /v2/snaps?select=all`, `status != active` revizyonlar; satır "{ad} {sürüm} (rev {N})", `installed-size` | snap_revision (G3; yetki) |
| 9 | `autoremove` (Artık gerekmeyen paketler) | isteğe bağlı, işaretsiz | `apt-get -s autoremove` | package (PackageKit, her seferinde parola) |
| 10 | `screenshots` (Unutulmuş ekran görüntüleri) | isteğe bağlı, işaretsiz | G4 klasörünün **üst düzeyi**; ad G4 desenine birebir uyuyor (yeniden adlandırılmamış); `max(atime, mtime)` `screenshot-age-days` günden eski; yaş 0 ya da G4 başarısız → grup yok | trash |
| 11 | `trash` (Çöp) | isteğe bağlı, işaretsiz, **kalıcı** | Aşama 6 `Trash::item_count`; boyut `trash:///` üst düzey öğelerinin `standard::allocated-size` toplamı | trash_empty |
| 12 | `info_apt_cache` (İndirilmiş paket dosyaları) | yalnız bilgi | `/var/cache/apt/archives/*.deb` toplam boyutu (okunabilir) | info; komut `sudo apt clean` |
| 13 | `info_journal` (Sistem günlükleri) | yalnız bilgi | `journalctl --disk-usage` (LC_ALL=C; okunamıyorsa "boyut bilinmiyor") | info; komut `sudo journalctl --vacuum-size=200M`; not "journald kendi sınırını uygular." |
| 14 | `info_rc` (Kaldırılmış paketlerin ayarları) | yalnız bilgi | `dpkg-query -W -f='${db:Status-Abbrev}\n'` → `rc` sayısı | info; komut `sudo apt purge '~c'` |
| 15 | `info_crash` (Çökme raporları) | yalnız bilgi | `/var/crash/*.crash` toplam boyutu ve sayısı (D22: ev dizini dışı) | info; not "apport bunları kendisi temizler." |

- **Bir yol bir kez görünür:** önceki grubun aldığı yol sonraki grupta çıkmaz (`~/.cache/go-build` geliştirici grubunda
  ise önbellekler grubunda yoktur).
- **Çalışan uygulamanın önbelleği** (`policy::running_owner`): `caches`/`other_caches` girdisinin adı, kendi
  süreçlerinin cgroup uygulama kimliğindeki ya da `comm`'undaki belirteçle (açık eşleme tablosu: `google-chrome` ↔
  `chrome`, `BraveSoftware` ↔ `brave`, `mozilla` ↔ `firefox`, `chromium` ↔ `chromium`, `microsoft-edge` ↔ `msedge`;
  yoksa ad belirteci eşitliği) eşleşirse girdi **işaretsiz** olur ve "Uygulama açık" notu alır (R§10.2); otomatik
  temizlik onu atlar.
- Her grup boyuta göre azalan sıralıdır; grup toplamları durumda yayınlanır (§15.6).
- **GNOME'un zaten yaptığı** (sayfada bilgi): küçük resim önbelleği budaması ve Ayarlar → Gizlilik'teki "eski Çöp
  ve geçici dosyaları sil" seçeneği (R§10.2).

### 12.3 Tarama

- `scan` → `phase: scanning`, `scan_id` + 1; gruplar sırayla `gio::spawn_blocking` içinde (tek havuz görevi, iptal
  bayrağı `Arc<AtomicBool>`); her grup bitince `_scan_progress {scan_id, group, items}` → durum grup toplamı. Eski
  `scan_id`'nin sonuçları atılır (Vorssaint `scanToken`). `cancel` → bayrak; o ana kadarki gruplar kalır, `phase:
  results` + `partial: true`.
- snapd/PackageKit/`apt-get`/`journalctl`/`dpkg-query` çağrıları kendi gruplarında; arka uç yoksa grup yok; hata → grup
  satırında ileti (diğer gruplar sürer).
- Büyük dizin ölçümü (ör. 10 GB npm önbelleği) aynı havuz görevinde; ilerleme metni grup adıdır. Bir grubun ölçümü
  60 s'yi aşarsa grup "boyut ölçülüyor…" ile listelenir ve ölçüm sürer (öğe yine seçilebilir; boyutu biter bitmez
  güncellenir).

### 12.4 Temizleme (`clean {rev, confirmed: true}`)

Sıra (Vorssaint, R§2.3):

1. `trash` seçiliyse **önce** Çöp boşaltılır (Aşama 6 `Trash::empty`; yoksa bu temizliğin Çöp'e attıkları da giderdi).
2. `startup` içindeki kullanıcı servisleri: kullanıcı yöneticisinde `StopUnit` + `DisableUnitFiles` (yetki yok).
3. `trash` türü öğeler: her biri `review::may_trash` + kategori yeniden doğrulaması → `DesktopLauncher::trash`; biri
   başarısızsa diğerleri sürer.
4. `old_snaps` (tek iş, revizyon başına `remove` + `revision`; §4.5 ön koşulu) ve `autoremove` (tek
   `RemovePackages`) — her biri kendi yetki istemiyle; reddedilirse yalnız o grup başarısız.
5. `done: {trashed_bytes, trashed, permanent_bytes, failed, trash_emptied}`; metin "%s Çöp'e taşındı" (+ kalıcı
   kaldırılan varsa "%s kalıcı olarak kaldırıldı"), başarısız varsa "Bazı öğeler Çöp'e taşınamadı."; "Yeniden tara".

Onay (ayarlar): başlık "%s temizlensin mi?" (seçili boyut), gövde "%d öğe Çöp'e taşınacak." + kalıcılar ayrı satırda
("Çöpü boşaltmak kalıcıdır." / "snapd eski sürümleri kalıcı olarak kaldırır; Çöp'e gitmez." / "Artık gerekmeyen
paketler kaldırılacak; yönetici parolanız istenecek."); düğmeler "İptal" / "%s temizle" (yıkıcı).

### 12.5 Otomatik temizlik (R§2.4)

- `schedule ≠ off` iken `schedule::next_run` ile tek atımlık zamanlayıcı (§3.6); kaçırılan 120 s, ilk etkinleştirmede
  telafi yok, elle oturum sürüyorsa 600 s erteleme.
- Yalnız **güvenli kısım**: elle taramanın ön işaretlediği seçim aynen (`startup`, `caches`, `logs`, `developer`;
  "Uygulama açık" olanlar hariç); ekran görüntüleri, eski snap'ler, artık paketler ve Çöp **hiç** taranmaz (yetki
  istemez, kalıcı bir şey yapmaz).
- Sonuç durum dosyasına (`last: {at, trashed_bytes, failed}`, §14) ve `notify-when-done` açıksa bildirime: "%s Çöp'e
  gönderildi." (+ "Bazı öğeler Çöp'e taşınamadı."); hiçbir şey bulunmasa da gönderilir (yaşam belirtisi, Vorssaint).
  Bildirim eylemi `show` → "Göster" (ayarlar sayfası).
- Ayarlar: "Sonraki temizlik: %s." (`glib::DateTime::format("%e %B %H:%M")`, Ubikit'in ileti dilinde), "Son otomatik temizlik %s Çöp'e taşıdı.".
- Bildirimler kapalıysa (GNOME Ayarlar → Bildirimler'de Ubikit kapalı): Ubikit bunu bilemez; satır alt yazısı
  "Bildirimler GNOME Ayarlar'da kapalıysa görünmez." (Vorssaint "Open Notification Settings…" karşılığı:
  "Bildirim ayarlarını aç" → `gnome-control-center notifications`).

### 12.6 Bilgi satırları (D3)

Eylemsizdir: başlık, boyut/sayı, kısa açıklama, kopyalanabilir komut ("Ubikit bunu çalıştırmaz; isterseniz
terminalde çalıştırın:" + `plain::row` komut + "Kopyala"). Onay kutusu yoktur ve seçim toplamına girmez; "%s bulundu"
toplamına da girmez (ayrı satır: "Ayrıca yönetici yetkisi gerektiren %s").

## 13. GSettings

Tüm yeni anahtarlar `schema_defaults()`'a ve `data/io.github.furkan.Ubikit.gschema.xml`'e eklenir
(`tests/schema_xml.rs` eşleşmeyi denetler). `KeyType` kümesi (`b`, `u`, `s`, `as`) değişmez. Şema kimlikleri
`io.github.furkan.Ubikit.<id-kebab>`, yollar `/io/github/furkan/Ubikit/features/<id-kebab>/`. Anahtar sayısı
148 → **175** (27 yeni; `settings.rs`'teki toplam testi güncellenir).

### 13.1 `io.github.furkan.Ubikit.port-manager`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `show-udp` | `b` | `false` | UDP soketleri de listelenir |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi kartı |

### 13.2 `io.github.furkan.Ubikit.kill-process`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `group-related` | `b` | `true` | Vorssaint |
| `sort-column` | `s` | `'cpu'` | `<choices>` `cpu`, `memory`, `pid`, `name` (yön sütundan: sayılar azalan, ad A-Z) |
| `only-mine` | `b` | `false` | D30 |

### 13.3 `io.github.furkan.Ubikit.app-updates`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `background-check` | `s` | `'off'` | `<choices>` `off`, `daily`, `weekly` |
| `notify` | `b` | `true` | yalnız arka plan geçişi |
| `skipped-versions` | `as` | `[]` | `<snap:ad\|flatpak:kimlik>=<sürüm>`, en çok 256 |
| `ignored` | `as` | `[]` | `<snap:ad\|flatpak:kimlik>`, en çok 256 |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi kartı |

### 13.4 `io.github.furkan.Ubikit.package-manager`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `search-kind` | `s` | `'all'` | `<choices>` `all`, `apt`, `snap`, `flatpak`; arka ucu olmayan değer okurken `all` |
| `all-packages` | `b` | `false` | apt aramasında kütüphaneler dahil (D6) |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi kartı + hızlı panel görünümü |

### 13.5 `io.github.furkan.Ubikit.uninstaller`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi kartı + hızlı panel görünümü |

### 13.6 `io.github.furkan.Ubikit.cleaner`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `schedule` | `s` | `'off'` | `<choices>` `off`, `daily`, `weekly` |
| `schedule-hour` | `u` | `9` | `<range min="0" max="23"/>` |
| `schedule-minute` | `u` | `0` | `<range min="0" max="59"/>` |
| `schedule-weekday` | `u` | `1` | `<range min="1" max="7"/>`; ISO, 1 = Pazartesi (D25) |
| `notify-when-done` | `b` | `true` | — |
| `screenshot-age-days` | `u` | `30` | `<range min="0" max="90"/>`; okurken {0, 7, 14, 30, 60, 90}'ın en yakınına yuvarlanır; 0 = kapalı |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi kartı + hızlı panel görünümü |

### 13.7 Doğrulama ve yazma

- `settings::u32_range` ve `settings::str_choices` yeni aralık/seçenekleri döndürür; içe aktarma Aşama 0–6 kurallarıyla
  reddeder. `skipped-versions`/`ignored` içe aktarımda biçim dışı öğe → `OutOfRange` değil, öğe atlanır (`skipped`),
  çünkü liste ayarıdır (Aşama 6 `item-order` gibi).
- Yazanlar: ayarlar uygulaması düz anahtarları doğrudan bağlar (Aşama 1 deseni); `skipped-versions`/`ignored`
  yalnızca daemon eylemleriyle (`skip_version`, `ignore`, `unignore`) `ctx.set` üzerinden yazılır (doğrulama tek
  yerde). Eklenti hiçbir anahtar yazmaz.
- Dışa aktarma bu anahtarların hepsini içerir; durum dosyaları (§14) ayar değildir, dışa aktarılmaz.

## 14. Depolama

Ortak kural Aşama 5 §14: dizinler 0700, dosyalar 0600, atomik yazma (`clipboard::persist::write_private_atomic`),
bağ izlenmez. Yeni dosyalar yalnızca **durum** dosyalarıdır (`${XDG_STATE_HOME:-~/.local/state}/ubikit/`, Aşama 5 §14.3):

| Dosya | İçerik | Not |
|---|---|---|
| `cleaner.json` | `{"version":1,"last_auto":{"at":1764316800,"trashed_bytes":N,"failed":N}\|null,"last_run_target":unix\|null}` | kaçırılan çalışma hesabı için; okunamaz/bozuksa yok sayılır, sonraki çalışmada yeniden yazılır |
| `app-updates.json` | `{"version":1,"last_check":unix\|null,"notified":["snap:firefox@128.0", "apt:openssl@3.0.13-0ubuntu3.5", …]}` | en çok 512 kimlik (D33) |

- İkisi de ayar değildir, dışa aktarılmaz; `uninstall.sh --purge` siler. Hiçbir dosya paket adı dışında kişisel içerik
  (dosya yolu, süreç adı) tutmaz.
- Tarama sonuçları, seçimler, süreç/port listeleri, arama sonuçları ve iş günlükleri **yalnızca bellektedir**; servis
  yeniden başlayınca kaybolur (yeniden taranır).
- Ubikit'in Aşama 5'te kurduğu AppImage dosyaları kullanıcının verisidir (Aşama 5 §14.5); kaldırıcı onları yalnızca
  kullanıcı onayıyla Çöp'e taşır.

## 15. D-Bus eylemleri ve durum JSON'u

API sürümü **1** kalır (yalnızca eklemeler). Aşama 5 §15 / Aşama 6 §13 kuralları geçerlidir: her eylem güncel durumu
döndürür; "→" ile gösterilen alanlar yalnızca o dönüştedir; eksik/yanlış tipli argüman → `InvalidArgs`; çalışmayan
özelliğe çağrı → `NotRunning`; `_` önekli iç eylemler dışarıdan çağrılamaz. Yıkıcı her eylem `confirmed: true` ister
(yoksa `InvalidArgs`; asıl onay arayüzdedir, Aşama 6 `empty_trash` deseni). **Durum sinyalleri liste, yol, paket
adı ya da süreç adı taşımaz** (§3.5); `job.names` istisnadır (en çok 3 ad + sayı; kullanıcının başlattığı işin
başlığı).

### 15.1 Ortak `job` ve `env`

`job` §3.4'teki nesnedir (`null`: iş yok). `env`: `{"packagekit": b, "snapd": b, "flatpak": b,
"system_monitor": b, "snap_writes": "interactive"|"app_center"}` (G3); `refresh_env {}` her özellikte yeniden hesaplar.
`job_log {id}` → `{lines: [s]}` (yalnız o iş, bellekteki son 200 satır). `cancel_job {id}`.

### 15.2 `port_manager`

```json
{"status": "running", "show_udp": false, "show_in_panel": true, "env": {…},
 "count": null, "own": null, "rev": 0, "busy": false, "last": null}
```

`count`/`own` son `list`'in özetidir. `last`: `{action, outcome: "done"|"gone"|"failed", message?, at}`; `message` sabit, çevrilmiş bir cümledir (birim adı ya da systemd/işletim sistemi metni taşımaz, D16; ayrıntı günlükte). `kill`/`stop_service` gösterilen `list` yanıtının `rev`'ini taşır; `rev` o listeninki ve güncel değer değilse `Failed("This confirmation is no longer valid. Review the current items and confirm again.")` (D17): `rev` değişince istemci yeniden `list` ister. `unit` olan satırlar `stoppable: b` da taşır (birim ve tetiklediği servisler durdurulabilir mi; `false` ise "Servisi durdur" yok).

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `list` | `{}` | → `{rows: [{proto, address, port, all_interfaces, inode, uid, user, own, pid?, start?, name?, also?, unit?, service?}]}`; `count`, `own`, `rev` |
| `kill` | `{rev, pid, start, inode, signal: "term"\|"kill", confirmed: true}` | §7.3; yalnız son `list`'in kendi satırının sahibi; `busy`; aynı kimlik için süren istek varken `Failed`; sonuç `_killed` → `last` |
| `stop_service` | `{rev, unit, confirmed: true}` | yalnız son `list`'te başkasının satırındaki birim; soket + tetiklenen servis `StopUnit`; korumalıysa `Failed`; aynı birim/servis için süren istek varken `Failed`; sonuç `_unit` |
| `open_system_monitor` | `{}` | `gnome-system-monitor -p`; yoksa `Failed` |
| `refresh_env` / `retry` | | |

### 15.3 `kill_process`

```json
{"status": "running", "group_related": true, "sort_column": "cpu", "only_mine": false, "env": {…},
 "rev": 0, "busy": false, "pending": 0, "last": null}
```

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `list` | `{}` | → `{measured: b, count, truncated: u, rows: [{pid, start, ppid, uid, user, name, cpu, rss, app_key, app_name, own, ubikit, protected, warn, service}], groups: [{key, name, cpu, rss, count, pids, desktop: b, scopes: u}], paths}` + durum alanları (§8.2); `paths` yalnız kendi süreçlerin exe yolları |
| `kill` | `{pid, start, signal: "term"\|"kill", confirmed: true}` | §3.3; Ubikit süreci için `confirmed` gerekmez |
| `kill_name` | `{name, pids: [[pid, start]], confirmed: true}` | yalnız verilen kimlikler (adla yeniden arama yok) |
| `kill_tree` | `{pid, start, confirmed: true}` | ağaç o anda yeniden çıkarılır; korumalı varsa `Failed` |
| `kill_app` | `{app_key, confirmed: true}` | scope'lar `KillUnit` (TERM → 5 s → KILL) |
| `restart` | `{app_key, confirmed: true}` | §8.3 |
| `stop_service` | `{unit, confirmed: true}` | §3.3 |
| `open_system_monitor` / `refresh_env` / `retry` | | |

Sonuç `_killed`/`_unit` → `last: {action, done: u, gone: u, failed: [{pid, reason}] (≤ 5), message?, at}`; `done`/`gone`
sayıdır; `message` sabit, çevrilmiş bir cümledir ve süreç, unit ya da uygulama adı taşımaz (D16). `pending` süren
sonlandırma sayısı (grace bekleyenler).

**Bağlama (D17, Görev 16 ile eklendi; §15.2 ile aynı kural):** `list` dışındaki her eylem (`kill`, `kill_name`,
`kill_tree`, `kill_app`, `restart`, `stop_service`) kullanıcının onayladığı `list` yanıtının `rev`'ini taşır. `rev`
son listenin ve güncel durumun `rev`'ine eşit değilse ya da hedef o listenin bir satırı/grubu değilse eylem "no longer
valid" ile reddedilir. `rev` bir sonuç geldiğinde ve `only_mine` değiştiğinde ilerler; istemci yeni `rev`'de yeniden
listeler. Aynı kimlik, uygulama anahtarı ya da unit üzerinde süren bir eylem varken ikinci istek "This is already in
progress." alır. Ubikit pencereleri grup/ad/ağaç eylemlerine ve `restart`'a girmez ("Ubikit's windows close one at a
time."); scope'u olmayan bir grup (`scopes = 0`) `kill_app`/`restart` ile baştan reddedilir.

### 15.4 `app_updates`

```json
{"status": "running", "background_check": "off", "notify": true, "show_in_panel": true, "env": {…},
 "checking": false, "last_check": 1764316800, "next_check": null, "rev": 3,
 "apt": {"count": 12, "security": 3, "auto": 3, "blocked": 0, "error": null},
 "snap": {"count": 5, "held": 0, "error": null}, "flatpak": null,
 "total": 6, "selected": 6, "reboot_required": false, "job": null}
```

`flatpak` Flatpak yokken `null`, varken `{"count": u, "error": s|null}` (snap ile aynı biçim). `total` = apt grubu 1 sayılır
(yalnız `apt.count > 0` iken) + snap + Flatpak satırları (ignored/skipped düşülmüş); örnekte 1 + 5 = 6.

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `check` | `{refresh?: b}` | `refresh: true` yalnız "Şimdi denetle" (apt `RefreshCache`); `checking` → `_checked` |
| `list` | `{}` | → `{apt: {rows: [{name, from, to, kind, auto, blocked}]}, snaps: [{id, name, from, to, publisher, held, running, selected, new}], flatpaks: [...]\|null, apt_selected: b}` |
| `set_selected` | `{ids: [s], value: b}` | `apt` kimliği apt grubudur; `rev` + 1 |
| `update` | `{ids, rev, confirmed: true, preview_id?}` | §9.3; apt varsa önce `preview` gerekir (`preview_id`) |
| `preview` | `{}` | apt güncellemesinin önizlemesi → `{preview_id}`; `_preview` → `preview: {…}` |
| `skip_version` | `{id, version}` | `skipped-versions` += ; listeden düşer |
| `ignore` / `unignore` | `{id}` | `ignored` ± |
| `reboot` | `{}` | `gnome-session-quit --reboot` |
| `job_log` / `cancel_job` / `refresh_env` / `retry` | | |

### 15.5 `package_manager`

```json
{"status": "running", "search_kind": "all", "all_packages": false, "show_in_panel": true, "env": {…},
 "search": {"id": 7, "phase": "done", "count": 23, "errors": {"snap": null}},
 "installed_rev": 2, "focus": {"seq": 0, "ref": null}, "preview": null, "job": null}
```

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `installed` | `{backend: "apt"\|"snap"\|"flatpak"}` | → `{groups: [{id, title, rows: [{ref, name, summary, version, kind, has_update}]}]}` (zaman uyumsuz okunur: ilk çağrıda `phase: "loading"`, `_installed` sonrası `installed_rev` artar, istemci yeniden ister) |
| `search` | `{query, kind?, all_packages?}` | → `{search_id}`; `search.phase` `running` → `_search` → `done` |
| `results` | `{search_id}` | → `{rows: [{ref, name, summary, version, backend, installed, kind}]}`; eski kimlik → `InvalidArgs` |
| `details` | `{ref}` | → `{request_id}`; `_details` → durumda `details: {request_id, ready}`; `details_result {request_id}` → ayrıntı nesnesi |
| `preview` | `{ref, action}` | §10.4 → `{preview_id}` |
| `install` / `remove` | `{ref, preview_id, confirmed: true, warning_ack?}` | §10.4 |
| `focus` | `{ref}` | `focus.seq` + 1, `focus.ref` (Shell kartından ayrıntı açma isteği; tek ref, kullanıcının tıkladığı) |
| `autoremove_list` | `{}` | → `{rows}`; `autoremove {ids, preview_id, confirmed: true}` |
| `job_log` / `cancel_job` / `refresh_env` / `retry` | | |

### 15.6 `uninstaller`

```json
{"status": "running", "show_in_panel": true, "env": {…},
 "phase": "review", "rev": 4,
 "app": {"ref": "org.gnome.TextEditor.desktop", "name": "Text Editor", "source": "deb", "package": "gnome-text-editor",
         "version": "46.0-1", "running": false, "removable": true, "reason": null},
 "summary": {"items": 6, "selected": 4, "selected_bytes": 1048576, "package": true, "warning": null},
 "done": null, "job": null}
```

`phase`: `idle` | `scanning` | `review` | `removing` | `done` | `failed`. `app.name` kullanıcıya gösterilecek ad
olduğu için durumda yer alır (tek ad; kullanıcının kendi seçimi).

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `apps` | `{query?}` | → `{rows: [{ref, name, icon, source, removable, reason}]}` (en çok 500; `query` ad/kimlikte alt dize) |
| `select` | `{ref}` | tarama başlar (§11.3–11.4); `_scanned` → `review` |
| `select_file` | `{path}` | `.desktop` ya da Ubikit `.AppImage`; başka dosya → `InvalidArgs("Bu dosya bir uygulama değil.")` |
| `items` | `{}` | → `{groups: [{id, title, rows: [{id, path, display, bytes, exact, checked, note}]}], package: {…}\|null}` |
| `set_checked` | `{ids: [s], value: b}` | `rev` + 1 |
| `remove` | `{rev, confirmed: true, warning_ack?}` | §11.5 |
| `cancel` / `dismiss` | `{}` | tarama iptali / `idle`'a dönüş |
| `job_log` / `cancel_job` / `refresh_env` / `retry` | | |

### 15.7 `cleaner`

```json
{"status": "running", "show_in_panel": true, "env": {…}, "screenshots": true,
 "phase": "results", "scan_id": 2, "partial": false, "rev": 9, "progress": null,
 "found_bytes": 13421772800, "info_bytes": 1229000000,
 "groups": [{"id": "caches", "section": "safe", "bytes": 2147483648, "count": 14, "checked": 12, "permanent": false},
            {"id": "info_apt_cache", "section": "info", "bytes": 713031680, "count": 41}],
 "selected_bytes": 9663676416, "selected_count": 31, "total_count": 58,
 "schedule": {"frequency": "off", "hour": 9, "minute": 0, "weekday": 1, "notify": true, "next": null,
              "last": null},
 "screenshot_age_days": 30, "done": null, "job": null}
```

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `scan` | `{}` | §12.3; çalışan tarama varsa yok sayılır |
| `cancel` | `{}` | tarama iptali |
| `items` | `{group?}` | → `{rows: [{id, group, display, detail, bytes, checked, note, kind, command?}]}` |
| `set_checked` | `{ids, value}` | `rev` + 1 |
| `set_group` | `{group, value}` | gruptaki tüm (seçilebilir) öğeler; `rev` + 1 |
| `clean` | `{rev, confirmed: true}` | §12.4 |
| `dismiss` | `{}` | `idle` |
| `run_schedule_now` | `{}` | yalnız `Testing` sahtesi etkinken (kabul/test kolaylığı); aksi `InvalidArgs` |
| `job_log` / `cancel_job` / `refresh_env` / `retry` | | |

### 15.8 Test nesnesi eklemeleri (`UBIKIT_DESKTOP_FAKE=1`)

`Apply` yeni işlemleri (hepsi bellekte; gerçek sistem çağrısı yok):

```
{"op":"desk_apt","packages":[…],"updates":[…],"autoremove":[…],"script":[…],"available":b}   sahte PackageKit/apt
{"op":"desk_snap","snaps":[…],"revisions":[…],"refresh":[…],"find":[…],"script":[…],"available":b,"auth":"ok"|"cancel"}
{"op":"desk_flatpak","apps":[…],"updates":[…],"search":[…],"script":[…],"available":b}
{"op":"desk_procs","rows":[{pid,start,ppid,uid,comm,cgroup,rss,ticks}],"term_ignored":[pid],"eperm":[pid]}
{"op":"desk_sockets","tcp":"<proc/net/tcp metni>","tcp6":"…","udp":"…","own":{"<inode>":[pid,start,comm]}}
{"op":"desk_units","user":[…],"system":[…],"sockets":[…],"stop_result":"done"|"auth-cancelled"}
{"op":"desk_apps","entries":[{id, path, keys, owner}]}     sahte masaüstü uygulaması dizini
{"op":"desk_unattended","dump":"<apt-config dump metni>","os_release":"…"}
```

`Calls()` ayrıca şunları döndürür: PackageKit yöntemleri (ad, bayraklar, kimlikler, ipuçları), snapd istekleri (yöntem,
yol, gövde, `X-Allow-Interaction`), Flatpak komutları (argüman dizisi), sinyaller (pid, start, sinyal), `KillUnit`/
`StopUnit` çağrıları (veri yolu, birim, bayrak), Çöp'e taşımalar, `launch_desktop_file` ve `gnome-system-monitor`/
`gnome-session-quit` başlatmaları. Zamanlayıcılar sahte saate bağlıdır (`desk_wall`, `desk_advance`; Aşama 5). Sahte
yokken `desk_*` işlemleri `InvalidArgs`.

## 16. GNOME Shell eklentisi arayüzü

### 16.1 Kart sözleşmesi ve kurallar

- Beş kart `registerToolCard` ile kaydedilir; `tools-model.js::TOOL_CARDS` = `['clipboard', 'url', 'shelf',
  'scratchpad', 'cleaning', 'launcher', 'cleaner', 'uninstaller', 'packages', 'updates', 'ports']` (Aşama 6 sırası
  korunur, yeni kartlar sona; D43). Her kart özellik kurulu ∧ `show_in_panel` iken görünür.
- Kartlar ayar okumaz/yazmaz; yalnızca `Invoke`, `GetState`, `OpenSettings(<id>)`. Güvenilmeyen metin (paket, süreç,
  uygulama adı, ileti) `St.Label` düz metinle verilir (Pango işaretlemesi yok).
- Menü açılınca (Araçlar sekmesindeyse) her kart bir kez veri ister; menü kapalıyken hiçbir çağrı yoktur.
- Boyutlar `GLib.format_size` (eklenti) ve `glib::format_size` (Rust) ile aynı biçimdedir (ortak vektör, §21.6).

### 16.2 Kartlar

| Kart | Başlık | İçerik | Düğmeler |
|---|---|---|---|
| `cleaner` | `ubikit-cleaner-symbolic` + "Temizleyici" | `idle`: "Önbellekleri, günlükleri ve kalıntıları tarayın."; `scanning`: "Taranıyor… {grup}"; `results`: "%s bulundu" + en büyük 3 grup (ad · boyut); `done`: "%s Çöp'e taşındı"; otomatik açıksa "Sonraki temizlik: %s" | `idle`/`done`: "Tara" → `Invoke(cleaner, scan)`; `scanning`: "İptal"; `results`: "Gözden geçir…" → `OpenSettings("cleaner")`, menü kapanır |
| `uninstaller` | `ubikit-uninstaller-symbolic` + "Kaldırıcı" | arama alanı (`St.Entry`, 200 ms debounce) + en çok 8 uygulama (Shell `Shell.AppSystem` simgesi, ad, kaynak rozeti) | satır → `Invoke(uninstaller, select, {ref})` + `OpenSettings("uninstaller")`, menü kapanır |
| `packages` | `ubikit-packages-symbolic` + "Paket yöneticisi" | arama alanı (300 ms) + en çok 8 sonuç (ad, arka uç rozeti, "Kurulu") | satır → `Invoke(package_manager, focus, {ref})` + `OpenSettings("package_manager")` (sayfa `focus.seq` artışında o paketin ayrıntısını açar; Aşama 6 `open_seq` deseni), menü kapanır; "Tümünü göster…" → yalnız `OpenSettings` |
| `updates` | `ubikit-updates-symbolic` + "Uygulama güncellemeleri" | "%d güncelleme" (`ngettext`) / "Her şey güncel"; apt satırı "Sistem güncellemeleri (%d, %d güvenlik)", snap/Flatpak sayısı; `checking`: "Denetleniyor…"; `reboot_required`: "Yeniden başlatma gerekli" | "Şimdi denetle" → `Invoke(app_updates, check, {refresh: true})`; "Güncellemeleri göster…" → `OpenSettings("app_updates")` |
| `ports` | `ubikit-ports-symbolic` + "Port yöneticisi" | "%d açık port" + en çok 6 **kendi** port satırı ("{port} · {süreç}" + "Tüm arayüzler" noktası); başkalarınınki yalnız sayı ("ve %d sistem portu") | satır menüsü: "Sonlandır" → satır içi onay ("PID %d sonlandırılarak %d portu kapatılsın mı?" [İptal] [Sonlandır]) → `Invoke(port_manager, kill, {…, signal: "term", confirmed: true})`; "Tarayıcıda aç"; "Tümünü göster…" → `OpenSettings("port_manager")` |

- **Satır içi onay** (`app-mgmt-model.js`): `idle → confirming → running → (idle | failed 2,4 s)` (Aşama 6 `toggles-model`
  deseni); Esc onayı iptal eder.
- Kartlar silme/kaldırma/paket onayı **sunmaz** (D15); "Gözden geçir…" ve satır tıklamaları ayarlar penceresinde,
  tam listeyle sürer.

### 16.3 Hızlı panelde barındırılan görünümler

`launcher-model.js::RUN` += `cleaner`, `package_manager`, `uninstaller` (tür `hosted`); görünüm aynı kart sınıfıdır
(`launcher/hosted.js`, Aşama 6 §7.6 sözleşmesi; `closeMenu` = paneli kapat). Yeşil nokta: `cleaner` tarama sürerken
(`phase = scanning`), diğerlerinde iş sürerken (`job != null`). `ITEMS` sırası değişmez (Aşama 6 §7.2: 2, 9, 12).
Kurulu değilse öğe görünmez (Aşama 6 kuralı). `app_updates` ve `port_manager` hızlı panelde yoktur (Vorssaint).

### 16.4 Kısayol, OSD, bildirim

Yeni kısayol yok (Vorssaint'te de yok). Eklenti bildirim göstermez; bildirimleri daemon gönderir (temizlik sonucu,
güncelleme bulguları; `ActionNotifier`, eylem `show`). OSD yok.

## 17. Ayarlar uygulaması

### 17.1 Ortak

- `client::has_page` altı özellik için `true`; her sayfa "Etkin" `Adw.SwitchRow` ile başlar (Aşama 1). Düz anahtarlar
  GSettings'e doğrudan bağlanır.
- Sayfalar yalnız görünürken veri ister; `list` yenilemesi (süreçler) yalnız sayfa görünür ∧ pencere `is-active`.
- **Güvenilmeyen metin** (dosya yolları, paket/süreç/uygulama adları, arka uç iletileri, komutlar) her zaman
  `plain::row` / `plain::expander` / `gtk::Label::set_use_markup(false)`; onaylar `adw::AlertDialog`
  `body-use-markup = false`.
- `--page=<id>` (mevcut) altı sayfayı açar; Shell kartlarının `OpenSettings(<id>)`'i bunu kullanır.
- Ortak iş şeridi (`job_banner.rs`): aşama metni, yüzde çubuğu, "İptal" (`cancellable`), "Ayrıntılar" (`job_log`).
- Arka ucu olmayan her seçenek/satır (Flatpak, snap, apt) **oluşturulmaz** (gizli, D19); `env` değişince sayfa yeniden
  kurulur.

### 17.2 "Port Yöneticisi" sayfası (`port_manager`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `port-manager-enabled` | Enabled → Etkin | `enabled` |
| `port-manager-list` | Listening ports → Dinleyen portlar | `gtk::ColumnView` (Port, Protokol, Adres, Süreç/Kullanıcı, PID) + "Port, süreç ya da PID'e göre süz" + "%d açık" + "Yenile"; "Tüm arayüzler" rozeti ipucu "Her ağ arayüzünde dinliyor; ağdaki diğer aygıtlar bağlanabilir." (Vorssaint); satır menüsü §7.3 |
| `port-manager-show-udp` | Show UDP sockets → UDP soketlerini göster | `show-udp` |
| `port-manager-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |
| `port-manager-others-note` | Other users' ports → Diğer kullanıcıların portları | bilgi: "Başka kullanıcıların ve sistemin portları salt okunur görünür. Bir systemd servisine aitse durdurulabilir." |

### 17.3 "Süreç Sonlandır" sayfası (`kill_process`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `kill-process-enabled` | Enabled → Etkin | `enabled` |
| `kill-process-list` | Processes → Süreçler | `gtk::ColumnView` (Süreç, CPU, Bellek, PID, Kullanıcı); başlık tıklaması `sort-column`'u yazar; "Ada ya da PID'e göre süz"; "Süreçler: %d"; gruplar açılır satır (`gtk::TreeListModel`); korumalı satır kilit simgeli; satır menüsü §8.3 |
| `kill-process-group` | Group related processes → İlişkili süreçleri grupla | `group-related` |
| `kill-process-only-mine` | Only my processes → Yalnızca benim süreçlerim | `only-mine` |
| `kill-process-unresponsive-note` | Frozen windows → Donan pencereler | bilgi: "GNOME yanıt vermeyen bir pencere için kendisi “Zorla Kapat” sorar." (D5) |
| `kill-process-others-note` | Other users' processes → Diğer kullanıcıların süreçleri | bilgi: "Başka kullanıcıların ve sistemin süreçleri salt okunur görünür. Sistem servisleri systemd'nin kendi yetki istemiyle durdurulabilir; diğerleri için Sistem İzleyicisi'ni kullanın." |

### 17.4 "Uygulama Güncellemeleri" sayfası (`app_updates`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `app-updates-enabled` | Enabled → Etkin | `enabled` |
| `app-updates-list` | Updates → Güncellemeler | "Şimdi denetle", son denetim ("Son denetim: %s"), apt açılır satırı + snap/Flatpak satırları (onay kutusu, sürüm, yayıncı, notlar, sağ tık "%s sürümünü atla" / "Bu uygulamayı denetleme"), "Tümünü seç" / "Temizle", "%d güncelle" (önerilen); arka uç hatası satırı "Denetim tamamlanamadı" |
| `app-updates-reboot` | Restart required → Yeniden başlatma gerekli | yalnız `reboot_required`; "Yeniden başlat…" |
| `app-updates-background` | Check in the background → Arka planda denetle | `background-check`: Off → Kapalı / Every day → Her gün / Every week → Her hafta |
| `app-updates-notify` | Notify about new updates → Yeni güncellemeleri bildir | `notify`; alt yazı "Yalnızca arka plan denetiminde ve Ubuntu'nun kendisi kurmayacağı güncellemeler için." |
| `app-updates-ignored` | Ignored apps → Denetlenmeyen uygulamalar | `ignored` + `skipped-versions` listesi, satır başına "Kaldır" (`unignore` / atlamayı geri al) |
| `app-updates-ubuntu-note` | Ubuntu's own updates → Ubuntu'nun kendi güncellemeleri | bilgi: §9.4 çift bildirim notu |
| `app-updates-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |

### 17.5 "Paket Yöneticisi" sayfası (`package_manager`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `package-manager-enabled` | Enabled → Etkin | `enabled` |
| `package-manager-search` | Search packages → Paket ara | `gtk::SearchEntry` + tür seçici ("Tümü / apt / Snap / Flatpak", `search-kind`; olmayan arka uç seçeneği yok) + sonuç listesi + snap notu "Snap araması Snap Store'a gönderilir." |
| `package-manager-all-packages` | All packages → Tüm paketler | `all-packages`; alt yazı "Kapalıyken yalnızca uygulamalar aranır; açıkken kütüphaneler ve araçlar da." |
| `package-manager-installed` | Installed → Kurulu | arka uç sekmeleri (`adw::ViewSwitcher`): apt / Snap / Flatpak; gruplar §10.2 |
| `package-manager-autoremove` | No longer needed → Artık gerekmeyenler | §10.2 alt yazısı; "Hepsini kaldır…" |
| `package-manager-details` | Package details → Paket ayrıntıları | seçilen paketin ayrıntı paneli (`adw::NavigationView` alt sayfası) + "Kur"/"Kaldır" |
| `package-manager-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |

### 17.6 "Kaldırıcı" sayfası (`uninstaller`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `uninstaller-enabled` | Enabled → Etkin | `enabled` |
| `uninstaller-drop` | Drag an app here → Buraya bir uygulama sürükleyin | bırakma alanı + "ya da taramak için birini seçin" + "Uygulama seç…" (aramalı `adw::Dialog`: "Uygulama ara", "Uygulama bulunamadı") + "Onayınız olmadan hiçbir şey kaldırılmaz." |
| `uninstaller-review` | Review → Gözden geçir | `review_list.rs` grupları + uygulama/paket satırı (önizleme listesi) + "%d / %d seçili" + "İptal" + "Kaldır" / "Çöp'e taşı" |
| `uninstaller-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |

### 17.7 "Temizleyici" sayfası (`cleaner`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `cleaner-enabled` | Enabled → Etkin | `enabled` |
| `cleaner-scan` | Clean up your computer → Bilgisayarınızı temizleyin | giriş metni (§12.1) + "Tara"; tarama/sonuç/bitti görünümleri; üç bölüm (`review_list.rs`); alt çubuk "%d / %d seçili", "İptal", "%s temizle" |
| `cleaner-schedule` | Automatic cleanup → Otomatik temizlik | `schedule` (Kapalı / Her gün / Her hafta); alt yazı "Seçilen saatte yalnızca güvenli kısmı kendiliğinden temizler ve her şeyi Çöp'e gönderir." (Vorssaint) |
| `cleaner-schedule-time` | Time → Saat | `schedule-hour` + `schedule-minute` (`gtk::SpinButton` ikilisi; 12/24 saat oturumun `org.gnome.desktop.interface clock-format`'ına uyar) |
| `cleaner-schedule-weekday` | Day → Gün | `schedule-weekday` (yalnız haftalıkta duyarlı; gün adları `glib::DateTime` ile yerel) |
| `cleaner-notify` | Notify when done → Bitince bildir | `notify-when-done`; alt yazı §12.5 bildirim notu + "Bildirim ayarlarını aç" |
| `cleaner-next` | Next cleanup → Sonraki temizlik | bilgi: "Sonraki temizlik: %s." / "Son otomatik temizlik %s Çöp'e taşıdı." |
| `cleaner-screenshot-age` | Forgotten screenshots → Unutulmuş ekran görüntüleri | `screenshot-age-days` (Kapalı / 7 / 14 / 30 / 60 / 90 gün); G4 başarısızsa satır yok |
| `cleaner-gnome-note` | GNOME's own cleanup → GNOME'un kendi temizliği | bilgi: §12.2 notu |
| `cleaner-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |

### 17.8 Arama dizini (`search.rs`)

§17.2–17.7'deki **her satır** `ENTRIES`'e eklenir (Aşama 6 §15.6 kuralları; koşullu gizlenen `cleaner-screenshot-age`
ve `app-updates-reboot` dahil — sayfa vardır, satır G4/durum koşuluyla gizlenir). Flatpak'e özgü satır yoktur (D19).
Anahtar sözcükler (msgid, virgüllü):

| Sayfa | Anahtar sözcükler |
|---|---|
| Port yöneticisi | "port, listening, socket, network, server, localhost" |
| Süreç sonlandır | "process, kill, task manager, force quit, pid, cpu" |
| Uygulama güncellemeleri | "update, upgrade, apt, snap, security" |
| Paket yöneticisi | "package, install, apt, snap, software, app store" |
| Kaldırıcı | "uninstall, remove, delete app, leftovers" |
| Temizleyici | "clean, junk, cache, logs, disk space, free space" |

Mevcut arama testleri altı yeni sayfayı kapsar.

## 18. Gizlilik ve güvenlik

**Tehdit modeli** Aşama 5 §18 / Aşama 6 §16 ile aynıdır: tek kullanıcılı masaüstü; aynı kullanıcının süreçleri
`/proc`'u ve oturum veri yolunu zaten okuyabilir. Yeni olan: Ubikit artık kullanıcı adına **sistem değiştiren**
işlemler başlatabilir; güvenlik bunun etrafında kuruludur.

**Ayrıcalık (D11):**

1. Ubikit `sudo`, `pkexec`, `su`, `gsm-kill` ya da başka bir ayrıcalıklı yardımcı çalıştırmaz; yeni polkit eylemi ve yeni
   ayrıcalıklı yardımcı eklemez (D3); `ubikit-helper` salt okunur kalır. Parola Ubikit'in hiçbir sürecine ulaşmaz:
   istemi polkit ajanı (gnome-shell) gösterir, sonucu arka uç bildirir.
2. Yazma işlemleri yalnızca kullanıcı eyleminden doğar ve D-Bus'ta `confirmed: true` + geçerli `rev`/`preview_id`
   ister; gözetimsiz geçişler yetki istemez ve kalıcı bir şey yapmaz (§3.1, §12.5).
3. Yazma işlemleri yalnızca **güvenilen** depolardan (`ONLY_TRUSTED`); imzasız paket kurulmaz. Snap `classic` kurulumu
   ikinci onay ister.
4. Arka uca giden her ad doğrulanır (§5.4); alt süreçler kabuksuz, argüman dizisiyle çalışır.

**Kullanıcı verisinin güvenliği (D14):**

1. Temizleyici ve kaldırıcı **önizleme listesi + açık onay** olmadan hiçbir şey taşımaz/silmez; onay yalnız ayarlar
   penceresinde, her öğe yoluyla görünürken verilir (D15). Seçim değiştiyse onay geçersizdir (D17).
2. Dosyalar **Çöp'e** taşınır (geri alınabilir). Kalıcı olanlar — Çöp'ü boşaltma, eski snap sürümleri, paket kaldırma —
   her yüzeyde "kalıcı" diye işaretlidir ve hiçbiri ön işaretli değildir; Çöp'e taşınamayan dosya için kalıcı silmeye
   **düşülmez** (§3.2).
3. Tarama sembolik bağları izlemez, dosya sistemi sınırını geçmez, yalnız sabit köklerin doğrudan çocuklarını öğe yapar;
   kritik kökler asla öğe olmaz; taşımadan hemen önce `(dev, ino)` ve kanonik yol yeniden doğrulanır (§3.2).
4. Temizleyici yalnız `$HOME`'da dosya taşır (D22); kaldırıcı `$HOME` dışında yalnızca paket yöneticileri aracılığıyla
   değişiklik yapar (D8). Elle kurulmuş uygulamaların hiçbir öğesi ön işaretli değildir.
5. Süreç sonlandırma `(pid, start)` kimliğiyle ve pidfd ile yapılır (yeniden kullanılmış pid'e sinyal gitmez);
   SIGTERM önce, 5 s sonra SIGKILL; Ubikit dışı her süreç onaylıdır; oturum için gerekli süreçler korumalıdır (§3.3).

**Gizlilik:**

1. Durum sinyalleri dosya yolu, süreç adı, komut satırı, port listesi ya da arama sorgusu taşımaz (§3.5); listeler
   yalnızca açık sorgu yanıtlarındadır.
2. Günlüğe (journal) yalnızca eylem, sayı, boyut, arka uç ve hata türü yazılır; dosya yolları, süreç komut satırları ve
   arama sorguları **yazılmaz**. İş günlükleri yalnız bellektedir (D40).
3. Ağ: apt `RefreshCache` (yalnız "Şimdi denetle"), Snap Store araması/ayrıntısı/yenileme denetimi, Flatpak uzak
   depoları — hepsi arka ucun kendi ağ erişimidir; Ubikit'in kendi telemetrisi yok. Snap aramasının Snap Store'a
   gittiği sayfada yazılıdır (D41).
4. Süreç komut satırları yalnız kendi süreçlerinde ve yalnız ad çıkarmak için okunur; başkalarınınki okunmaz.

**Ajan/geliştirme kuralı:** uygulayıcı ajanlar `sudo`/`pkexec`/polkit gerektiren hiçbir adımı çalıştırmaz, gerçek
PackageKit/snapd/Flatpak **değiştiren** hiçbir yöntemi çağırmaz, gerçek süreç öldürmez (testin kendi çocuğu hariç),
gerçek dosya taşımaz/silmez ve gerçek Çöp'e dokunmaz; kapılar §4 kurallarıyla, "(elle)" adımlar kullanıcı tarafından
yapılır.

## 19. Dil desteği

- Yeni metinler İngilizce kaynaklı; Rust `gettext`/`ngettext`, JS `_()`/`ngettext()` (eklentinin `i18n/gettext.js`'i,
  Aşama 6 §27). Yeni dosyalar `po/POTFILES`'a; `make check-po` Türkçenin eksiksizliğini zorlar. Katalogdaki iki ad ve
  `kill_process`/`port_manager` açıklamalarının Türkçesi güncellenir (§2).
- **Dil seçeneği (Aşama 6 §27):** daemon ve ayarlar uygulaması `language`'a uyar; eklenti `LanguageController`'a uyar.
  PackageKit `locale` ipucu Ubikit diline göre (§6.1). Ubikit'in başlattığı uygulamalar (Yeniden başlat, Sistem
  İzleyicisi, tarayıcı, `gnome-session-quit`) oturumun dilini alır (`language::restore_for_child`). Ayrıştırılan alt
  süreçler her zaman `LC_ALL=C` ile çalışır (D42). snapd/PackageKit/Flatpak'ın kendi ileti metinleri ("Tamamlanamadı:
  {}") çevrilmez.
- Vorssaint'in Türkçesi olduğu yerde o kullanılır (R§9); "Mac" → "bilgisayar", "Finder" → "Dosyalar", "Çöp Sepeti" →
  "Çöp", "İşlem" → "süreç", hitap "siz".
- Terim sözlüğü (bağlayıcı):

| İngilizce | Türkçe |
|---|---|
| Cleaner / Clean up your computer / Scan / Scanning… / Scan again | Temizleyici / Bilgisayarınızı temizleyin / Tara / Taranıyor… / Yeniden tara |
| %s found / Safe cleanup / Optional, review first / Information only | %s bulundu / Güvenli temizlik / İsteğe bağlı, önce gözden geçirin / Yalnızca bilgi |
| Orphaned startup items / Caches / Logs / Developer caches | Sahipsiz başlangıç öğeleri / Önbellekler / Günlükler / Geliştirici önbellekleri |
| Leftovers from removed apps / Other caches / pnpm store / Old snap versions | Kaldırılmış uygulama kalıntıları / Diğer önbellekler / pnpm deposu / Eski snap sürümleri |
| Packages no longer needed / Forgotten screenshots / Trash | Artık gerekmeyen paketler / Unutulmuş ekran görüntüleri / Çöp |
| Downloaded package files / System logs / Settings of removed packages / Crash reports | İndirilmiş paket dosyaları / Sistem günlükleri / Kaldırılmış paketlerin ayarları / Çökme raporları |
| %d of %d selected / Clean %s / Clean %s? / %d items will be moved to the Trash. | %d / %d seçili / %s temizle / %s temizlensin mi? / %d öğe Çöp'e taşınacak. |
| Done! / %s moved to the Trash / %s removed for good | Bitti! / %s Çöp'e taşındı / %s kalıcı olarak kaldırıldı |
| Items went to the Trash and can be recovered from there. The space frees up when the Trash is emptied. | Öğeler Çöp'e gitti, oradan geri alınabilir. Yer, Çöp boşaltılınca açılır. |
| Some items couldn't be moved to the Trash. / Nothing to clean. Your computer is tidy. | Bazı öğeler Çöp'e taşınamadı. / Temizlenecek bir şey yok. Bilgisayarınız derli toplu. |
| Emptying the Trash is permanent. / snapd removes old versions for good; they don't go to the Trash. | Çöpü boşaltmak kalıcıdır. / snapd eski sürümleri kalıcı olarak kaldırır; Çöp'e gitmez. |
| App is open / Changed since the scan | Uygulama açık / Taramadan sonra değişti |
| Automatic cleanup / Off / Daily / Weekly / Notify when done | Otomatik temizlik / Kapalı / Her gün / Her hafta / Bitince bildir |
| Next cleanup: %s. / The last automatic cleanup moved %s to the Trash. / %s sent to the Trash. | Sonraki temizlik: %s. / Son otomatik temizlik %s Çöp'e taşıdı. / %s Çöp'e gönderildi. |
| Ubikit doesn't run this; you can in a terminal: / Copy | Ubikit bunu çalıştırmaz; isterseniz terminalde çalıştırın: / Kopyala |
| Uninstaller / Drag an app here / or choose one to scan / Choose app… / Search apps / No apps found | Kaldırıcı / Buraya bir uygulama sürükleyin / ya da taramak için birini seçin / Uygulama seç… / Uygulama ara / Uygulama bulunamadı |
| Nothing is removed without your confirmation. | Onayınız olmadan hiçbir şey kaldırılmaz. |
| Settings / Data / State / Launcher / Startup | Ayarlar / Veriler / Durum / Başlatıcı / Başlangıç |
| Move to Trash / Uninstall / Uninstall another / and %d more | Çöp'e taşı / Kaldır / Başka bir uygulama kaldır / ve %d tane daha |
| Configuration files may remain on the system. | Yapılandırma dosyaları sistemde kalabilir. |
| This confirmation is no longer valid. Review the current items and confirm again. | Bu onay artık geçerli değil. Güncel öğeleri gözden geçirip yeniden onaylayın. |
| Source unknown; remove it with its own uninstaller. / This app is part of the system; it can't be removed. | Kaynağı bilinmiyor; kendi kaldırıcısıyla kaldırın. / Bu uygulama sistemin parçası; kaldırılamaz. |
| Package Manager / Search packages / All / All packages / Installed / No longer needed | Paket Yöneticisi / Paket ara / Tümü / Tüm paketler / Kurulu / Artık gerekmeyenler |
| Install with apt? / Install with Snap? / Install with Flatpak? / %s will be downloaded and installed. Dependencies may also be installed. | apt ile kurulsun mu? / Snap ile kurulsun mu? / Flatpak ile kurulsun mu? / %s indirilip kurulacak. Bağımlılıklar da kurulabilir. |
| Remove with apt? / Remove anyway / Your administrator password will be asked. | apt ile kaldırılsın mı? / Yine de kaldır / Yönetici parolanız istenecek. |
| Preparing… / Waiting for authorization… / Downloading… %d%% / Installing… / Removing… / Updating… / Finishing… | Hazırlanıyor… / Yetki bekleniyor… / İndiriliyor… %%%d / Kuruluyor… / Kaldırılıyor… / Güncelleniyor… / Tamamlanıyor… |
| Waiting for another package operation to finish… / Another package operation is running. | Başka bir paket işleminin bitmesi bekleniyor… / Başka bir paket işlemi sürüyor. |
| Authorization was not given; nothing changed. / Could not complete: %s | Yetki verilmedi; hiçbir şey değişmedi. / Tamamlanamadı: %s |
| App Updates / Check now / Checking… / Last checked %s / Everything is up to date | Uygulama Güncellemeleri / Şimdi denetle / Denetleniyor… / Son denetim: %s / Her şey güncel |
| System updates (%d) / System updates (%d, %d security) / Ubuntu installs this itself | Sistem güncellemeleri (%d) / Sistem güncellemeleri (%d, %d güvenlik) / Ubuntu bunu kendisi kuracak |
| Update %d / Select all / Clear / Skip version %s / Don't check this app / Held | %d güncelle / Tümünü seç / Temizle / %s sürümünü atla / Bu uygulamayı denetleme / Bekletildi |
| Updates when you close the app / Check incomplete / Restart to finish updating | Uygulamayı kapatınca güncellenecek / Denetim tamamlanamadı / Güncellemeleri tamamlamak için yeniden başlatın |
| One app has a newer version. / %d apps have a newer version. | Bir uygulamanın yeni sürümü var. / %d uygulamanın yeni sürümü var. |
| Kill Process / Processes: %d / Filter by name or PID / Group related processes / Only my processes | Süreç Sonlandır / Süreçler: %d / Ada ya da PID'e göre süz / İlişkili süreçleri grupla / Yalnızca benim süreçlerim |
| Kill / Force Kill / Kill all “%s” / Kill process tree / Quit the whole app / Restart | Sonlandır / Zorla sonlandır / Tüm “%s” süreçlerini sonlandır / Süreç ağacını sonlandır / Uygulamayı tamamen kapat / Yeniden başlat |
| Stop service / Open in System Monitor / Copy PID / Copy path | Servisi durdur / Sistem İzleyicisi'nde aç / PID'i kopyala / Yolu kopyala |
| Waiting for it to close… / Force killed / Measuring… | Kapanması bekleniyor… / Zorla sonlandırıldı / Ölçülüyor… |
| Couldn't kill process / The process may have already exited or require additional privileges. | Süreç sonlandırılamadı / Süreç zaten çıkmış olabilir ya da ek yetki gerektiriyor. |
| This process is needed for your session. | Bu süreç oturumun çalışması için gerekli. |
| Port Manager / Listening ports / %d open / Filter by port, process, or PID / Refresh | Port Yöneticisi / Dinleyen portlar / %d açık / Port, süreç ya da PID'e göre süz / Yenile |
| All interfaces / Listening on every network interface, so other devices on the network may be able to connect. | Tüm arayüzler / Her ağ arayüzünde dinliyor; ağdaki diğer aygıtlar bağlanabilir. |
| Terminate %s? / This closes port %d by terminating PID %d. / Open in browser / Copy port / Copy address | “%s” sonlandırılsın mı? / Bu, PID %2$d sonlandırılarak %1$d portunu kapatır. / Tarayıcıda aç / Portu kopyala / Adresi kopyala |
| Show UDP sockets / No listening ports. | UDP soketlerini göster / Dinleyen port yok. |

## 20. Hata yönetimi

| Durum | Davranış |
|---|---|
| PackageKit / snapd / Flatpak yok | O arka uç her yüzeyde gizli (D19); `env` bayrağı `false` |
| PackageKit var ama yanıt vermiyor / etkinleştirilemiyor | apt satırları "PackageKit yanıt vermiyor: {}"; diğer arka uçlar sürer |
| Polkit reddi ya da iptali (PK `not-authorized`, snapd `auth-cancelled`, systemd `AccessDenied`/`InteractiveAuthorizationRequired`) | İş `failed`, "Yetki verilmedi; hiçbir şey değişmedi."; kaldırıcıda kalıntılar taşınmaz |
| apt kilidi (`cannot-get-lock`) / PK `waiting-for-lock` durumu | "Başka bir paket işleminin bitmesi bekleniyor…" (iş sürer); kilit hatasıyla biterse "Başka bir paket işlemi sürüyor (ör. otomatik güncellemeler). Biraz sonra yeniden deneyin." |
| `dep-resolution-failed` | "Bağımlılıklar çözülemedi: {details}" |
| `no-network` / snap mağazasına ulaşılamadı | "Ağ bağlantısı yok." / "Snap Store'a ulaşılamadı."; o kaynak `error`, diğerleri gösterilir ("Denetim tamamlanamadı") |
| `no-space-on-device` | "Diskte yeterli yer yok." |
| snapd `snap-change-conflict` | "Bu snap için başka bir işlem sürüyor." |
| snapd ertelemesi (uygulama açık) | Satır "Uygulamayı kapatınca güncellenecek"; iş `done` (snapd'nin kendi bildirimi de gelir) |
| G2 başarısız ve `apt-get -s` de başarısız | Önizleme `failed`: "Ön izleme yapılamadı: {}"; **kurma/kaldırma düğmesi devre dışı** (önizlemesiz paket değişikliği yok) |
| G3 başarısız | Snap yazmaları yok; "Uygulama Merkezi'nde aç"; eski snap sürümleri bilgi satırı (§4.3) |
| G4 başarısız | Ekran görüntüsü kategorisi ve ayar satırı yok |
| Taşıma anında öğe değişmiş (`may_trash` tutmuyor) | Öğe atlanır, başarısız sayılır, satırda "Taramadan sonra değişti" |
| Çöp'e taşınamadı (Çöp yok, izin, aygıt meşgul) | Öğe başarısız; **silinmez**; "Bazı öğeler Çöp'e taşınamadı." + ilk 5 yol |
| `trash:///` yok (gvfs yok) | `trash` grubu yok; dosya taşımaları yine `gio::File::trash` (ev Çöp'ü) |
| Tarama iptal edildi | `partial: true`, bulunanlar gösterilir |
| Onaylanan `rev`/`preview_id` eski | "Bu onay artık geçerli değil. Güncel öğeleri gözden geçirip yeniden onaylayın." |
| Kaldırılmak istenen uygulama korumalı / essential | Seçilemez; "Bu uygulama sistemin parçası; kaldırılamaz." |
| Uygulama 10 s içinde kapanmadı (kaldırıcı) | SIGKILL'e yükseltilir; o da başarısızsa kaldırma `failed`: "“%s” kapatılamadı; hiçbir şey kaldırılmadı." |
| Süreç sonlandırma `EPERM` | "Süreç sonlandırılamadı" + Vorssaint açıklaması; satır salt okunur işaretlenir |
| Süreç zaten çıkmış (`ESRCH`, kimlik uyuşmuyor) | Başarı sayılır (`gone`); satır düşer |
| Korumalı süreç/birim için eylem çağrısı | `Failed("Bu süreç oturumun çalışması için gerekli.")` / `Failed("Bu servis durdurulamaz.")` |
| `StopUnit` başarısız (`result ≠ done`) | "Servis durdurulamadı: {result}" |
| `/proc/net` okunamıyor | `list` → `Failed`; istemci eski listeyi tutar |
| `gnome-system-monitor` yok | Düğme gösterilmez (`env.system_monitor = false`) |
| Yeniden başlatmada masaüstü dosyası açılamadı | "Uygulama kapatıldı ama yeniden açılamadı: {}" |
| Otomatik temizlik sırasında servis kapandı | Yarım iş yok sayılır (taşınanlar Çöp'te); durum dosyası güncellenmez; sonraki açılışta kaçırılan çalışma kuralı |
| Durum dosyası bozuk | Yok sayılır, `warn` bir kez; bir sonraki yazımda yeniden oluşur |
| Dışarıdan `_` önekli eylem | `InvalidArgs("Bilinmeyen eylem: {}")` |

Günlük: `journalctl --user -u ubikitd`, `journalctl -u packagekit`, `journalctl -u snapd`.

## 21. Test stratejisi

Tüm otomatik testler yalıtılmıştır: özel D-Bus veri yolu (`dbus-run-session`, `UBIKIT_TEST_BUS`),
`GSETTINGS_BACKEND=memory`, geçici `HOME`/`XDG_DATA_HOME`/`XDG_STATE_HOME`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME`/
`XDG_RUNTIME_DIR` **`dbus-run-session`'dan önce dışa aktarılır** ve testin başında `io.github.furkan.Ubikit1`'in
sahibinin testin başlattığı süreç olduğu doğrulanır (Aşama 6 olayı: yalıtılmış bir test gerçek `ubikitd`'yi D-Bus ile
etkinleştirmişti). Sahte masaüstü portları (`UBIKIT_DESKTOP_FAKE=1`), sahte sistem kaynakları
(`UBIKIT_SYSTEM_SOURCE=fake`). **Hiçbir otomatik test** gerçek PackageKit'in, snapd'nin ya da Flatpak'ın değiştiren
yöntemini çağırmaz, gerçek bir süreci öldürmez (yalnız testin kendi `sleep` çocuğu), gerçek Çöp'e, gerçek dconf'a ya da
kullanıcının dosyalarına dokunmaz.

`tests/tools/isolated-bus.sh` veri yolunu varsayılan `session.conf` yerine kendi yazdığı özel bir yapılandırmayla (`dbus-run-session --config-file=$T/session.conf`) başlatır; bu yapılandırmanın tek hizmet dizini boş `$T/services`'tir, bu yüzden `/usr/share/dbus-1/services` (`.deb`'in kurduğu `io.github.furkan.Ubikit1.service` dahil) ve kullanıcının hizmet dosyaları okunmaz, test veri yolunda yalnız `org.freedesktop.DBus` etkinleştirilebilir görünür.

### 21.1 `ubikit-core` birim testleri

- `catalog`: `implemented_set_matches_phase_eight`, `tools_entries_match_phase_eight` (§2 tablosu),
  `hidden_entries_are_reserved` (27/37, değişmez).
- `schedule`: günlük/haftalık sonraki çalışma (saat dilimi, yaz saati geçişi günü, hafta günü 1–7, gün sonu sarması);
  kaçırılan çalışma (kapalıyken geçti → 120 s), ilk etkinleştirmede telafi yok; `interval_due` (1/7 gün, 180 s).
- `procs_kill`: korumalı/uyarılı kurallar (pid 1, ppid 2, `gnome-shell`, `systemd` kendi uid'iyle, `pipewire`), başlangıç
  zamanı yoksa korumalı; ağaç en derin önce, döngülü ppid tablosuna dayanıklı, 4096 sınırı, ağaçta korumalı → kapalı;
  `service_unit` (`system.slice/postgresql@16-main.service`, `user.slice/...` → yok), `PROTECTED_UNITS` desenleri;
  `app_scopes` (aynı uygulamanın iki `vte-spawn` scope'u).
- `procs_list`: gruplama (`app:` gruplanır, `exe:` tek), toplamlar, sıralama (4 sütun), süzgeç (ad alt dizesi, tam PID,
  `12` ≠ `123`), passwd ayrıştırıcı.
- `sockets`: `/proc/net/tcp` ve `tcp6` örnekleri (bu makinedeki 13 dinleyicinin biçimleri: `0100007F:1F90`,
  `00000000:0050`, IPv4-mapped `0000000000000000FFFF00000100007F`, `::`), `0A` dışı durumlar atlanır, UDP `07`,
  `all_interfaces`, `browser_url` üç eşlemesi, `socket:[N]`.
- `review`: `may_trash` vektörleri (`tests/vectors/review-may-trash.json`): bağ, inode değişimi, bağlı ata, kök dışı,
  derinlik, `CRITICAL` (tümü), `ENOENT`; seçim + `rev`; toplamlar; aynı `(dev, ino)` bir kez.
- `apps`: masaüstü ayrıştırma (`Exec` alan kodları, `env A=b prog`, tırnaklar), kaynak sınıflandırması (R§10.1 tablosunun
  beş satırı), kalıntı eşleşmesi (`tests/vectors/leftover-match.json`: exact/related/hiç; ters DNS yalnız tam kimlik;
  `GENERIC_TOKENS`; başka uygulamanın exact hakkı), koruma listesi, uygulama klasörü adayı kuralları.
- `packages`: PackageKit sabitleri (G1 sonucuyla), paket kimliği ayrıştırma, `apt-get -s` / `apt-cache policy` /
  `apt-config dump` / `extended_states` / `dpkg-query` metin fikstürleri, `unattended::auto_installed`
  (`tests/vectors/unattended.json`: varsayılan Ubuntu 24.04 kökenleri, `-updates` eklenmiş yapılandırma, Origins-Pattern,
  kara liste, u-u kapalı, köken bilinmiyor → yalnız security), DEP-11 satır tarayıcı, snapd JSON türleri + `kind`
  metinleri, Flatpak sütun çıktıları, `Rules` (atla/denetleme, 256 sınırı, geçersiz öğe).
- `cleaner`: politika listeleri (güvenli/hiç gösterilmeyen/işaretsiz), çalışan uygulama eşlemesi, öksüz başlangıç
  (iki sinyal), ekran görüntüsü deseni (`tests/vectors/screenshot-names.json`; `Screenshot from 2026-11-01 10-00-00.png`
  ✓, `-1` soneki ✓, yeniden adlandırılmış ✗, alt klasör ✗, yaş sınırı 30/31 gün), `screenshot-age-days` yuvarlama.
- `mo`: iki msgid'i bulan `.mo` okuyucusu (her iki bayt sırası; Aşama 6 `tests/vectors/mo-reader.po` fikstürü
  yeniden kullanılır).

### 21.2 `ubikitd` birim testleri

- `desktop/packagekit.rs`: özel veri yolunda (`PkClient::on_bus`, Aşama 5 deseni) sahte PackageKit sunucusu: okuma
  yöntemleri ve sinyal sırası; `SIMULATE` bayrağı; `interactive=false` ipucu okumalarda; `RemovePackages` argümanları;
  hata adları; `Finished` öncesi bağlantı kopması.
- `desktop/snapd.rs`: geçici dizinde sahte Unix soketi sunucusu (`UBIKIT_SNAPD_SOCKET`): `Content-Length` ve `chunked`
  yanıtlar, 16 MiB sınırı, zaman aşımı, `X-Allow-Interaction` başlığının yalnız yazmalarda gönderilmesi, change izleme
  (`Doing` → `Done`/`Error`), `abort`; etkin revizyonu silme isteğinin **gönderilmemesi**.
- `desktop/flatpak.rs`: sahte CLI (`tests/fakes/flatpak`) ile keşif, liste/arama/güncelleme ayrıştırma, yazma
  komutlarının argüman dizisi, ikili yokken gizlilik.
- `desktop/signals.rs`: testin kendi `sleep 60` çocuğu üzerinde gerçek pidfd: TERM, `start` uyuşmazlığında `Gone`
  (gönderim yok), çıkmış çocukta `ESRCH` → `Gone`; SIGTERM'i yok sayan çocukta (`trap '' TERM`) 5 s sonra SIGKILL
  (sahte saatle grace; gerçek sinyal yalnız çocuğa).
- `features/*` (`Runtime<MemoryBackend>` + `FakeDesktop` + sahte metrik kaynakları + geçici dizinler):
  - `port_manager`: `list` satırları (kendi/başkası/soket birimi), `kill` kimlik ve inode yeniden doğrulaması,
    `confirmed`'sız `InvalidArgs`, `stop_service` iki birim sırası, korumalı birim.
  - `kill_process`: `list` (ölçülüyor → CPU), gruplar, 3 s önbellek, `kill` TERM → grace → KILL (sahte süreç TERM'i yok
    sayar), `kill_name` yalnız verilen kimlikler, `kill_tree` sırası, `kill_app` `KillUnit` çağrıları, `restart`
    (quit → `UnitRemoved` → `launch_desktop_file`; 10 s zaman aşımı), Ubikit süreci için `AppActivator::quit`,
    korumalılar.
  - `app_updates`: üç kaynak birleşimi, bir kaynak hatası, apt grubu sayıları (güvenlik/otomatik/bekletilen), kurallar,
    `rev` geçersiz onay, güncelleme sırası, arka plan zamanlayıcısı (kaçırılan 180 s, telafi yok), bildirim yalnız yeni
    ve otomatik olmayanlar için, `notified` kalıcılığı, `reboot_required`.
  - `package_manager`: kurulu gruplar, arama birleştirme ve eski `search_id`'nin atılması, apps-only süzgeci (G1'in iki
    yolu da), önizleme uyarıları (`meta`, `many`, `essential` → ret, `classic`), `preview_id` eskimesi, iş evreleri ve
    8/6/20 s temizliği, iptal.
  - `uninstaller`: beş kaynak için kaldırma yolu ve çağrıları, koruma, kalıntı grupları ve ön işaretler (elle kurulmuşta
    hepsi işaretsiz), uygulama açıkken kapatma sırası, paket yolu başarısızsa hiçbir taşıma yok, snap sonrası
    `~/snap/<ad>` yeniden denetimi, `rev` geçersizliği.
  - `cleaner`: geçici `HOME` ağacında her kategori (fikstür betiği `tests/fixtures/cleaner-home.sh`), bağların ve
    bağlama noktalarının atlanması, sert bağ tekilliği, pnpm `nlink`, iptal ve `partial`, temizleme sırası (Çöp önce),
    taşıma anında değişen öğe, otomatik temizliğin yalnız güvenli kısmı ve yetkisizliği, bildirim, `run_schedule_now`.

### 21.3 D-Bus entegrasyon testleri (`crates/ubikitd/tests/dbus_appmgmt.rs`)

Servis `UBIKIT_DESKTOP_FAKE=1`, `UBIKIT_SYSTEM_SOURCE=fake`, `GSETTINGS_BACKEND=memory` ve geçici XDG dizinleriyle başlar
(dizinler `dbus-run-session`'dan önce; sahip doğrulaması).

1. `GetCatalog`: altı özellik `implemented: true`, §2 alanları; görünür girdi sayısı 37.
2. Altı özelliği kur → §15 durum alanlarının tamamı; `env` sahte değerlerle.
3. Yıkıcı her eylem `confirmed`'sız → `InvalidArgs`; eski `rev`/`preview_id` → `Failed` (Vorssaint metni).
4. Temizleyici: `scan` → `results` → `set_group` → `clean` → `Calls()` taşınan yollar yalnız sahte `HOME`'da; Çöp
   boşaltma önce.
5. Kaldırıcı: deb (sahte PK `RemovePackages` argümanları), snap, Flatpak, AppImage, kullanıcı başlatıcısı.
6. Paket yöneticisi: arama, önizleme, kurma; sahte PK `ONLY_TRUSTED` bayrağı her yazmada.
7. Güncellemeler: `check`, `list`, `update` sırası.
8. Süreç/port: `list`, `kill` → `Calls()` sinyal kaydı (gerçek sinyal yok), `stop_service` → `StopUnit` bayrağı
   `ALLOW_INTERACTIVE_AUTHORIZATION`.
9. `FeatureStateChanged` gövdelerinde sahte dosya yolları, süreç adları ve arama sorgusu **geçmez** (sinyal izleme).
10. İç eylemler dışarıdan → `InvalidArgs`. `ExportSettings` yeni anahtarları içerir, durum dosyalarını içermez; seçenek
    dışı `schedule`/`background-check`/`sort-column` içe aktarımı reddedilir.

Makefile'ın `dbus-run-session` satırına `--test dbus_appmgmt` eklenir (Aşama 6 D40 kuralı).

### 21.4 Eklenti testleri (`gjs -m tests/extension/run.js`)

`app-mgmt-model.js` (kart metinleri, `ngettext`, boyut biçimi, satır içi onay durum makinesi ve 2,4 s, debounce),
`tools-model.js` (on bir kart, `show_in_panel`), `launcher-model.js` (`RUN`'da üç yeni öğe, kurulu değilken görünmez,
yeşil nokta koşulları), kart sınıfları sahte istemciyle (doğru `Invoke`/`OpenSettings`; silme onayı sunmaz; port
kartında `confirmed: true`). Lint: `eslint`.

### 21.5 Ayarlar uygulaması

`has_page` (altı sayfa); arama dizini testleri; G4/G3 sonuçlarına göre satır görünürlüğü; arka uç yokken seçeneklerin
oluşturulmaması; `procs_list` sıralama/süzgecinin sayfa tarafından kullanılması; onay pencerelerinde `body-use-markup =
false`.

### 21.6 Diller arası ortak vektörler

| Dosya | Tüketenler | Kapsam |
|---|---|---|
| `tests/vectors/review-may-trash.json` | Rust `review` | §21.1 |
| `tests/vectors/leftover-match.json` | Rust `apps::leftovers` | §21.1 |
| `tests/vectors/unattended.json` | Rust `packages::unattended` | §21.1 |
| `tests/vectors/screenshot-names.json` | Rust `cleaner::screenshots` (G4 üretir) | §21.1 |
| `tests/vectors/format-size.json` | JS `app-mgmt-model.js`, Rust `glib::format_size` | 0 B, 999 B, 1 kB, 1,5 MB, 3,0 GB, TB sınırı |

`make check` = Aşama 6 tanımı + yeni cargo testleri + gjs testleri + `make check-po`. Prototipler `make check`'e girmez.

## 22. Enerji ve performans bütçesi

| Senaryo | ubikitd | Not |
|---|---|---|
| Altı özellik kurulu, zamanlamalar kapalı, ayarlar kapalı, 60 s boşta | < %0,1 CPU, sinyal yok | izleyici/zamanlayıcı yok |
| Otomatik temizlik ya da arka plan denetimi açık | tek atımlık zamanlayıcı + `/etc/localtime` izleyicisi | uyanma sinyali Aşama 6 aboneliği |
| Süreç sayfası açık ve odakta | `list` başına ≤ 25 ms (400 süreç), 3 s'de bir | odak kaybında çağrı yok |
| Port listesi | ≤ 15 ms (kendi fd'leri ≤ 5 000) | yalnız istekle |
| Temizleyici taraması | havuz iş parçacığında; ana döngü takılmaz (≤ 5 ms işler) | 10 GB/400 000 dosya ≈ dakikalar; iptal edilebilir |
| Paket araması | apt yerel ≤ 1 s; snap ağ ≤ 8 s | sonuçlar ≤ 200 / arka uç |

- **RSS:** ubikitd Aşama 6 temeline göre boşta ≤ +1 MB; tarama sırasında öğe listesi (≤ 50 000 öğe) ≤ +20 MB, `dismiss`
  sonrası bırakılır; DEP-11 kümesi (yedek yol) ≤ 2 MB.
- **D-Bus:** durum sinyalleri ≤ 2 KB; liste yanıtları ≤ 4 MB (süreç listesi 5 000 satır sınırı).

## 23. Paketleme, kurulum ve kaldırma

- Yeni çalışma zamanı bağımlılığı yok (PackageKit Aşama 5'ten `depends`'te; snapd ve Flatpak isteğe bağlı, yoksa
  gizli). `.deb` `recommends` += `gnome-system-monitor` (zaten Ubuntu varsayılanı). Derleme bağımlılığı yok.
- `make install` / `packaging/install.sh` (sudo yok): yeni simgeler eklentinin `icons/` dizinine; şema anahtarları;
  `.mo` dosyaları. Yeni ikili yok.
- `packaging/uninstall.sh --purge`: `~/.local/state/ubikit/{cleaner,app-updates}.json` de silinir. Ubikit'in kaldırılması
  kurulan paketlere, Çöp'e taşınmış öğelere ve Ubikit'in kurduğu AppImage'lara dokunmaz.
- `.deb` `extended-description` altı yeni özelliği anar.
- Makefile: `--test dbus_appmgmt` (§21.3).

## 24. Uygulama sırası ve paralellik

**Varsayılan sıralıdır: aynı anda bir alt ajan** (kullanıcının 2026-10-28 kuralı, her proje için); paralel şerit yalnızca
kullanıcı o belirli parti için açıkça onay verirse açılır, eski onay devretmez (D48). Her dalga ilgili crate testleri ve
`make test-extension` ile kapanır; `make check` (çeviri dahil) yalnız kapanış dalgasında. Küçük, yeşil adımlarda commit.

| Dalga | İçerik |
|---|---|
| **8.0 Temel** | Aşama 0 yol haritası notu (D2); katalog değişiklikleri (§2); `ubikit-core` modülleri (§5.3: `schedule`, `procs_kill`, `procs_list`, `sockets`, `review`, `apps/*`, `mo`); `ProcSample.start`; şema iskeleti (27 anahtar); `desktop/` yeni port iskeletleri + `FakeDesktop` + `desk_*` |
| **8.1 Port yöneticisi** | `SystemSource::proc_net`/`own_socket_inodes`, `desktop/signals.rs`, `desktop/units.rs`, `features/proc_actions.rs`, `port_manager`; ayarlar sayfası; port kartı |
| **8.2 Süreç sonlandır** | `kill_process` (liste, gruplar, eylemler, yeniden başlatma, servis durdurma); ayarlar sayfası |
| **8.3 Paket arka uçları** | **G1 → G2 kapıları (ilk görev)**; PackageKit genişlemesi; **G3 kapısı (snap şeridinin ilk görevi, elle)**; snapd istemcisi; Flatpak CLI + sahte CLI; `pkg_job.rs`; `app_index.rs` |
| **8.4 Uygulama güncellemeleri** | `app_updates` + `unattended`; arka plan zamanlayıcısı + bildirim; ayarlar sayfası; güncelleme kartı |
| **8.5 Paket yöneticisi** | `package_manager`; ayarlar sayfası; paket kartı + hızlı panel görünümü |
| **8.6 Kaldırıcı** | `uninstaller` (kaynak yolları, kalıntılar, kapatma, AppImage); ayarlar sayfası (sürükle-bırak); kaldırıcı kartı + hızlı panel görünümü |
| **8.7 Temizleyici** | **G4 kapısı (ilk görev)**; `cleaner` (kategoriler, tarama, temizleme, otomatik temizlik); ayarlar sayfası; temizleyici kartı + hızlı panel görünümü |
| **8.8 Kapanış** | çeviri tamamlama (`po/tr.po`, `POTFILES`), paketleme, `README`, kabul (§25) |

- Sıra küçük ve yetkisizden büyüğe (R§11.1): 8.1/8.2 hiçbir paket arka ucuna bağlı değildir; 8.4–8.7 8.3'e bağlıdır;
  8.7 kaldırıcının kalıntı kurallarını (`apps::leftovers`) ve paket işlerini kullanır.
- **Paylaşılan dosyalar** (`gschema.xml`, `settings.rs`, `catalog.rs`, `features/mod.rs`, `desktop/mod.rs`,
  `desktop/fake.rs`, `testing.rs`, `panel/tools-model.js`, `launcher/launcher-model.js`, `search.rs`, `po/*`,
  `Makefile`) bir anda tek şeritte değişir; `po/tr.po` ve `po/POTFILES` yalnız kapanış dalgasında.

## 25. Kabul kriterleri (Aşama 8 tamam)

Bu makinede, gerçek oturumda doğrulanır. Yardımcı betik `tests/tools/fixtures.sh` (Aşama 6) + yeniler:
`ubk_pkg_snapshot` / `ubk_pkg_compare` (`sha256sum /var/lib/dpkg/status`, `snap list --all`, `flatpak list` varsa →
`$XDG_RUNTIME_DIR`), `ubk_cleaner_home` (deneme öğelerini oluşturur: `~/.cache/ubk-accept-cache/` (diğer önbellekler),
`~/.local/state/ubk-accept/x.log` (günlükler), `Exec=/nonexistent/ubk-accept` olan
`~/.config/autostart/ubk-accept-orphan.desktop` (sahipsiz başlangıç); `ubikit` önekli önbellekler hiç gösterilmediği
için ad `ubk-` öneklidir; kaldırıcı adımları için `ubk-accept.desktop` ve `~/Downloads/ubk-accept/run.sh`), `ubk_trash_seed`/Çöp kuralı (Aşama 6: kabul başında Çöp
boş değilse durur). **Her kabul oturumu `ubk_dconf_snapshot` + `ubk_pkg_snapshot` ile başlar ve `ubk_dconf_restore` ile
biter.** "(elle)" adımlar fiziksel eylem, parola ya da kullanıcının onayını gerektirir ve **kullanıcı tarafından**
yapılır; ajanlar yalnızca sonucu doğrular. "(göz)" görsel kontroldür.

1. `make check` temiz (cargo, gjs, `check-po`).
2. G1–G4 sonuçları §4 ve §27'ye kanıtıyla yazılmış; `packages::pk` ve `cleaner::screenshots` sabitleri, `SNAP_WRITES`
   sonuçla tutarlı.
3. `make install` + oturum yenileme: Özellik Merkezi'nde altı özellik kurulabilir; `kill_process` açıklamasında
   "unresponsive"/"yanıt vermeyen" yok; Flatpak kurulu olmadığı için hiçbir sayfada Flatpak seçeneği/rozeti yok (göz).
4. **Port yöneticisi:** `python3 -m http.server 8765` (deneme süreci) → sayfada 8765, süreç adı, "Tüm arayüzler"
   rozeti; "Tarayıcıda aç" sayfayı açar; "Sonlandır" onayı → süreç çıkar, satır düşer. Kök portları (631, 80 varsa) ve
   `postgres` (5432) satırları salt okunur, kullanıcı adıyla. Araçlar kartında 8765 ve satır içi onaylı sonlandırma.
   `kill_process` kurulu değilken de çalışır.
5. **Süreç sonlandır:** gnome-text-editor açık → grup "Text Editor"; "Sonlandır" onayı → kapanır; `sh -c 'trap "" TERM;
   sleep 600'` deneme süreci → "Sonlandır" → "Kapanması bekleniyor…" → 5 s sonra "Zorla sonlandırıldı". gnome-shell,
   Xwayland satırları kilitli, eylemsiz. "Yalnızca benim süreçlerim" başkalarını gizler. Sayfa arka plandayken
   (`dbus-monitor` ile) `list` çağrısı yok.
6. **Yeniden başlat:** gnome-text-editor grubu → "Yeniden başlat" → pencere kapanıp 10 s içinde yeniden açılır.
7. **Uygulamanın tamamı:** iki gnome-terminal penceresi/sekmesi → "Uygulamayı tamamen kapat" onayı süreç sayısını söyler →
   hepsi kapanır.
8. **Ubikit penceresi:** karalama defteri açıkken süreç listesinden sonlandırma onaysız ve not kaybı olmadan kapatır.
9. **(elle) Servisi durdur:** bir sistem servisinin süreci (ör. `postgresql@16-main`) → "Servisi durdur" → polkit istemi
   görünür → kullanıcı **İptal**'e basar → "Yetki verilmedi; hiçbir şey değişmedi.", servis `active` kalır
   (`systemctl is-active`). "Sistem İzleyicisi'nde aç" Süreçler sekmesini açar.
10. **Güncellemeler:** "Şimdi denetle" → apt satırı (bu makinede 0 ise "Sistem güncellemeleri" yok, "Her şey güncel"
    yalnız snap de yoksa) ve snap satırları (`snap refresh --list` ile aynı adlar). Bir snap'e "Bu uygulamayı denetleme"
    → satır düşer, `gsettings get … app-updates ignored` içerir; "Kaldır" ile geri gelir.
11. **(elle) Snap güncelleme:** bir snap seçilip "1 güncelle" → polkit istemi (G3) → kimlik doğrulanınca güncellenir
    (`snap list` revizyonu); çalışan bir uygulamada "Uygulamayı kapatınca güncellenecek".
12. **Arka plan denetimi:** `background-check = daily`, `app-updates.json`'da `last_check` 2 gün öncesine çekilip servis
    yeniden başlatılınca 180 ± 10 s sonra tek bildirim (yalnız snap/otomatik olmayan apt); ikinci yeniden başlatmada
    aynı bulgular için bildirim yok.
13. **Paket arama:** "gimp" → apt'de uygulama satırı var, `libgimp*` yok; "Tüm paketler" açınca `libgimp*` de görünür.
    Snap sonuçları ve "Snap araması Snap Store'a gönderilir." notu.
14. **(elle) Paket kur/kaldır:** apt `hello` → onayda ek paket listesi (G2 yolu) → polkit → kurulur (`dpkg -l hello`);
    aynı paket kaldırıcıdan kaldırılır → önizleme, "Yapılandırma dosyaları sistemde kalabilir.", polkit, kaldırılır.
    `ubk_pkg_compare` yalnız `hello` farkını gösterir.
15. **Kaldırıcı — koruma:** Dosyalar, Ayarlar, Terminal seçicide yok; `nautilus.desktop` sürüklenince "Bu uygulama
    sistemin parçası; kaldırılamaz.".
16. **Kaldırıcı — AppImage:** Aşama 5 ile kurulmuş bir deneme AppImage'ı → üç dosya işaretli → "Çöp'e taşı" → üçü de Çöp'te
    (`gio list trash:///`), `~/.local/share/applications`'ta girdi yok.
17. **Kaldırıcı — kullanıcı başlatıcısı:** `~/.local/share/applications/ubk-accept.desktop` (Exec `~/Downloads/ubk-accept/run.sh`)
    → başlatıcı ve `~/Downloads/ubk-accept` **işaretsiz** listelenir; hiçbiri seçilmeden "Kaldır" devre dışı; seçilince
    Çöp'e. `/usr` altında hiçbir şey değişmez (`ubk_pkg_compare`).
18. **Kaldırıcı — onay geçerliliği:** inceleme ekranındayken başka bir yüzeyden seçim değiştirilince (`ubk_invoke
    uninstaller set_checked …`) "Kaldır" → "Bu onay artık geçerli değil…".
19. **Temizleyici (elle: seçim):** `ubk_cleaner_home` sonrası "Tara" → güvenli bölümde deneme günlüğü ve öksüz
    başlangıç öğesi işaretli; deneme önbelleği "Diğer önbellekler"de işaretsiz; bilgi bölümünde apt önbelleği boyutu
    ve `sudo apt clean` komutu ("Kopyala"), onay kutusu yok. Deneme önbelleği dizinine `ln -s ~/Documents docs` bağı
    konursa bağ hiçbir boyuta ve listeye girmez. Kullanıcı **yalnız deneme öğelerini** seçili bırakır (diğer grupların
    onayını kaldırır; gerçek önbellekleri temizlemek kullanıcının kararıdır) → "%s temizle" → onay penceresi yalnız
    deneme yollarını listeler → deneme öğeleri Çöp'te, `~/Documents` dokunulmamış, metin "Çöp'e taşındı… Yer, Çöp
    boşaltılınca açılır."
20. **Temizleyici — taşıma anında değişiklik:** tarama sonrası bir deneme öğesi silinip aynı adla yeniden oluşturulunca
    temizlik onu atlar ("Taramadan sonra değişti").
21. **(elle, isteğe bağlı) Eski snap sürümleri:** bir eski revizyon seçilip temizlenir → polkit → `snap list --all`'da o
    revizyon yok, etkin revizyon aynı.
22. **Otomatik temizlik (yalıtılmış oturumda, geçici `HOME` + `ubk_cleaner_home`):** `schedule = daily`, saat 2 dk
    sonrası → zamanında yalnız güvenli kısım (deneme günlüğü + öksüz başlangıç öğesi) geçici Çöp'e, deneme önbelleği
    yerinde; bildirim "%s Çöp'e gönderildi."; polkit istemi açılmaz; Çöp boşaltılmaz. Gerçek oturumda otomatik temizlik
    kabul için açılmaz (gerçek önbellekleri taşırdı).
23. **(isteğe bağlı, Flatpak kurulursa)** Flatpak seçenekleri ve satırları görünür; bir kullanıcı kurulumu uygulaması
    listelenir. (Kullanıcı kararı: kurulu değilken bu adım atlanır.)
24. **Hızlı panel:** temizleyici, paket yöneticisi ve kaldırıcı kuruluyken üç kutucuk (2, 9, 12. sıralar) barındırılan
    görünümleri açar; Esc ızgaraya döner; "Gözden geçir…" ayarlar sayfasını açar.
25. **Enerji:** altı özellik kurulu, zamanlamalar kapalı, ayarlar kapalı, 60 s: `pidstat` ubikitd < %0,1;
    `dbus-monitor --session "sender='io.github.furkan.Ubikit1'"` sinyal yok.
26. **Gizlilik:** tarama/arama/süreç sayfası kullanılırken `FeatureStateChanged` gövdelerinde deneme dosya yolları, süreç
    adları ve arama sorgusu yok; `journalctl --user -u ubikitd` içinde de yok.
27. `LANGUAGE=tr` (ya da Ubikit dili Türkçe) ile altı sayfa, beş kart, onaylar ve bildirimlerde İngilizce metin kalmaz;
    `make check-po` geçer.
28. Kabul sonunda `ubk_pkg_compare` yalnız bilinçli adımların (14, 21, 11) farklarını gösterir; `ubk_dconf_restore`;
    deneme dosyaları Çöp'ten kullanıcı onayıyla boşaltılır.

## 26. Bilinen farklar (Vorssaint'le birebir eşlenemeyenler)

- **Temizleyici:** macOS `~/Library` kökleri yerine `~/.cache`, `~/.local/state`, geliştirici önbellekleri; iPhone
  yedekleri ve Xcode önbellekleri yok; eski snap sürümleri ve artık paketler Ubikit'e özgü (kalıcı, yetkili); kök
  gerektirenler yalnız bilgi; `/var/crash` bilgi; "freed" yerine "Çöp'e taşındı" (yer Çöp boşalınca açılır); ekran
  görüntüsü tanıma xattr yerine klasör + GNOME varsayılan adı (G4); WhatsApp indirmeleri yok.
- **Kaldırıcı:** elle kurulmuş sistem geneli uygulamalar kaldırılamaz (yalnız ev dizini kalıntıları, işaretsiz); dconf
  ayarları gösterilmez; snap kullanıcı verisini snapd yönetir; her deb kaldırmada parola (PackageKit `auth_admin`).
- **Paket yöneticisi:** Homebrew yerine apt/snap/Flatpak; popülerlik, tap güveni, "Update Homebrew", "Terminal'de aç"
  yok; güncellemeler `app_updates`'te.
- **Uygulama güncellemeleri:** App Store ve çevrimiçi katalog kaynakları yok; apt tek satır ve kuralsız; bildirim
  Ubuntu'nun kendi bildirimleriyle çakışmasın diye daraltılmış.
- **Süreç sonlandır:** başkasının süreci öldürülemez (yalnız sistem servisi durdurma ve Sistem İzleyicisi devri); "Kill"
  TERM'den 5 s sonra KILL'e yükselir; "Uygulamayı tamamen kapat" Ubikit'e özgü; "yanıt vermiyor" algılaması yok
  (GNOME'un kendi iletişimi var); Komut Çubuğu entegrasyonu yok.
- **Port yöneticisi:** başkalarının portları da (salt okunur) görünür; UDP isteğe bağlı; `kill_process` gerektirmez.
- **Saat değişimi:** saat ileri alınırsa zamanlanmış çalışma monotonik süre dolunca yapılır (geç).
- **Eklenti kapalıyken** kartlar ve hızlı panel görünümleri yoktur; ayarlar sayfaları ve zamanlanmış işler çalışır.

## 27. Karar günlüğü

| # | Karar | Gerekçe |
|---|---|---|
| D1 | **Kullanıcı kararı (2026-11-28):** altı özelliğin hepsi bu aşamada yapılır: `cleaner`, `uninstaller`, `package_manager`, `app_updates`, `kill_process`, `port_manager` | Yol haritası Aşama 8 (R§11.1) |
| D2 | **Kullanıcı kararı:** mesajlaşma/"WhatsApp indirmeleri" alt aracı ve düzenleyicisi yapılmaz; Aşama 0 yol haritasına not düşülür | Linux'ta kaynak sinyali yok; ad tahmini "asla tahmin etme" ilkesini bozar (R§0.5, R§10.3, R§11.3/1) |
| D3 | **Kullanıcı kararı:** yeni yazma yetkili ayrıcalıklı yardımcı yok; kök gerektiren temizlik (apt önbelleği, sistem günlükleri, `rc` paketler; ayrıca `/var/crash`) yalnızca boyut/sayı bilgi satırı, komut yalnız kopyalanır | `ubikit-helper` bilerek salt okunur (Aşama 2 §9.1); en büyük kazanç (eski snap'ler) yardımcısız alınabiliyor (R§11.3/2) |
| D4 | **Kullanıcı kararı:** Flatpak yalnızca kuruluysa desteklenir; yoksa hiçbir yüzeyde görünmez; sahte CLI ile test edilir | Ubuntu 24.04 varsayılanında yok, bu makinede sınanamaz (R§0.8, R§11.3/4) |
| D5 | **Koordinatör kararı:** "yanıt vermeyen süreç" algılaması ve `is-alive` rozeti yapılmaz; `kill_process` açıklamasından "unresponsive" çıkar; sayfada GNOME'un "Zorla Kapat" iletişimi notu; `is-alive` zamanlaması kapısı gereksiz | Vorssaint'te yok; GNOME zaten gösteriyor; rozet özelliği `both` yapardı (R§0.4, R§11.3/3) |
| D6 | **Koordinatör kararı:** paket araması varsayılan yalnız uygulamalar + "Tüm paketler" anahtarı (`all-packages`); "uygulama"nın tanımı G1'e bağlı (PackageKit `application` süzgeci ya da DEP-11 yedeği) | apt araması kütüphanelerle binlerce satır döndürür; Vorssaint formül/cask ayrımının karşılığı (R§11.3/5) |
| D7 | **Koordinatör kararı:** başka kullanıcıların ve sistemin süreçleri/portları görünür ama salt okunur; sistem birimleri için systemd'nin kendi polkit istemiyle "Servisi durdur"; ayrıca "Sistem İzleyicisi'nde aç" | Yeni yardımcı gerektirmez; Vorssaint'in yönetici istemli öldürmesinin güvenli karşılığı (R§11.3/6) |
| D8 | **Koordinatör kararı:** kaldırıcı deb, snap, Flatpak ve Ubikit'in kurduğu AppImage'larda tam; elle kurulmuş uygulamalarda yalnız kullanıcı başlatıcısı ve ev dizini kalıntıları, varsayılan işaretsiz; `/usr`'a ya da `$HOME` dışına PackageKit/snapd/Flatpak dışında asla dokunulmaz | Paket yöneticisi olmayan dosyaları kök olmadan güvenle silmenin yolu yok (R§11.3/7) |
| D9 | **Koordinatör kararı:** apt tek açılır "Sistem güncellemeleri (N, M güvenlik)" satırı; snap ve Flatpak uygulama başına; arka plan denetimi varsayılan kapalı; açıkken yalnız snap/Flatpak ve unattended-upgrades'in kurmayacağı apt güncellemeleri duyurulur | update-notifier ile çift bildirim olmasın; apt yüzlerce kütüphane satırı üretir (R§11.3/8–9) |
| D10 | **Koordinatör kararı:** port yöneticisi `kill_process` kurulu olmadan da süreç sonlandırır (ortak `proc_actions` + `ubikit_core::procs_kill`) | Vorssaint'teki bağımlılık yalnız Kill Process'in beta olmasından (R§11.3/10) |
| D11 | **Koordinatör kararı:** her ayrıcalıklı işlem PackageKit / snapd / systemd / Flatpak'ın kendi yetkilendirmesinden geçer; Ubikit `sudo`/`pkexec` çalıştırmaz, parola saklamaz | Güvenlik ilkesi; yeni polkit eylemi gerekmez (R§0.2, R§10.1) |
| D12 | **Koordinatör kararı:** araştırmanın açık bıraktığı her nokta güvenli varsayılan alır; davranışı belirleyenler erken, yalıtılmış kapılarla (G1 PackageKit salt okunur, G2 `SIMULATE` yetkisizliği, G3 snapd etkileşimli yetkisi, G4 ekran görüntüsü adları) kapanır; hiçbir kapı gerçek makinede yıkıcı değildir (salt okuma, `SIMULATE` + `interactive=false`, var olmayan nesneye istek); purge, `~/snap/<ad>`, Flatpak biçimi, revizyon silme ve systemd istemi kapısız güvenli varsayılanla (§4.5) | Aşama 6 D35 ilkesi: yalnız gerçek bilinmeyene kapı |
| D13 | **Koordinatör kararı:** yüzeyler Aşama 6 desenleriyle: özellik başına ayarlar sayfası (arama girdileriyle), Vorssaint'in panelde gösterdiği beşi için Araçlar sekmesi kartı, üçü için hızlı panelde barındırılan görünüm; Türkçe tam; dil seçeneğine uyulur; gizli girdi kuralları; eklenti ayar yazmaz | Tutarlılık (R§1) |
| D14 | **Koordinatör kararı:** kullanıcı verisinin güvenliği — temizleyici önizleme listesi ve açık onay olmadan silmez; mümkün olan her şeyi Çöp'e taşır, olmayanları (Çöp boşaltma, snap revizyonları, paketler) "kalıcı" diye işaretler; taranan köklerin dışına bağ izlemez; kaldırıcı kalıntıları her zaman gözden geçirilir; sonlandırma SIGTERM, süre sonunda SIGKILL, Ubikit dışı süreçlerde onaylı | Vorssaint "önce gözden geçir, sonra Çöp" modeli (R§0.1) |
| D15 | Silme/kaldırma/paket değişikliği onayı yalnız ayarlar penceresinde, her öğe listelenmişken; Shell kartları tarar, özetler ve sayfayı açar; tek istisna port kartında tek kendi sürecini satır içi onayla sonlandırmak | Shell menüsünde yüzlerce öğelik önizleme güvenle gösterilemez; D14'ün "önizleme listesi" şartı |
| D16 | Büyük listeler (süreç, port, arama, öğe, güncelleme) durum sinyalinde değil sorgu eyleminin yanıtında; durum yalnız sayılar, aşama, `rev` | Sinyaller her dinleyiciye gider (gizlilik, boyut) |
| D17 | Seçim daemon'da tutulur ve `rev`'lidir; onay `rev`/`preview_id` taşır, uyuşmazsa Vorssaint'in "This confirmation is no longer valid…" iletisi | Kart ve sayfa aynı seçimi görür; eski onay yeni öğeye uygulanmaz (R§1, R§3.2) |
| D18 | Özellikler arası paket iş kuyruğu yok; özellik başına tek iş; PackageKit ve snapd kendi sıralamasını yapar, çakışma hataları metne çevrilir | Basitlik; arka uçlar zaten kilitli |
| D19 | Arka ucu (PackageKit, snapd, Flatpak, gnome-system-monitor) olmayan her seçenek/satır/rozet gizlidir; arka uç var ama hata veriyorsa ileti | Aşama 6 §2 gizli girdi ilkesinin özellik içi uzantısı; D4 ile tutarlı |
| D20 | Katalog: beş özellik `side = both`, `kill_process` `daemon`; `support = partial`: `cleaner`, `uninstaller`, `kill_process`; `app_updates` `energy = idle` | Kart/hosted görünüm Shell'de; Vorssaint'in yapıp Ubikit'in yapamadıkları dürüstçe; zamanlayıcı tek atımlık |
| D21 | TR adlar "Süreç Sonlandır" (İşlemi Sonlandır idi) ve "Port Yöneticisi" (Bağlantı Noktası Yöneticisi idi); metinde "süreç", "Çöp" | GNOME Sistem İzleyicisi terimi; Vorssaint TR kısa adı (R§9) |
| D22 | Temizleyici yalnız `$HOME` içinde dosya taşır (+ `trash:///` boşaltma, snapd, PackageKit); `/var/crash` dahil ev dışı her şey bilgi satırı | Tek, denetlenebilir sınır; kullanıcının sahip olduğu ev dışı dosyalar bile Çöp'e güvenle gidemez |
| D23 | Tarama ve ölçüm `gio::spawn_blocking` havuzunda; dosya sistemi sınırı geçilmez, bağ izlenmez, boyut ayrılmış blok, `(dev, ino)` tekil, pnpm'de `nlink == 1` | 10 GB'lık önbellekte ana döngü takılmasın; doğru boyut (R§10.2) |
| D24 | Sonuç metni "freed" yerine "%s Çöp'e taşındı … Yer, Çöp boşaltılınca açılır."; bildirim "%s Çöp'e gönderildi." | Dürüstlük: Çöp'e taşımak yer açmaz |
| D25 | Otomatik temizlik hafta günü ISO (1 = Pazartesi; Vorssaint'in 2'si), varsayılan 09:00 | GLib `DateTime::day_of_week` ile aynı sayım |
| D26 | Zamanlayıcılar tek atımlık; uyanmada ve `/etc/localtime` değişiminde yeniden hesap; ateşlemede duvar saati denetimi; boşta yoklama yok | Vorssaint gözlemcilerinin Linux karşılığı; enerji |
| D27 | "Sonlandır" = SIGTERM → `KILL_GRACE_MS = 5000` → SIGKILL (aynı kimlikse); "Zorla sonlandır" = SIGKILL; pidfd ile gönderim; Ubikit pencereleri `AppActivator::quit` ile, onaysız | D14; pid yeniden kullanımı yarışı kapanır; not kaybı olmasın |
| D28 | Korumalı süreçler ve birimler listesi (§3.3) | gnome-shell/oturum süreçlerini öldürmek oturumu kaybettirir (R§10.7) |
| D28a | Birim portu (`desktop/units.rs`, `procs_kill::unit_allowed`) işlem başına tür izin listesi uygular — istemcinin verdiği ada her D-Bus çağrısından önce, yazmadan önce de yetkisiz `GetUnit` ile çözülen yüklü birimin `Id`'sine ve tüm `Names`'ine (takma ad korumalı birime ulaşamaz, ör. `udev.service` → `systemd-udevd.service`; yüklü olmayan birim reddedilir): `KillUnit` yalnız `app-*.scope`/`snap.*.scope`; sistem `StopUnit` yalnız `*.service`/`*.socket` (tetiklediği birimlerden biri reddedilen soket de reddedilir); kullanıcı `StopUnit`/`DisableUnitFiles` yalnız `*.service`; `REFUSED_UNITS` (`*.slice`, `*.target`, `*.mount`, `*.device`, `*.swap`, `session-*.scope`, `init.scope`, `org.gnome.Shell*`, `gnome-session*`, `dbus*`, `systemd-*`, `gdm*`, `polkit*`) ve `PROTECTED_UNITS` her zaman reddedilir | Görev 11 incelemesi: yalnız `*.service` desenleri `dbus.socket`, `session-N.scope`, `user.slice`, `graphical.target` yoluyla aşılabiliyordu; ad D-Bus istemcisinden gelir |
| D29 | "Uygulamayı tamamen kapat" kullanıcı systemd yöneticisinde scope `KillUnit`; onay süreç sayısını söyler | Linux'ta en temiz "ağaç"; Terminal sekmeleri uyarısı (R§10.7) |
| D30 | Süreç listesi varsayılan olarak tüm kullanıcıları gösterir (Vorssaint); "Yalnızca benim süreçlerim" anahtarı (`only-mine`, kapalı) | Vorssaint birebir; GNOME alışkanlığına seçenek |
| D31 | Port: UDP varsayılan kapalı anahtar; sistem soket birimleriyle zenginleştirme; soket biriminde "Servisi durdur" = tetiklenen servis + soket | UDP gürültülü (R§10.8); soket etkinleştirmeli port yalnız servis durdurmakla kapanmaz |
| D32 | apt güncelleme grubu tek seçim birimidir, alt küme ve kural yok; atlama/denetlememe kuralları yalnız snap/Flatpak, GSettings `as` (`skipped-versions`, `ignored`) | Kısmi apt güncellemesi tutarsız durum üretebilir; güvenlik güncellemesi atlanmamalı |
| D33 | Duyurulmuş güncelleme kimlikleri ve son denetim/son otomatik temizlik durum dosyalarında, ayar değil | Ubikit kuralı: veri ayar değildir (Aşama 5 §13.6) |
| D34 | unattended-upgrades'in kuracağı apt güncellemeleri `apt-config dump` (Allowed-Origins, Origins-Pattern, kara liste, Periodic) + güncellemenin kökeni (G1: paket kimliği ya da `apt-cache policy`) ile belirlenir; köken bilinmiyorsa yalnız `security` otomatik sayılır | Varsayılan Ubuntu yapılandırması bu makinede okundu; özelleştirilmiş yapılandırmada da doğru |
| D35 | apt elle kurulanlar `/var/lib/apt/extended_states`'ten; artık gerekmeyenler `apt-get -s autoremove`'dan (ikisi de normal kullanıcıyla, salt okunur) | PackageKit'te "manual" süzgeci yok (R§10.5) |
| D36 | Kaldırıcı: uygulama açıksa onay metninde söylenir, `quit` → 5 s → scope TERM → 5 s → KILL; paket yolu başarısızsa hiçbir kalıntı taşınmaz; snap kaldırma sonrası `~/snap/<ad>` yeniden denetlenir; dconf'a dokunulmaz | R§10.4; yarım kaldırma olmasın |
| D37 | Elle kurulmuş uygulamada uygulama klasörü adayı yalnız `$HOME`, `~/Applications`, `~/Downloads`, `~/opt`, `~/.local/opt` köklerinin doğrudan çocuğu ve ad eşleşmesiyle; aksi yalnız `Exec` dosyası; hepsi işaretsiz | D8'in "ev dizini kalıntıları"nın sınırlı, öngörülebilir tanımı |
| D38 | Kalıntı eşleşmesi: exact = tam ad (işaretli), related = ≥ 4 karakterli, genel olmayan belirteç (işaretsiz); ters DNS yalnız tam kimlikle; başka kurulu uygulamanın exact adayı listeye girmez. **Düzeltme (Görev 7 incelemesi):** exact adaylar yalnız masaüstü dosyası kimliği, paket/snap adı ve ters DNS uygulama kimliğidir (`Name`, `Exec` taban adı, `StartupWMClass` yalnız belirteç verir; tek sözcüklü `Name=Fonts` `~/.local/share/fonts`'u işaretleyemez); oturumun paylaşılan klasörleri (`leftovers::NEVER`: `fonts`, `icons`, `themes`, `dconf`, `gtk-3.0`, `Trash`, `user-dirs.dirs` …) dört kökte ve XDG biçimlerinde asla sunulmaz; ters DNS = harfle başlayan ≥ 3 etiket; başka kurulu uygulamanın hakkı geniş kümeyle denetlenir (kimlik, paket, snap/Flatpak, `Exec` taban adı, `StartupWMClass`, `Name`: Writer kuruluyken Calc kaldırılırsa `~/.config/libreoffice` listelenmez) | Vorssaint güven düzeyleri (R§3.2); Linux'ta serbest adlar (R§0.6) |
| D39 | Testlerde sahte PackageKit (özel veri yolu), sahte snapd (geçici Unix soketi), sahte Flatpak CLI, sahte süreç/soket/birim tabloları; gerçek değiştiren çağrı ve gerçek sinyal yok (testin kendi çocuğu hariç); geçici XDG dizinleri `dbus-run-session`'dan önce | Aşama 6 olayı; kullanıcının makinesi korunur |
| D40 | Paket iş günlüğü yalnız bellekte, son 200 satır, `job_log` yanıtında | Vorssaint akan günlüğünün gizlilikle uyumlu karşılığı |
| D41 | Snap aramasının Snap Store'a gittiği sayfada yazılır | Gizlilik dürüstlüğü (ağ) |
| D42 | Ayrıştırılan alt süreçler `LC_ALL=C`, `LANGUAGE=` ile; kullanıcıya açılan uygulamalar oturumun diliyle | Kararlı ayrıştırma; Aşama 6 §27 |
| D43 | Araçlar sekmesi kart sırası: Aşama 6'nın altısı + Temizleyici, Kaldırıcı, Paketler, Güncellemeler, Portlar; hepsinin `show-in-panel` varsayılanı açık | Aşama 6 D26 ilkesi (yeni kartlar sona); Vorssaint `panelUtility*` varsayılanları |
| D44 | Ekran görüntüsü kategorisi G4'e bağlı; Ubikit dili değil gnome-shell'in ileti dili + İngilizce msgid; Aşama 7'nin klasörü o aşamada eklenir | Adı gnome-shell verir; Aşama 7 henüz yapılmadı |
| D45 | Önizlemesiz paket değişikliği yok: G2 ve `apt-get -s` ikisi de başarısızsa kurma/kaldırma devre dışı | D14; zincirleme kaldırma riski (R§10.4) |
| D46 | apt arındırma bilinmiyor: metin "Yapılandırma dosyaları sistemde kalabilir."; `rc` paketler bilgi satırı (`sudo apt purge '~c'`) | İki durumda da doğru (§4.5) |
| D47 | Yeniden başlatma gereksinimi `RequireRestart` ve `/var/run/reboot-required`'dan; "Yeniden başlat…" GNOME'un kendi iletişimini (`gnome-session-quit --reboot`) açar | Ubikit yeniden başlatmaz |
| D48 | Uygulama sırası 8.0 → 8.8, varsayılan sıralı tek alt ajan; paralel şerit yalnız kullanıcının o parti için onayıyla | Kullanıcının 2026-10-28 kuralı (her proje) |
| D49 | §25'te gerçek uygulama kapatan/öldüren (5–8) ve gerçek Çöpe taşıyan (16, 17, 19, 20) adımlar **kullanıcı (elle)** adımıdır; ajan yalnız komut çıktısını ölçer. Dalga sonu "çalışırken gör" denetimleri ajanda yalıtılmış oturumda yapılır; gerçek oturum yalnız kapanış dalgasında (8.8) ve kullanıcıyla. §18'e istisna yok | Koordinatör kararı (builder check 1) |
| D50 | Kapılar (G1–G4) kendi dalgalarının ilk görevidir; her kapı tek yolu seçer ve **yalnız seçilen yol** yapılır (testler seçilen yol içindir; G1 iki yol testi seçilen yolun iki dalı içindir). G3 elle adımı kullanıcı o an yoksa iş durmaz: güvenli yol `snap_writes = "app_center"` seçilir, kullanıcı sonra dener ve `interactive` çıkarsa küçük bir izleyen görev açılır | Koordinatör kararı (builder check 2) |
| D51 | Özellikler arası veri: daemon'a küçük, salt okunur bir paylaşılan durum (`SharedFacts`: son güncelleme kimlikleri + `packages_changed` sayacı) eklenir (8.0'da); `app_updates` yazar, `package_manager` okur; paket değiştiren her özellik sayacı artırır, ilgili özellikler önbelleğini yeniler. `package_manager` kendi güncelleme sorgusunu yapmaz (fazladan Snap Store çağrısı yok) | Koordinatör kararı (builder check 3) |
| D52 | Deb kaldırmada yalnız önizlemede gösterilen paketler kaldırılır: `RemovePackages(autoremove=false)` + önizlemede hesaplanan "bu kaldırmayla yeni sahipsiz kalanlar" listesi (SIMULATE'in autoremove'lu/autoremove'suz farkı; G2 yedeğinde `apt-get -s` iki kez). Önceden sahipsiz olanlar dokunulmaz, "Artık gerekmeyenler" Temizleyici'de ayrı kalır (D45) | Koordinatör kararı (builder check 4) |
| D53 | Shell paket kartı yazarken yalnız yerel kaynaklarda arar (apt önbelleği, Flatpak); Snap Store araması yalnız ayarlar sayfasında, D41 notu görünürken ya da karttaki açık "Snap Store'da ara" düğmesiyle yapılır — yazılan metin kendiliğinden ağa gitmez | Koordinatör kararı (builder check 5, gizlilik) |

**Prototip sonuçları** (kapı görevleri doldurur):

- G1 sonucu: (bekliyor)
- G2 sonucu: (bekliyor)
- G3 sonucu: (bekliyor)
- G4 sonucu: başarılı — kanıt: beş öğe (+ `-${i}` son eki) kaynakla aynı; yerel ayar `LANG=en_US.UTF-8` (`LANGUAGE`,
  `LC_ALL`, `LC_MESSAGES` boş); .mo yok (`en_US`, `en`; langpack ve `/usr/share/locale`) → `("Screenshots",
  "Screenshot from ")`; desene uyan 74, uymayan 5; klasör + dconf parmak izi önce/sonra aynı; ölçüt 4 (elle, isteğe
  bağlı) kullanıcıda bekliyor; `SCREENSHOTS = true`.

## 28. Öz-inceleme

- **Yer tutucular:** tek bilinçli boşluk §27'deki G1–G4 sonuç satırlarıdır; kapı görevleri doldurur ve o zamana kadarki
  güvenli yedekler §4'te açıkça yazılıdır. Başka "TBD" yoktur. PackageKit sayısal sabitleri `pk-enum.h`'den alınmış,
  G1'de gerçek PackageKit'e karşı (salt okunur) sabitlenecek değerlerdir.
- **Tutarlılık denetimleri:** varsayılanlar §7.1/§8.1/§9.1/§10.1/§12.1 tabloları ile §13 şemaları aynı (UDP kapalı;
  gruplama açık, CPU, tüm kullanıcılar; arka plan kapalı, bildirim açık; `all`, yalnız uygulamalar; Kapalı, 09:00,
  Pazartesi = 1, bildir açık, 30 gün; altı `show-in-panel` açık); anahtar sayısı 27 (3 + 4 + 6 + 4 + 2 + 8) → 175;
  sabitler (5 000 ms grace, 3 000 ms liste, 500 ms uzlaşma, 10 000 ms yeniden başlatma, 4 096 ağaç, 120/180/600 s, 10 dk
  bayatlık, 8/6/20 s iş temizliği, 200 günlük satırı, 256/512 liste sınırları) §3, §8, §9, §12, §15 ve §21'de aynı;
  durum alanları (§15) ile kartların okuduğu alanlar (§16) aynı (`phase`, `found_bytes`, `groups`, `app`, `search`,
  `apt`/`snap`/`flatpak`, `count`/`own`, `job`, `show_in_panel`); sinyallerde liste yok (§3.5 ↔ §15 ↔ §18 ↔ §21.3/9 ↔
  §25/26); Flatpak gizliliği (§2 ↔ §6.3 ↔ §17.1 ↔ §17.8 ↔ D4/D19).
- **Kapsam:** kullanıcı kararlarının hepsi yer aldı: altı özellik (§1, D1); kök gerektirenler yalnız bilgi, yeni
  yardımcı yok (§12.6, D3); Flatpak koşullu ve sahte CLI (§6.3, §21.2, D4); WhatsApp yok, kapsam dışı ve karar günlüğünde
  (§1, D2). Koordinatör kararları D5–D14 olarak kayıtlı: "unresponsive" düzeltmesi (§2, §17.3), arama kapsamı (§10.3),
  salt okunur başkaları + "Servisi durdur" + Sistem İzleyicisi (§3.3, §7.3, §8.3), kaldırıcı kapsamı (§11.3), apt tek
  satır ve bildirim daraltması (§9), port bağımsızlığı (§7), yetki ilkesi (§3.1, §18), kapılar ve güvenli varsayılanlar
  (§4), yüzeyler (§16, §17), veri güvenliği (§3.2, §3.3, §12.4, §18).

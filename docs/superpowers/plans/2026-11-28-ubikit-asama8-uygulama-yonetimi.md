# Ubikit Aşama 8 (Uygulama yönetimi) Uygulama Planı

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `tools` grubundaki altı özelliği (`port_manager`, `kill_process`, `app_updates`, `package_manager`, `uninstaller`, `cleaner`) Vorssaint davranışına en yakın biçimde, yalnız PackageKit/snapd/systemd/Flatpak'ın kendi yetkilendirmesiyle ve "önce gözden geçir, sonra Çöp" modeliyle uçtan uca kurulabilir hâle getirmek; dört prototip kapısını (G1–G4) ilgili kod yazılmadan önce kapatıp yalnız seçilen yolu yapmak.

**Architecture:** Saf kurallar (zamanlama, süreç kimliği/koruma, `/proc/net` ayrıştırma, gözden geçir → Çöp öğe modeli, masaüstü dosyası → kaynak, kalıntı eşleşmesi, paket metin ayrıştırıcıları, temizleyici politikası) `ubikit-core`'da; `ubikitd`'de altı yeni `Feature`, sistemle her temas `desktop/` portlarının arkasında (`Signals`, `Units`, `AppSource`, `Apt`, `Snaps`, `Flatpaks`, `Tools`, `SysFiles`; `FakeDesktop` + `desk_*` ile sahtelenir), ortak parçalar `features/{shared,blocking,proc_actions,pkg_job,app_index,fs_walk}.rs`. Liste verisi yalnız sorgu eylemlerinin yanıtında, durum sinyalinde yalnız özet (§3.5). Arayüz: ayarlar uygulamasında altı sayfa (onaylar yalnız orada, D15), eklentide beş Araçlar kartı ve üç barındırılan hızlı panel görünümü; kart mantığı gjs'te sınanabilen saf `*Logic` sınıflarında.

**Tech Stack:** Aşama 6 yığını (Rust 1.85+ workspace, zbus 5.19, glib/gio 0.22, gtk4 0.11 `v4_14`, libadwaita 0.9 `v1_5`, serde/serde_json, thiserror 2, async-trait, async-channel 2, futures 0.3, tracing, gettext-rs 0.8, libc 0.2; GJS 1.80 ESM, ESLint 9). **Yeni bağımlılık yok** (snapd HTTP/1.1 elle, `gio::SocketClient` üzerinde; pidfd `libc::syscall`). Çalışma zamanı: PackageKit 1.2.8 (apt), snapd 2.78 (`/run/snapd.socket`), isteğe bağlı Flatpak CLI, systemd kullanıcı/sistem yöneticileri, gvfs Çöp. Prototipler: `python3 -I` + `gi.repository.Gio` (yalnız `tools/proto/`).

**Spec:** `docs/superpowers/specs/2026-11-28-ubikit-asama8-uygulama-yonetimi-design.md` (bu planda `§n` o dokümanın bölümü, `Dn` karar günlüğü satırı, `Gn` kapı). Davranış kaynağı: `docs/research/vorssaint-app-management.md` (`R§n`). Stil referansı: `docs/superpowers/plans/2026-10-28-ubikit-asama6-gunluk-araclar.md`. Uygulayıcı kendi görevini ve görevin andığı spec bölümlerini okur; uzun tablolar (kategori tablosu §12.2, ayar satırları §17.2–17.7, terim sözlüğü §19, hata tablosu §20, kabul §25) spec'te kalır ve görev onları adıyla bağlar.

## Global Constraints

Aşama 0–6'dan (aynen geçerli):

- Hedef: Ubuntu 24.04 LTS, GNOME Shell 46, GTK 4.14, libadwaita 1.5, Wayland (X11 en iyi çaba, test edilmez). `metadata.json` `shell-version` değişmez.
- Lisans GPL-3.0-or-later; yorum alabilen her kaynak dosyanın ilk satırı `SPDX-License-Identifier: GPL-3.0-or-later` (Rust/JS `//`, Python/sh/Makefile `#`, XML/CSS `<!-- -->`/`/* */`; shebang varsa ikinci satır). JSON vektörleri hariç.
- Kimlikler: uygulama `io.github.furkan.Ubikit`; D-Bus adı/arayüzü `io.github.furkan.Ubikit1`, nesne yolu `/io/github/furkan/Ubikit`; eklenti UUID `ubikit@furkan.github.io`; gettext alanı `ubikit`; şemalar `io.github.furkan.Ubikit.<id-kebab>` (`/io/github/furkan/Ubikit/features/<id-kebab>/`).
- Katalog ID'leri kalıcıdır (Aşama 0 §4). **Tek yazar:** her ayar yazımı daemon'un `ctx.set`'inden ya da ayarlar uygulamasının düz anahtar bağlamasından geçer; `skipped-versions`/`ignored` yalnız daemon eylemleriyle (§13.7). **Eklenti hiçbir ayar yazmaz**; okuduğu yalnız Aşama 6'nın üç salt okunur istisnasıdır (kısayol anahtarları, `…monitor`, `language`); her tercih durum JSON'undan gelir.
- D-Bus API sürümü **1** kalır (yalnız eklemeler). `_` önekli eylemler yalnız `Msg::Internal` ile; dışarıdan `InvalidArgs("Bilinmeyen eylem: {}")`. Eksik/yanlış tipli argüman `InvalidArgs`; çalışmayan özellik `NotRunning`. **Yıkıcı her eylem `confirmed: true` ister** (yoksa `InvalidArgs`). Hata metinleri oluşturuldukları yerde çevrilir.
- Servis tokio kullanmaz; runtime uzun işi `await` etmez: uzun işler `glib::spawn_future_local` (testte `QueueSpawner`), disk yürüyüşleri ve büyük metin ayrıştırma `features/blocking.rs::Blocking` üzerinden `gio::spawn_blocking` havuzunda (D23; testte satır içi); sonuçlar `_` iç eylemleriyle döner. Yeni sürekli iş parçacığı yok.
- Her eşzamansız sonuç bir `gen` (her `start`/`stop`'ta artar) ve gerekiyorsa işe özgü kimlik (`scan_id`, `search_id`, `preview_id`, iş `id`) taşır; güncel olmayan sonuç sessizce atılır (Aşama 6 Review Focus 1 kuralı).
- **Yeni bağımlılık yok** (crate, JS kütüphanesi, `.deb` `depends`). `.deb` `recommends` += `gnome-system-monitor` (§23).
- Kaynak dil İngilizce; kullanıcıya görünen her dizgi çevrilebilir (Rust `gettext`/`ngettext`/statiklerde `n_()`, yer tutucular `crate::i18n::fill` `{}`; sırası değişen tek cümle için Görev 13'ün `i18n::fill_n` `{1}`/`{2}`; JS `_()`/`ngettext()`/`pgettext()` + `%s`/`%d`). §19 terim sözlüğü bağlayıcıdır ("süreç", "Çöp", hitap "siz"). Msgid kuralı aşağıda ("İngilizce kaynak metinleri").
- Dil seçeneği (Aşama 6 §27): daemon ve ayarlar uygulaması `language`'a, eklenti `LanguageController`'a uyar. PackageKit `locale=` ipucu `ubikit_core::language::started()`'a göre (`tr` → `tr_TR.UTF-8`, `en` → `en_US.UTF-8`, `system` → oturumun `LANG`'ı; §6.1). Ubikit'in kullanıcıya açtığı uygulamalar oturumun dilini alır (`language::restore_for_child` / `language::launch::context()`). **Ayrıştırılan her alt süreç** `LC_ALL=C`, `LANGUAGE=` ile, kabuksuz, argüman dizisiyle, 30 s zaman aşımı, stdout ≤ 16 MiB (D42, §5.4).
- **Gizli girdiler:** `!catalog::Entry::visible()` olan 27 girdi hiçbir yüzeyde görünmez; görünür girdi sayısı **37** değişmez (§2). Özellik içi gizlilik (D19): arka ucu (PackageKit, snapd, Flatpak, gnome-system-monitor) olmayan her satır/seçenek/rozet **oluşturulmaz**; "kurulu değil" rozeti de yoktur.
- **Gizlilik (§3.5, §18):** `FeatureStateChanged` ≤ 2 KB; liste, dosya yolu, paket adı (istisna: `job.names` en çok 3 ad + sayı, `uninstaller` `app.name`), süreç adı, komut satırı, port listesi, arama sorgusu taşımaz. Günlüğe (journal) yalnız eylem, sayı, boyut, arka uç, hata türü yazılır. İş günlükleri yalnız bellekte, son 200 satır (D40). Durum dosyaları paket adı dışında kişisel içerik tutmaz.
- Aşama 1–6 dersleri: JS `replace` ikinci argümanı fonksiyon; saf JS modelleri (`*-model.js`) hiçbir `gi://`/`resource:///` içe aktarmaz, kart sınıfları kararlarını saf `*Logic` sınıflarından alır; GTK sayfaları alt öğelere zayıf referans tutar, işleyici bağlandığı öğeyi yakalamaz, zamanlayıcılar `destroy`/`unmap`'te durur; güvenilmeyen metin `plain::row`/`plain::expander`/`set_use_markup(false)`, onaylar `adw::AlertDialog` `body-use-markup = false`; Shell 46 API'leri `gresource extract /usr/lib/gnome-shell/libshell-14.so <yol>` ile doğrulanır; uygulama başlatma yalnız `launcher::spawn_scoped`, `AppActivator` ya da `DesktopLauncher::launch_desktop_file` ile; `FakeDesktop` saatleri: `desk_wall` yalnız duvar saati, `desk_advance` ikisi birden.
- **Süreç adları 15 bayttır** (`comm`): kabuk betiklerinde ve kabulde 15 karakterden uzun ad için `pgrep -x`/`pkill -x` **kullanılmaz** (`pgrep -f <tam yol>` ya da `/proc/<pid>/exe`); Rust'ta korumalı/uyarılı ad eşleşmesi yalnız `procs_kill::comm_matches` ile (`gnome-session-binary` → `gnome-session-b`).
- Sahteler: `UBIKIT_DESKTOP_FAKE=1` (`FakeDesktop`, tüm yeni portlar), `UBIKIT_SYSTEM_SOURCE=fake` + `UBIKIT_SYSTEM_FAKE_FIXTURE=<json>` (spec'teki `UBIKIT_SYSTEM_SOURCE=fake` yazımı budur). **Plan kararı:** spec'in `UBIKIT_PK_BUS`, `UBIKIT_SNAPD_SOCKET`, `UBIKIT_FLATPAK` değişkenleri yayın kodunda okunmaz; birim testleri aynı yeri kurucu argümanıyla verir (`PkClient::on_bus`, `SnapdClient::new(socket)`, `CliFlatpaks::with_program(path)`), D-Bus testleri `FakeDesktop` kullanır. Salt okunur sistem dosyaları (`/etc/passwd`, `/etc/os-release`, `extended_states`, `/var/run/reboot-required`, `/var/cache/apt/archives`, `/var/crash`) yalnız `SysFiles` portundan okunur.

Güvenlik ve süreç kuralları (Aşama 6 dersleri + D11, D12, D39, D49):

- **Uygulayıcı ajanlar** `sudo`, `pkexec`, `su`, `gsm-kill` çalıştırmaz; **polkit penceresi tetiklemez**; gerçek PackageKit/snapd/Flatpak/systemd'nin **değiştiren** hiçbir yöntemini çağırmaz (tek istisnalar: G2'nin `SIMULATE` + `interactive=false` çağrıları ve G3'ün §4.3/1 isteği — var olmayan snap'e başlıksız; hepsi değişmezlik kanıtıyla); gerçek süreç öldürmez (yalnız testin kendi `sleep`/`sh` çocukları); gerçek kullanıcı dosyasını taşımaz/silmez, gerçek Çöp'e, dconf'a, GSettings'e dokunmaz; `make install`, gerçek `HOME`'da `packaging/uninstall.sh`, gnome-shell/ubikitd/systemd birimi yeniden başlatma, oturum kapatma **yapmaz**. Gerçek oturumdaki her adım (kurulum, "(elle)", "(göz)", gerçek uygulama kapatan/öldüren ve gerçek Çöp'e taşıyan kabul adımları) **kullanıcınındır**; ajan yalnız komut çıktısını ölçer (D49).
- **Yalıtılmış D-Bus testleri (Aşama 6 OLAYI, 2026-11-27: bir ajanın yalıtılmış sanılan oturumu gerçek `ubikitd`'yi D-Bus ile etkinleştirip gerçek bir notu yok etti):** geçici `HOME`/`XDG_DATA_HOME`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME`/`XDG_STATE_HOME`/`XDG_RUNTIME_DIR` ve `XDG_DATA_DIRS=/usr/share` **`dbus-run-session` başlamadan önce** dışa aktarılır — yalnız `tests/tools/isolated-bus.sh` (Görev 1) ile; veri yolunda bir Ubikit adı etkinleştirilebilir görünürse betik durur; `io.github.furkan.Ubikit1`'e daemon adı almadan **hiçbir çağrı yapılmaz** ve ad sahibinin pid'i testin başlattığı süreçle doğrulanır (`support::wait_ready`). Elle yalıtılmış oturum (kabul 22, kapı denemeleri) aynı betikle açılır.
- Kapılar (§4, D50): her kapı kendi dalgasının **ilk görevidir**; yalnız seçilen yol yapılır (seçilmeyen yolun kodu, testi, metni yazılmaz). Sonuç kapı görevinin commit'inde spec §4.x sonuna ve §27 "Prototip sonuçları"na tek satırla: "Gn sonucu: başarılı/başarısız — kanıt: …". Kapı başında ve sonunda değişmezlik kanıtı (§4 girişi) alınır ve aynı olduğu gösterilir. Prototipler `tools/proto/` altında, `make install`/`make check`'e girmez. **G3'ün elle adımı:** kullanıcı o an yoksa iş durmaz, `SNAP_WRITES = AppCenter` seçilir (D50).
- Commit mesajları İngilizce, Conventional Commits; **her commit iki satırla biter:**
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`
  `Co-Authored-By: Furkan Özdemir <74561643+Furkan-Ozdemir@users.noreply.github.com>`
  (Görevlerdeki commit adımları yalnız mesajın ilk satırını verir; bu iki satır her zaman eklenir.) **Sık commit:** her yeşil adımda (test + geçti, modül bitti, düzeltme) küçük commit; yanıt vermeden önce bitmiş iş commit'siz kalmaz. `git add` yalnız görevin kendi yollarıyla (asla `-A`/`.`/`commit -a`); `.git/index.lock`'ta 2 s bekleyip en çok 5 kez yeniden dener.
- **Aynı anda bir alt ajan** (varsayılan sıralı, D48); paralel parti yalnız kullanıcının **o parti için** açık onayıyla, asla 3'ten fazla; eski onay devretmez. Paralel çalışan görevler aynı crate'i aynı anda derlemez/sınamaz.
- **`po/` yalnız Görev 40'ındır.** Önceki görevler `make check`, `make check-po`, `make pot` çalıştırmaz; `po/`'da değişiklik olursa `git checkout -- po/` ile geri alır.
- Görev denetimleri (adımlarda adıyla anılır):
  - **G-check(crate…)**: `cargo fmt --all --check && cargo clippy -p <crate> --all-targets -- -D warnings && cargo test -p <crate>` (her crate için).
  - **D-check**: `make schemas && tests/tools/isolated-bus.sh cargo test -p ubikitd --test dbus_appmgmt -- --test-threads=1` (yalnız Görev 1'den sonra; öncesinde Makefile'daki satır).
  - **E-check**: `make test-extension && npx --no-install eslint extension tests/extension`.
- Bir port/tip ilk tüketicisinden önce eklenirse `#[cfg_attr(not(test), allow(dead_code))] // used by Task N` taşır; Task N bu satırı siler; Görev 40'ta `grep -rn 'used by Task' crates/` boş olmalıdır.
- **Ayarlar araması:** yeni her ayar satırı kararlı widget adı (`.name("<satır-kimliği>")`, §17.2–17.7 kimlikleri) taşır ve `crates/ubikit-settings/src/search.rs` `ENTRIES`'e `SearchEntry {page, row, title, subtitle, keywords}` olarak eklenir (koşullu gizlenenler dahil, §17.8; anahtar sözcükler §17.8 tablosu); `page_source` yeni sayfayı kaydeder.

Aşama 8'e özgü sabitler (spec'ten birebir):

- Süreç (§3.3, §8): kimlik `(pid, start)` (`/proc/<pid>/stat` alan 22); `KILL_GRACE_MS = 5000`, `RECONCILE_MS = 500`, `LIST_CACHE_MS = 3000`, `RESTART_WAIT_MS = 10000`, `TREE_LIMIT = 4096`; liste ≤ 5 000 satır (aşılırsa CPU'ya göre ilk 5 000 + `truncated`); korumalı süreç/birim listeleri §3.3 (D28); uygulama scope'u TERM → 5 s → KILL.
- Port (§7): TCP `0A`, UDP `07` + uzak adres sıfır; `browser_url` `0.0.0.0` → `127.0.0.1`, `::` → `[::1]`; kart en çok 6 kendi portu.
- Paket işi (§3.4): özellik başına tek iş; aşamalar `preparing` → (`simulating`) → `authorizing` → `downloading` → `installing|removing|updating` → `finishing` → `done|failed|cancelled`; bitmiş iş 8 s (başarı) / 6 s (iptal) / 20 s (hata) kalır; günlük ≤ 200 satır; önizleme 10 dk geçerli; yazmalar yalnız `ONLY_TRUSTED`.
- snapd (§6.2): istek başına bağlantı, `Connection: close`, gövde ≤ 16 MiB, okuma 10 s, `/v2/find` 8 s, change izleme 1 s aralık; ad `^[a-z0-9-]{1,40}$`; apt adı `^[a-z0-9][a-z0-9+.-]*$`; Flatpak kimliği ters DNS.
- Zamanlama (§3.6): kaçırılan temizlik 120 s, kaçırılan denetim 180 s, elle oturum sürüyorsa 600 s erteleme, yüzey açılışında denetim bayatlığı 10 dk; ilk etkinleştirmede telafi yok; hafta günü ISO 1 = Pazartesi (D25).
- Sınırlar: kurallar (`skipped-versions`, `ignored`) ≤ 256; `notified` ≤ 512; arama sorgusu 2–64 karakter, arka uç başına ≤ 200 sonuç, kartta 300 ms (kaldırıcı kartı 200 ms) debounce; `apps` ≤ 500; uygulama dizini önbelleği 60 s; tarama grubu 60 s'yi aşarsa "boyut ölçülüyor…"; satır içi onay hatası 2,4 s; systemd `JobRemoved` ≤ 30 s.
- GSettings anahtar sayısı 148 → **175** (§13); durum dosyaları `${XDG_STATE_HOME:-~/.local/state}/ubikit/{cleaner,app-updates}.json` (0600, atomik `clipboard::persist::write_private_atomic`, ayar değil, dışa aktarılmaz, `--purge` siler).
- Araçlar kart sırası (D43): `['clipboard', 'url', 'shelf', 'scratchpad', 'cleaning', 'launcher', 'cleaner', 'uninstaller', 'packages', 'updates', 'ports']`; hızlı panel `ITEMS` sırası değişmez (`cleaner`, `package_manager`, `uninstaller` 2., 9., 12.).
- Kapı sonuç sabitleri: G1 → `ubikit_core::packages::pk::{APPS_FILTER, ORIGIN}`; G2 → `pk::PREVIEW`; G3 → `ubikit_core::packages::snapd::SNAP_WRITES`; G4 → `ubikit_core::cleaner::screenshots::SCREENSHOTS`. Kapı sonuçlanana kadar güvenli varsayılan: `APPS_FILTER = Dep11`, `ORIGIN = AptPolicy`, `PREVIEW = AptGetSimulate`, `SNAP_WRITES = AppCenter`, `SCREENSHOTS = false`.

## Review Focus

Spec'in ima ettiği ama hiçbir spec testinin yoklamadığı, kullanıcıyı en olası ısıracak beş girdi/durum (en olası önce). Her satırın testi sahibi görevin adımlarına eklendi.

1. **Zombi ve çıkmakta olan süreçler:** `kill_process` listesinde `Z` durumundaki (ebeveyni toplamamış) bir süreç; ona "Sonlandır" sonsuza dek "Kapanması bekleniyor…" göstermemeli, uzlaşmada geri gelmemeli → zombi listelenmez, ona giden sinyal `Gone` sayılır (Görev 5: `pid_stat_reads_the_state`; Görev 10: `zombie_is_gone_without_a_signal`; Görev 16: `zombies_are_not_listed`).
2. **Sabit kökün kendisi sembolik bağ** (`~/.cache` başka diske bağlı — yaygın kurulum): tarama ya tüm grubu "Taramadan sonra değişti" diye düşürmemeli ya da bağın ötesine sınırsız yürümemeli → kök tarama başında bir kez kanonikleştirilir, öğeler kanonik kökün doğrudan çocuklarıdır, `may_trash` kanonik üstü karşılaştırır; `CRITICAL` hem gerçek hem kanonik yolda uygulanır (Görev 6: `root_symlink_is_resolved_once`; Görev 36: `cache_root_symlinked_to_another_dir_is_scanned_there`).
3. **Özellik durdurulurken/yeniden başlarken süren iş:** tarama, önizleme, sonlandırma süresi ya da paket işi sürerken özellik kapatılır ya da servis yeniden başlar; geç gelen `_` sonuç yeni oturumun durumuna uygulanmamalı, `job`/`busy` takılı kalmamalı, süre dolunca ölü bir kimliğe KILL gitmemeli → `gen` kuralı + `stop`'ta zamanlayıcılar/izleyiciler bırakılır (Görev 12: `grace_timer_is_dropped_on_stop`; Görev 25: `late_events_of_a_stopped_job_are_dropped`; Görev 36: `scan_results_after_restart_are_dropped`).
4. **UTF-8 olmayan, satır sonu ya da `: ` içeren yollar:** `~/.cache`'te geçersiz UTF-8 adlı bir girdi, `dpkg-query -S` çıktısında `diversion by` satırı ve `:` içeren yol; D-Bus JSON'u geçersiz UTF-8 taşıyamaz → eylem her zaman öğe `id`'siyle ve kayıtlı bayt yoluyla yapılır, ekranda `display()` kayıplı gösterilir, sahiplik yanlış pakete atanmaz (Görev 20: `dpkg_owners_skip_diversions_and_keep_colons`; Görev 32: `non_utf8_leftover_is_trashed_by_its_bytes`; Görev 37: `non_utf8_entry_is_trashed_by_its_bytes`).
5. **Aynı onayın iki kez gelmesi:** "Temizle"/"Kaldır"/"Güncelle" çift tıklanır ya da kart ve sayfa aynı anda onaylar; iş iki kez çalışmamalı → ilk kabul edilen onay `rev`'i artırır ve fazı değiştirir, ikincisi `Failed` (geçersiz onay ya da "Başka bir paket işlemi sürüyor.") alır, arka uca tek çağrı gider (Görev 26: `second_update_is_refused`; Görev 32: `second_remove_while_removing_is_refused`; Görev 37: `second_clean_while_cleaning_is_refused`).

---

## Dosya yapısı

Görev numaraları parantezde; birden çok görev değiştiriyorsa sıra soldan sağa. "Plan kararı" işaretliler spec §5'te yoktur (tek sorumluluk ya da sınanabilirlik için eklendi).

```
docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md        §3 "mesajlaşma indirmeleri yapılmadı, D2" notu (T1)
docs/superpowers/specs/2026-11-28-ubikit-asama8-uygulama-yonetimi-design.md   §4.1+§27 G1 (T18), §4.2+§27 G2 (T19), §4.3+§27 G3 (T22), §4.4+§27 G4 (T35)
Makefile                                   test hedefi isolated-bus.sh ile (T1), --test dbus_appmgmt (T2)
data/io.github.furkan.Ubikit.gschema.xml   altı şema (T3)
tests/tools/isolated-bus.sh                yalıtılmış veri yolu koşucusu (T1; plan kararı)
tests/tools/fixtures.sh                    ubk_pkg_snapshot/compare, ubk_cleaner_home (T40)
tests/fakes/flatpak                        sahte Flatpak CLI (T24)
tests/fixtures/cleaner-home.sh             temizleyici fikstür ağacı (T36)
tests/vectors/review-may-trash.json (T6)  leftover-match.json (T7)  format-size.json (T13)
tests/vectors/unattended.json (T26)        screenshot-names.json (T35)
tools/proto/pk-probe.py (T18; T19 genişletir)  snapd-auth.py (T22)  g4-screenshots.sh (T35)

crates/ubikit-core/src/
  lib.rs                 + schedule, mo (T4), procs_kill, procs_list, sockets (T5), review (T6), apps (T7), cleaner (T35)
  catalog.rs (T2)  settings.rs (T3)  transfer.rs (T3, yalnız sayılar)
  monitor/procs.rs       ProcSample.start/zombie, PidStat.state (T5)
  schedule.rs  mo.rs (T4)   procs_kill.rs  procs_list.rs  sockets.rs (T5)   review.rs (T6)
  apps/{mod,desktop,source,leftovers,protect}.rs (T7)
  packages/mod.rs        + flatpak (T9 enum → T24), snapd (T12 sabit → T22 → T23 türler), pk (T18 → T19), apt_text, model, dep11 (T20; dep11 yalnız G1 = Dep11), unattended (T26)
  cleaner/{mod,screenshots}.rs (T35)  cleaner/{policy,startup}.rs (T36)
crates/ubikit-core/tests/schema_xml.rs     (T3)

crates/ubikitd/src/
  desktop/mod.rs         Signals, Units, AppSource; DesktopLauncher/Trash/EnvProbe ekleri (T8); Apt, Snaps, Flatpaks, Tools, SysFiles (T9)
  desktop/fake.rs        sahteler + desk_signals/desk_units/desk_apps (T8), desk_apt/desk_snap/desk_flatpak/desk_tools/desk_sysfiles/desk_unattended/desk_timezone (T9)
  desktop/real.rs        GioLauncher open_settings/spawn_app, RealEnv system_monitor, GioTrash allocated_size, geçici Unavailable (T8, T9)
  desktop/trash.rs (T8)  signals.rs (T10)  units.rs (T11)  apps.rs (T15; plan kararı: gerçek AppSource)
  desktop/packagekit.rs  tools.rs  sysfiles.rs (T21; tools/sysfiles plan kararı)   snapd.rs (T23)  flatpak.rs (T24)
  metrics/mod.rs  procfs.rs  fake.rs        processes start/zombie (T5); proc_net, own_socket_inodes, exe_path, cmdline_first (T10)
  metrics/hub.rs         app_name → pub(crate) (T16)
  testing.rs             yeni desk_* (T8), desk_procs/desk_sockets yönlendirmesi (T10)
  features/mod.rs        pub mod'lar (T8), sahte sinyal bağlantısı (T10), MgmtDeps + port_manager (T12), AppIndex (T15), kill_process (T16), pkg_job (T25), app_updates (T26), package_manager (T29), uninstaller (T32), cleaner (T36)
  features/shared.rs     SharedFacts + MgmtDeps (T8; plan kararı) → Env (T12) → apps (T15)    blocking.rs (T8; plan kararı)
  features/test_support.rs   MgmtHarness (T8)
  features/proc_actions.rs (T12)  app_index.rs (T15)  pkg_job.rs (T25)  fs_walk.rs (T32; plan kararı)
  features/port_manager.rs (T12)  kill_process.rs (T16)  app_updates.rs (T26)  package_manager.rs (T29)  uninstaller.rs (T32)  cleaner.rs (T36 → T37)
  features/package_installer.rs   PackageKit koşucusuna geçiş, davranış aynı (T21)
crates/ubikitd/tests/support/mod.rs        sahip pid'i ve HOME koruması (T1)
crates/ubikitd/tests/dbus_api.rs           isolation_rules testi (T1)
crates/ubikitd/tests/dbus_appmgmt.rs       (T2 oluşturur; T12, T16, T26, T29, T32, T37, T40 kendi bölümlerini ekler)
crates/ubikitd/Cargo.toml                  [package.metadata.deb] (T40)

crates/ubikit-settings/src/
  i18n.rs                fill_n (T13)
  client.rs  window.rs  main.rs  search.rs     her sayfa görevi kendi satırını ekler (T13, T17, T27, T30, T33, T38)
  app_mgmt/{mod,columns,confirm,size}.rs (T13)  job_banner.rs (T27)  review_list.rs (T33)
  port_manager.rs (T13)  kill_process.rs (T17)  app_updates.rs (T27)  package_manager.rs (T30)  uninstaller.rs (T33)  cleaner.rs (T38)

extension/ubikit@furkan.github.io/
  panel/app-mgmt-model.js    formatSize, InlineConfirm, debounce, *Logic sınıfları (T14 → T28 → T31 → T34 → T39)
  panel/ports-card.js (T14)  updates-card.js (T28)  packages-card.js (T31)  uninstaller-card.js (T34)  cleaner-card.js (T39)
  panel/tool-cards.js  panel/tools-model.js  stylesheet.css    T14 → T28 → T31 → T34 → T39 (her biri kendi satırı/bloğu)
  launcher/launcher-model.js RUN + dotOn (T31 → T34 → T39); launcher/hosted.js değişmez (createHosted kart kaydını kullanır)
  icons/ubikit-{ports,updates,packages,uninstaller,cleaner}-symbolic.svg (sahibi kartın görevi)
tests/extension/app-mgmt-model.test.js (T14 → … → T39)  tools-model.test.js  launcher-model.test.js (sahibi görevler)

packaging/install.sh  uninstall.sh  deb-assets.sh  README.md  po/POTFILES  po/tr.po  po/ubikit.pot   (yalnız T40)
.superpowers/sdd/phase8-acceptance.md      kabul kaydı (T40; git'e girmez)
```

## İngilizce kaynak metinleri (plan kararı)

Kural: msgid önce §19 terim sözlüğünden, sonra §17 satır tablolarının "msgid → tr" sütunundan alınır. Spec'in yalnız Türkçesini verdiği metinlerde msgid, Türkçenin düz İngilizce karşılığıdır (cümle sonu noktalaması korunur, `{}`/`%d` aynı sırada); bir Türkçe cümleye tek msgid. Görev 40 Türkçeyi spec'teki metinden yazar. Birden çok bileşenin paylaştığı ya da biçimi karar gerektiren metinler:

| msgid (İngilizce) | Türkçe (spec) | Kullanan |
|---|---|---|
| `This closes port {1} by terminating PID {2}.` (`fill_n`) | Bu, PID {2} sonlandırılarak {1} portunu kapatır. | T13 |
| `Terminate PID %d to close port %d?` | PID %d sonlandırılarak %d portu kapatılsın mı? | T14 |
| `%d open port` / `%d open ports` | %d açık port | T14 |
| `and %d system port` / `and %d system ports` | ve %d sistem portu | T14 |
| `Show all…` | Tümünü göster… | T14, T31 |
| `Review…` | Gözden geçir… | T39 |
| `Show updates…` | Güncellemeleri göster… | T28 |
| `%d update` / `%d updates` | %d güncelleme | T27, T28 |
| `Restart required` | Yeniden başlatma gerekli | T27, T28 |
| `Search the Snap Store` | Snap Store'da ara | T31 |
| `Scan your caches, logs and leftovers.` | Önbellekleri, günlükleri ve kalıntıları tarayın. | T39 |
| kart başlıkları `pgettext("tool", "Package Manager")`, `pgettext("tool", "App Updates")`, `pgettext("tool", "Port Manager")` | Paket yöneticisi / Uygulama güncellemeleri / Port yöneticisi | T14, T28, T31 |
| `Next cleanup: %s.` (kart ve sayfa aynı) | Sonraki temizlik: %s. | T38, T39 |
| `Authorization was not given; nothing changed.` (her arka uç) | Yetki verilmedi; hiçbir şey değişmedi. | T12, T16, T25 |
| `Could not complete: {}` | Tamamlanamadı: {} | T24, T25 |
| `This confirmation is no longer valid. Review the current items and confirm again.` | (sözlük) | T26, T32, T37 |
| `This confirmation is no longer valid. Please try again.` (önizleme) | Bu onay artık geçerli değil. Lütfen yeniden deneyin. | T26, T29 |
| `Downloading… {}%` | İndiriliyor… %{} | T25 |

---

## Görevler

### Task 1: Yalıtılmış D-Bus test koşucusu ve yol haritası notu

Dalga 8.0. §1 "Kapsam dışı" (D2), §21 giriş paragrafı, D39; Aşama 6 olayı (Global Constraints). Bundan sonraki her D-Bus
testi ve elle yalıtılmış oturum bu betikle çalışır.

**Files:**
- Create: `tests/tools/isolated-bus.sh` (`chmod +x`)
- Modify: `Makefile` (`test` hedefinin iki `dbus-run-session` satırı betiğe geçer)
- Modify: `crates/ubikitd/tests/support/mod.rs` (`isolation_problem`, `wait_ready` sahip pid'i, `start_opts` koruması)
- Modify: `crates/ubikitd/tests/dbus_api.rs` (`isolation_rules`)
- Modify: `docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md` (§3 karar notları bloğu, mevcut "Karar (2026-11-27)" satırının üstüne)

**Interfaces:**
- Produces (`tests/tools/isolated-bus.sh <komut> [argüman…]`, bash, `set -euo pipefail`): `T=$(mktemp -d /tmp/ubk-bus.XXXXXX)`; altında `home data config cache state runtime` (runtime 0700); gerçek `HOME`'dan önce `CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"`, `RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"` hesaplanır; sonra `env -i PATH="$PATH" CARGO_HOME RUSTUP_HOME [CARGO_TARGET_DIR varsa] LANG=C.UTF-8 HOME=$T/home XDG_DATA_HOME=$T/data XDG_CONFIG_HOME=$T/config XDG_CACHE_HOME=$T/cache XDG_STATE_HOME=$T/state XDG_RUNTIME_DIR=$T/runtime XDG_DATA_DIRS=/usr/share GSETTINGS_BACKEND=memory GIO_USE_VFS=local dbus-run-session -- bash -c '<iç betik>' _ "$@"`. İç betik: `dbus-send --session --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.ListActivatableNames` çıktısında `io.github.furkan.Ubikit` geçerse "a Ubikit D-Bus service is activatable on the test bus; refusing" yazıp 3 ile çıkar; `HOME` `/tmp/ubk-bus.` ile başlamıyorsa 2 ile çıkar; aksi `export UBIKIT_TEST_BUS="$DBUS_SESSION_BUS_ADDRESS"; exec "$@"`. `trap 'rm -rf "$T"' EXIT`. Betik çıktıları İngilizce.
- Produces (`support`): `pub fn isolation_problem(home: &str, test_bus: Option<&str>) -> Option<String>` (`test_bus` varken `home` `/tmp/ubk-bus.` önekli değilse "run D-Bus tests through tests/tools/isolated-bus.sh (make test)"); `start_opts` ve `spawn_daemon_with_desktop_fake` daemonu başlatmadan önce bunu `HOME` ve `UBIKIT_TEST_BUS` ile çağırır ve `Some` ise panikler; `wait_ready`, ad sahibi bulunduktan sonra `DBusProxy::get_connection_unix_process_id("io.github.furkan.Ubikit1")` değerini `daemon.child.id()` ile karşılaştırır, farklıysa "io.github.furkan.Ubikit1 belongs to pid {n}, not the test daemon {m}" ile panikler (ad almadan önce yalnız `name_has_owner` çağrılır; bu etkinleştirmez).
- Makefile `test`: `tests/tools/isolated-bus.sh cargo test -p ubikitd --test dbus_api --test dbus_monitor --test dbus_clipboard --test dbus_tools -- --test-threads=1` ve `tests/tools/isolated-bus.sh cargo test -p ubikit-helper --test helper_bus -- --test-threads=1`.

- [ ] **Step 1: Koruma testini yaz** (`dbus_api.rs`, veri yolu gerektirmez)

```rust
#[test]
fn isolation_rules() {
    assert_eq!(support::isolation_problem("/tmp/ubk-bus.Ab12Cd/home", Some("unix:path=/tmp/x")), None);
    assert!(support::isolation_problem("/home/furkan", Some("unix:path=/tmp/x")).is_some());
    assert!(support::isolation_problem("/tmp/other/home", Some("unix:path=/tmp/x")).is_some());
    assert_eq!(support::isolation_problem("/home/furkan", None), None); // skip_reason handles it
}
```

- [ ] **Step 2: Başarısız olduğunu gör**

Run: `cargo test -p ubikitd --test dbus_api isolation_rules`
Expected: FAIL (`isolation_problem` yok).

- [ ] **Step 3: Betiği, `support` değişikliklerini ve Makefile'ı uygula** (Interfaces'teki gibi)

- [ ] **Step 4: Doğrula**

Run: `bash -n tests/tools/isolated-bus.sh && tests/tools/isolated-bus.sh sh -c 'echo "$HOME"; ls "$XDG_DATA_HOME"; test -z "$(ls -A "$XDG_DATA_HOME")" && echo empty'`
Expected: `/tmp/ubk-bus.*/home`, `empty`; betik bitince `ls -d /tmp/ubk-bus.*` o dizini göstermez.
Run: `make schemas && tests/tools/isolated-bus.sh cargo test -p ubikitd --test dbus_api --test dbus_tools -- --test-threads=1`
Expected: PASS (`isolation_rules` dahil); `journalctl --user -u ubikitd --since "-5 min"` test süresince yeni başlatma göstermez.

- [ ] **Step 5: Commit**

```bash
git add tests/tools/isolated-bus.sh Makefile crates/ubikitd/tests/support/mod.rs crates/ubikitd/tests/dbus_api.rs
git commit -m "test: run D-Bus tests on a bus started inside a throwaway HOME"
```

- [ ] **Step 6: Yol haritası notu ve commit**

Aşama 0 §3 karar bloğuna: `> **Karar (2026-11-28):** Aşama 8'in "mesajlaşma indirmeleri" maddesi yapılmadı (D2): Linux'ta güvenilir kaynak sinyali yok; ad tahmini temizleyicinin "asla tahmin etme" ilkesini bozar (ayrıntı: [Aşama 8 spec'i §1](2026-11-28-ubikit-asama8-uygulama-yonetimi-design.md)).`

```bash
git add docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md
git commit -m "docs(roadmap): note that Phase 8 does not build messaging downloads (D2)"
```

### Task 2: Katalog — altı girdinin meta verisi (§2)

Dalga 8.0. §2 tablosu birebir. `implemented: true` (`.done()`) bu görevde; `GetCatalog`'un `implemented` alanı özellik
`all()`'a kaydolunca `true` olur (runtime `installable`), o yüzden D-Bus `implemented` iddiaları her özelliğin kendi görevindedir.

**Files:**
- Modify: `crates/ubikit-core/src/catalog.rs` (altı girdi; `implemented_set_matches_phase_six` → `implemented_set_matches_phase_eight`; `tools_entries_match_phase_six` → `tools_entries_match_phase_eight`)
- Create: `crates/ubikitd/tests/dbus_appmgmt.rs` (`mod support;` + `catalog_entries_match_phase_eight`)
- Modify: `Makefile` (ilk `isolated-bus.sh` satırına `--test dbus_appmgmt`)
- Modify (yalnız kırılırsa): `crates/ubikit-settings/src/hub.rs`/`labels.rs` testlerindeki uygulanmış küme sayıları

**Interfaces:**
- Produces: `cleaner` `BOTH, IDLE, POLKIT, PARTIAL, T_TOOLS`; `uninstaller` `BOTH, IDLE, POLKIT, PARTIAL, T_TOOLS`; `package_manager` `BOTH, IDLE, POLKIT, FULL, T_TOOLS`; `app_updates` `BOTH, IDLE, POLKIT, FULL, T_TOOLS`; `kill_process` `DAEMON, IDLE, NO_PERM, PARTIAL, T_NONE`, açıklama `n_("Search running processes, then stop, force quit or restart them.")`; `port_manager` `BOTH, IDLE, NO_PERM, FULL, T_TOOLS`; altısı `.done()`. Adlar/diğer açıklamalar değişmez (TR adları Görev 40'ta po'da: "Süreç Sonlandır", "Port Yöneticisi").

- [ ] **Step 1: Çekirdek testlerini güncelle** — `implemented_set_matches_phase_eight` = Aşama 6 kümesi + katalog sırasıyla `cleaner`, `uninstaller`, `package_manager`, `app_updates`, `kill_process`, `port_manager`; `tools_entries_match_phase_eight` her biri için `(side, energy, support, panel_tab, permissions, visible())` §2 tablosu; `kill_process` açıklamasında `"unresponsive"` yok; `hidden_entries_are_reserved` değişmeden 27/37.
- [ ] **Step 2: D-Bus testi** — `catalog_entries_match_phase_eight`: `support::start()`; `GetCatalog`'ta altı girdinin `side`, `support`, `energy`, `panel_tab` alanları §2 ile aynı; görünür girdi sayısı 37.
- [ ] **Step 3: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-core catalog::` → FAIL.
- [ ] **Step 4: Uygula** (Interfaces).
- [ ] **Step 5: Doğrula** — G-check(ubikit-core, ubikit-settings) + D-check. Expected: PASS.
- [ ] **Step 6: Commit** — `git add crates/ubikit-core/src/catalog.rs crates/ubikitd/tests/dbus_appmgmt.rs Makefile [settings testleri]`; `feat(catalog): mark the six Phase 8 app management features implemented`

### Task 3: GSettings şemaları ve ayar sabitleri (§13)

Dalga 8.0. §13.1–13.7; 27 yeni anahtar (3 + 4 + 6 + 4 + 2 + 8), 148 → 175.

**Files:**
- Modify: `data/io.github.furkan.Ubikit.gschema.xml` (altı şema, `<choices>`/`<range>` §13 tabloları)
- Modify: `crates/ubikit-core/src/settings.rs` (sabitler, `schema_defaults`, `u32_range`, `str_choices`, `defaults_are_loaded` toplamı 175 ve altı şema kimliği)
- Modify: `crates/ubikit-core/tests/schema_xml.rs` (yalnız gerekirse; genel eşleşme testi altı şemayı kendiliğinden kapsar)
- Modify: `crates/ubikit-core/src/transfer.rs` (yalnız anahtar sayısı sabitleyen testler)

**Interfaces:**
- Produces (`settings.rs`, hepsi `pub const &str`): `PM_SHOW_UDP = "show-udp"`; `KP_GROUP_RELATED = "group-related"`, `KP_SORT_COLUMN = "sort-column"`, `KP_ONLY_MINE = "only-mine"`; `AU_BACKGROUND_CHECK = "background-check"`, `AU_NOTIFY = "notify"`, `AU_SKIPPED_VERSIONS = "skipped-versions"`, `AU_IGNORED = "ignored"`; `PKG_SEARCH_KIND = "search-kind"`, `PKG_ALL_PACKAGES = "all-packages"`; `CL_SCHEDULE = "schedule"`, `CL_SCHEDULE_HOUR = "schedule-hour"`, `CL_SCHEDULE_MINUTE = "schedule-minute"`, `CL_SCHEDULE_WEEKDAY = "schedule-weekday"`, `CL_NOTIFY_WHEN_DONE = "notify-when-done"`, `CL_SCREENSHOT_AGE_DAYS = "screenshot-age-days"`; `APP_MGMT_SHOW_IN_PANEL = "show-in-panel"` (beş şemada ortak; `port-manager`, `app-updates`, `package-manager`, `uninstaller`, `cleaner`).
- Kurallar: `str_choices` → `sort-column` `["cpu","memory","pid","name"]`, `background-check`/`schedule` `["off","daily","weekly"]`, `search-kind` `["all","apt","snap","flatpak"]`; `u32_range` → `schedule-hour` (0, 23), `schedule-minute` (0, 59), `schedule-weekday` (1, 7), `screenshot-age-days` (0, 90). `skipped-versions`/`ignored` içe aktarımda yalnız tip denetlenir; biçim dışı/yinelenen öğeler okurken atılır (Görev 20 `Rules::read`), içe aktarımı reddetmez (§13.7).

- [ ] **Step 1: Testleri güncelle** — `defaults_are_loaded`: altı şema kimliği listede, `assert_eq!(total, 175)`; yeni test `phase_eight_ranges_and_choices` (yukarıdaki dört aralık ve dört seçenek kümesi birebir; `u32_range("io.github.furkan.Ubikit.cleaner", "schedule-hour") == Some((0, 23))` vb.).
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-core settings::` → FAIL.
- [ ] **Step 3: Şemaları ve sabitleri uygula.**
- [ ] **Step 4: Doğrula** — `make schemas && cargo test -p ubikit-core` (schema_xml dahil) + G-check(ubikit-core). Expected: PASS; `glib-compile-schemas --strict` uyarısız.
- [ ] **Step 5: Commit** — `feat(settings): add the Phase 8 schemas (175 keys)`

### Task 4: Zamanlama matematiği ve `.mo` okuyucusu

Dalga 8.0. §3.6, §5.3 `schedule.rs`, `mo.rs`; R§2.4, R§5. Saf; saat dilimi bir trait arkasında (çekirdekte glib yok).

**Files:**
- Create: `crates/ubikit-core/src/schedule.rs`, `crates/ubikit-core/src/mo.rs`; Modify: `crates/ubikit-core/src/lib.rs` (`pub mod mo; pub mod schedule;`)

**Interfaces:**
```rust
// schedule.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Frequency { Off, Daily, Weekly }
impl Frequency { pub fn parse(s: &str) -> Frequency /* bilinmeyen → Off */; pub fn as_str(self) -> &'static str }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Plan { pub freq: Frequency, pub hour: u32, pub minute: u32, pub weekday: u32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct LocalParts { pub year: i32, pub month: u32, pub day: u32, pub hour: u32, pub minute: u32, pub weekday: u32 /* ISO 1..=7 */ }
pub trait LocalTime {
    fn parts(&self, utc: i64) -> LocalParts;
    /// UNIX time of a local wall time; `None` when it does not exist (spring-forward gap).
    fn to_utc(&self, year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Option<i64>;
}
pub const MISSED_CLEAN_S: u32 = 120; pub const MISSED_CHECK_S: u32 = 180;
pub const BUSY_DEFER_S: u32 = 600; pub const STALE_CHECK_S: i64 = 600;
pub const DAY_S: i64 = 86_400; pub const WEEK_S: i64 = 604_800;
/// First matching local time strictly after `now`; a gap time moves to the first valid minute after it; None when Off.
pub fn next_run(now: i64, plan: &Plan, tz: &dyn LocalTime) -> Option<i64>;
/// The run armed for `target` was missed: target ≤ now and nothing ran at or after it. `target == None` (first enable) → false.
pub fn missed_run(target: Option<i64>, last_done: Option<i64>, now: i64) -> bool;
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Due { At(i64), After(u32) }
/// Update checks: None → At(now + every) (no catch-up); last + every ≤ now → After(MISSED_CHECK_S); else At(last + every).
pub fn interval_due(last_check: Option<i64>, now: i64, every: i64) -> Due;
// mo.rs
/// msgid → msgstr from a GNU .mo image (either byte order); None when absent or malformed.
pub fn lookup(mo: &[u8], msgid: &str) -> Option<String>;
```

- [ ] **Step 1: Testleri yaz** (`schedule.rs` `mod tests`; `Fixed(offset)` ve hand-coded DST'li `Eu` (son Mart Pazarı 03:00 → 04:00, son Ekim Pazarı 04:00 → 03:00, UTC+3/+2 değil: UTC+2/+3) test saat dilimleri)

```rust
#[test] fn daily_next_is_today_or_tomorrow() {
    let p = Plan { freq: Frequency::Daily, hour: 9, minute: 0, weekday: 1 };
    let tz = Fixed(3 * 3600);
    // 2026-11-28 08:59 +03 → same day 09:00; 09:00 exactly → next day
    assert_eq!(next_run(utc(2026, 11, 28, 5, 59), &p, &tz), Some(utc(2026, 11, 28, 6, 0)));
    assert_eq!(next_run(utc(2026, 11, 28, 6, 0), &p, &tz), Some(utc(2026, 11, 29, 6, 0)));
}
#[test] fn weekly_uses_iso_weekday() { /* 2026-11-28 Cumartesi; weekday 1 → 2026-11-30 09:00; weekday 7 → 2026-11-29 */ }
#[test] fn off_never_runs() { assert_eq!(next_run(0, &Plan { freq: Frequency::Off, hour: 9, minute: 0, weekday: 1 }, &Fixed(0)), None); }
#[test] fn dst_gap_moves_forward_and_overlap_runs_once() { /* Eu: 2026-03-29 03:30 plan → 04:00 local; 2026-10-25 03:30 plan → ilk geçerli an, bir kez */ }
#[test] fn month_and_year_wrap() { /* 2026-12-31 23:59 daily 00:00 → 2027-01-01 00:00 */ }
#[test] fn missed_runs_and_first_enable() {
    assert!(!missed_run(None, None, 1000));
    assert!(missed_run(Some(900), Some(100), 1000));
    assert!(!missed_run(Some(900), Some(950), 1000));
    assert!(!missed_run(Some(1100), None, 1000));
}
#[test] fn interval_due_rules() {
    assert_eq!(interval_due(None, 1000, DAY_S), Due::At(1000 + DAY_S));
    assert_eq!(interval_due(Some(0), 2 * DAY_S, DAY_S), Due::After(180));
    assert_eq!(interval_due(Some(1000), 2000, WEEK_S), Due::At(1000 + WEEK_S));
}
```
`mo.rs`: `lookup_reads_both_byte_orders` — test `msgfmt [--endianness=big] -o - tests/vectors/mo-reader.po` çıktısını (`std::process::Command`) okur: `lookup(.., "Language") == Some("Dil")`, `lookup(.., "Missing") == None`; `lookup(b"junk", "Language") == None`.

- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-core schedule:: mo::` → FAIL.
- [ ] **Step 3: Uygula** (`next_run`: aday gün `parts(now)`'dan başlayarak en çok 8 gün ileri yürünür, gün sonu `to_utc(y, m, d+1…)` takvim aritmetiği çekirdekte; gap'te `to_utc` `None` → aynı günün sonraki dakikaları; çakışmada `to_utc` en erken anı döndürür).
- [ ] **Step 4: Doğrula** — G-check(ubikit-core). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(core): add schedule math and a minimal .mo reader`

### Task 5: Süreç kimliği, süreç listesi ve soket ayrıştırıcısı

Dalga 8.0. §3.3, §5.3 (`procs_kill`, `procs_list`, `sockets`), §7.2, §8.2, §21.1; D27, D28, D30. Review Focus 1'in çekirdek kısmı.

**Files:**
- Create: `crates/ubikit-core/src/procs_kill.rs`, `procs_list.rs`, `sockets.rs`; Modify: `lib.rs`
- Modify: `crates/ubikit-core/src/monitor/procs.rs` (`PidStat.state: char`, `ProcSample.start: Option<u64>`, `ProcSample.zombie: bool`; ikisi `#[serde(default)]`)
- Modify: `crates/ubikitd/src/metrics/procfs.rs` (`processes()` `start` = `Some(stat.start)` (0 → `None`) ve `zombie = state == 'Z'` doldurur; mevcut testlere iki iddia)

**Interfaces:**
```rust
// procs_kill.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)] pub struct Identity { pub pid: u32, pub start: u64 } // JSON [pid, start]
pub const KILL_GRACE_MS: u64 = 5000; pub const RECONCILE_MS: u64 = 500; pub const LIST_CACHE_MS: u64 = 3000;
pub const RESTART_WAIT_MS: u64 = 10_000; pub const TREE_LIMIT: usize = 4096; pub const COMM_LEN: usize = 15;
/// comm (≤ 15 bytes) equals `name` cut to 15 bytes; a pattern ending in '*' matches the cut prefix.
pub fn comm_matches(comm: &str, pattern: &str) -> bool;
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Protected { Init, Kernel, Ubikitd, Session, NoStart }
pub fn protected_reason(s: &ProcSample, own_pid: u32) -> Option<Protected>;   // §3.3 PROTECTED listesi
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Warn { Audio, GnomeRestarts, Portal }
pub fn warn_reason(comm: &str) -> Option<Warn>;   // pipewire, pipewire-pulse, wireplumber → Audio; gsd-* → GnomeRestarts; xdg-desktop-portal* → Portal
/// Descendants of `root` deepest first, then `root`; cycle-safe; at most TREE_LIMIT pids.
pub fn tree(root: u32, ppids: &[(u32, u32)]) -> Vec<u32>;
/// "/system.slice/<n>.service" or ".../<n>@<i>.service" → unit name; anything under user.slice → None.
pub fn service_unit(cgroup: &str) -> Option<String>;
pub fn unit_protected(unit: &str) -> bool;   // §3.3 PROTECTED_UNITS desenleri
/// Scope units (from `(unit, control group)`) whose cgroup app key equals `app_key` ("app:<id>").
pub fn app_scopes(scopes: &[(String, String)], app_key: &str) -> Vec<String>;
/// Ubikit's own windows by exe basename: ubikit-scratchpad / ubikit-shelf / ubikit-settings → their app id.
pub fn ubikit_app(exe_name: &str) -> Option<&'static str>;
// procs_list.rs
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row { pub pid: u32, pub start: u64, pub ppid: u32, pub uid: u32, pub user: String, pub name: String,
    pub cpu: Option<f64>, pub rss: Option<u64>, pub app_key: String, pub app_name: String, pub own: bool,
    pub ubikit: bool, pub protected: bool, pub warn: Option<String>, pub service: Option<String> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group { pub key: String, pub name: String, pub cpu: f64, pub rss: u64, pub count: u32, pub pids: Vec<u32>, pub desktop: bool, pub scopes: u32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum SortColumn { Cpu, Memory, Pid, Name }
impl SortColumn { pub fn parse(s: &str) -> SortColumn /* bilinmeyen → Cpu */; pub fn as_str(self) -> &'static str }
pub const ROW_LIMIT: usize = 5000;
pub fn group(rows: &[Row]) -> Vec<Group>;        // yalnız "app:" anahtarları; desktop/scopes false/0 (daemon doldurur)
pub fn sort(rows: &mut [Row], col: SortColumn);  // sayılar azalan (None en sonda), ad A-Z (büyük/küçük harf duyarsız), eşitlikte pid
pub fn filter<'a>(rows: &'a [Row], query: &str) -> Vec<&'a Row>; // boş → hepsi; tümü rakamsa tam PID; aksi ad alt dizesi (ASCII duyarsız)
pub fn passwd(text: &str) -> BTreeMap<u32, String>;
// sockets.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)] pub enum Proto { Tcp, Tcp6, Udp, Udp6 }
#[derive(Clone, Debug, PartialEq, Eq)] pub struct Listener { pub proto: Proto, pub addr: std::net::IpAddr, pub port: u16, pub uid: u32, pub inode: u64 }
/// LISTEN (0A) TCP rows, or unconnected (07, remote 0) UDP rows; IPv4-mapped IPv6 becomes IPv4; duplicates once.
pub fn parse(proto: Proto, text: &str) -> Vec<Listener>;
pub fn all_interfaces(addr: &IpAddr) -> bool;
pub fn browser_url(addr: &IpAddr, port: u16) -> String;   // "127.0.0.1:8765", "[::1]:8765", "192.168.1.5:80"
pub fn display(addr: &IpAddr, port: u16) -> String;       // IPv6 köşeli parantezli
pub fn fd_target_inode(link: &str) -> Option<u64>;        // "socket:[12345]" → 12345
```

- [ ] **Step 1: Testleri yaz** (spec §21.1 `procs_kill`, `procs_list`, `sockets` maddeleri birebir; örnekler)

```rust
#[test] fn long_names_match_their_15_byte_comm() {
    assert!(comm_matches("gnome-session-b", "gnome-session-binary"));
    assert!(comm_matches("dbus-broker-lau", "dbus-broker-launch"));
    assert!(comm_matches("gdm-session-wor", "gdm*"));
    assert!(!comm_matches("gnome-shell-cal", "gnome-shell"));
}
#[test] fn protected_and_warned() {
    // pid 1; ppid 2 (kthread); own pid; comm gnome-shell / Xwayland / systemd; start None → NoStart; pipewire → Warn::Audio, not protected
}
#[test] fn tree_is_deepest_first_and_bounded() {
    assert_eq!(tree(10, &[(11, 10), (12, 11), (13, 10)]), vec![12, 11, 13, 10]);
    assert_eq!(tree(10, &[(10, 11), (11, 10)]).last(), Some(&10)); // cycle-safe
    let big: Vec<(u32, u32)> = (1..=5000).map(|p| (p + 100, 100)).collect();
    assert_eq!(tree(100, &big).len(), TREE_LIMIT);
}
#[test] fn service_units_and_scopes() {
    assert_eq!(service_unit("/system.slice/system-postgresql.slice/postgresql@16-main.service"), Some("postgresql@16-main.service".into()));
    assert_eq!(service_unit("/user.slice/user-1000.slice/user@1000.service/app.slice/x.service"), None);
    assert!(unit_protected("dbus-broker.service") && unit_protected("user@1000.service") && unit_protected("ubikitd.service"));
    assert!(!unit_protected("postgresql@16-main.service"));
    // two vte-spawn scopes of org.gnome.Terminal → app_scopes(.., "app:org.gnome.Terminal").len() == 2
}
#[test] fn pid_stat_reads_the_state() { /* "4242 (sleep) Z 1 …" → state 'Z' (Review Focus 1) */ }
#[test] fn filter_exact_pid_and_name() { /* "12" bulur 12, 123'ü bulmaz; "edit" gnome-text-editor'ı bulur */ }
#[test] fn proc_net_tcp_rows() {
    // 0100007F:1F90 0A → 127.0.0.1:8080; 00000000:0050 0A → 0.0.0.0:80 all_interfaces;
    // tcp6 0000000000000000FFFF00000100007F:1F90 → 127.0.0.1:8080 (mapped);
    // tcp6 00000000000000000000000000000000:0277 → [::]:631 all_interfaces; 01 (ESTABLISHED) satırı atlanır;
    // udp 00000000:14E9 07 remote 00000000:0000 → 0.0.0.0:5353
    assert_eq!(browser_url(&"0.0.0.0".parse().unwrap(), 80), "127.0.0.1:80");
    assert_eq!(browser_url(&"::".parse().unwrap(), 631), "[::1]:631");
    assert_eq!(fd_target_inode("socket:[12345]"), Some(12345));
    assert_eq!(fd_target_inode("pipe:[1]"), None);
}
```

- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-core procs_kill:: procs_list:: sockets::` → FAIL.
- [ ] **Step 3: Uygula** (`procs.rs` ve `procfs.rs` değişiklikleri dahil; Aşama 2 tüketicileri etkilenmez).
- [ ] **Step 4: Doğrula** — G-check(ubikit-core, ubikitd). Expected: PASS (Aşama 2 hub testleri dahil).
- [ ] **Step 5: Commit** — `feat(core): add process identity, process list and /proc/net rules`

### Task 6: "Gözden geçir → Çöp" öğe modeli (`review`)

Dalga 8.0. §3.2, §5.3 `review.rs`, §21.1 `review`; D14, D17, D23. Review Focus 2'nin çekirdek kısmı.

**Files:**
- Create: `crates/ubikit-core/src/review.rs`; Modify: `lib.rs`
- Create: `tests/vectors/review-may-trash.json`

**Interfaces:**
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "snake_case")]
pub enum Kind { Trash, TrashEmpty, SnapRevision, Package, Info }
#[derive(Clone, Debug, PartialEq)]
pub struct Item { pub id: String, pub group: String, pub kind: Kind, pub path: Option<PathBuf>,
    /// Canonical root this path is a direct child of, or the exact path itself for exact-path entries.
    pub root: Option<PathBuf>, pub dev: u64, pub ino: u64, pub bytes: u64, pub files: u64,
    pub checked: bool, pub selectable: bool, pub permanent: bool, pub note: Option<String>, pub detail: Option<String> }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Meta { pub dev: u64, pub ino: u64, pub symlink: bool }
#[derive(Clone, Debug, PartialEq, Eq)] pub enum Verdict { Ok, AlreadyGone, Changed }
/// `now`: Ok(Some(meta)) | Ok(None) for ENOENT | Err(()) for any other error; `parent_canonical`: canonicalize(path.parent()).
/// `rule_holds`: the category rule re-checked by the caller.
pub fn may_trash(item: &Item, now: Result<Option<Meta>, ()>, parent_canonical: Option<&Path>, critical: &Critical, rule_holds: bool) -> Verdict;
pub struct Critical { /* literal + canonical paths */ }
impl Critical {
    /// §3.2 CRITICAL for `home` and the XDG user dirs; `canonical(p)` adds each one's resolved path.
    pub fn new(home: &Path, user_dirs: &[PathBuf], canonical: &dyn Fn(&Path) -> Option<PathBuf>) -> Critical;
    pub fn contains(&self, p: &Path) -> bool;
}
/// A fixed root resolved once per scan (Review Focus 2): `None` when it does not exist or is critical-only.
pub fn resolve_root(root: &Path, canonical: &dyn Fn(&Path) -> Option<PathBuf>) -> Option<PathBuf>;
#[derive(Default)] pub struct Seen(HashSet<(u64, u64)>);
impl Seen { pub fn first(&mut self, dev: u64, ino: u64) -> bool }
#[derive(Default)] pub struct Selection { items: Vec<Item>, rev: u64 }
impl Selection {
    pub fn replace(&mut self, items: Vec<Item>);            // rev + 1
    pub fn push_group(&mut self, items: Vec<Item>);         // rev + 1 (tarama ilerledikçe)
    pub fn set_checked(&mut self, ids: &[String], value: bool) -> bool; // yalnız selectable; değiştiyse rev + 1
    pub fn set_group(&mut self, group: &str, value: bool) -> bool;
    pub fn rev(&self) -> u64; pub fn check_rev(&self, rev: u64) -> bool;
    pub fn items(&self) -> &[Item]; pub fn checked(&self) -> impl Iterator<Item = &Item>;
    pub fn totals(&self) -> Totals;                          // selected/total count + bytes (info hariç)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)] pub struct Totals { pub selected_count: u32, pub selected_bytes: u64, pub total_count: u32, pub found_bytes: u64, pub info_bytes: u64 }
```
Vektör satırı: `{"name", "item": {path, root, dev, ino, kind}, "now": {"meta": {dev, ino, symlink}} | {"enoent": true} | {"error": true}, "parent_canonical", "rule_holds", "verdict": "ok"|"already_gone"|"changed"}`.

- [ ] **Step 1: Vektörü ve testleri yaz** — vektör adları: `unchanged_child_ok`, `symlink_now_changed`, `inode_changed`, `device_changed`, `bound_ancestor_changed` (parent_canonical ≠ root), `outside_root_changed`, `grandchild_changed` (derinlik), her `CRITICAL` kök için `critical_<ad>_changed` (`/`, `$HOME`, 8 XDG dizini, `~/.config`, `~/.local`, `~/.local/share`, `~/.local/state`, `~/.cache`, `~/snap`, `~/.var`, `~/.var/app`, `~/Applications`, `~/.ssh`, `~/.gnupg`, `~/.pki`, `~/.local/share/keyrings`, `~/.mozilla`, `~/.config/google-chrome`, `~/.local/share/Trash`, `~/.local/share/ubikit`, `~/.local/state/ubikit`, `~/.cache/ubikit-x`), `enoent_already_gone`, `other_error_changed`, `rule_no_longer_holds_changed`, `root_symlink_is_resolved_once` (root `/mnt/disk/cache` kanonik, parent_canonical aynı → ok; `~/.cache` literal kritik kalır). Rust testleri: `may_trash_vectors`, `selection_rev_moves_only_on_change` (aynı değere set → rev sabit; info öğesi seçilemez), `seen_counts_hard_links_once`, `totals_exclude_info`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-core review::` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikit-core). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(core): add the review-then-Trash item model`

### Task 7: Masaüstü uygulaması kuralları (`apps/*`)

Dalga 8.0. §5.3 `apps/`, §6.4 kaynak kuralları, §11.2–11.4; D8, D37, D38; R§10.1 tablosu.

**Files:**
- Create: `crates/ubikit-core/src/apps/{mod,desktop,source,leftovers,protect}.rs`; Modify: `lib.rs` (`pub mod apps;`)
- Create: `tests/vectors/leftover-match.json`

**Interfaces:**
```rust
// apps/desktop.rs — [Desktop Entry] only, unlocalized keys, Type=Application required
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopKeys { pub name: String, pub exec: Option<String>, pub try_exec: Option<String>, pub icon: Option<String>,
    pub no_display: bool, pub hidden: bool, pub startup_wm_class: Option<String>, pub snap_instance: Option<String>,
    pub flatpak: Option<String>, pub ubikit_appimage: Option<String> }
pub fn parse(text: &str) -> Option<DesktopKeys>;
/// Drops leading `env` and VAR=value words, field codes (%f %U …), unquotes; returns the program word (absolute path or name).
pub fn exec_program(exec: &str) -> Option<String>;
// apps/source.rs
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)] #[serde(tag = "source", rename_all = "snake_case")]
pub enum Source { Deb { package: String }, Snap { name: String }, Flatpak { id: String, installation: String },
    UbikitAppimage { path: PathBuf }, User, Unknown }
impl Source { pub fn badge(&self) -> &'static str /* "deb","snap","flatpak","appimage","user","unknown" */ }
pub fn classify(desktop_path: &Path, keys: &DesktopKeys, dpkg_owner: Option<&str>, home: &Path) -> Source;
// apps/leftovers.rs
pub const GENERIC_TOKENS: &[&str]; // §11.4 listesi birebir
#[derive(Clone, Debug, Default, PartialEq)] pub struct AppIdentity { pub app_id: Option<String>, pub desktop_stem: String,
    pub package: Option<String>, pub snap: Option<String>, pub flatpak: Option<String>, pub exec_base: Option<String>,
    pub wm_class: Option<String>, pub name: String }
#[derive(Clone, Debug, Default, PartialEq)] pub struct Candidates { exact: Vec<String>, tokens: Vec<String> }
pub fn candidates(app: &AppIdentity) -> Candidates;   // normalize Name ≥ 4, küçük harf (ASCII)
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Match { Exact, Related, None }
pub fn matches(entry_name: &str, c: &Candidates) -> Match;   // uzantısız, ASCII büyük/küçük harf duyarsız; ters DNS yalnız tam kimlikle
/// Exact for another installed app → that entry is not listed (Exact); related → kept unchecked with a note (Related).
pub fn claimed_by_other(entry_name: &str, others: &[Candidates]) -> Match;
/// D37: the ancestor of `exec_abs` that is a direct child of $HOME, ~/Applications, ~/Downloads, ~/opt or ~/.local/opt,
/// not critical, and related to the app's candidates; None → caller falls back to the Exec file itself.
pub fn app_folder_candidate(exec_abs: &Path, home: &Path, c: &Candidates, critical: &crate::review::Critical) -> Option<PathBuf>;
// apps/protect.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Refusal { Essential, DesktopCore, SnapBase, Runtime, Ubikit }
pub fn refuse_package(name: &str, essential: bool, priority: &str) -> Option<Refusal>;   // §11.2 desenleri
pub fn refuse_snap(name: &str, kind: &str) -> Option<Refusal>;
pub const UBIKIT_PACKAGE: &str = "ubikit";
```
Vektör satırı: `{"entry", "app": {AppIdentity alanları}, "others": [AppIdentity…], "expect": "exact"|"related"|"none"|"claimed"}`.

- [ ] **Step 1: Vektörü ve testleri yaz** — `desktop_exec_variants` (`Exec=env BAMF_DESKTOP_FILE_HINT=/x /snap/bin/firefox %u` → `/snap/bin/firefox`; `Exec="/opt/My App/run" --x %F` → `/opt/My App/run`; `Exec=flatpak run org.x.Y` → `flatpak`; `NoDisplay=true`, `Hidden=true`, yerelleştirilmiş `Name[tr]` yok sayılır), `classify_five_sources` (R§10.1 tablosunun beş satırı + `/usr` sahipsiz → `Unknown`, `~/.local/share/applications/x.desktop` → `User`, `ubikit-appimage-foo.desktop` → `UbikitAppimage`), `leftover_vectors` (`org.gnome.TextEditor` exact; `gnome-text-editor` exact (paket); `text-editor-backup` related; `gnome` hiçbir şey (genel); `com.vercel.cli` ters DNS yalnız tam kimlikle; başka uygulamanın exact adayı → claimed), `app_folder_rules` (`~/Downloads/ubk-accept/run.sh` + ad "ubk-accept" → `~/Downloads/ubk-accept`; `~/Downloads/run.sh` → None; `~/.config/x/run` → None (kök listesinde değil)), `refusals` (`gnome-shell`, `nautilus`, `ubuntu-desktop-minimal`, `yaru-theme-icon`, `systemd-oomd`, `essential=true`, `priority=important`, snap `core22` (`base`), `snapd-desktop-integration`, `ubikit` → `Some`; `gimp` → `None`).
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-core apps::` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikit-core). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(core): add desktop entry, app source and leftover matching rules`

### Task 8: Süreç, birim ve uygulama portları; paylaşılan durum; test düzeneği

Dalga 8.0. §5.4, §6.4, §6.5, §15.8; D51. Gerçek `Signals`/`Units`/`AppSource` uygulamaları Görev 10, 11, 15'tedir; burada
trait'ler, sahteler ve `Desktop` alanları. Trait imzaları sonradan **değişmez** (gerekirse rapor edilir, koordinatör karar verir).

**Files:**
- Modify: `crates/ubikitd/src/desktop/mod.rs`, `desktop/fake.rs`, `desktop/real.rs`, `desktop/trash.rs`
- Create: `crates/ubikitd/src/features/shared.rs`, `features/blocking.rs`; Modify: `features/mod.rs` (`pub mod` satırları), `features/test_support.rs` (`MgmtHarness`)
- Modify: `crates/ubikitd/src/testing.rs` (yeni `desk_*` işlemleri `FakeDesktop::apply`'a gider; mevcut desen)

**Interfaces:**
```rust
// desktop/mod.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Sig { Term, Kill }
#[derive(Clone, Debug, PartialEq, Eq)] pub enum Delivery { Sent, Gone, NotOwned, Failed(String) }
pub trait Signals {
    fn send(&self, id: Identity, sig: Sig) -> Delivery;   // Identity = ubikit_core::procs_kill::Identity
    fn alive(&self, id: Identity) -> bool;                 // zombi = false
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)] pub enum UnitBus { User, System }
#[derive(Clone, Debug, PartialEq, Eq)] pub enum UnitError { Denied, Failed(String) }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct SocketUnit { pub id: String, pub listen: Vec<(String, String)>, pub triggers: Vec<String> }
#[async_trait(?Send)] pub trait Units {
    async fn kill_unit(&self, unit: &str, signal: i32) -> Result<(), String>;               // kullanıcı yöneticisi, "all"
    async fn stop_unit(&self, bus: UnitBus, unit: &str) -> Result<(), UnitError>;           // JobRemoved ≤ 30 s; System'de ALLOW_INTERACTIVE_AUTHORIZATION
    async fn scopes(&self) -> Result<Vec<(String, String)>, String>;                        // (unit, ControlGroup) app-*.scope, snap.*.scope
    async fn active_state(&self, bus: UnitBus, unit: &str) -> Result<Option<String>, String>;
    async fn system_sockets(&self) -> Result<Vec<SocketUnit>, String>;
    async fn disable_user_unit(&self, unit: &str) -> Result<(), String>;                    // StopUnit + DisableUnitFiles([u], false) + Reload
    fn watch_removed(&self, sink: Rc<dyn Fn(String)>) -> WatchHandle;                      // kullanıcı yöneticisi UnitRemoved
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct AppFile { pub id: String, pub path: PathBuf, pub keys: DesktopKeys, pub owner: Option<String> }
#[async_trait(?Send)] pub trait AppSource {
    async fn scan(&self) -> Vec<AppFile>;                       // §6.4 sırası, ilk kazanır, Hidden atılır; owner = dpkg paketi
    fn watch(&self, sink: Rc<dyn Fn()>) -> WatchHandle;          // applications/ dizinleri değişince
}
// ekler: DesktopLauncher { fn open_settings(&self, page: &str) -> Result<(), String>; fn spawn_app(&self, program: &str, args: &[&str]) -> Result<(), String>; }
//        Trash { async fn allocated_size(&self) -> Result<u64, TrashError>; }   // trash:/// üst düzey standard::allocated-size toplamı (§12.2/11)
//        EnvProbe { fn system_monitor(&self) -> bool; }                         // find_program_in_path("gnome-system-monitor")
// Desktop += pub signals: Rc<dyn Signals>, pub units: Rc<dyn Units>, pub apps_source: Rc<dyn AppSource>
// features/shared.rs
#[derive(Default)] pub struct SharedFacts { /* updates: ref → hedef sürüm; packages_changed sayacı */ }
impl SharedFacts { pub fn set_updates(&self, by_ref: BTreeMap<String, String>); pub fn update_for(&self, r: &str) -> Option<String>;
    pub fn bump_packages(&self); pub fn packages_changed(&self) -> u64 }
pub struct MgmtDeps { pub desktop: Rc<Desktop>, pub hub: Rc<MetricsHub>, pub facts: Rc<SharedFacts>, pub blocking: Rc<dyn Blocking>,
    pub spawner: Rc<dyn Spawner>, pub home: PathBuf, pub state_dir: Option<PathBuf>, pub own_pid: u32, pub own_uid: u32 }
// Görev 15 ekler: pub apps: Rc<AppIndex>
// features/blocking.rs
pub type AnyBox = Box<dyn std::any::Any + Send>;
pub trait Blocking { fn run(&self, job: Box<dyn FnOnce() -> AnyBox + Send>) -> LocalBoxFuture<'static, AnyBox>; }
pub struct GioBlocking;   // gio::spawn_blocking
pub fn blocking<T: Send + 'static>(b: &dyn Blocking, f: impl FnOnce() -> T + Send + 'static) -> LocalBoxFuture<'static, T>;
#[cfg(test)] pub struct InlineBlocking;   // hemen çalıştırır
```
- Sahte işlemler (`FakeDesktop::apply`; hepsi bellekte): `desk_signals {alive: [[pid, start]…], term_ignored: [pid], eperm: [pid], zombie: [pid]}` (TERM `term_ignored` dışındakini öldürür; KILL `eperm` dışındakini; `zombie` → `alive` false, `send` `Gone`); `desk_units {user: [{unit, cgroup}], system: [{unit, active}], sockets: [SocketUnit], stop_result: "done"|"auth-cancelled"|"failed", remove_on_kill: b}`; `desk_apps {entries: [AppFile]}`. `FakeDesktop::set_signal_sink(Rc<dyn Fn(u32, Sig)>)`: teslim edilen her öldürücü sinyal bildirilir (Görev 10 bunu `FakeSystem`'e bağlar). `Calls()`'a: `{"call": "signal", pid, start, sig}`, `{"call": "kill_unit"|"stop_unit"|"disable_user_unit", bus, unit, signal?, interactive?}`, `{"call": "spawn_app", program, args}`, `{"call": "open_settings", page}`.
- `MgmtHarness` (`test_support.rs`): `FakeDesktop` + `MonitorHarness`'in sahte sistem kaynakları + `MemoryBackend` + `QueueSpawner` + `InlineBlocking` + `RecordingPost` + `std::env::temp_dir().join("ubk-mgmt-<pid>-<sayaç>")` altında `home/`, `state/` (düşünce silinir); `deps()`, `ctx()`, `commit()`, `deliver(feature, &mut dyn Feature)` (kaydedilen `_` iç eylemleri sırayla `invoke` eder), `advance(ms)` (sahte duvar + monoton saat).

- [ ] **Step 1: Sahte testlerini yaz** (`fake.rs` `mod tests`): `signals_follow_the_table` (TERM öldürür, `term_ignored`'ı öldürmez, KILL öldürür, `eperm` → `NotOwned`, `zombie` → `Gone`, ölü kimlik → `Gone`, yanlış `start` → `Gone`); `units_record_calls_and_stop_result` (`stop_unit(System, …)` kaydında `interactive: true`; `stop_result: "auth-cancelled"` → `UnitError::Denied`); `apps_source_returns_entries`; `blocking_inline_runs_job` (`blocking.rs`).
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd desktop::fake` → FAIL.
- [ ] **Step 3: Uygula** — gerçek `Desktop` alanları bu görevde `Signals`/`Units`/`AppSource` için geçici `real::Unavailable` (her çağrı `Err("not available yet")`, `alive` false) ile doldurulur; Görev 10, 11, 15 gerçeğiyle değiştirir (`// used by Task N` kuralı). `GioLauncher::open_settings` = `launcher::open_settings`; `spawn_app` = `launcher::spawn_scoped(find_program_in_path(program)?, args, None)`; `GioTrash::allocated_size` = `trash:///` çocuklarının `standard::allocated-size` toplamı.
- [ ] **Step 4: Doğrula** — G-check(ubikitd). Expected: PASS (mevcut testler dahil).
- [ ] **Step 5: Commit** — `feat(desktop): add signal, unit and app source ports with fakes`

### Task 9: Paket arka ucu portları ve sahteleri

Dalga 8.0. §5.4, §6.1–6.3, §15.8. Gerçek uygulamalar Görev 21 (Apt, Tools, SysFiles), 23 (Snaps), 24 (Flatpaks).

**Files:**
- Modify: `crates/ubikitd/src/desktop/mod.rs`, `desktop/fake.rs`, `desktop/real.rs` (geçici `Unavailable` uygulamaları)
- Create: `crates/ubikit-core/src/packages/flatpak.rs` (yalnız `FlatpakCmd` + `key()`; Görev 24 argv ve ayrıştırıcıları ekler); Modify: `packages/mod.rs`

**Interfaces:**
```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct PkPackage { pub info: u32, pub id: String, pub summary: String }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)] pub struct PkDetails { pub id: String, pub summary: String,
    pub description: String, pub license: String, pub url: String, pub size: u64 }
#[derive(Clone, Debug, PartialEq)] pub enum PkQuery { Packages(u64), SearchNames(u64, Vec<String>), Resolve(u64, Vec<String>),
    Details(Vec<String>), Updates(u64), TimeSinceAction(u32) }
#[derive(Clone, Debug, Default, PartialEq)] pub struct PkReply { pub packages: Vec<PkPackage>, pub details: Vec<PkDetails>, pub seconds: Option<u32> }
#[derive(Clone, Debug, PartialEq)] pub enum PkWrite { Install(Vec<String>), Remove { ids: Vec<String>, allow_deps: bool, autoremove: bool },
    Update(Vec<String>), RefreshCache }
#[derive(Clone, Debug, PartialEq, Eq)] pub struct PkFailure { pub code: String, pub details: String }  // code = error_name ya da "not-available"
// PkEvent += Package { info: u32, id: String, summary: String }, Status(u32), RequireRestart(u32)
#[async_trait(?Send)] pub trait Apt {
    async fn available(&self) -> bool;
    async fn query(&self, q: PkQuery) -> Result<PkReply, PkFailure>;                         // interactive=false
    /// ONLY_TRUSTED always for Install/Remove/Update; `simulate` adds SIMULATE and interactive=false; RefreshCache interactive=false;
    /// every other write interactive=true.
    async fn write(&self, w: PkWrite, simulate: bool, events: Rc<dyn Fn(PkEvent)>) -> Result<(), PkFailure>;
    fn cancel(&self);
}
#[derive(Clone, Debug, PartialEq, Eq)] pub struct SnapError { pub status: u16, pub kind: Option<String>, pub message: String }
#[derive(Clone, Debug, PartialEq)] pub struct SnapReply { pub status: u16, pub change: Option<String>, pub result: Value }   // 202 → change
#[async_trait(?Send)] pub trait Snaps {
    async fn available(&self) -> bool;
    async fn get(&self, path_and_query: &str, store: bool) -> Result<Value, SnapError>;     // "result" alanı; store → 8 s
    async fn post(&self, path: &str, body: Value) -> Result<SnapReply, SnapError>;         // X-Allow-Interaction: true
    async fn change(&self, id: &str) -> Result<Value, SnapError>;
}
// ubikit_core::packages::flatpak (ubikitd bunu kullanır)
#[derive(Clone, Debug, PartialEq, Eq)] pub enum FlatpakCmd { ListApps, ListRuntimes, RemoteLsUpdates { installation: String },
    Search(String), RemoteInfo { remote: String, id: String }, InfoLocation(String),
    Install { installation: String, remote: String, id: String }, Uninstall { installation: String, id: String },
    Update { installation: String, ids: Vec<String> } }
#[async_trait(?Send)] pub trait Flatpaks {
    fn available(&self) -> bool;
    fn probe(&self) -> bool;                                                                 // refresh_env: yeniden keşif
    async fn run(&self, cmd: FlatpakCmd, lines: Option<Rc<dyn Fn(String)>>) -> Result<String, String>;
    fn cancel(&self);                                                                        // çalışan çocuğa SIGTERM
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum SimAction { Install, RemoveAutoremove, Remove, Upgrade, Autoremove }
#[derive(Clone, Debug, PartialEq, Eq)] pub enum Tool { AptGetSimulate { action: SimAction, packages: Vec<String> },
    AptCachePolicy(Vec<String>), AptConfigDump, DpkgOwners(Vec<PathBuf>), DpkgFields(Vec<String>), DpkgStatusAbbrev, JournalDiskUsage }
impl Tool { pub fn key(&self) -> &'static str; /* "apt_get_simulate_install", …, "journal_disk_usage" */ }
#[async_trait(?Send)] pub trait Tools { async fn run(&self, tool: &Tool) -> Result<String, String>; }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum SysFile { ExtendedStates, OsRelease, RebootRequired, Passwd }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum SysGlob { AptArchives, Crash }   // /var/cache/apt/archives/*.deb, /var/crash/*.crash
pub trait SysFiles {
    fn read(&self, f: SysFile) -> Option<String>;
    fn exists(&self, f: SysFile) -> bool;
    fn glob_size(&self, g: SysGlob) -> Option<(u64, u32)>;                                  // ayrılmış bayt, adet
    fn watch_timezone(&self, sink: Rc<dyn Fn()>) -> WatchHandle;                            // /etc/localtime bağının kendisi
}
// Desktop += pub apt: Rc<dyn Apt>, pub snaps: Rc<dyn Snaps>, pub flatpaks: Rc<dyn Flatpaks>, pub tools: Rc<dyn Tools>, pub sysfiles: Rc<dyn SysFiles>
```
- Sahte işlemler: `desk_apt {available, packages: [PkPackage], updates: [PkPackage], details: [PkDetails], script: [PkEvent JSON…], fail: {code, details}|null}` (yazmalar `script` olaylarını sırayla yayar; her çağrı `Calls()`'a `{"call": "pk", method, flags, ids, allow_deps?, autoremove?, simulate, interactive}`); `desk_snap {available, snaps, revisions, refresh, find, changes: {id: [status…]}, auth: "ok"|"cancel", fail: {path: SnapError}}` (`post` kaydı `{"call": "snapd", method, path, body, interaction}`; `auth: "cancel"` → `SnapError {status: 401, kind: "auth-cancelled"}`); `desk_flatpak {available, outputs: {cmd_key: text}, script: [line…], fail: {cmd_key: msg}}` (kayıt `{"call": "flatpak", argv}` — argv Görev 24'ün `packages::flatpak::argv`'ı ile; o görev gelene kadar `Debug` biçimi); `desk_tools {outputs: {key: text | {"error": msg}}}` (kayıt `{"call": "tool", key}`); `desk_sysfiles {files: {"extended_states"|"os_release"|"reboot_required"|"passwd": text|null}, globs: {"apt_archives"|"crash": [bytes, count]}}`; `desk_unattended {dump, os_release}` = `desk_tools` `apt_config_dump` + `desk_sysfiles` `os_release` kısayolu; `desk_timezone {}` `watch_timezone` dinleyicilerini tetikler.

- [ ] **Step 1: Sahte testlerini yaz** — `apt_fake_scripts_writes_and_records_flags` (Install → kayıtta `simulate: false, interactive: true`; simulate → `interactive: false`), `snap_fake_auth_cancel`, `flatpak_fake_unavailable_hides`, `tools_fake_outputs_and_errors`, `sysfiles_fake_and_timezone_event`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd desktop::fake` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikitd). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(desktop): add apt, snap, flatpak, tool and system file ports with fakes`

### Task 10: `/proc/net` ve kendi soketleri okuyucusu; pidfd sinyal portu

Dalga 8.1. §3.3 gönderim, §5.4 `metrics/procfs.rs`, `desktop/signals.rs`, §7.2/1–2, §21.2 `signals.rs`; Review Focus 1.

**Files:**
- Modify: `crates/ubikitd/src/metrics/mod.rs` (`SystemSource` ekleri), `metrics/procfs.rs`, `metrics/fake.rs`
- Modify: `crates/ubikitd/src/testing.rs` (`desk_procs`, `desk_sockets`), `crates/ubikitd/src/features/mod.rs` (sahte sinyal havuzunu `FakeSystem`'e bağlama)
- Create: `crates/ubikitd/src/desktop/signals.rs`; Modify: `desktop/mod.rs` (`pub mod signals;`, gerçek `Desktop.signals`)

**Interfaces:**
```rust
// metrics/mod.rs — SystemSource ekleri
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)] pub struct SocketOwner { pub inode: u64, pub pid: u32, pub start: u64, pub comm: String }
fn proc_net(&self, proto: ubikit_core::sockets::Proto) -> Result<String, SourceError>;
fn own_socket_inodes(&self) -> Vec<SocketOwner>;            // uid'i getuid() olan her pid'in /proc/<pid>/fd/* → socket:[N]
fn exe_path(&self, pid: u32) -> Option<PathBuf>;            // yalnız kendi süreçleri (okunamazsa None)
fn cmdline_first(&self, pid: u32) -> Option<String>;        // yalnız kendi süreçleri; argv[0]
// desktop/signals.rs
pub struct PidfdSignals { proc_root: PathBuf }               // gerçek: "/"
impl PidfdSignals { pub fn new(proc_root: impl Into<PathBuf>) -> Self }
impl Signals for PidfdSignals { /* §3.3: pidfd_open → stat start yeniden okunur → pidfd_send_signal; ENOSYS → yeniden okuma + kill(2);
   ESRCH → Gone; EPERM → NotOwned; stat durumu 'Z' → Gone (sinyal yok); alive: pidfd poll okunabilir değil ∧ durum ≠ 'Z' ∧ start aynı */ }
```
- `desk_procs {rows: [{pid, start, ppid, uid, comm, cgroup, rss, ticks, state?, exe?, cmdline0?}], term_ignored, eperm}` (Testing): `FakeSystem` süreçlerini değiştirir ve `desk_signals {alive: satır kimlikleri, term_ignored, eperm, zombie: state == "Z" olanlar}` uygular; `FakeDesktop::set_signal_sink` teslim edilen öldürücü sinyalde pid'i `FakeSystem`'den düşürür (bağlantı `features/mod.rs::all`'da sahteler varken ve `MgmtHarness`'ta kurulur). `desk_sockets {tcp, tcp6, udp, udp6, own: {"<inode>": [pid, start, comm]}}`.

- [ ] **Step 1: Testleri yaz**
  - `procfs.rs` (`Tree` fikstürü): `proc_net_returns_the_raw_table`; `own_socket_inodes_maps_fd_links` (`proc/4242/fd/3 -> socket:[777]`, `fd/4 -> pipe:[1]`; yalnız 777; başka uid'li pid atlanır); `exe_and_cmdline_only_for_own`.
  - `signals.rs` (gerçek pidfd, **yalnız testin kendi çocukları**): `term_reaches_own_child` (`sleep 60` → `Sent`, çocuk çıkar); `wrong_start_is_gone_and_sends_nothing` (çocuk yaşıyor kalır; test sonunda `Child::kill`); `exited_child_is_gone`; `zombie_is_gone_without_a_signal` (Review Focus 1: `sh -c 'exit 0'` beklenmeden zombi → `alive == false`, `send(.., Term) == Gone`); `trap_ignores_term_until_kill` (`sh -c 'trap "" TERM; sleep 60'`: `Term` → `Sent`, `alive` true; `Kill` → çıkar).
  - `metrics/fake.rs`: `desk_procs_and_signal_sink_drop_killed_rows`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd signals procfs::tests::proc_net` → FAIL.
- [ ] **Step 3: Uygula** (`libc::syscall(libc::SYS_pidfd_open, pid, 0)`, `libc::SYS_pidfd_send_signal`; fd `OwnedFd`; `libc::poll` 0 ms).
- [ ] **Step 4: Doğrula** — G-check(ubikitd). Expected: PASS; testten sonra `pgrep -f 'sleep 60'` testin bıraktığı süreç göstermez.
- [ ] **Step 5: Commit** — `feat(metrics): read listening sockets and signal processes through pidfd`

### Task 11: systemd birim portu (`desktop/units.rs`)

Dalga 8.1. §3.3 sistem servisi, §6.5; D7, D29, D31. Testler yalnız özel veri yolundaki sahte `org.freedesktop.systemd1`'e
karşıdır; gerçek sistem yöneticisinde hiçbir yazma çağrısı yapılmaz.

**Files:**
- Create: `crates/ubikitd/src/desktop/units.rs`; Modify: `desktop/mod.rs` (gerçek `Desktop.units`; `used by Task 11` satırı silinir)

**Interfaces:**
- Produces: `pub struct ZbusUnits` — `ZbusUnits::new(session: zbus::Connection) -> Self` (sistem bağlantısı ilk sistem çağrısında `zbus::Connection::system()` ile tembel açılır); `#[cfg(test)] ZbusUnits::on_bus(address: &str, job_timeout: Duration) -> Self` (iki "veri yolu" da aynı özel adres); `pub const JOB_TIMEOUT: Duration = Duration::from_secs(30)`.
- Davranış: kullanıcı yöneticisi çağrıları `NO_AUTO_START`; `stop_unit(System, …)` ileti bayrağı `ALLOW_INTERACTIVE_AUTHORIZATION` (zbus `MethodFlags::AllowInteractiveAuth`), `StopUnit(unit, "replace")` dönen iş yolu için `JobRemoved(id, job, unit, result)` beklenir (abonelik çağrıdan önce); `result == "done"` → `Ok`, diğer → `UnitError::Failed(result)`, süre aşımı → `Failed("timeout")`; `org.freedesktop.DBus.Error.AccessDenied` / `InteractiveAuthorizationRequired` / `org.freedesktop.systemd1.…` yetki hataları → `UnitError::Denied`. `scopes()` `ListUnitsByPatterns([], ["app-*.scope", "snap.*.scope"])` + her biri `Scope.ControlGroup`; `system_sockets()` `ListUnitsByPatterns(["active"], ["*.socket"])` + `Socket.Listen` (`a(ss)`) + `Unit.Triggers`; `disable_user_unit` sırası `StopUnit` → `DisableUnitFiles([u], false)` → `Reload`.

- [ ] **Step 1: Testleri yaz** (`packagekit.rs`'teki `private_bus()` deseni; sahte yönetici her çağrıyı ve başlık bayraklarını kaydeder): `kill_unit_targets_all_with_the_signal`, `stop_on_system_allows_interactive_auth`, `stop_waits_for_job_removed` (`done` → Ok; `failed` → `Failed("failed")`), `access_denied_is_denied` (iki hata adı), `job_timeout_fails` (`on_bus(.., 200 ms)`, sahte `JobRemoved` göndermez), `system_sockets_read_listen_and_triggers` (`cups.socket` `[("ListenStream", "/run/cups/cups.sock"), ("ListenStream", "0.0.0.0:631")]`, triggers `["cups.service"]`), `disable_user_unit_order`, `scopes_return_control_groups`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd units` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikitd). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(desktop): stop and kill systemd units through the managers' own authorization`

### Task 12: Ortak sonlandırma akışı ve `port_manager` özelliği

Dalga 8.1. §3.3, §5.2 port akışı, §7, §15.1–15.2, §20 süreç satırları, §21.2 `port_manager`, §21.3/2,3,8,10; D10, D27, D31.
Review Focus 3.

**Files:**
- Create: `crates/ubikitd/src/features/proc_actions.rs`, `features/port_manager.rs`
- Modify: `crates/ubikitd/src/features/shared.rs` (`Env`, `probe_env`), `features/mod.rs` (`MgmtDeps` kurulumu `all()`'da + `port_manager` kaydı; `used by Task 12` satırları silinir)
- Create: `crates/ubikit-core/src/packages/snapd.rs` (yalnız `SnapWrites` + güvenli varsayılan); Modify: `packages/mod.rs`
- Modify: `crates/ubikitd/tests/dbus_appmgmt.rs`

**Interfaces:**
```rust
// ubikit_core::packages::snapd
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum SnapWrites { Interactive, AppCenter }
impl SnapWrites { pub fn as_str(self) -> &'static str /* "interactive" | "app_center" */ }
pub const SNAP_WRITES: SnapWrites = SnapWrites::AppCenter;   // G3 (Görev 22) belirler
// features/shared.rs
#[derive(Clone, Debug, Default, PartialEq, Serialize)] pub struct Env { pub packagekit: bool, pub snapd: bool, pub flatpak: bool, pub system_monitor: bool, pub snap_writes: &'static str }
pub async fn probe_env(desktop: &Desktop) -> Env;   // apt.available, snaps.available, flatpaks.probe, env.system_monitor, SNAP_WRITES
// features/proc_actions.rs
pub const POLL_MS: u64 = 250;   // plan kararı: grace içinde ölüm denetimi (yalnız bekleyen sonlandırma varken)
pub struct ProcActions { /* signals, timers, post, bekleyenler */ }
impl ProcActions {
    pub fn new(signals: Rc<dyn Signals>, timers: Rc<dyn Ticker>, post: Rc<dyn Post>) -> Rc<ProcActions>;
    /// Sends `sig` to every id now; for Term, ids still alive at KILL_GRACE_MS get Kill. Posts
    /// `_killed {gen, token, action, done, gone, failed: [{pid, reason}], escalated}` (kimlikler [pid, start]) once every id settled.
    pub fn start(&self, gen: u64, token: u64, action: &'static str, ids: Vec<Identity>, sig: Sig);
    pub fn pending(&self) -> u32;
    pub fn cancel_all(&self);          // stop(): zamanlayıcılar bırakılır, sonradan hiçbir şey gönderilmez
}
// features/port_manager.rs
pub const ID: &str = "port_manager";
pub const SOCKET_UNITS_MAX_AGE_MS: u64 = 30_000;   // plan kararı
pub struct PortManager;  impl PortManager { pub fn new(deps: &MgmtDeps, post: Rc<dyn Post>) -> Self }
```
- Durum (§15.2 birebir): `show_udp`, `show_in_panel`, `env`, `count`, `own`, `rev`, `busy`, `last {action, outcome: "done"|"gone"|"failed", message?, at}`.
- `list`: `/proc/net/tcp{,6}` (+ `udp{,6}` `show_udp` iken) → `sockets::parse` → `own_socket_inodes` (en küçük pid sahip, diğerleri `also`) → `procs_list::passwd(SysFile::Passwd)` ile `user` (yoksa `"uid N"`) → soket birimi önbelleğiyle `unit`/`service` (port + adres eşleşmesi `Listen` içinde `"<addr>:<port>"`, `"[::]:<port>"` ya da yalnız port). Yanıt `{rows}` (§15.2 alanları), sıralama port sonra ad; `count`/`own` güncellenir. Önbellek `SOCKET_UNITS_MAX_AGE_MS`'ten eskiyse `_sockets {gen, units}` yenilemesi başlar; tablo değiştiyse `rev` + 1. `/proc/net` okunamazsa `Failed` (istemci eski listeyi tutar).
- `kill {pid, start, inode, signal, confirmed: true}`: `own` değil ya da `protected_reason` → `Failed(gettext("This process is needed for your session."))`; kimlik ya da inode artık o süreçte değil → `Failed(gettext("The port no longer belongs to this process."))`; aksi `ProcActions::start(.., "kill", [id], Term|Kill)`, `busy` true; `_killed` → `last`, `busy` false, `rev` + 1.
- `stop_service {unit, confirmed: true}`: `unit` önbellekteki soket birimlerinden biri değilse `InvalidArgs`; `unit_protected` → `Failed(gettext("This service can't be stopped."))`; sıra tetiklenen servis(ler) sonra soket, `stop_unit(System, …)`; sonuç `_unit {gen, unit, outcome, message}`: `Denied` → "Authorization was not given; nothing changed.", `Failed(r)` → `fill("Could not stop the service: {}", r)`.
- `open_system_monitor {}`: `env.system_monitor` false → `Failed`; aksi `launcher.spawn_app("gnome-system-monitor", &["-p"])`. `refresh_env`/`retry`: `_env {gen, env}`.
- `stop`: `ProcActions::cancel_all`, `gen` + 1, `busy`/`last` temizlenir.

- [ ] **Step 1: `proc_actions` testleri** (`MgmtHarness` + `desk_procs`): `term_then_exit_reports_done` (`POLL_MS` sonra `done`); `term_ignored_escalates_after_grace` (`advance(4999)` → gönderim yok; `advance(1)` → `Kill` çağrısı, `escalated`'da); `force_kill_is_immediate`; `eperm_is_failed_and_gone_is_gone`; `grace_timer_is_dropped_on_stop` (Review Focus 3: `start` → `cancel_all` → `advance(10_000)` → hiçbir `Kill`, hiçbir `_killed`); `real_child_ignoring_term_gets_killed_after_grace` (`PidfdSignals` + testin kendi `sh -c 'trap "" TERM; sleep 60'` çocuğu + sahte zamanlayıcı).
- [ ] **Step 2: `port_manager` testleri**: `list_rows_own_other_and_socket_unit` (8765 kendi `python3`, 631 kök `cups.socket`/`cups.service`, 5432 `postgres`; `count == 3`, `own == 1`, `all_interfaces`, `user`); `udp_only_when_asked`; `kill_needs_confirmation` (`InvalidArgs`, çağrı yok); `kill_rechecks_identity_and_inode` (inode başka süreçte → Failed metni); `kill_other_users_port_is_refused`; `stop_service_order_and_denial` (`stop_result: "auth-cancelled"` → `last.message` "Authorization was not given; nothing changed."; çağrı sırası `cups.service`, `cups.socket`; ikisinde `interactive: true`); `protected_unit_refused`; `system_monitor_hidden_without_binary`; `results_after_restart_are_dropped` (eski `gen`'li `_killed`/`_unit` uygulanmaz).
- [ ] **Step 3: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd proc_actions port_manager` → FAIL.
- [ ] **Step 4: Uygula.**
- [ ] **Step 5: D-Bus testi** (`dbus_appmgmt.rs`; `dbus_tools.rs::start_tools` deseniyle `fn start_mgmt(home: &FakeHome, system_fixture: &str)` = `FakeHome::env()` + `UBIKIT_SYSTEM_SOURCE=fake` + fikstür → `spawn_daemon_with_desktop_fake`; sonraki D-Bus görevleri bunu kullanır): `port_manager_over_dbus` — `GetCatalog` `port_manager.implemented == true`; kur → §15.2 alanlarının hepsi; `list` satırları; `kill {}` → `InvalidArgs`; `kill {.., confirmed: true}` → `Calls()`'ta `signal` kaydı (gerçek sinyal yok); `stop_service` → `stop_unit` kaydında `interactive: true`; dışarıdan `_killed` → `InvalidArgs`.
- [ ] **Step 6: Doğrula** — G-check(ubikit-core, ubikitd) + D-check. Expected: PASS.
- [ ] **Step 7: Commit** — `feat(port_manager): list listening ports and stop their processes`

### Task 13: Ayarlar ortak parçaları ve "Port Yöneticisi" sayfası

Dalga 8.1. §5.6 (`columns`, `confirm`, `size`), §7.3–7.4, §17.1–17.2, §17.8, §21.5, §21.6 `format-size.json`.

**Files:**
- Create: `crates/ubikit-settings/src/app_mgmt/{mod,columns,confirm,size}.rs`, `crates/ubikit-settings/src/port_manager.rs`
- Create: `tests/vectors/format-size.json`
- Modify: `crates/ubikit-settings/src/{i18n,client,window,main,search}.rs`

**Interfaces:**
- `i18n::fill_n(template: &str, args: &[&str]) -> String` — `{1}`…`{9}` 1 tabanlı; olmayan dizin olduğu gibi kalır.
- `app_mgmt::size::format(bytes: u64) -> String` = `glib::format_size`. Vektör `[{bytes, text}]`: 0, 1, 999, 1000, 1500, 1_500_000, 3_000_000_000, 999_999_999_999, 1_000_000_000_000 için `glib::format_size`'ın C yerelindeki çıktısı (ondalık ayırıcı `.`); Rust testi eşitliği, Görev 14'ün JS'i aynı vektörü sınar.
- `app_mgmt::confirm`: `pub struct ConfirmSpec { pub heading: String, pub body: String, pub details: Option<String>, pub cancel: String, pub accept: String, pub destructive: bool, pub second: Option<Box<ConfirmSpec>> }`; `pub fn show(parent: &impl IsA<gtk::Widget>, spec: ConfirmSpec, on_accept: impl FnOnce() + 'static)` — her pencerede `set_body_use_markup(false)`; `details` `gtk::Label::set_use_markup(false)` ile ek alan; `second` varsa ilk "accept" ikinci pencereyi açar, `on_accept` yalnız ikincisinde.
- `app_mgmt::columns`: `pub fn column_view<T: 'static>(columns: &[(&str, fn(&T) -> String, Option<fn(&T, &T) -> Ordering>)]) -> (gtk::ColumnView, gio::ListStore)` (`glib::BoxedAnyObject` satırları); `pub fn poll_while_visible(widget: &impl IsA<gtk::Widget>, period: Duration, tick: impl Fn() + 'static)` — yalnız widget eşlenmiş ∧ kök pencere `is-active` iken çalışır, `unmap`/`destroy`'da durur, zayıf referanslı.
- `port_manager.rs`: `pub fn build(proxy) -> gtk::Widget`; saf `pub fn port_matches(row: &Value, query: &str) -> bool` (port tam/önek, süreç adı alt dizesi, PID tam); satır menüsü §7.3 (Sonlandır/Zorla sonlandır onayı `fill_n("This closes port {1} by terminating PID {2}.", …)`, Servisi durdur, Sistem İzleyicisi'nde aç, Kopyala ×3 istemci panosuna, Tarayıcıda aç `language::launch::open_uri`); "Yenile" ve açılışta `list`; `rev` değişince yeniden `list`. `client::has_page("port_manager")`, `window.rs` yönlendirme, `search.rs` §17.2'nin beş satırı + anahtar sözcükler.

- [ ] **Step 1: Testleri yaz** — `i18n::tests::fill_n_reorders`; `size::tests::matches_the_vector`; `confirm::tests::confirm_never_uses_markup` (`include_str!("confirm.rs")` `set_body_use_markup(false)` içerir, `(true)` içermez); `port_manager::tests::filter_rules` (`"80"` 80 ve 8080'i bulur, `"8080"` 80'i bulmaz; `"pyth"` python3'ü bulur; `"4242"` PID); `search` testleri altı sayfa kuralının bu sayfası (`every_*` dört test kendiliğinden kapsar); `client::tests` `has_page("port_manager")`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-settings` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikit-settings). Expected: PASS. Sayfanın görsel denetimi gerçek oturumdadır ve Görev 40'ta kullanıcıyla yapılır (ajan ayarlar penceresini gerçek oturumda açmaz).
- [ ] **Step 5: Commit** — `feat(settings): add the Port Manager page and shared app management widgets`

### Task 14: Eklenti — ortak model ve "Port yöneticisi" kartı

Dalga 8.1. §5.5, §16.1–16.2 `ports` satırı, §16.4, §21.4, §21.6; D15, D43.

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/app-mgmt-model.js`, `panel/ports-card.js`, `icons/ubikit-ports-symbolic.svg`
- Modify: `panel/tool-cards.js` (`registerToolCard('ports', …)`), `panel/tools-model.js` (`TOOL_CARDS` sonuna `'ports'`, `FEATURE_OF.ports = 'port_manager'`), `stylesheet.css` (`.ubikit-appmgmt-*`)
- Create: `tests/extension/app-mgmt-model.test.js`; Modify: `tests/extension/tools-model.test.js`

**Interfaces (`app-mgmt-model.js`, saf, içe aktarma yalnız `../i18n/gettext.js`):**
```js
export function formatSize(bytes, sep = '.')           // glib::format_size eşdeğeri; vektör tests/vectors/format-size.json
export const CONFIRM_FAIL_MS = 2400;
export class InlineConfirm {                           // idle → confirming → running → idle | failed (2400 ms) ; Esc → idle
    constructor({now}) ; get phase() ; ask(key) ; cancel() ; run() ; finish(ok, now) ; tick(now)
}
export function debounce(timers, ms, fn)               // timers: {add(ms, cb) → id, remove(id)}
export class PortsCardLogic {
    view(state, rows)   // → {summary: '%d open port(s)', rows: ≤6 own [{key, text: '{port} · {name}', allInterfaces, browser: bool}], others: 'and %d system port(s)'|null}
    kill(row)           // → {feature: 'port_manager', action: 'kill', args: {pid, start, inode, signal: 'term', confirmed: true}}
    openAll()           // → [{openSettings: 'port_manager'}, {closeMenu: true}]
}
```
- `ports-card.js`: menü Araçlar sekmesinde açılınca bir kez `client.invoke('port_manager', 'list', {})`; satır menüsü "Sonlandır" → `InlineConfirm` metni `Terminate PID %d to close port %d?` [İptal] [Sonlandır] → `client.invoke(...kill...)`; "Tarayıcıda aç" `Gio.AppInfo.launch_default_for_uri('http://' + url + '/', global.create_app_launch_context(0, -1))`; "Tümünü göster…" `client.openSettings('port_manager')` + `closeMenu()`. Güvenilmeyen metin `St.Label` düz metin. Kart ayar okumaz/yazmaz.

- [ ] **Step 1: Testleri yaz** (`app-mgmt-model.test.js`): `formatSize matches the vector`; `inline confirm runs once and fails for 2.4 s` (`ask` → `run` → `finish(false, t)` → `tick(t + 2399)` `failed`, `tick(t + 2400)` `idle`; `running` iken `ask` yok sayılır); `ports view shows at most six own rows and a count of the others`; `kill sends confirmed term`; `open all closes the menu`. `tools-model.test.js`: `'ports'` son sırada, `port_manager` kurulu ∧ `show_in_panel` iken görünür.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `gjs -m tests/extension/app-mgmt-model.test.js` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — E-check. Expected: PASS, lint temiz.
- [ ] **Step 5: Commit** — `feat(extension): add the Port Manager card and the app management model`

### Task 15: Masaüstü uygulaması dizini (`app_index`)

Dalga 8.2 (plan kararı: spec §24'te 8.3'tedir; `kill_process`'in "Yeniden başlat"ı ve uygulama adları buna dayandığı için
öne alındı). §6.4; R§10.1. Deb sahipliği `Tools::run(DpkgOwners)` üzerinden; gerçek `Tools` Görev 21'e kadar
`Unavailable` olduğundan o zamana dek `/usr` uygulamalarının kaynağı `Unknown` görünür (yalnız kaldırıcıyı etkiler, 8.6).

**Files:**
- Create: `crates/ubikitd/src/desktop/apps.rs` (gerçek `XdgAppSource`); Modify: `desktop/mod.rs` (gerçek `Desktop.apps_source`)
- Create: `crates/ubikitd/src/features/app_index.rs`; Modify: `features/shared.rs` (`MgmtDeps.apps: Rc<AppIndex>`), `features/mod.rs`

**Interfaces:**
```rust
// desktop/apps.rs
pub struct XdgAppSource { data_home: PathBuf, data_dirs: Vec<PathBuf>, tools: Rc<dyn Tools> }
impl XdgAppSource { pub fn from_env(tools: Rc<dyn Tools>) -> Self }   // $XDG_DATA_HOME, $XDG_DATA_DIRS (+ flatpak exports dizinleri varsa)
// features/app_index.rs
pub const CACHE_MS: u64 = 60_000;
#[derive(Clone, Debug, PartialEq)] pub struct App { pub id: String /* masaüstü kimliği, ".desktop" dahil */, pub app_id: String /* uzantısız */,
    pub path: PathBuf, pub name: String, pub icon: Option<String>, pub source: Source, pub listed: bool /* ¬NoDisplay */, pub keys: DesktopKeys }
pub struct AppIndex { /* source, clock (Mono), önbellek, izleyici */ }
impl AppIndex {
    pub fn new(source: Rc<dyn AppSource>, clock: Rc<dyn crate::metrics::Clock>, home: PathBuf) -> Rc<AppIndex>;
    pub async fn apps(&self) -> Rc<Vec<App>>;      // 60 s önbellek; izleyici geçersizlerse yeniden
    pub fn by_app_id(&self, app_id: &str) -> Option<App>;   // son önbellekten, eşzamanlı
    pub fn watch(&self) -> WatchHandle;            // özellik çalışırken; düşünce izleyici kalkar
    pub fn invalidate(&self);
}
```
- `XdgAppSource::scan`: dizinler `$XDG_DATA_HOME/applications`, sonra `$XDG_DATA_DIRS` sırasıyla `applications/`; aynı kimlikte ilk kazanır; `Hidden=true` atılır; `/usr` altındakiler için tek toplu `Tools::run(DpkgOwners(paths))`, bulunamayan için ikinci toplu sorgu `Exec` programının yoluyla (`apt_text::dpkg_owners` Görev 20'de; o zamana kadar boş eşleme). `watch`: yalnız var olan `applications/` dizinlerine `gio::FileMonitor`.

- [ ] **Step 1: Testleri yaz** — `apps.rs` (geçici XDG ağacı): `first_dir_wins_and_hidden_is_dropped`, `nodisplay_is_indexed_but_not_listed`, `snap_and_flatpak_exports_classified`; `app_index.rs` (`desk_apps` sahtesi + sahte monoton saat): `cache_expires_after_60_s`, `invalidate_reloads`, `by_app_id_strips_desktop_suffix`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd app_index apps::` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikitd). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(apps): index desktop apps with their package source`

### Task 16: `kill_process` özelliği

Dalga 8.2. §3.3, §5.2 süreç akışı, §8, §15.3, §20, §21.2 `kill_process`, §21.3/8; D7, D14, D27–D30. Review Focus 1.

**Files:**
- Create: `crates/ubikitd/src/features/kill_process.rs`; Modify: `features/mod.rs`
- Modify: `crates/ubikitd/src/metrics/hub.rs` (`app_name` → `pub(crate)`; davranış aynı)
- Modify: `crates/ubikitd/tests/dbus_appmgmt.rs`

**Interfaces:**
- `pub const ID: &str = "kill_process";` `pub struct KillProcess;` `impl KillProcess { pub fn new(deps: &MgmtDeps, post: Rc<dyn Post>) -> Self }`.
- Durum (§15.3): `group_related`, `sort_column`, `only_mine`, `env`, `pending` (= `ProcActions::pending`), `last {action, done, gone, failed, message?, at}`.
- `list {}` → `{measured, count, truncated, rows, groups}`: `processes(ProcWant {cpu: true, memory: true})` (zombiler atılır), `ProcessMeter::update(.., interval = 3)` (`measured == false` → her `cpu: null`); `Row` alanları §8.2 (`name`: `comm`, kendi süreçlerinde `cmdline_first` taban adı `comm` ile başlıyor ve daha uzunsa o; `ubikit` = kendi ∧ `ubikit_app(exe taban adı)`; `service` yalnız başkasının sürecinde `service_unit`); `only_mine` → başkaları atılır; 5 000'den fazlaysa CPU'ya göre ilk 5 000, `truncated` = kalan. Gruplar `procs_list::group` + `desktop` (`AppIndex::by_app_id`) + `scopes` (`Units::scopes` önbelleği, `app_scopes`). Aynı veri `LIST_CACHE_MS` içinde ikinci çağrıya önbellekten. Sayfa çağırmayı bırakınca (son `list`'ten 3 × `LIST_CACHE_MS` sonra) `release_processes()`.
- Eylemler (§15.3 tablosu): `kill`, `kill_name` (yalnız verilen kimlikler; her biri `own ∧ ¬protected`), `kill_tree` (o anki ppid tablosundan `tree`; ağaçta korumalı varsa `Failed(protected metni)`), `kill_app` (`app_scopes` → `kill_unit(scope, 15)` → 5 s sonra hâlâ `scopes()`'ta olanlara `kill_unit(scope, 9)`), `restart` (§8.3: önce `AppActivator::quit(app_id)`; `Ok(true)` dönmezse ya da 10 s'de çıkmazsa `kill_unit(scope, 15)`; tüm scope'lar `watch_removed` ile gidince en çok `RESTART_WAIT_MS` içinde `launch_desktop_file(path)`; süre dolarsa `Failed(fill("“{}” didn't close in 10 seconds; it was not reopened.", name))`, açma hatası `fill("The app was closed but could not be reopened: {}", e)`), `stop_service` (`stop_unit(System, unit)`; Görev 12 metinleri), `open_system_monitor`, `refresh_env`, `retry`. **Ubikit penceresi** (`ubikit: true`): `kill` `confirmed` istemez, `AppActivator::quit(app_id)` ile kapanır (sinyal yok). `ubikitd`'nin kendisi korumalı.
- Sonuç `_killed`/`_unit` → `last`; `RECONCILE_MS` uzlaşması istemcidedir (Görev 17). `list` yanıtı ayrıca `paths: {"<pid>": "<exe yolu>"}` taşır (yalnız kendi süreçleri, `exe_path`; "Yolu kopyala" için; plan kararı).

- [ ] **Step 1: Testleri yaz** (`MgmtHarness`; spec §21.2 `kill_process` maddeleri birebir): `first_list_is_measuring_then_cpu`, `groups_sum_cpu_and_rss`, `list_is_cached_for_3_s`, `zombies_are_not_listed` (Review Focus 1), `only_mine_hides_others`, `rows_over_5000_are_truncated_by_cpu`, `kill_escalates_when_term_is_ignored`, `kill_name_targets_only_given_ids`, `kill_tree_deepest_first_and_refuses_protected`, `kill_app_kills_every_scope_then_escalates` (iki `vte-spawn` scope'u; `remove_on_kill: false` → 5 s sonra `signal: 9`), `restart_quits_waits_and_launches` (`UnitRemoved` → `launch_desktop_file`), `restart_gives_up_after_10_s`, `ubikit_window_quits_without_confirmation`, `protected_rows_refuse_every_action` (pid 1, `gnome-shell`, `gnome-session-b`, kendi pid), `stop_service_on_system_bus_with_prompt`, `destructive_actions_need_confirmation`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd kill_process` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: D-Bus testi** — `kill_process_over_dbus`: `implemented == true`; kur → §15.3 alanları; `list` (`desk_procs`) satır ve grup alanları; `kill {confirmed: true}` → `Calls()` sinyal kaydı; `kill_app` → `kill_unit` kayıtları; `stop_service` → `interactive: true`; `kill {}` → `InvalidArgs`.
- [ ] **Step 5: Doğrula** — G-check(ubikitd) + D-check. Expected: PASS.
- [ ] **Step 6: Commit** — `feat(kill_process): list processes by app and stop them safely`

### Task 17: Ayarlar — "Süreç Sonlandır" sayfası

Dalga 8.2. §8.2 yenileme, §8.3 onay tablosu, §17.3, §17.8.

**Files:**
- Create: `crates/ubikit-settings/src/kill_process.rs`; Modify: `crates/ubikit-settings/src/{client,window,main,search}.rs`

**Interfaces:**
- `pub fn build(proxy) -> gtk::Widget`; satırlar §17.3 (kimlikler birebir). Liste `gtk::ColumnView` + `gtk::TreeListModel` (grup satırı açılır), sütunlar Süreç/CPU/Bellek/PID/Kullanıcı; başlık tıklaması `sort-column`'u GSettings'e yazar (düz anahtar); sıralama ve süzgeç `ubikit_core::procs_list::{sort, filter}`; "Processes: %d". `app_mgmt::columns::poll_while_visible(page, 3 s, list)`; bir eylem başarılı dönünce satırlar hemen düşer ve `RECONCILE_MS` sonra yeniden `list`. Satır menüsü ve onaylar §8.3 tablosu (`warn` cümlesi gövdeye eklenir; `Warn::Audio` → "Audio stops for a few seconds.", `GnomeRestarts` → "GNOME restarts this service by itself."; `Portal` → uyarı cümlesi yok, yalnız onay); korumalı satır kilit simgeli, eylemsiz, ipucu "This process is needed for your session."; `last.failed` boş değilse ileti "Couldn't kill process" / "The process may have already exited or require additional privileges." ve o satır salt okunur işaretlenir; "Yolu kopyala" yalnız `own` ve `paths`'te yolu olanlarda. `env.system_monitor` false iken "Sistem İzleyicisi'nde aç" oluşturulmaz.
- Saf yardımcı: `pub fn confirm_for(action: &str, row: &Value, group: Option<&Value>) -> ConfirmSpec` (§8.3 başlık/gövde metinleri).

- [ ] **Step 1: Testleri yaz** — `confirm_texts_match_the_table` (altı eylem için başlık ve gövde; `kill_app` gövdesinde süreç sayısı; `warn` eki); `poll_stops_when_hidden` (sahte `should_poll` girdileri); `search` + `client` testleri.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-settings kill_process` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikit-settings). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(settings): add the Kill Process page`

### Task 18: G1 prototip kapısı — PackageKit salt okunur sondası

Dalga 8.3'ün ilk görevi. §4 girişi, §4.1; D6, D12, D50; R§10.1. TDD uygulanmaz; kanıt ölçüm çıktısıdır. Ajan yalnız
salt okunur çağrıları **sistem veri yolundaki gerçek PackageKit'e** yapar (`interactive=false`); "(göz)" ölçütü (polkit
penceresi görünmedi) kullanıcınındır: koordinatör Step 3'ten önce kullanıcıya "G1 sondası çalışırken bir yetki penceresi
görürseniz söyleyin" der.

**Files:**
- Create: `tools/proto/pk-probe.py` (`#!/usr/bin/python3 -I`, `chmod +x`)
- Create: `crates/ubikit-core/src/packages/pk.rs`; Modify: `packages/mod.rs` (`pub mod pk;`)
- Modify (Step 6): spec §4.1 sonuna ve §27 "Prototip sonuçları" G1 satırına tek satır

**Interfaces:**
- Produces (`pk-probe.py`): alt komutlar `snapshot <dosya>` (§4 değişmezlik kanıtı: `sha256(/var/lib/dpkg/status)`, `ls -l --time-style=full-iso /var/lib/apt/lists /var/cache/apt/archives` çıktısının sha256'sı, `/run/snapd.socket` üzerinden yalnız `GET /v2/snaps?select=all` gövdesinin sha256'sı ve `GET /v2/changes?select=all` sonuç sayısı), `compare <a> <b>` (fark yoksa 0), `g1` (JSON rapor stdout'a). **Koruma:** tüm PackageKit çağrıları tek `call(method, …)` işlevinden geçer; `ALLOWED = {"GetPackages", "SearchNames", "Resolve", "GetDetails", "GetUpdates", "GetUpdateDetail", "GetTimeSinceAction"}` dışı bir ad `SystemExit(2)`; her işlemden önce `SetHints(["interactive=false", "locale=C"])`; Manager özellikleri `BackendName`, `Roles`, `Filters`. `RefreshCache` çağrılmaz.
- Produces (`ubikit_core::packages::pk`):
```rust
pub mod filter { pub const NONE: u64 = 1 << 1; pub const INSTALLED: u64 = 1 << 2; pub const NOT_INSTALLED: u64 = 1 << 3;
    pub const NOT_DEVEL: u64 = 1 << 5; pub const GUI: u64 = 1 << 6; pub const NEWEST: u64 = 1 << 16; pub const ARCH: u64 = 1 << 18;
    pub const APPLICATION: u64 = 1 << 24; }
pub mod flags { pub const ONLY_TRUSTED: u64 = 1 << 1; pub const SIMULATE: u64 = 1 << 2; }
pub mod info { pub const INSTALLED: u32 = 1; pub const AVAILABLE: u32 = 2; pub const LOW: u32 = 3; pub const ENHANCEMENT: u32 = 4;
    pub const NORMAL: u32 = 5; pub const BUGFIX: u32 = 6; pub const IMPORTANT: u32 = 7; pub const SECURITY: u32 = 8; pub const BLOCKED: u32 = 9;
    pub const DOWNLOADING: u32 = 10; pub const UPDATING: u32 = 11; pub const INSTALLING: u32 = 12; pub const REMOVING: u32 = 13; }
pub mod status { pub const REMOVE: u32 = 6; pub const DOWNLOAD: u32 = 8; pub const INSTALL: u32 = 9; pub const UPDATE: u32 = 10;
    pub const CLEANUP: u32 = 11; pub const COMMIT: u32 = 16; pub const FINISHED: u32 = 18; pub const WAITING_FOR_LOCK: u32 = 30;
    pub const WAITING_FOR_AUTH: u32 = 31; }               // 20–25 = indirme alt durumları
pub mod role { pub const REFRESH_CACHE: u32 = 13; }
pub mod restart { pub const SYSTEM: u32 = 4; pub const SECURITY_SYSTEM: u32 = 6; }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum AppsFilter { Pk, Dep11 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Origin { PkData, AptPolicy }
pub const APPS_FILTER: AppsFilter = /* G1 sonucu */;  pub const ORIGIN: Origin = /* G1 sonucu */;
pub fn apps_search_filter() -> u64;          // Pk → APPLICATION|NEWEST|ARCH ; Dep11 → NEWEST|ARCH
pub fn all_search_filter() -> u64;           // NEWEST|ARCH
/// §3.4 phase of a Status value: "downloading" (8, 20–25), "installing" (9), "removing" (6), "updating" (10),
/// "finishing" (11, 16), "authorizing" (31); 30 → None (message only); others None.
pub fn phase_of_status(status: u32) -> Option<&'static str>;
```
Sayısal değerler `pk-enum.h` (PackageKit 1.2.8) sırasıdır; ajan `strings /usr/lib/x86_64-linux-gnu/libpackagekit-glib2.so.18` içindeki `pk_filter_enum`/`pk_info_enum`/`pk_status_enum`/`pk_role_enum`/`pk_restart_enum` dize tablolarının sırasıyla doğrular (R§10.1'de bayraklar böyle bulundu); uyuşmazsa sabit düzeltilir (§4.1 "1 başarısız" satırı).

- [ ] **Step 1: Sondayı yaz** (Interfaces).
- [ ] **Step 2: Sözdizimi** — Run: `python3 -I -m py_compile tools/proto/pk-probe.py && echo ok` → `ok`; `grep -c 'RefreshCache\|InstallPackages\|RemovePackages\|UpdatePackages' tools/proto/pk-probe.py` → 0.
- [ ] **Step 3: Ölç (ajan; kullanıcı ekrana bakar)** — Run: `tools/proto/pk-probe.py snapshot $XDG_RUNTIME_DIR/ubk-g1-before.json && tools/proto/pk-probe.py g1 > $XDG_RUNTIME_DIR/ubk-g1.json && tools/proto/pk-probe.py snapshot $XDG_RUNTIME_DIR/ubk-g1-after.json && tools/proto/pk-probe.py compare $XDG_RUNTIME_DIR/ubk-g1-before.json $XDG_RUNTIME_DIR/ubk-g1-after.json; echo $?`
  Expected: rapor §4.1 ölçütleri 1–4'ün her birini içerir (`SearchNames(installed, ["bash"])` yalnız info 1; `~installed` yalnız 2; `newest|arch` ad başına tek satır; `Filters` bit alanında `application` ve `gui` var mı; `gimp`/`inkscape`/`vlc` için süzgeçli/süzgeçsiz sayılar ve `lib*`/`*-dev`/`*-common`/`*-data` sayısı; kurulu ve kurulu olmayan paket kimliklerinin `data` biçimi; `GetTimeSinceAction(13)` değeri); `compare` çıkışı `0`. Kullanıcı polkit penceresi görmedi (ölçüt 5).
- [ ] **Step 4: Sonucu seç** — §4.1 sonuç tablosu: ölçüt 2 geçtiyse `APPS_FILTER = Pk`, değilse `Dep11`; ölçüt 3'te köken `data`'da (`o=`/`a=` çıkarmaya yetiyor) ise `ORIGIN = PkData`, değilse `AptPolicy`; ölçüt 1 başarısızsa sabitler gerçek değerlere düzeltilir.
- [ ] **Step 5: `pk.rs` testleri ve uygulaması** — `filter_and_info_values_match_pk_enum` (yukarıdaki değerler birebir), `g1_selected_paths` (`APPS_FILTER`/`ORIGIN` Step 4 sonucu; `apps_search_filter()` buna göre), `status_phases` (8 → downloading, 22 → downloading, 9 → installing, 6 → removing, 10 → updating, 16 → finishing, 31 → authorizing, 30 → None). Run: G-check(ubikit-core) → PASS.
- [ ] **Step 6: Kaydet ve commit** — spec §4.1 sonuna ve §27'ye: `G1 sonucu: başarılı|başarısız — kanıt: <ölçüt 1–5 tek satır özet>; APPS_FILTER = …, ORIGIN = …`.
```bash
git add tools/proto/pk-probe.py crates/ubikit-core/src/packages/{pk,mod}.rs docs/superpowers/specs/2026-11-28-ubikit-asama8-uygulama-yonetimi.md
git commit -m "chore(proto): run the G1 PackageKit read-only probe and pin its constants"
```

### Task 19: G2 prototip kapısı — PackageKit `SIMULATE` yetkisiz mi?

Dalga 8.3, G1'den hemen sonra. §4.2; D12, D45, D50, D52. Ajan çalıştırır; tek "yazma" yöntemleri `SIMULATE` +
`interactive=false` ile; değişmezlik kanıtı zorunlu; kullanıcı ekrana bakar (göz).

**Files:**
- Modify: `tools/proto/pk-probe.py` (`g2` alt komutu), `crates/ubikit-core/src/packages/pk.rs` (`Preview`, `PREVIEW`)
- Modify (Step 5): spec §4.2 sonu ve §27 G2 satırı

**Interfaces:**
- `pk-probe.py g2 <kurulu-olmayan> <kurulu-uç> [<güncelleme-kimliği>]`: üç yazma yöntemi **yalnız** `simulate_call(method, flags, …)` üzerinden; işlev `flags & SIMULATE == SIMULATE` ve ipuçlarında `interactive=false` olduğunu `assert` eder, aksi hiçbir çağrı yapılmadan çıkar. Ek ölçüm (D52): `RemovePackages(ONLY_TRUSTED|SIMULATE, [uç], allow_deps=true, autoremove=true)` ile `autoremove=false` sonuçlarının farkı ve `apt-get -s autoremove` adayları raporlanır.
- Paket seçimi (ajan, salt okunur): kurulu olmayan küçük paket `hello` (`Resolve(installed, ["hello"])` boşsa); kurulu uç paket: `apt-cache rdepends --installed <p>` boş, `Essential`/`Priority required|important` değil, `apps::protect` reddetmiyor; güncelleme varsa `GetUpdates`'in ilki.
- `pk.rs`: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Preview { PkSimulate, AptGetSimulate }` `pub const PREVIEW: Preview = /* G2 sonucu */;`

- [ ] **Step 1: `g2`'yi yaz; Step 2: sözdizimi** — Run: `python3 -I -m py_compile tools/proto/pk-probe.py && echo ok`.
- [ ] **Step 3: Ölç (ajan; kullanıcı ekrana bakar)** — `snapshot` → `g2 hello <uç> [<güncelleme>]` → `snapshot` → `compare`.
  Expected (geçme): her çağrı `Package` sinyalleri (info `installing`/`removing`/`updating`) + `Finished(success)`; `ErrorCode(not-authorized)` yok; `compare` 0 (`/var/cache/apt/archives` dahil); kullanıcı pencere görmedi.
- [ ] **Step 4: Sonuç ve sabit** — geçti → `PREVIEW = PkSimulate`; `not-authorized` ya da desteklenmiyor → `AptGetSimulate`. Test `g2_selected_path` sabitler. Run: G-check(ubikit-core).
- [ ] **Step 5: Kaydet ve commit** — `G2 sonucu: … — kanıt: …; PREVIEW = …; D52 farkı: <autoremove'lu − autoremove'suz paket sayısı>`; `chore(proto): run the G2 PackageKit simulate probe and pin the preview path`.

### Task 20: apt metin ayrıştırıcıları ve paket modeli

Dalga 8.3. §5.3 `packages/{apt_text,model,dep11}.rs`, §9.2 kurallar, §10.2–10.3, §13.7, §21.1 `packages`; D32, D35, D50.
**D50:** yalnız seçilen yol: `APPS_FILTER = Dep11` değilse `dep11.rs` yazılmaz; `ORIGIN = AptPolicy` değilse
`policy_origins` yazılmaz; `PREVIEW = PkSimulate` ise `simulate_lines` yalnız `autoremove` için (D35) kullanılır ama yine yazılır.

**Files:**
- Create: `crates/ubikit-core/src/packages/apt_text.rs`, `packages/model.rs`, [koşullu] `packages/dep11.rs`; Modify: `packages/mod.rs`

**Interfaces:**
```rust
// apt_text.rs — hepsi LC_ALL=C metni
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum SimOp { Inst, Remv, Conf }
#[derive(Clone, Debug, PartialEq, Eq)] pub struct SimLine { pub op: SimOp, pub name: String, pub version: Option<String> }
pub fn simulate_lines(text: &str) -> Vec<SimLine>;   // "Inst hello (2.10-3 Ubuntu:24.04/noble [amd64])", "Remv foo [1.0]", "Conf hello (2.10-3 …)"
#[derive(Clone, Debug, Default, PartialEq, Eq)] pub struct Release { pub o: String, pub a: String, pub n: String, pub l: String, pub c: String }
pub fn policy_origins(text: &str) -> BTreeMap<String, Vec<Release>>;   // [koşullu ORIGIN = AptPolicy] aday sürümün "release o=…" satırları
pub fn origin_from_data(data: &str) -> Option<Release>;                 // [koşullu ORIGIN = PkData] G1'in kaydettiği `data` biçiminden
#[derive(Clone, Debug, Default, PartialEq, Eq)] pub struct AptConfig { pub unattended: Option<String>, pub allowed_origins: Vec<String>,
    pub origins_pattern: Vec<String>, pub blacklist: Vec<String> }
pub fn config_dump(text: &str) -> AptConfig;
pub fn auto_installed_set(extended_states: &str) -> BTreeSet<String>;
/// "pkg[:arch][, pkg2…]: /path" lines; "diversion by …" lines are skipped; the path starts at the first ": /".
pub fn dpkg_owners(text: &str) -> BTreeMap<PathBuf, String>;
#[derive(Clone, Debug, Default, PartialEq, Eq)] pub struct PkgFields { pub essential: bool, pub priority: String, pub section: String }
pub fn dpkg_fields(text: &str) -> BTreeMap<String, PkgFields>;        // "${Package}\t${Essential}\t${Priority}\t${Section}"
pub fn rc_count(text: &str) -> u32;
pub fn journal_usage(text: &str) -> Option<u64>;                      // "… take up 471.0M in the file system." → bayt
// model.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)] #[serde(rename_all = "lowercase")] pub enum Backend { Apt, Snap, Flatpak }
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)] pub enum Ref { Apt(String), Snap(String), Flatpak { installation: String, id: String } }
impl Ref { pub fn parse(s: &str) -> Option<Ref>; pub fn backend(&self) -> Backend; pub fn rule_id(&self) -> String /* "snap:x", "flatpak:id" */ }
impl std::fmt::Display for Ref   // "apt:<ad>", "snap:<ad>", "flatpak:<kurulum>:<kimlik>"
pub fn valid_apt_name(s: &str) -> bool; pub fn valid_snap_name(s: &str) -> bool; pub fn valid_flatpak_id(s: &str) -> bool;
#[derive(Clone, Debug, PartialEq, Eq)] pub struct PkgId { pub name: String, pub version: String, pub arch: String, pub data: String }
impl PkgId { pub fn parse(id: &str) -> Option<PkgId> }  // "name;version;arch;data"
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)] #[serde(rename_all = "lowercase")] pub enum PkgKind { App, Runtime, Package, Base }
#[derive(Clone, Debug, PartialEq, Serialize)] pub struct Pkg { #[serde(rename = "ref")] pub r: String, pub name: String, pub summary: String,
    pub version: String, pub installed: bool, pub backend: Backend, pub kind: PkgKind }
pub const RULES_MAX: usize = 256;
#[derive(Clone, Debug, Default, PartialEq)] pub struct Rules { /* skipped: id → sürümler; ignored */ }
impl Rules {
    pub fn read(skipped: &[String], ignored: &[String]) -> Rules;      // biçim dışı/yinelenen/apt kimliği atılır, ilk 256
    pub fn hides(&self, id: &str, version: &str) -> bool;
    pub fn with_skip(&self, id: &str, version: &str) -> Vec<String>; pub fn with_ignore(&self, id: &str) -> Vec<String>;
    pub fn without_ignore(&self, id: &str) -> Vec<String>; pub fn without_skip(&self, id: &str, version: &str) -> Vec<String>;
}
/// Search ranking (§10.3): exact name, name prefix, others; then backend apt, snap, flatpak; stable.
pub fn rank(rows: &mut Vec<Pkg>, query: &str);
// dep11.rs [koşullu]
pub fn desktop_app_packages(yaml: &str) -> BTreeSet<String>;   // "---" belgeleri; "Type: desktop-application" ∧ "Package: <ad>"
```

- [ ] **Step 1: Testleri yaz** (metin fikstürleri test içinde): `simulate_parses_inst_remv_conf`; `config_dump_ubuntu_defaults` (R§10.1 makinesindeki `APT::Periodic::Unattended-Upgrade "1";`, `Unattended-Upgrade::Allowed-Origins:: "${distro_id}:${distro_codename}";` ve `-security`, ESM kökenleri); `extended_states_auto_set`; `dpkg_owners_skip_diversions_and_keep_colons` (Review Focus 4: `diversion by dash from: /bin/sh` atlanır; `libfoo:amd64, libfoo:i386: /usr/lib/x: y.so` → yol `/usr/lib/x: y.so`, paket `libfoo`); `dpkg_fields_tabs`; `rc_count`; `journal_usage_units` (`471.0M`, `1.2G`, `512.0K`); `refs_round_trip_and_validate` (`apt:-x` geçersiz, `snap:Firefox` geçersiz, `flatpak:user:org.gimp.GIMP` geçerli); `pkg_id_parse`; `rules_read_drops_bad_items_and_caps` (`snap:x=1.0`, `apt:x=1` atılır, yinelenen atılır, 300 öğe → 256); `rank_exact_prefix_backend`; [koşullu] `policy_candidate_release_lines` ya da `origin_from_data_recorded_format` (G1 kaydındaki örnek), `dep11_desktop_apps`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-core packages::` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikit-core). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(core): parse apt tool output and model package refs and rules`

### Task 21: PackageKit istemcisinin genişlemesi; alt süreç ve sistem dosyası portları

Dalga 8.3. §3.1 yetki haritası, §6.1, §5.4 alt süreç kuralları, §20 PackageKit satırları, §21.2 `packagekit.rs`; D11, D42, D50.

**Files:**
- Modify: `crates/ubikitd/src/desktop/packagekit.rs` (genel koşucu, `impl Apt for PkClient`, `error_name` ekleri, ipuçları)
- Create: `crates/ubikitd/src/desktop/tools.rs` (`SubprocessTools`), `desktop/sysfiles.rs` (`RootSysFiles`); Modify: `desktop/mod.rs` (gerçek `apt`, `tools`, `sysfiles`; `used by Task 21` satırları; D50'ye göre seçilmeyen `Tool` varyantları silinir: `ORIGIN = PkData` → `AptCachePolicy`; `PREVIEW = PkSimulate` → `SimAction::{Install, Remove, RemoveAutoremove, Upgrade}`)
- Modify: `crates/ubikitd/src/features/package_installer.rs` (yalnız koşucuya geçişin gerektirdiği çağrı değişikliği; Aşama 5 davranışı ve testleri aynı)

**Interfaces:**
- `packagekit.rs`: `pub fn locale_hint(language: &str, lang_env: Option<&str>) -> String` (`"tr"` → `tr_TR.UTF-8`, `"en"` → `en_US.UTF-8`, `"system"` → `lang_env` ya da `C`); `pub fn hints(interactive: bool, locale: &str) -> Vec<String>`; `async fn transaction(&self, call: TxCall, hints: &[String], events: &dyn Fn(PkEvent)) -> Result<(), PkFailure>` (abonelik çağrıdan önce; `PropertiesChanged` `Percentage`/`Status`, `Package`, `Details`, `RequireRestart`, `ErrorCode`, `Finished`; `Finished`'ten önce bağlantı koparsa `PkFailure {code: "disconnected", …}`); `error_name` ekleri: 2 `no-network`, 3 `not-supported`, 7 `package-not-installed`, 8 `package-not-found`, 10 `package-download-failed`, 13 `dep-resolution-failed`, 16 `transaction-error`, 20 `cannot-remove-system-package`, 25 `cannot-cancel`, 46 `no-space-on-device`, 65 `cancelled-priority` (mevcutlar korunur); `Apt::available` = sistem veri yolunda `org.freedesktop.PackageKit` sahibi var ya da `ListActivatableNames` içinde.
- `tools.rs`: `pub fn argv(tool: &Tool) -> Vec<OsString>` — `apt-get -s -q -o Debug::NoLocking=1 install|remove --autoremove|remove|install --only-upgrade|autoremove <paketler>`, `apt-cache policy <paketler>`, `apt-config dump`, `dpkg-query -S -- <yollar>`, `dpkg-query -W -f=${Package}\t${Essential}\t${Priority}\t${Section}\n -- <adlar>`, `dpkg-query -W -f=${db:Status-Abbrev}\n`, `journalctl --disk-usage`; paket adı `valid_apt_name` değilse çalıştırmadan `Err`; `pub async fn run_argv(argv: &[OsString], timeout: Duration, cap: usize) -> Result<String, String>` (`gio::Subprocess`, ortam `LC_ALL=C`, `LANGUAGE=`; zaman aşımında `force_exit`; çıkış 0 dışı → `Err`, `dpkg-query -S/-W` için 1 de kabul).
- `sysfiles.rs`: `RootSysFiles::new(root: impl Into<PathBuf>)` (gerçek `/`); `glob_size` üst düzey düzenli dosyaların `st_blocks × 512` toplamı; `watch_timezone` `/etc` dizinine `gio::FileMonitor`, yalnız `localtime` adlı olaylar.

- [ ] **Step 1: Testleri yaz** — `packagekit.rs` (mevcut özel veri yolu sahte sunucusu genişler): `reads_use_interactive_false`, `search_names_streams_packages_in_order`, `simulate_sets_only_trusted_and_simulate` (bayrak 6, `interactive=false`), `remove_passes_allow_deps_and_autoremove`, `refresh_cache_is_not_interactive`, `require_restart_event`, `error_names_new_codes`, `disconnect_before_finished_fails`, `locale_hint_follows_language`; mevcut Aşama 5 testleri değişmeden geçer. `tools.rs`: `argv_for_each_tool` (tam diziler, `--` dahil), `invalid_names_never_spawn`, `run_argv_times_out` (`sleep 5`, 100 ms), `run_argv_caps_stdout`, `run_argv_uses_c_locale` (`env` çıktısında `LC_ALL=C` ve boş `LANGUAGE`). `sysfiles.rs` (geçici kök): `reads_and_globs`, `timezone_watch_fires_for_localtime_only`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd packagekit tools sysfiles` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikitd). Expected: PASS (Aşama 5 `package_installer` testleri dahil).
- [ ] **Step 5: Commit** — `feat(desktop): extend the PackageKit client and add tool and system file ports`

### Task 22: G3 prototip kapısı — snapd etkileşimli yetkisi

Dalga 8.3 snap şeridinin ilk görevi. §4.3; D12, D50. **Ajan** yalnız Step 1 (başlıksız istek, istem açılamaz) ve Step 4'ü
(salt okunur) yapar. **Step 2 ve 3 polkit penceresi açar ve kullanıcının kendi terminalinde çalıştırdığı adımlardır
(elle);** ajan bunları çalıştırmaz. Kullanıcı o an yoksa iş durmaz: `SNAP_WRITES = AppCenter` seçilir; kullanıcı sonra
dener ve `interactive` çıkarsa koordinatör küçük bir izleyen görev açar (D50).

**Files:**
- Create: `tools/proto/snapd-auth.py` (`#!/usr/bin/python3 -I`, `chmod +x`)
- Modify: `crates/ubikit-core/src/packages/snapd.rs` (`SNAP_WRITES`)
- Modify (Step 5): spec §4.3 sonu ve §27 G3 satırı

**Interfaces:**
- `snapd-auth.py`: `snapshot <dosya>` (yalnız `GET /v2/snaps?select=all` sha256 + `GET /v2/changes?select=all` sayısı), `step1` (önce `GET /v2/snaps/ubikit-nonexistent-probe` 404 olmalı, değilse 2 ile çıkar; sonra `POST /v2/snaps/ubikit-nonexistent-probe {"action":"remove"}` **başlıksız**; durum ve `result.kind` yazılır), `step2` ve `step3` (aynı istek `X-Allow-Interaction: true` ile; yalnız `--i-am-the-user` bayrağıyla çalışır, ajan talimatı bunu yasaklar), `read` (devre dışı revizyonların `status`, `revision`, `installed-size`; `GET /v2/find?select=refresh` biçimi; adlar yerine sayılar ve alan adları). Ad sabittir; başka ad kabul etmez.

- [ ] **Step 1: Sondayı yaz; sözdizimi** — Run: `python3 -I -m py_compile tools/proto/snapd-auth.py && echo ok`.
- [ ] **Step 2: Ajan ölçümü** — `snapshot before` → `step1` → `read` → `snapshot after` → karşılaştırma. Expected: step1 401/403, `kind` kayıtlı, istem yok; snapshot'lar aynı.
- [ ] **Step 3: Kullanıcı adımı (elle; koordinatör kullanıcıya iletir)** — kullanıcı kendi terminalinde `tools/proto/snapd-auth.py step2 --i-am-the-user`: polkit penceresi görünür (göz) → **İptal** → 401/403, `kind` (`auth-cancelled` beklenir). İsteğe bağlı `step3 --i-am-the-user`: kimlik doğrulanır → 404 `snap-not-found`; ardından ajan `snapshot` alır, öncekiyle aynı. Kullanıcı yoksa bu adım atlanır.
- [ ] **Step 4: Sonuç ve sabit** — step2 geçtiyse `SNAP_WRITES = Interactive`; geçmediyse ya da yapılamadıysa `AppCenter` (kayıtta "elle adım yapılmadı" notu). Test `g3_selected_path`. Run: G-check(ubikit-core).
- [ ] **Step 5: Kaydet ve commit** — `G3 sonucu: … — kanıt: step1 <durum/kind>, step2 <durum/kind | yapılmadı>, snapshot aynı; SNAP_WRITES = …`; `chore(proto): run the G3 snapd authorization probe and pin snap writes`.

### Task 23: snapd istemcisi

Dalga 8.3. §6.2, §20 snapd satırları, §21.2 `snapd.rs`; D50. **D50:** `SNAP_WRITES = AppCenter` ise yazma yolu yazılmaz:
`post` `Err(SnapError {status: 0, kind: Some("not-supported"), message})` döner; yalnız bunun testi yazılır.

**Files:**
- Create: `crates/ubikitd/src/desktop/snapd.rs` (`SnapdClient`); Modify: `desktop/mod.rs` (gerçek `Desktop.snaps`)
- Modify: `crates/ubikit-core/src/packages/snapd.rs` (yanıt türleri + metinler)

**Interfaces:**
```rust
// desktop/snapd.rs
pub struct SnapdClient { socket: PathBuf }                      // gerçek "/run/snapd.socket"
impl SnapdClient { pub fn new(socket: impl Into<PathBuf>) -> Self }
pub const BODY_MAX: usize = 16 << 20; pub const READ_TIMEOUT: Duration = Duration::from_secs(10); pub const STORE_TIMEOUT: Duration = Duration::from_secs(8);
/// Status line + headers; body by Content-Length or chunked; > BODY_MAX → Err.
pub(crate) fn parse_response(bytes: &[u8]) -> Result<(u16, Value), String>;
// ubikit_core::packages::snapd
#[derive(Clone, Debug, Deserialize, PartialEq)] pub struct Snap { pub name: String, pub version: String, pub revision: String,
    #[serde(rename = "type")] pub kind: String, pub status: String, #[serde(default)] pub apps: Vec<SnapApp>,
    #[serde(rename = "installed-size", default)] pub installed_size: u64, #[serde(rename = "tracking-channel", default)] pub tracking: String,
    #[serde(default)] pub hold: Option<String>, #[serde(default)] pub publisher: Option<Publisher> }
pub struct SnapApp { #[serde(rename = "desktop-file", default)] pub desktop_file: Option<String> }
pub struct Publisher { #[serde(rename = "display-name")] pub name: String, #[serde(default)] pub validation: String }
pub struct FindResult { pub name, pub summary, pub version, pub confinement, pub publisher: Option<Publisher>, #[serde(rename = "download-size", default)] pub download_size: u64 }
pub struct Change { pub id: String, pub status: String, pub tasks: Vec<Task> }   // Task { summary, status, progress: {done, total} }
pub fn change_percent(c: &Change) -> Option<u32>;
pub fn disabled_revisions(all: &[Snap]) -> Vec<&Snap>;           // status != "active"
pub fn is_base_kind(kind: &str) -> bool;                         // base, core, snapd, os, kernel, gadget
/// §6.2 kind → user text (gettext'li metinler ubikitd'de; burada anahtar): "conflict" | "needs_classic" | "auth" | "busy" | "network" | "other".
pub fn kind_class(kind: Option<&str>) -> &'static str;
```
- İstek: `gio::SocketClient` + `gio::UnixSocketAddress`, istek başına bağlantı, `Host: localhost`, `Connection: close`; `post` (Interactive) `X-Allow-Interaction: true` ve `Content-Type: application/json`; `get` asla bu başlığı göndermez.

- [ ] **Step 1: Testleri yaz** (geçici dizinde `std::os::unix::net::UnixListener` sahte sunucusu, ayrı iş parçacığında; istekleri kaydeder): `get_with_content_length`, `get_chunked`, `body_over_16_mib_fails`, `read_timeout_fails` (sunucu yanıt vermez; testte `READ_TIMEOUT` yerine kurucu ile kısa süre — `SnapdClient::with_timeouts`), `no_interaction_header_on_reads`, `missing_socket_is_unavailable` (`ENOENT`/`ECONNREFUSED` → `available() == false`); Interactive ise ayrıca `post_sends_interaction_header_and_returns_change`, `change_doing_then_done`; AppCenter ise `post_is_not_supported`. Çekirdek: `snap_json_types` (R§10.1 biçimlerinden kısaltılmış fikstür), `change_percent_sums_tasks`, `disabled_revisions_only`, `kind_classes`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd snapd; cargo test -p ubikit-core packages::snapd` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikit-core, ubikitd). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(desktop): talk to snapd over its Unix socket`

### Task 24: Flatpak CLI sarmalayıcısı ve sahte CLI

Dalga 8.3. §6.3, §21.2 `flatpak.rs`; D4, D19.

**Files:**
- Create: `crates/ubikitd/src/desktop/flatpak.rs` (`CliFlatpaks`); Modify: `desktop/mod.rs` (gerçek `Desktop.flatpaks`; `fake.rs`'in `Debug` argv'si `argv`'ye geçer)
- Create: `crates/ubikit-core/src/packages/flatpak.rs`; Modify: `packages/mod.rs`
- Create: `tests/fakes/flatpak` (POSIX sh, `chmod +x`)

**Interfaces:**
```rust
// ubikit_core::packages::flatpak
pub fn argv(cmd: &FlatpakCmd) -> Vec<String>;      // FlatpakCmd Görev 9'da bu modülde tanımlı
// ListApps → ["list", "--app", "--columns=application,name,version,branch,origin,installation,size"]
// ListRuntimes → ["list", "--runtime", "--columns=application,name,version,branch,origin,installation,size"]
// RemoteLsUpdates{inst} → ["remote-ls", "--updates", "--app", "--<inst>", "--columns=application,version,branch,origin"]
// Search(q) → ["search", "--columns=application,name,description,version,remotes", q]
// RemoteInfo{remote,id} → ["remote-info", remote, id]; InfoLocation(id) → ["info", "--show-location", id]
// Install{inst,remote,id} → ["install", "--noninteractive", "--<inst>", remote, id]; Uninstall → ["uninstall", "--noninteractive", "--<inst>", id]
// Update{inst,ids} → ["update", "--noninteractive", "--<inst>", ids…]
#[derive(Clone, Debug, PartialEq, Eq)] pub struct FlatpakApp { pub id: String, pub name: String, pub version: String, pub branch: String,
    pub origin: String, pub installation: String, pub size: String }
pub fn parse_list(text: &str) -> Vec<FlatpakApp>;        // sekme ayrımlı
pub fn parse_updates(text: &str, installation: &str) -> Vec<(String /*id*/, String /*version*/)>;
pub fn parse_search(text: &str) -> Vec<(String, String, String, String, Vec<String>)>;
pub fn progress_percent(line: &str) -> Option<u32>;      // satırdaki son "NN%" deseni
// desktop/flatpak.rs
pub struct CliFlatpaks { program: RefCell<Option<PathBuf>>, child: RefCell<Option<gio::Subprocess>> }
impl CliFlatpaks { pub fn discover() -> Self /* find_program_in_path("flatpak") */; #[cfg(test)] pub fn with_program(p: PathBuf) -> Self }
```
- Okumalar `run_argv`'nin kurallarıyla (30 s, 16 MiB, C yereli); `install`/`update`'te zaman aşımı yok, satırlar `lines` geri çağrısına; `cancel` çalışan çocuğa SIGTERM (`send_signal(15)`).
- Sahte CLI: `$UBIKIT_FAKE_FLATPAK_DIR/<alt komut>.out` dosyasını basar (yoksa boş), `$UBIKIT_FAKE_FLATPAK_DIR/<alt komut>.fail` varsa içeriğini stderr'e yazıp 1 ile çıkar; her çağrının argv'si `$UBIKIT_FAKE_FLATPAK_LOG`'a satır olarak eklenir; hiçbir şey kurmaz (plan kararı: spec'teki JSON fikstür yerine dizin, sh'ta JSON ayrıştırma yok).

- [ ] **Step 1: Testleri yaz** — çekirdek: `argv_shapes` (dokuz komut), `parse_list_tabs`, `parse_updates_per_installation`, `progress_percent_last_match`; `flatpak.rs` (sahte CLI ile): `discovers_and_lists`, `write_commands_are_logged_not_run`, `failure_text_comes_from_stderr`, `missing_binary_hides_flatpak` (`available() == false`), `cancel_terminates_child`.
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd flatpak; cargo test -p ubikit-core packages::flatpak` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — `sh -n tests/fakes/flatpak` + G-check(ubikit-core, ubikitd). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(desktop): wrap the Flatpak CLI behind a port with a fake CLI`

### Task 25: Ortak paket işi (`pkg_job`) ve apt önizlemesi

Dalga 8.3. §3.4, §10.4/1, §20 iş satırları, §21.2 (iş evreleri, 8/6/20 s, iptal); D18, D40, D45, D52; Review Focus 3.

**Files:**
- Create: `crates/ubikitd/src/features/pkg_job.rs`; Modify: `features/mod.rs` (`pub mod pkg_job;`)

**Interfaces:**
```rust
pub const DONE_LINGER_MS: u64 = 8000; pub const CANCEL_LINGER_MS: u64 = 6000; pub const FAIL_LINGER_MS: u64 = 20_000;
pub const LOG_LINES: usize = 200; pub const SNAP_POLL_MS: u64 = 1000; pub const PREVIEW_TTL_S: f64 = 600.0;
#[derive(Clone, Debug, PartialEq)] pub enum JobSpec {
    Apt { write: PkWrite, names: Vec<String> },
    Snap { action: &'static str, names: Vec<String>, path: String, body: Value },        // yalnız SNAP_WRITES = Interactive
    SnapRemoveRevisions(Vec<(String, String)>),                                         // aynı koşul; her biri önce GET /v2/snaps/<ad>, etkinse atlanır
    Flatpak { cmd: FlatpakCmd, names: Vec<String> } }
pub struct PkgJob { /* desktop, post, timers, durum, günlük */ }
impl PkgJob {
    pub fn new(desktop: Rc<Desktop>, post: Rc<dyn Post>) -> Rc<PkgJob>;
    pub fn busy(&self) -> bool;
    /// Err(Failed("Another package operation is running.")) when busy; else the new job id.
    pub fn start(&self, gen: u64, spec: JobSpec) -> Result<u64, InvokeError>;
    pub fn state_json(&self) -> Value;                    // null | {id, backend, action, names (≤3), count, phase, percent, message, cancellable, log_lines}
    pub fn log(&self, id: u64) -> Result<Vec<String>, InvokeError>;
    pub fn cancel(&self, id: u64) -> Result<(), InvokeError>;   // aşama dışı → Failed("This can't be cancelled at this stage.")
    pub fn stop(&self);                                          // apt.cancel / flatpaks.cancel; durum ve zamanlayıcılar bırakılır
}
// Owning feature gets `_job {gen, id}` on every change and `_job_done {gen, id, outcome: "done"|"failed"|"cancelled", message, restart: bool}` once.
pub fn pk_failure_text(f: &PkFailure) -> String;        // §20: not-authorized → "Authorization was not given; nothing changed.", cannot-get-lock, dep-resolution-failed "{details}", no-network, no-space-on-device, not-available/disconnected → "PackageKit is not responding: {}", diğer "Could not complete: {}"
pub fn snap_failure_text(e: &SnapError) -> String;      // kind_class'a göre §6.2 metinleri
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum AptPreviewAction { Install, Remove, Upgrade, Autoremove }
#[derive(Clone, Debug, Default, PartialEq, Serialize)] pub struct AptPreview { pub extra_install: Vec<String>, pub extra_remove: Vec<String>,
    pub remove_ids: Vec<String> /* D52: hedef + yeni sahipsiz kalanlar */, pub download_bytes: u64, pub install_bytes: u64, pub warning: Option<&'static str> }
/// PREVIEW path (PkSimulate: SIMULATE writes; AptGetSimulate: Tools::AptGetSimulate). Remove (D52): newly orphaned =
/// sim(autoremove=true) − sim(autoremove=false) − `orphaned_before`; warnings "essential" (refused), "meta", "many" (> 10 extra).
pub async fn preview_apt(desktop: &Desktop, action: AptPreviewAction, names: &[String], orphaned_before: &BTreeSet<String>) -> Result<AptPreview, String>;
```
- Aşamalar `PkEvent`'ten (`Authorizing` → `authorizing`, `Status` → `pk::phase_of_status`, `Status(30)` → ileti "Waiting for another package operation to finish…", `Percentage` → `percent` ve `downloading`'de `fill("Downloading… {}%", p)`); `Package` olayları ve snapd görev özetleri ve Flatpak satırları günlüğe (≤ 200, en eskiler düşer); `RequireRestart(SYSTEM|SECURITY_SYSTEM)` → `_job_done.restart = true`. Bitince durum `DONE_LINGER_MS`/`CANCEL_LINGER_MS`/`FAIL_LINGER_MS` kalır, sonra `null` (tek atımlık `Ticker::once`). `cancellable`: apt `preparing|authorizing|downloading`, snap `Do|Doing`, Flatpak yalnız `downloading`.

- [ ] **Step 1: Testleri yaz** (`MgmtHarness`): `apt_job_phases_and_linger` (`desk_apt.script` → `authorizing` → `downloading` 40 → `installing` → `done`; `advance(7999)` durum var, `advance(1)` `null`); `failed_job_lingers_20_s_with_text` (`not-authorized` → "Authorization was not given; nothing changed."); `second_job_is_refused`; `log_keeps_last_200`; `cancel_only_while_cancellable`; `flatpak_progress_from_lines`; `late_events_of_a_stopped_job_are_dropped` (Review Focus 3: `stop` sonra sahte olaylar → `_job` gönderilmez, durum `null`); `preview_remove_lists_only_new_orphans` (D52: `orphaned_before` dışarıda kalır; `remove_ids` = hedef + yeni sahipsizler); `preview_warnings` (`ubuntu-desktop-minimal` → `meta`; 11 ek → `many`; `Essential: yes` → `essential`); Interactive ise `snap_change_polled_to_done`, `active_revision_is_never_removed` (`GET /v2/snaps/<ad>` etkin revizyonu döndürürse `post` çağrısı yok).
- [ ] **Step 2: Başarısız olduğunu gör** — Run: `cargo test -p ubikitd pkg_job` → FAIL.
- [ ] **Step 3: Uygula.**
- [ ] **Step 4: Doğrula** — G-check(ubikitd). Expected: PASS.
- [ ] **Step 5: Commit** — `feat(features): add the shared package job and apt preview`

### Task 26: `app_updates` özelliği

Dalga 8.4. §3.6, §5.2 güncelleme akışı, §9, §13.3, §14, §15.4, §20, §21.1 `unattended`, §21.2 `app_updates`, §21.3/7;
D9, D32–D34, D47, D51; Review Focus 5.

**Files:**
- Create: `crates/ubikit-core/src/packages/unattended.rs`; Modify: `packages/mod.rs`; Create: `tests/vectors/unattended.json`
- Create: `crates/ubikitd/src/features/app_updates.rs`; Modify: `features/mod.rs`
- Modify: `crates/ubikitd/tests/dbus_appmgmt.rs`

**Interfaces:**
```rust
// unattended.rs
#[derive(Clone, Debug, Default, PartialEq, Eq)] pub struct OsRelease { pub id: String /* "Ubuntu" büyük harfli */, pub codename: String }
pub fn os_release(text: &str) -> OsRelease;
/// D34: u-u enabled (Periodic ≠ "0") ∧ origin matches Allowed-Origins ("${distro_id}:${distro_codename}[-security]" expanded)
/// or an Origins-Pattern (o=,a=,n=,l=,c= subset) ∧ name not in Package-Blacklist. Unknown origin → only kind security counts.
pub fn auto_installed(name: &str, kind: &str, origin: Option<&Release>, config: &AptConfig, os: &OsRelease) -> bool;
// features/app_updates.rs
pub const ID: &str = "app_updates"; pub const NOTIFIED_MAX: usize = 512;
pub struct AppUpdates; impl AppUpdates { pub fn new(deps: &MgmtDeps, post: Rc<dyn Post>) -> Self }
```
- Durum §15.4 birebir (`flatpak: null` Flatpak yokken; `total` = apt grubu 1 + snap + Flatpak satırları, kurallarla gizlenenler düşülmüş; `next_check` arka plan açıkken).
- `check {refresh?}`: `checking` true; `refresh: true` ise önce `apt.write(RefreshCache, false, …)`; sonra üç kaynak paralel (`futures::join!`), her biri kendi `error`'uyla: apt `query(Updates(filter::NONE))` + kurulu sürümler `Resolve(INSTALLED, adlar)` + köken (`ORIGIN = PkData` → `PkgId.data`; `AptPolicy` → tek `Tools::AptCachePolicy`) + `Tools::AptConfigDump` + `SysFile::OsRelease` → satır `{name, from, to, kind, origin, auto, blocked}`; snap `get("/v2/find?select=refresh", store=true)` + `get("/v2/snaps")` (`from`, `hold` → `held`) + `Units::scopes` (`snap.<ad>.*` → `running`); Flatpak `RemoteLsUpdates` `user` ve `system`. Sonuç `_checked {gen, check_id, …}`: en az bir kaynak başarılıysa `last_check` = duvar saati ve durum dosyası; `SharedFacts::set_updates` (ref → hedef sürüm); `rev` + 1; yeni satırlar (`<ref>@<to>` önceki listede yok) `selected` ve `new`; `held`/`blocked` seçilmez; `Rules::hides` olanlar listeye girmez.
- `list {}` → §15.4 biçimi. `set_selected {ids, value}` (`"apt"` apt grubu) → `rev` + 1. `preview {}` → `{preview_id}`; `pkg_job::preview_apt(Upgrade, bekletilmeyen apt adları, ∅)` → `_preview` → durumda `preview`.
- `update {ids, rev, confirmed: true, preview_id?}`: `rev` uyuşmazsa `Failed(<sözlük geçersiz onay metni>)`; `ids` ⊆ son liste; `apt` varsa `preview_id` geçerli (son, ≤ 10 dk) olmalı (değilse `Failed("This confirmation is no longer valid. Please try again.")`); **ilk kabul edilen `update` `rev`'i artırır** ve işler sırayla başlar (apt `Update(ids)`, sonra snap toplu `refresh` (Interactive) — `AppCenter` ise snap kimlikleri `InvalidArgs` —, sonra Flatpak `Update`); her `_job_done` sonrakini başlatır; hepsi bitince `check {refresh: false}` ve `SharedFacts::bump_packages`; `_job_done.restart` ya da `SysFiles::exists(RebootRequired)` → `reboot_required`.
- `skip_version {id, version}`, `unskip {id, version}` (plan kararı: §17.4'ün "atlamayı geri al"ı için; §15.4'te yok), `ignore {id}`, `unignore {id}`: yalnız `snap:`/`flatpak:` kimlikleri (aksi `InvalidArgs`); `ctx.set(AU_SKIPPED_VERSIONS|AU_IGNORED, Rules::with_*)`; satır listeden düşer, `rev` + 1. `reboot {}` → `launcher.spawn_app("gnome-session-quit", &["--reboot"])`. `job_log`, `cancel_job`, `refresh_env`, `retry`.
- Arka plan (§9.4): `background-check ≠ off` iken `schedule::interval_due(last_check, now, DAY_S|WEEK_S)` → tek atımlık `Ticker::once`; ateşlenince duvar saati erkense yeniden kurulur; yeniden hesap `start`, ayar değişimi, `SessionEvent::Resume` (`desktop.session.watch(sleep)`) ve `SysFiles::watch_timezone`'da; geçiş yalnız okur (`refresh: false`). Yeni bulgular = `<ref>@<to>` (apt'den yalnız `auto == false` olanlar) − `notified`; `notify` ∧ > 0 → `notifier.notify_actions(gettext("App updates"), ngettext("One app has a newer version.", "%d apps have a newer version.", n), &[("show", gettext("Show"))])`; `show` eylemi → `launcher.open_settings("app_updates")`; duyurulanlar `notified`'a (≤ 512, listede olmayanlar budanır). Durum dosyası `app-updates.json` §14 biçimi (`read_private` / `write_private_atomic`; bozuksa bir kez `warn`, yok sayılır).

- [ ] **Step 1: Çekirdek testleri** — `unattended_vectors` (`tests/vectors/unattended.json`: varsayılan Ubuntu 24.04 kökenleri → `-security` otomatik, `-updates` değil; `-updates` eklenmiş yapılandırma; `Origins-Pattern` `o=Ubuntu,a=noble-updates`; kara liste; `Periodic "0"` → hiçbiri; köken yok → yalnız security), `os_release_uppercases_the_id`.
- [ ] **Step 2: Daemon testleri** (`MgmtHarness`; spec §21.2 `app_updates` maddeleri birebir): `three_sources_merge_and_count` (apt 12/3 güvenlik/3 otomatik/0 bekletilen, snap 5, Flatpak yok → `flatpak: null`, `total == 6`), `one_source_failing_keeps_the_others` (`last_check` güncellenir), `all_sources_failing_keeps_last_check`, `rules_hide_rows_and_write_settings` (skip → satır düşer, `ctx.set` yazımı; `unskip`/`unignore` geri getirir; apt kimliği `InvalidArgs`), `stale_rev_is_refused`, `apt_update_needs_a_fresh_preview`, `update_runs_apt_then_snap_then_flatpak`, `second_update_is_refused` (Review Focus 5: aynı `rev` ile iki `update` → ikincisi `Failed`, tek `pk` `Update` çağrısı), `missed_background_check_runs_after_180_s` (`last_check` 2 gün önce; `advance(179_999)` yok, `advance(1)` var), `first_enable_has_no_catch_up`, `notification_only_for_new_non_auto`, `notified_survives_restart` (durum dosyası), `reboot_required_from_restart_event_and_flag`, `results_after_restart_are_dropped`.
- [ ] **Step 3: Başarısız olduğunu gör** — Run: `cargo test -p ubikit-core packages::unattended; cargo test -p ubikitd app_updates` → FAIL.
- [ ] **Step 4: Uygula.**
- [ ] **Step 5: D-Bus testi** — `app_updates_over_dbus`: `implemented == true`; §15.4 alanları; `check` → `list` (sahte apt + snap) → `update {confirmed: true}` (eksik `preview_id` → `Failed`; `preview` sonrası) → `Calls()` sırası; `pk` kaydında `ONLY_TRUSTED` (bayrak 2).
- [ ] **Step 6: Doğrula** — G-check(ubikit-core, ubikitd) + D-check. Expected: PASS.
- [ ] **Step 7: Commit** — `feat(app_updates): check apt, snap and Flatpak updates in one list`

### Task 27: Ayarlar — "Uygulama Güncellemeleri" sayfası ve ortak iş şeridi

Dalga 8.4. §9.3 onay, §17.1 iş şeridi, §17.4, §17.8.

**Files:**
- Create: `crates/ubikit-settings/src/app_mgmt/job_banner.rs`, `crates/ubikit-settings/src/app_updates.rs`; Modify: `app_mgmt/mod.rs`, `{client,window,main,search}.rs`

**Interfaces:**
- `job_banner::JobBanner::new(proxy, feature: &'static str) -> JobBanner` (`widget()`, `update(job: &Value)`): aşama metni (`job_phase_text(phase, message, percent) -> String`, saf, §19 "Preparing…" … "Finishing…" + "Waiting for authorization…"), `gtk::ProgressBar` (`percent` yoksa nabız), "İptal" (`cancellable`) → `cancel_job {id}`, "Ayrıntılar" → `job_log {id}` → `plain` satırlı açılır liste.
- `app_updates.rs`: satırlar §17.4 (kimlikler birebir); sayfa görünür olunca `last_check` 10 dk'dan eskiyse `check {refresh: false}`; "Şimdi denetle" `check {refresh: true}`; apt `adw::ExpanderRow` başlığı `ngettext`'li "System updates (%d, %d security)" (güvenlik 0 → "System updates (%d)"), açılınca paketler yalnız bilgi, `auto` → "Ubuntu installs this itself" rozeti, `blocked` → "Held"; snap/Flatpak satırları onay kutulu, sağ tık menüsü `fill("Skip version {}", to)` / "Don't check this app"; `SNAP_WRITES = AppCenter` iken snap satırında onay kutusu yerine "Open in App Center" (`snap://<ad>`, `language::launch::open_uri`) — plan kararı msgid; "Update %d" (`ngettext`) → apt seçiliyse önce `preview {}`, `preview` hazır olunca `ConfirmSpec` (başlık `ngettext("Install %d update?", "Install %d updates?", n)`, gövde seçili kaynak özeti + "Your administrator password may be asked for system updates.", `details` = ek paketler; `extra_remove` boş değilse `second`) → `update {ids, rev, confirmed: true, preview_id}`; `reboot_required` satırı + "Restart…" → `reboot {}`; arka plan seçici, bildirim anahtarı, denetlenmeyenler listesi (`ignored` ve `skipped-versions`; satır başına "Remove" → `unignore {id}` ya da `unskip {id, version}`; ayarlar uygulaması bu iki anahtarı doğrudan yazmaz, §13.7).
- Ortak `JobBanner` §3.4 durumunu gösterir.

- [ ] **Step 1: Testleri yaz** — `job_phase_texts` (yedi aşama + `percent`), `apt_group_title_counts` (`(12, 3)` → "System updates (12, 3 security)"; `(4, 0)` → "System updates (4)"), `update_confirm_spec` (n = 1 ve 3; `extra_remove` → `second`), search/client testleri.
- [ ] **Step 2–4:** başarısız gör → uygula → G-check(ubikit-settings).
- [ ] **Step 5: Commit** — `feat(settings): add the App Updates page and the shared job banner`

### Task 28: Eklenti — "Uygulama güncellemeleri" kartı

Dalga 8.4. §16.2 `updates` satırı.

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/updates-card.js`, `icons/ubikit-updates-symbolic.svg`
- Modify: `panel/app-mgmt-model.js` (`UpdatesCardLogic`), `panel/tool-cards.js`, `panel/tools-model.js` (`'updates'` `'ports'`'tan önce; `FEATURE_OF.updates = 'app_updates'`), `stylesheet.css`
- Modify: `tests/extension/app-mgmt-model.test.js`, `tests/extension/tools-model.test.js`

**Interfaces:**
- `UpdatesCardLogic.view(state)` → `{title: pgettext('tool', 'App Updates'), lines: ["%d update(s)" | "Everything is up to date", "System updates (%d, %d security)"|null, "%d snap/Flatpak"…], checking: bool, reboot: bool}`; `checkNow()` → `{feature: 'app_updates', action: 'check', args: {refresh: true}}`; `show()` → `[{openSettings: 'app_updates'}, {closeMenu: true}]`; `onOpen(state, nowS)` → `last_check` 10 dk'dan eskiyse `check {refresh: false}` etkisi, değilse yok.

- [ ] **Step 1: Testleri yaz** — `updates view counts and checking`, `stale check on open only after 10 min`, `check now refreshes`; tools-model sırası (`updates` `ports`'tan önce).
- [ ] **Step 2–4:** başarısız gör → uygula → E-check.
- [ ] **Step 5: Commit** — `feat(extension): add the App Updates card`

### Task 29: `package_manager` özelliği

Dalga 8.5. §5.2 paket akışı, §10, §13.4, §15.5, §21.2 `package_manager`, §21.3/6; D6, D35, D41, D45, D51–D53.

**Files:**
- Create: `crates/ubikitd/src/features/package_manager.rs`; Modify: `features/mod.rs`
- Modify: `crates/ubikitd/tests/dbus_appmgmt.rs`

**Interfaces:**
- `pub const ID: &str = "package_manager"; pub const RESULTS_MAX: usize = 200; pub const QUERY_MIN: usize = 2; pub const QUERY_MAX: usize = 64;` `impl PackageManager { pub fn new(deps: &MgmtDeps, post: Rc<dyn Post>) -> Self }`.
- Durum §15.5 birebir (+ `details: {request_id, ready}|null`).
- `installed {backend}`: önbellek yoksa ya da `SharedFacts::packages_changed` değiştiyse zaman uyumsuz yükleme, `phase: "loading"` yanıtı; `_installed {gen, backend, groups}` → `installed_rev` + 1. apt: `Packages(INSTALLED|NEWEST|ARCH)` ∧ `SysFile::ExtendedStates` → elle kurulanlar; "apps" grubu = elle kurulan ∧ uygulama kümesi (`APPS_FILTER = Pk` → `Packages(INSTALLED|APPLICATION|NEWEST|ARCH)` adları; `Dep11` → DEP-11 kümesi), "other_manual" grubu yalnız `all_packages` iken; snap `get("/v2/snaps")` → `is_base_kind` "bases" (eylemsiz) / "apps"; Flatpak `ListApps` / `ListRuntimes` (bilgi). Satır `{ref, name, summary, version, kind, has_update}` (`has_update` = `SharedFacts::update_for(ref).is_some()`).
- `search {query, kind?, all_packages?, store?}` (plan kararı: `store` varsayılan `true`; Shell kartı yazarken `false` gönderir, D53): sorgu 2–64 karakter değilse `InvalidArgs`; `search_id` + 1, eski arka uç yanıtları atılır; apt `SearchNames(apps_search_filter() | all_search_filter(), terimler)` (`Dep11` ise sonuç DEP-11 kümesiyle süzülür; küme ilk aramada `gio::spawn_blocking`'te `/usr/share/swcatalog/yaml/*.yml.gz` (`gio::ZlibDecompressor`) okunur, `mtime` değişince yenilenir); snap yalnız `store` ∧ tür izinliyse `get("/v2/find?q=<url-kodlu>", store=true)`; Flatpak `Search`. Her arka uç ≤ 200; `model::rank`; `_search` → `search: {id, phase: "done", count, errors}`.
- `results {search_id}` (eski → `InvalidArgs`), `details {ref}` → `_details` → `details_result {request_id}` (apt `Details`, snap `find?name=`, Flatpak `RemoteInfo`).
- `preview {ref, action}` ve `preview {action: "autoremove", ids}` (plan kararı: artık gerekmeyenlerin önizlemesi `Remove {allow_deps: false}` simülasyonu): apt → `pkg_job::preview_apt` (`orphaned_before` = `Tools::AptGetSimulate{Autoremove}` adayları); snap kur → `find?name=` `confinement == "classic"` → `warning: "classic"`; Flatpak → önizleme hemen hazır, boş. `_preview` → durumda `preview`. Önizleme başarısızsa `phase: "failed"`, ileti `fill("Couldn't preview: {}", e)`; kurma düğmesi bu önizlemeyle çağrılamaz (D45).
- `install|remove {ref, preview_id, confirmed: true, warning_ack?}`: `preview_id` son ve ≤ 10 dk değilse `Failed("This confirmation is no longer valid. Please try again.")`; `essential` → `Failed("This app is part of the system; it can't be removed.")`; `warning` varsa `warning_ack` şart (`InvalidArgs`); apt kur `Install([id])`, apt kaldır `Remove {ids: remove_ids, allow_deps: true, autoremove: false}` (D52), snap `install` `{"action":"install","channel":"stable"[,"classic":true]}` / `remove` (yalnız Interactive), Flatpak `Install` (ilk uygun uzak; varsa `flathub`) / `Uninstall`; bitince `bump_packages` + kurulu önbellek ve son arama sonucunun `installed` bayrağı yenilenir.
- `focus {ref}` → `focus.seq` + 1; `autoremove_list {}` → `{rows}`; `autoremove {ids, preview_id, confirmed: true}` → `Remove {ids, allow_deps: false, autoremove: false}`. `job_log`, `cancel_job`, `refresh_env`, `retry`.

- [ ] **Step 1: Testleri yaz** (spec §21.2 `package_manager` birebir): `installed_groups_manual_apps_and_bases`, `installed_reloads_after_packages_changed`, `search_merges_and_drops_old_ids`, `apps_only_filter_selected_path` (G1 yolu: `Pk` → süzgeç bayrağı `APPLICATION`; `Dep11` → küme süzgeci), `card_search_never_reaches_the_store` (`store: false` → `snapd` kaydı yok), `snap_store_errors_do_not_block_apt`, `preview_warnings_meta_many_classic_and_essential_refusal`, `preview_id_expires_after_10_min`, `remove_removes_only_previewed_packages` (D52), `install_job_phases_and_cleanup`, `cancel_job`, `has_update_from_shared_facts`, `results_after_restart_are_dropped`.
- [ ] **Step 2–3:** başarısız gör → uygula.
- [ ] **Step 4: D-Bus testi** — `package_manager_over_dbus`: `implemented == true`; `search` → `results`; `preview` → `install {confirmed: true}` → `pk` kaydı `ONLY_TRUSTED`, `simulate: false`; eski `preview_id` → `Failed`.
- [ ] **Step 5: Doğrula** — G-check(ubikitd) + D-check. Expected: PASS.
- [ ] **Step 6: Commit** — `feat(package_manager): search, install and remove apt, snap and Flatpak packages`

### Task 30: Ayarlar — "Paket Yöneticisi" sayfası

Dalga 8.5. §10.4 onaylar, §17.5, §17.8; D41.

**Files:**
- Create: `crates/ubikit-settings/src/package_manager.rs`; Modify: `{client,window,main,search}.rs`

**Interfaces:**
- Satırlar §17.5 (kimlikler birebir). Arama: `gtk::SearchEntry` 300 ms → `search {query, kind, all_packages, store: true}`; tür seçicisi yalnız var olan arka uçlar (`env`); snap seçiliyken kalıcı not "Snap search is sent to the Snap Store."; kurulu sekmeleri `adw::ViewSwitcher` (yalnız var olan arka uçlar); ayrıntı `adw::NavigationView` alt sayfası, `focus.seq` artışında o `ref`'in ayrıntısı açılır (Aşama 6 `open_seq` deseni); "Kur"/"Kaldır" → `preview` → hazır olunca saf `pub fn confirm_for(preview: &Value, pkg: &Value, action: &str) -> ConfirmSpec` (§10.4/2 metinleri; her apt işleminde "Your administrator password will be asked."; `warning` → `second` "Remove anyway" + uyarı cümlesi; `essential` → onay yok, ileti) → `install|remove {.., confirmed: true, warning_ack}`. `SNAP_WRITES = AppCenter` iken snap ayrıntısında "Open in App Center". Ortak `JobBanner`.

- [ ] **Step 1: Testleri yaz** — `confirm_for_install_remove_and_warnings` (apt/snap/Flatpak başlıkları; `meta`, `many` (`fill`'li sayı), `classic` ikinci onay; `essential` onaysız), search/client testleri.
- [ ] **Step 2–4:** başarısız gör → uygula → G-check(ubikit-settings).
- [ ] **Step 5: Commit** — `feat(settings): add the Package Manager page`

### Task 31: Eklenti — "Paket yöneticisi" kartı ve hızlı panel görünümü

Dalga 8.5. §16.2 `packages`, §16.3; D53.

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/packages-card.js`, `icons/ubikit-packages-symbolic.svg`
- Modify: `panel/app-mgmt-model.js` (`PackagesCardLogic`), `panel/tool-cards.js`, `panel/tools-model.js` (`'packages'` `'updates'`'tan önce), `launcher/launcher-model.js` (`RUN.package_manager = {kind: 'hosted', card: 'packages'}`; `dotOn` `job != null`), `stylesheet.css`
- Modify: `tests/extension/{app-mgmt-model,tools-model,launcher-model}.test.js`

**Interfaces:**
- `PackagesCardLogic`: `onInput(text)` → 300 ms debounce sonrası `{feature: 'package_manager', action: 'search', args: {query, store: false}}` (2 karakterden kısa → etki yok); `searchStore(text)` → aynı, `store: true` (yalnız "Search the Snap Store" düğmesi; `env.snapd` false ise düğme yok); `view(state, rows)` → en çok 8 satır (ad, arka uç rozeti, "Installed"); `pick(row)` → `[{invoke: focus {ref}}, {openSettings: 'package_manager'}, {closeMenu: true}]`; `showAll()` → `[{openSettings}, {closeMenu}]`. Kart sonuçları `search.id` ilerleyince `results {search_id}` ile çeker.

- [ ] **Step 1: Testleri yaz** — `typing searches only local sources`, `store button searches the store`, `pick focuses then opens settings`, `results are fetched once per search id`; `launcher-model`: `package_manager` hosted, kurulu değilken görünmez, `dotOn` iş sürerken.
- [ ] **Step 2–4:** başarısız gör → uygula → E-check.
- [ ] **Step 5: Commit** — `feat(extension): add the Package Manager card and its quick panel view`

### Task 32: `uninstaller` özelliği ve dosya sistemi yürüyüşü

Dalga 8.6. §3.2, §5.2 kaldırıcı akışı, §11, §15.6, §20, §21.2 `uninstaller`, §21.3/5; D8, D14, D17, D36–D38, D52; Review Focus 4, 5.

**Files:**
- Create: `crates/ubikitd/src/features/fs_walk.rs`, `features/uninstaller.rs`; Modify: `features/mod.rs`
- Modify: `crates/ubikitd/tests/dbus_appmgmt.rs`

**Interfaces:**
```rust
// fs_walk.rs — gerçek dosya sistemi; yalnız Blocking içinden çağrılır
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub struct Measure { pub bytes: u64, pub files: u64, pub partial: bool }
/// Allocated size (st_blocks × 512) without following links or leaving `root_dev`; each (dev, ino) once; `nlink_one` counts only
/// st_nlink == 1 files; unreadable subtrees set `partial`; stops when `cancel` is set.
pub fn measure(path: &Path, root_dev: u64, seen: &mut Seen, nlink_one: bool, cancel: &AtomicBool) -> Measure;
/// Direct children (lstat); symlinks and entries on another device are skipped.
pub fn children(root: &Path) -> std::io::Result<Vec<(PathBuf, std::fs::Metadata)>>;
pub fn now_meta(path: &Path) -> Result<Option<Meta>, ()>;     // ENOENT → Ok(None)
pub fn canonical_parent(path: &Path) -> Option<PathBuf>;
pub fn display(home: &Path, path: &Path) -> String;           // "~/.config/foo", lossy
// uninstaller.rs
pub const ID: &str = "uninstaller"; pub const APPS_MAX: usize = 500; pub const QUIT_WAIT_MS: u64 = 5000;
pub struct Uninstaller; impl Uninstaller { pub fn new(deps: &MgmtDeps, post: Rc<dyn Post>) -> Self }
```
- Durum §15.6 birebir. `apps {query?}` → `AppIndex::apps()` listelenenleri + Ubikit AppImage'ları; `removable`/`reason` `apps::protect` (deb için `Tools::DpkgFields`; korumalılar listeye girmez, §11.2). `select {ref}` / `select_file {path}` (`.desktop` ya da `X-Ubikit-AppImage` girdisi olan `~/Applications/*.AppImage`; başka dosya `InvalidArgs("This file is not an app.")`; korumalı → `Failed(gettext("This app is part of the system; it can't be removed."))`) → `phase: scanning` → `Blocking` içinde kalıntı taraması (§11.4: kökler doğrudan çocuklar, `matches`/`claimed_by_other` (diğer adaylar = dizindeki tüm uygulamalar + kurulu snap/Flatpak adları), `CRITICAL` ve Ubikit dizinleri asla, boyut `measure`), kaynak yolu satırı (§11.3 tablosu; deb için `pkg_job::preview_apt(Remove, [paket], autoremove adayları)`), uygulama klasörü adayı (D37; `User`/`Unknown`); ön işaretler: exact işaretli, related işaretsiz, `User`/`Unknown`'da hepsi işaretsiz; snap `~/snap/<ad>` "snapd removes this" notlu ve seçilemez → `_scanned {gen, scan_id, …}` → `phase: review`, `rev` + 1.
- `items {}` → §15.6 biçimi (`id`'ler tarama başına benzersiz; `display` kayıplı; eylem `id` ile, kayıtlı `PathBuf` baytlarıyla). `set_checked {ids, value}` → `rev` + 1. `cancel` / `dismiss`.
- `remove {rev, confirmed: true, warning_ack?}`: `rev` uyuşmazsa sözlük geçersiz onay metni; deb önizlemesinde `warning` varsa `warning_ack` şart; **kabul edilen ilk `remove` `phase: removing` yapar**, sonrakiler `Failed(<geçersiz onay>)`. Akış §11.5: uygulama açıksa (`Units::scopes`'ta uygulama kimliği ya da kendi sürecinin `exe_path`'i `Exec` programı) `AppActivator::quit` → 5 s → `kill_unit(scope, 15)` → 5 s → `kill_unit(scope, 9)`; hâlâ açıksa `failed` `fill("“{}” couldn't be closed; nothing was removed.", name)`; paket yolu bir iş (deb `Remove {ids: remove_ids, allow_deps: true, autoremove: false}`, snap `remove` (Interactive; AppCenter'da paket satırı "Open in App Center" ve paket eylemi yok), Flatpak `Uninstall`); iş başarısızsa **hiçbir taşıma yok**; başarılıysa seçili her satır `may_trash` (kural: sahibi artık kurulu değil — `AppIndex::invalidate` + yeniden bakış) → `launcher.trash`; snap sonrası `~/snap/<ad>` hâlâ varsa işaretli yeni kalıntı satırıyla `phase: review`, `rev` + 1 (yeni onay); yoksa not "snapd removed the user data (its snapshot is kept by snapd for 31 days)". Sonuç `done {package_removed, trashed, trashed_bytes, failed, failures (ilk 5)}`; `bump_packages`.

- [ ] **Step 1: `fs_walk` testleri** (geçici ağaç): `symlinks_are_neither_followed_nor_counted`, `hard_links_count_once`, `nlink_one_for_pnpm`, `unreadable_subtree_is_partial` (`chmod 000` geçici dizin; test sonunda geri açılır), `other_device_is_skipped` (yalnız `/proc` gibi farklı `st_dev` taklidi: kök `dev` parametresi farklı verilerek), `display_is_tilde_relative_and_lossy`.
- [ ] **Step 2: `uninstaller` testleri** (`MgmtHarness` + `desk_apps` + geçici `HOME`; spec §21.2 `uninstaller` maddeleri birebir): `deb_path_previews_and_removes_only_previewed`, `snap_path_and_home_data_recheck`, `flatpak_path_trashes_var_app`, `appimage_three_files_checked`, `user_launcher_everything_unchecked_with_app_folder` (`~/Downloads/ubk-accept/run.sh`), `unknown_source_only_home_leftovers`, `protected_apps_are_not_listed_and_refused`, `running_app_is_closed_in_order` (`quit` → 5 s → TERM → 5 s → KILL kayıt sırası), `package_failure_moves_nothing`, `stale_rev_is_refused`, `second_remove_while_removing_is_refused` (Review Focus 5), `non_utf8_leftover_is_trashed_by_its_bytes` (Review Focus 4: `~/.config/` altında `OsStr::from_bytes(b"\xffapp")` adlı exact eşleşmeyen ama `User` kaynaklı uygulamanın klasörü → `trash` kaydındaki yol baytları aynı), `scan_results_after_restart_are_dropped`.
- [ ] **Step 3–4:** başarısız gör → uygula.
- [ ] **Step 5: D-Bus testi** — `uninstaller_over_dbus`: `implemented == true`; deb (sahte PK `RemovePackages` argümanları: `allow_deps: true, autoremove: false`), snap, Flatpak, AppImage, kullanıcı başlatıcısı yolları; `Calls()`'taki `trash` yolları yalnız sahte `HOME` altında.
- [ ] **Step 6: Doğrula** — G-check(ubikitd) + D-check. Expected: PASS.
- [ ] **Step 7: Commit** — `feat(uninstaller): remove apps by their source and review their leftovers`

### Task 33: Ayarlar — "Kaldırıcı" sayfası ve inceleme listesi

Dalga 8.6. §11.1, §11.5 onay metinleri, §17.6, §17.8; D15.

**Files:**
- Create: `crates/ubikit-settings/src/app_mgmt/review_list.rs`, `crates/ubikit-settings/src/uninstaller.rs`; Modify: `app_mgmt/mod.rs`, `{client,window,main,search}.rs`

**Interfaces:**
- `review_list::ReviewList::new(on_toggle: impl Fn(Vec<String>, bool) + 'static)`, `set_groups(groups: &Value)`: grup başına `adw::ExpanderRow` (grup onay kutusu = gruptaki seçilebilirlerin hepsi), öğeler `plain::row` (görüntü yolu, boyut `size::format`, "Show in Files" → `org.freedesktop.FileManager1.ShowItems` (Aşama 5 yolu), related → "Optional, review first" simgesi, `note`), grupta > 200 öğe varsa `gtk::ListView`; Görev 38 de kullanır (üç bölüm başlığı parametresiyle).
- `uninstaller.rs`: satırlar §17.6; `gtk::DropTarget` (`gdk::FileList`) → `select_file {path}`; "Uygulama seç…" `adw::Dialog` (`apps {query}`, "Search apps", "No apps found"); inceleme ekranı uygulama/paket satırı + önizleme listesi + `ReviewList` + "%d of %d selected" + "İptal" + "Uninstall" (paket varsa) / "Move to Trash" (yalnız dosya); hiçbir öğe seçili değilken ve paket satırı yokken düğme devre dışı; onay saf `pub fn confirm_for(state: &Value, items: &Value) -> ConfirmSpec` (deb: "Remove with apt?" + "Configuration files may remain on the system."; uygulama açıksa `fill("“{}” is open; it will be closed before removal. Unsaved changes may be lost.", name)`; `warning` → `second`); `done` görünümü "Done!", `fill("{} removed", …)`, başarısızlar (ilk 5 + `ngettext("and %d more", …)`), "Uninstall another" → `dismiss`.

- [ ] **Step 1: Testleri yaz** — `confirm_for_sources` (deb/snap/Flatpak/AppImage/kullanıcı; açık uygulama cümlesi; `warning` ikinci onay), `button_disabled_without_selection`, `review_list_group_toggle_targets_selectable_only` (saf yardımcı `group_toggle_ids(group: &Value) -> Vec<String>`), search/client testleri.
- [ ] **Step 2–4:** başarısız gör → uygula → G-check(ubikit-settings).
- [ ] **Step 5: Commit** — `feat(settings): add the Uninstaller page and the review list`

### Task 34: Eklenti — "Kaldırıcı" kartı ve hızlı panel görünümü

Dalga 8.6. §16.2 `uninstaller`, §16.3.

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/uninstaller-card.js`, `icons/ubikit-uninstaller-symbolic.svg`
- Modify: `panel/app-mgmt-model.js` (`UninstallerCardLogic`), `panel/tool-cards.js`, `panel/tools-model.js` (`'uninstaller'` `'packages'`'tan önce), `launcher/launcher-model.js` (`RUN.uninstaller = {kind: 'hosted', card: 'uninstaller'}`; `dotOn` `job != null`), `stylesheet.css`
- Modify: `tests/extension/{app-mgmt-model,tools-model,launcher-model}.test.js`

**Interfaces:**
- `UninstallerCardLogic`: `onInput(text)` → 200 ms sonra `{feature: 'uninstaller', action: 'apps', args: {query}}`; `view(rows)` → en çok 8 (ad, kaynak rozeti; simge Shell tarafında `Shell.AppSystem.get_default().lookup_app(ref)`); `pick(row)` → `[{invoke: select {ref}}, {openSettings: 'uninstaller'}, {closeMenu: true}]`. Kart kaldırma onayı sunmaz (D15).

- [ ] **Step 1: Testleri yaz** — `typing lists apps after 200 ms`, `pick selects then opens settings`, `no remove action on the card`; launcher-model hosted/dot.
- [ ] **Step 2–4:** başarısız gör → uygula → E-check.
- [ ] **Step 5: Commit** — `feat(extension): add the Uninstaller card and its quick panel view`

### Task 35: G4 prototip kapısı — GNOME ekran görüntüsü klasörü ve adları

Dalga 8.7'nin ilk görevi. §4.4, §12.2/10; D44, D50. Tamamen salt okunur; ajan yapar. Ölçüt 4 "(elle, isteğe bağlı)"
kullanıcınındır (PrtSc).

**Files:**
- Create: `tools/proto/g4-screenshots.sh` (`chmod +x`)
- Create: `crates/ubikit-core/src/cleaner/{mod,screenshots}.rs`; Modify: `lib.rs` (`pub mod cleaner;`)
- Create: `tests/vectors/screenshot-names.json`
- Modify (Step 5): spec §4.4 sonu ve §27 G4 satırı

**Interfaces:**
- `g4-screenshots.sh`: `gresource extract /usr/lib/gnome-shell/libshell-14.so /org/gnome/shell/ui/screenshot.js` içinde `_('Screenshots')`, `_('Screenshot from %s')`, `'%Y-%m-%d %H-%M-%S'`, `suffixes`, `.png` aranır ve var/yok yazılır; kendi uid'li `gnome-shell` (`pgrep -u "$(id -u)" -x gnome-shell`, ad 11 karakter) `environ`'undan yalnız `LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG` değerleri; `/usr/share/locale-langpack/<l>/LC_MESSAGES/gnome-shell.mo` ve `/usr/share/locale/<l>/LC_MESSAGES/gnome-shell.mo` var mı; `~/Pictures/Screenshots` (XDG Resimler dizini + çevrilmiş klasör) üst düzeyinde desene uyan ve uymayan dosyaların **yalnız sayıları** (adlar yazılmaz).
```rust
// cleaner/screenshots.rs
pub const SCREENSHOTS: bool = /* G4 sonucu */;
pub const AGES: [u32; 6] = [0, 7, 14, 30, 60, 90];
pub fn round_age(days: u32) -> u32;                                  // en yakın; eşitlikte küçük
/// LANGUAGE (":" list) → LC_ALL → LC_MESSAGES → LANG from a NUL-separated environ; "C"/"POSIX" dropped.
pub fn shell_locales(environ: &[u8]) -> Vec<String>;
pub fn mo_paths(locale: &str) -> Vec<PathBuf>;                       // langpack önce; "tr_TR.UTF-8" → tr_TR, tr
#[derive(Clone, Debug, PartialEq, Eq)] pub struct Pattern { pub folder: String, pub prefix: String }
/// English msgids always, plus each translation found (`lookup` = ubikit_core::mo::lookup over the .mo files); deduplicated.
pub fn patterns(translated: &[(Option<String>, Option<String>)]) -> Vec<Pattern>;
/// "<prefix>YYYY-MM-DD HH-MM-SS[-N].png" exactly (N ≥ 1).
pub fn default_name(name: &str, prefix: &str) -> bool;
pub fn old_enough(atime: i64, mtime: i64, now: i64, age_days: u32) -> bool;   // max(atime, mtime) < now − age_days × 86 400
```
Vektör `[{"name", "prefix", "expect": bool}]` + `[{"atime", "mtime", "now", "age", "expect"}]`.

- [ ] **Step 1: Sondayı yaz ve çalıştır (ajan)** — Run: `sh -n tools/proto/g4-screenshots.sh && tools/proto/g4-screenshots.sh`.
  Expected: beş öğe "var"; yerel ayar ve `.mo` sonucu bu makinede İngilizce msgid'leri verir (`gnome-shell.mo` Türkçesi kurulu değil); sayılar yazılı.
- [ ] **Step 2: Testleri yaz** — `screenshot_name_vectors` (`Screenshot from 2026-11-01 10-00-00.png` ✓, `… 10-00-00-1.png` ✓, `… 10-00-00-0.png` ✗, yeniden adlandırılmış ✗, `.jpg` ✗, alt klasör yolu ✗ (yalnız ad), yaş 30/31 gün), `shell_locales_order` (`LANGUAGE=tr:en` → `["tr", "en", …]`), `mo_paths_langpack_first`, `patterns_always_include_english`, `round_age_nearest` (`45` → 30; `75` → 60; `100` → 90; `0` → 0).
- [ ] **Step 3: Sonuç ve sabit** — geçti → `SCREENSHOTS = true`; biçim farklı ya da klasör belirlenemedi → `false` ve ayar satırı/kategori yok (§4.4). Testler sabitle tutarlı.
- [ ] **Step 4: Doğrula** — G-check(ubikit-core). Expected: PASS.
- [ ] **Step 5: Kaydet ve commit** — `G4 sonucu: … — kanıt: beş öğe; yerel ayar <değer>; .mo <yok|var>; desene uyan <n>, uymayan <m>`; `chore(proto): run the G4 screenshot name probe and pin the screenshot rules`.

### Task 36: Temizleyici politikası ve tarama

Dalga 8.7. §5.2 temizleyici akışı, §12.1–12.3, §12.6, §15.7, §21.1 `cleaner`, §21.2 `cleaner` (tarama kısmı); D3, D22, D23,
D44; Review Focus 2, 3, 4.

**Files:**
- Create: `crates/ubikit-core/src/cleaner/{policy,startup}.rs`; Modify: `cleaner/mod.rs`
- Create: `crates/ubikitd/src/features/cleaner.rs`; Modify: `features/mod.rs`
- Create: `tests/fixtures/cleaner-home.sh` (geçici `HOME` ağacı kurar; yalnız verilen dizine yazar, `$HOME`'a değil)

**Interfaces:**
```rust
// cleaner/policy.rs — §12.2 listeleri birebir
pub const SAFE_CACHES: &[&str]; pub const NEVER_SHOWN: &[&str]; pub const ALWAYS_UNCHECKED: &[&str];   // ms-playwright, JetBrains, huggingface, torch
pub const DEVELOPER_PATHS: &[&str];   // "~/.npm/_cacache" … "~/.m2/repository" (home göreli)
pub const RUNNING_ALIASES: &[(&str, &str)];   // google-chrome↔chrome, BraveSoftware↔brave, mozilla↔firefox, chromium↔chromium, microsoft-edge↔msedge
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Group { Startup, Caches, Logs, Developer, Leftovers, OtherCaches, Pnpm, OldSnaps, Autoremove,
    Screenshots, Trash, InfoAptCache, InfoJournal, InfoRc, InfoCrash }
impl Group { pub const ORDER: [Group; 15]; pub fn id(self) -> &'static str; pub fn section(self) -> &'static str /* safe|optional|info */;
    pub fn prechecked(self) -> bool; pub fn permanent(self) -> bool; pub fn auto(self) -> bool /* startup, caches, logs, developer */ }
pub fn never_shown(entry: &str) -> bool;         // "ubikit*", "keyring-*" desenleri dahil
pub fn safe_cache(entry: &str) -> bool;
/// The cache entry belongs to a running own process (cgroup app id token or comm, via RUNNING_ALIASES or equal token).
pub fn running_owner(entry: &str, running: &[(Option<String>, String)]) -> bool;   // (app id, comm)
pub fn log_file(name: &str) -> bool;            // *.log, *.log.<n>, *.log.gz
// cleaner/startup.rs — iki sinyal
pub fn orphan_autostart(keys: &DesktopKeys, program_exists: bool, installed_app_ids: &BTreeSet<String>, stem: &str) -> bool;
pub fn orphan_user_service(unit_text: &str, program_exists: &dyn Fn(&str) -> bool, active: bool) -> bool;   // ExecStart= ilk programı
// features/cleaner.rs
pub const ID: &str = "cleaner"; pub const SLOW_GROUP_MS: u64 = 60_000;
pub struct Cleaner; impl Cleaner { pub fn new(deps: &MgmtDeps, post: Rc<dyn Post>) -> Self }
```
- Durum §15.7 birebir (`screenshots` = `SCREENSHOTS`; `groups` yalnız id, bölüm, toplam, sayı, işaretli sayısı, `permanent`; yol ve ad yok).
- `scan {}` (çalışan tarama varsa yok sayılır): `phase: scanning`, `scan_id` + 1, iptal bayrağı `Arc<AtomicBool>`; gruplar `Group::ORDER` sırasıyla tek `Blocking` görevinde (dosya grupları) ve ana döngüde (port grupları: `old_snaps` `get("/v2/snaps?select=all")`, `autoremove` `Tools::AptGetSimulate{Autoremove}`, `trash` `Trash::item_count` + `allocated_size`, bilgi satırları `SysFiles::glob_size`/`Tools::JournalDiskUsage`/`Tools::DpkgStatusAbbrev`); her grup bitince `_scan_progress {gen, scan_id, group, items}` → `Selection::push_group`, durum toplamları. Kurallar §12.2 tablosu ve altındaki maddeler: **kökler tarama başında `review::resolve_root` ile bir kez kanonikleştirilir** (Review Focus 2); bir yol bir kez (önceki grubun aldığı sonraki grupta yok); boyut `fs_walk::measure` (`pnpm` `nlink_one`); her grup boyuta göre azalan; çalışan uygulamanın önbelleği işaretsiz + "App is open"; `old_snaps` `SNAP_WRITES = AppCenter` iken `info` türü + komut `sudo snap remove --revision=<N> <ad>`; `snapd`/PackageKit/Flatpak yoksa ilgili grup yok, hata → grup satırında ileti; `SCREENSHOTS = false` ya da yaş 0 → `screenshots` grubu yok; `trash:///` yoksa `trash` grubu yok. Bir grup 60 s'yi aşarsa grup "Measuring size…" ile listelenir, ölçüm sürer. Bilgi satırları `kind: info`, `command` alanıyla (§12.2 komutları birebir), seçim toplamına girmez.
- `cancel {}` → bayrak; o ana kadarki gruplar kalır, `phase: results`, `partial: true`. `items {group?}` → §15.7 biçimi. `set_checked`, `set_group` → `rev` + 1. `dismiss` → `idle`, öğeler bırakılır.

- [ ] **Step 1: Çekirdek testleri** — `policy_lists_match_the_spec` (üç liste birebir), `never_shown_patterns`, `running_owner_aliases_and_tokens`, `log_file_names`, `orphan_autostart_needs_both_signals`, `orphan_user_service_needs_both_signals`.
- [ ] **Step 2: Daemon testleri** (`MgmtHarness` + `tests/fixtures/cleaner-home.sh <geçici HOME>` ağacı; spec §21.2 `cleaner` tarama maddeleri birebir): her kategori için `scan_finds_<group>` (15 grup; bilgi satırları `desk_sysfiles`/`desk_tools` ile), `links_and_mount_points_are_skipped`, `hard_links_counted_once`, `pnpm_counts_nlink_one`, `a_path_appears_once`, `running_app_cache_unchecked`, `cancel_keeps_found_groups_partial`, `cache_root_symlinked_to_another_dir_is_scanned_there` (Review Focus 2: `~/.cache` → `<geçici>/other-disk/cache` bağı; öğeler bulunur, kök dışına çıkılmaz), `scan_results_after_restart_are_dropped` (Review Focus 3), `old_snaps_info_when_app_center`, `screenshots_group_follows_g4_and_age`, `state_signal_carries_no_paths` (durum JSON'unda fikstür yollarından hiçbiri yok).
- [ ] **Step 3–4:** başarısız gör → uygula.
- [ ] **Step 5: Doğrula** — `sh -n tests/fixtures/cleaner-home.sh` + G-check(ubikit-core, ubikitd). Expected: PASS.
- [ ] **Step 6: Commit** — `feat(cleaner): scan caches, logs and leftovers into a review list`

### Task 37: Temizleme ve otomatik temizlik

Dalga 8.7. §3.2 taşıma öncesi doğrulama, §3.6, §12.4–12.5, §14, §15.7, §20, §21.2 `cleaner` (temizleme kısmı), §21.3/4;
D14, D24–D26, D33; Review Focus 4, 5.

**Files:**
- Modify: `crates/ubikitd/src/features/cleaner.rs`, `crates/ubikitd/tests/dbus_appmgmt.rs`

**Interfaces:**
- `clean {rev, confirmed: true}`: `rev` uyuşmazsa sözlük geçersiz onay metni; **kabul edilen ilk `clean` `phase: cleaning` yapar ve `rev`'i artırır**, sonraki `Failed(<geçersiz onay>)`. Sıra (§12.4): (1) `trash` seçiliyse önce `Trash::empty`; (2) `startup`'taki kullanıcı servisleri `Units::disable_user_unit`; (3) `trash` türü her öğe: `fs_walk::now_meta` + `canonical_parent` + kategori kuralının yeniden denetimi (kalıntı sahibi hâlâ kurulu değil, ekran görüntüsü hâlâ varsayılan adlı ve eski, uygulama hâlâ kapalı) → `review::may_trash` → `Ok` ise `launcher.trash(path)`; `AlreadyGone` başarı; `Changed` → başarısız, satır notu "Changed since the scan"; taşıma hatası başarısız, **asla silinmez**; (4) `old_snaps` (Interactive) tek `SnapRemoveRevisions` işi, sonra `autoremove` tek `Apt Remove {allow_deps: false, autoremove: false}` işi; reddedilirse yalnız o grup başarısız. Sonuç `done {trashed_bytes, trashed, permanent_bytes, failed, trash_emptied}`; `bump_packages` (autoremove çalıştıysa).
- `run_schedule_now {}`: yalnız `FakeDesktop` etkinken (yoksa `InvalidArgs`).
- Otomatik temizlik (§12.5): `schedule ≠ off` iken `schedule::next_run(now, plan, &GlibLocalTime)` (plan kararı: `GlibLocalTime` `glib::DateTime`/`glib::TimeZone::local()` ile `schedule::LocalTime` uygulaması, `features/cleaner.rs` içinde; testte sabit ofsetli sahte) → `Ticker::once`; `last_run_target` ve `last_auto` durum dosyası `cleaner.json` (§14); `missed_run` → `MISSED_CLEAN_S` sonra; elle oturum (`phase ∈ {scanning, results, cleaning}`) → `BUSY_DEFER_S` erteleme; ateşlenince duvar saati erkense yeniden kurulur; yeniden hesap `start`, ayar değişimi, `Resume`, `watch_timezone`. Geçiş yalnız `Group::auto()` gruplarını tarar, ön işaretli ve "App is open" olmayanları taşır; ekran görüntüleri, eski snap'ler, artık paketler, Çöp **taranmaz**; hiçbir yetki istemez. Sonuç durum dosyasına ve `notify-when-done` ise `notify_actions(gettext("Cleaner"), fill("{} sent to the Trash.", size) [+ " Some items couldn't be moved to the Trash."], &[("show", gettext("Show"))])` (hiçbir şey bulunmasa da). Servis otomatik temizlik ortasında kapanırsa durum dosyası güncellenmez.

- [ ] **Step 1: Testleri yaz** (spec §21.2 `cleaner` temizleme maddeleri birebir): `trash_is_emptied_first`, `user_services_are_stopped_and_disabled_before_trashing`, `changed_item_is_skipped_as_changed` (silinip aynı adla yeniden oluşturulan dosya → farklı inode), `already_gone_counts_as_success`, `trash_failure_never_deletes` (sahte `trash` hatası → dosya yerinde), `non_utf8_entry_is_trashed_by_its_bytes` (Review Focus 4: `~/.cache/\xffjunk` → `trash` kaydındaki yol baytları aynı), `snap_revisions_and_autoremove_as_jobs`, `stale_rev_is_refused`, `second_clean_while_cleaning_is_refused` (Review Focus 5: tek `trash_empty`, tek taşıma turu), `auto_clean_only_safe_and_never_asks` (Çöp boşaltılmaz; `pk`/`snapd` kaydı yok), `auto_clean_notifies_even_when_nothing_found`, `missed_auto_clean_after_120_s_and_no_first_enable_catch_up`, `manual_session_defers_600_s`, `run_schedule_now_only_with_fake`.
- [ ] **Step 2–3:** başarısız gör → uygula.
- [ ] **Step 4: D-Bus testi** — `cleaner_over_dbus` (§21.3/4): `implemented == true`; `scan` → `results` → `set_group` → `clean {confirmed: true}` → `Calls()`'ta taşınan yollar yalnız sahte `HOME` altında, `trash_empty` önce; `clean {}` → `InvalidArgs`.
- [ ] **Step 5: Doğrula** — G-check(ubikitd) + D-check. Expected: PASS.
- [ ] **Step 6: Commit** — `feat(cleaner): move reviewed items to the Trash and clean on a schedule`

### Task 38: Ayarlar — "Temizleyici" sayfası

Dalga 8.7. §12.1 metinleri, §12.4 onay, §12.5 ayar metinleri, §12.6, §17.7, §17.8.

**Files:**
- Create: `crates/ubikit-settings/src/cleaner.rs`; Modify: `{client,window,main,search}.rs`

**Interfaces:**
- Satırlar §17.7 (kimlikler birebir); `idle`/`scanning`/`results`/`done` görünümleri; üç bölüm (`ReviewList`, başlıklar "Safe cleanup", "Optional, review first", "Information only"); bilgi satırı "Ubikit doesn't run this; you can in a terminal:" + `plain::row` komut + "Copy"; alt çubuk "%d of %d selected", "Cancel", `fill("Clean {}", size)`; onay saf `pub fn confirm_for(state: &Value) -> ConfirmSpec` (başlık `fill("Clean {}?", size)`, gövde `ngettext("%d item will be moved to the Trash.", "%d items will be moved to the Trash.", n)` + kalıcı satırlar §12.4 birebir); `done` "Done!", `fill("{} moved to the Trash", …)` (+ `fill("{} removed for good", …)`), "Items went to the Trash and can be recovered from there. The space frees up when the Trash is emptied.", başarısızlık cümlesi, "Scan again". Zamanlama satırları: saat `gtk::SpinButton` ikilisi (`org.gnome.desktop.interface clock-format` salt okunur; 12 saatlikte AM/PM gösterimi, değer 0–23 olarak yazılır), gün adları `glib::DateTime` ile yerel; "Next cleanup: %s." `glib::DateTime::format("%e %B %H:%M")` (Ubikit ileti dilinde); `cleaner-screenshot-age` yalnız `screenshots == true`; "Open notification settings" → `gnome-control-center notifications` (`spawn` ayarlar uygulamasında `language::restore_for_child`).

- [ ] **Step 1: Testleri yaz** — `confirm_for_permanent_lines` (Çöp, snap, autoremove satırları yalnız seçiliyken), `info_rows_have_no_checkbox` (saf `row_kind(item) -> RowKind`), `screenshot_row_hidden_without_g4`, search/client testleri.
- [ ] **Step 2–4:** başarısız gör → uygula → G-check(ubikit-settings).
- [ ] **Step 5: Commit** — `feat(settings): add the Cleaner page`

### Task 39: Eklenti — "Temizleyici" kartı ve hızlı panel görünümü

Dalga 8.7. §16.2 `cleaner`, §16.3.

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/cleaner-card.js`, `icons/ubikit-cleaner-symbolic.svg`
- Modify: `panel/app-mgmt-model.js` (`CleanerCardLogic`), `panel/tool-cards.js`, `panel/tools-model.js` (`'cleaner'` `'uninstaller'`'dan önce; son sıra D43 ile birebir), `launcher/launcher-model.js` (`RUN.cleaner = {kind: 'hosted', card: 'cleaner'}`; `dotOn` `phase == 'scanning'`), `stylesheet.css`
- Modify: `tests/extension/{app-mgmt-model,tools-model,launcher-model}.test.js`

**Interfaces:**
- `CleanerCardLogic.view(state)` → `idle`: "Scan your caches, logs and leftovers."; `scanning`: "Scanning…" + grup adı; `results`: `"%s found"` + en büyük 3 grup (ad · `formatSize`); `done`: `"%s moved to the Trash"`; otomatik açıksa `"Next cleanup: %s."`; düğmeler `idle|done` "Scan" → `scan {}`, `scanning` "Cancel" → `cancel {}`, `results` "Review…" → `[{openSettings: 'cleaner'}, {closeMenu: true}]`. Kart silme onayı sunmaz (D15).

- [ ] **Step 1: Testleri yaz** — `cleaner card phases and buttons`, `top three groups by size`, `review opens settings and closes`; `tools-model` son sıra `['clipboard', 'url', 'shelf', 'scratchpad', 'cleaning', 'launcher', 'cleaner', 'uninstaller', 'packages', 'updates', 'ports']`; `launcher-model` üç hosted öğe `ITEMS` sırasında (2, 9, 12), `cleaner` noktası tarama sürerken.
- [ ] **Step 2–4:** başarısız gör → uygula → E-check.
- [ ] **Step 5: Commit** — `feat(extension): add the Cleaner card and its quick panel view`

### Task 40: Kapanış — çeviri, paketleme, kabul yardımcıları ve kabul

Dalga 8.8. §19, §21.3/9–10, §21.6, §23, §25; D49. Tek başına koşar. `po/` yalnız bu görevindir. Steps 1–6 ajandır;
Step 7–10 kabuldür: (A) ajan yalıtılmış oturumda yapar, (B) gerçek oturumda **kullanıcı** yapar, ajan/koordinatör yalnız
salt okunur komut çıktısını ölçer.

**Files:**
- Modify: `po/POTFILES`, `po/tr.po`, `po/ubikit.pot`
- Modify: `crates/ubikitd/tests/dbus_appmgmt.rs` (§21.3/9–10)
- Modify: `packaging/install.sh`, `packaging/uninstall.sh`, `packaging/deb-assets.sh` (yalnız gerekirse), `crates/ubikitd/Cargo.toml` (`[package.metadata.deb]`), `README.md`
- Modify: `tests/tools/fixtures.sh`
- Create (git'e girmez): `.superpowers/sdd/phase8-acceptance.md`

**Interfaces:**
- `tests/tools/fixtures.sh` ekleri (§25 girişi): `ubk_pkg_snapshot` (`sha256sum /var/lib/dpkg/status`, `snap list --all`, `flatpak list` varsa → `$UBK_SNAP/ubk-pkg-*.txt`; `UBK_SNAP` varsayılanı `$XDG_RUNTIME_DIR`), `ubk_pkg_compare` (farkları basar; yoksa 0), `ubk_cleaner_home [HOME]` (yalnız `ubk-` önekli deneme öğeleri: `~/.cache/ubk-accept-cache/`, `~/.local/state/ubk-accept/x.log`, `Exec=/nonexistent/ubk-accept` olan `~/.config/autostart/ubk-accept-orphan.desktop`, `~/.local/share/applications/ubk-accept.desktop` + `~/Downloads/ubk-accept/run.sh`; var olan bir dosyanın üzerine yazmaz), `ubk_cleaner_home_list` (bu deneme yollarından hangilerinin hâlâ durduğunu listeler; hiçbirini silmez — silmek kullanıcının kararıdır). Süreç arayan her yardımcı `pgrep -x` yerine `pgrep -f <tam yol>` kullanır (15 bayt kuralı).
- Paketleme (§23): `recommends` += `gnome-system-monitor`; `extended-description` altı özelliği anar; `install.sh` yeni simgeleri eklentinin `icons/`'una kopyalar (dizin zaten kopyalanıyorsa değişiklik yok); `uninstall.sh --purge` `~/.local/state/ubikit/{cleaner,app-updates}.json`'u da siler. Yeni ikili, yeni hizmet dosyası yok.

- [ ] **Step 1: Gizlilik ve dışa aktarma D-Bus testleri** — `state_signals_carry_no_paths_names_or_queries` (§21.3/9: `dbus-monitor` yerine test kendi aboneliğiyle `FeatureStateChanged` gövdelerini toplar; tarama, arama (`"ubk-secret-query"`), süreç listesi sırasında hiçbir gövdede fikstür yolları, süreç adları, sorgu yok; her gövde ≤ 2 KB); `internal_actions_and_export` (§21.3/10: altı özelliğin `_` eylemleri dışarıdan `InvalidArgs`; `ExportSettings` 27 yeni anahtarı içerir, durum dosyalarını içermez; seçenek dışı `schedule`/`background-check`/`sort-column` içe aktarımı reddedilir). Run: D-check → PASS.
- [ ] **Step 2: POTFILES ve çıkarım** — `po/POTFILES`'a çeviri çağrısı içeren her yeni dosya (`grep -l "gettext\|ngettext\|pgettext\|n_(\|_(" <dosya>` ile doğrulanır; yoksa eklenmez). Run: `make pot && po/check-extraction.sh` → hata yok; `grep -c 'msgctxt "tool"' po/ubikit.pot` ≥ 4.
- [ ] **Step 3: Türkçe çeviri** — `msgmerge --update po/tr.po po/ubikit.pot`; her yeni msgid'e spec'in Türkçesi (§17 satır tabloları, §19 sözlük, §20, §12 metinleri, planın "İngilizce kaynak metinleri" tablosu); katalog: `Kill Process` → "Süreç Sonlandır", `Port Manager` → "Port Yöneticisi", `kill_process` ve `port_manager` açıklamaları §2'deki Türkçe; çoğullar `msgstr[0]`; bulanık girdi kalmaz; eski karşılıklar ("İşlemi Sonlandır", "Bağlantı Noktası Yöneticisi") `#~` olarak bile kalmaz. Run: `make check-po` → `tr: N translated messages.` ("untranslated"/"fuzzy" yok).
- [ ] **Step 4: Paketleme ve README** — Interfaces. Run: `sh -n packaging/install.sh && sh -n packaging/uninstall.sh && bash -n tests/tools/fixtures.sh && make deb` → paket üretilir; `dpkg-deb -f target/debian/ubikit_*.deb Recommends` `gnome-system-monitor` içerir. `uninstall.sh --purge` yalnız yalıtılmış `HOME`'da, `PATH` başında `systemctl`/`gnome-extensions`/`pkill` sapları ile denenir (Aşama 6 kabul 19 yöntemi; iki durum dosyası silinir, başka hiçbir yol); gerçek `HOME`'da asla.
- [ ] **Step 5: Tam denetim** — Run: `make check` → lint, `cargo test --workspace`, D-Bus testleri (`dbus_appmgmt` dahil), `make test-extension`, `make test-python`, `make check-po` geçer; `grep -rn 'used by Task' crates/` boş; `git status` yalnız bu görevin dosyaları.
- [ ] **Step 6: Commit** — `git add po/POTFILES po/tr.po po/ubikit.pot crates/ubikitd/tests/dbus_appmgmt.rs packaging/ crates/ubikitd/Cargo.toml README.md tests/tools/fixtures.sh`; `chore: translate, package and add acceptance helpers for Phase 8`
- [ ] **Step 7: Kabul (A) — ajan, yalıtılmış** — §25/1 (`make check` temiz, Step 5'in çıktısı), §25/2 (G1–G4 satırları spec §4 ve §27'de kanıtlı; `pk::{APPS_FILTER, ORIGIN, PREVIEW}`, `snapd::SNAP_WRITES`, `screenshots::SCREENSHOTS` kayıtla tutarlı — `grep`), §25/22 (otomatik temizlik: `tests/tools/isolated-bus.sh` içinde `target/release/ubikitd` gerçek portlarla, geçici `HOME` + `ubk_cleaner_home "$HOME"`; ad sahibinin pid'i doğrulanır; `schedule = daily`, saat 2 dk sonrası; zamanında yalnız deneme günlüğü + öksüz başlangıç öğesi geçici Çöp'te (`gio list trash:///` geçici oturumda), deneme önbelleği yerinde, Çöp boşaltılmadı, `pk`/snapd yazma isteği yok; bildirim çağrısı `UBIKIT_LOG=debug` günlüğünde). Sonuçlar ✓/✗ + kanıt satırıyla kabul kaydına.
- [ ] **Step 8: Kabul (B) — hazırlık (kullanıcı)** — `. tests/tools/fixtures.sh && ubk_dconf_snapshot && ubk_pkg_snapshot`; Çöp boş değilse kullanıcı karar verir (Aşama 6 kuralı, `ubk_trash_count`); **kullanıcı** `make install` + oturumu yeniler. Ajan bu adımı yapmaz.
- [ ] **Step 9: Kabul (B) — §25 maddeleri (kullanıcı; ajan ölçer)** — Kullanıcı (elle/göz): 3, 4, 5, 6, 7, 8 (gerçek uygulama kapatan/öldüren, D49), 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20 (gerçek Çöp'e taşıyan, D49), 21, 23 (Flatpak kuruluysa), 24, 27. Ajan/koordinatör yalnız salt okunur ölçer: `ubk_invoke`/`ubk_state`, `gsettings get`, `systemctl is-active`, `snap list --all`, `dpkg -l hello`, `gio list trash:///` (kullanıcının Çöp'ü yalnız listelenir), `pgrep -f`, `dbus-monitor --session "sender='io.github.furkan.Ubikit1'"` (5, 25, 26), `pidstat -p $(pgrep -x ubikitd) 60 1` (25), `journalctl --user -u ubikitd` (26). Madde 4'ün deneme sunucusu (`python3 -m http.server 8765`) ve 5'in `sh -c 'trap "" TERM; sleep 600'` deneme süreci kullanıcının terminalinde başlatılır. Her madde ✓/✗ + kanıt satırıyla kabul kaydına; başarısız madde → koordinatör sahibi görevin numarasıyla düzeltme görevi açar.
- [ ] **Step 10: Kabul (B) — kapanış (madde 28)** — `ubk_pkg_compare` yalnız bilinçli adımların (14, 21, 11) farklarını gösterir; `ubk_dconf_restore`; deneme dosyaları Çöp'ten yalnız kullanıcının onayıyla boşaltılır (kullanıcı kendisi). Sonuç kabul kaydına.

---

## Görev bağımlılıkları ve paralellik

**Varsayılan sıralıdır: aynı anda bir alt ajan** (D48; kullanıcının 2026-10-28 kuralı). Aşağıdaki "paralel aday" sütunu
yalnız kullanıcı **o parti için** açıkça onay verirse kullanılır (en çok 3; aynı crate'i aynı anda derleyen/sınayan iki görev
asla birlikte koşmaz); onay yoksa satırlar sırayla yürür. Her dalga ilgili crate testleri ve `make test-extension` temizken
kapanır; `make check` yalnız Görev 40'ta. Kapı görevleri dalgalarının ilk görevidir (D50).

| Görev | Başlık | Dalga | Önce bitmesi gerekenler | Paralel aday (onayla) | Yürüten |
|---|---|---|---|---|---|
| 1 | Yalıtılmış D-Bus koşucusu + yol haritası notu | 8.0 | — | — | ajan |
| 2 | Katalog | 8.0 | 1 | — | ajan |
| 3 | GSettings şemaları | 8.0 | 2 | — | ajan |
| 4 | Zamanlama + `.mo` | 8.0 | 3 (`lib.rs` sırası) | — | ajan |
| 5 | Süreç/soket çekirdeği | 8.0 | 4 (`lib.rs`) | — | ajan |
| 6 | `review` | 8.0 | 5 (`lib.rs`) | — | ajan |
| 7 | `apps/*` | 8.0 | 6 (`review::Critical`) | — | ajan |
| 8 | Süreç/birim/uygulama portları | 8.0 | 5, 7 | — | ajan |
| 9 | Paket portları | 8.0 | 8 | — | ajan |
| 10 | `/proc/net` + pidfd | 8.1 | 5, 8 | — | ajan |
| 11 | systemd birim portu | 8.1 | 8 | 14 | ajan |
| 12 | `proc_actions` + `port_manager` | 8.1 | 3, 9, 10, 11 | 14 | ajan |
| 13 | Ayarlar ortak + Port sayfası | 8.1 | 3, 12 (çekirdek düzenlemesi bitsin) | 14 | ajan |
| 14 | Eklenti modeli + port kartı | 8.1 | — (sözleşme §15.2) | 11, 13 | ajan |
| 15 | Uygulama dizini | 8.2 | 7, 8 | 14 | ajan |
| 16 | `kill_process` | 8.2 | 12, 15 | 17 (sözleşme §15.3) | ajan |
| 17 | Ayarlar: Süreç Sonlandır | 8.2 | 13 | 16 | ajan |
| 18 | **G1** | 8.3 | 9 | — (gerçek PackageKit; tek başına) | ajan + kullanıcı (göz) |
| 19 | **G2** | 8.3 | 18 | — | ajan + kullanıcı (göz) |
| 20 | apt metinleri + model | 8.3 | 18, 19 | — | ajan |
| 21 | PackageKit genişlemesi + Tools + SysFiles | 8.3 | 9, 19, 20 | — | ajan |
| 22 | **G3** | 8.3 (snap şeridi) | 9, 12 (`snapd.rs`) | — | ajan (§4.3/1, /4) + **kullanıcı (§4.3/2–3, elle)** |
| 23 | snapd istemcisi | 8.3 | 22 | — | ajan |
| 24 | Flatpak CLI | 8.3 | 9 | — | ajan |
| 25 | `pkg_job` + apt önizlemesi | 8.3 | 20, 21, 23, 24 | — | ajan |
| 26 | `app_updates` | 8.4 | 25, 15 | 28 (sözleşme §15.4) | ajan |
| 27 | Ayarlar: Uygulama Güncellemeleri | 8.4 | 17 (ayarlar şeridi), 26 (çekirdek düzenlemesi bitsin) | 28 | ajan |
| 28 | Eklenti: güncelleme kartı | 8.4 | 14 | 26, 27 | ajan |
| 29 | `package_manager` | 8.5 | 26 (`SharedFacts` yazarı) | 31 | ajan |
| 30 | Ayarlar: Paket Yöneticisi | 8.5 | 27 | 29, 31 | ajan |
| 31 | Eklenti: paket kartı + hosted | 8.5 | 28 | 29, 30 | ajan |
| 32 | `uninstaller` + `fs_walk` | 8.6 | 25, 15 | 34 | ajan |
| 33 | Ayarlar: Kaldırıcı + inceleme listesi | 8.6 | 30 | 32, 34 | ajan |
| 34 | Eklenti: kaldırıcı kartı + hosted | 8.6 | 31 | 32, 33 | ajan |
| 35 | **G4** | 8.7 | 4 (`mo`) | — | ajan (+ kullanıcı ölçüt 4, isteğe bağlı) |
| 36 | Temizleyici politikası + tarama | 8.7 | 35, 32 (`fs_walk`), 25 | 39 | ajan |
| 37 | Temizleme + otomatik temizlik | 8.7 | 36 | 38, 39 | ajan |
| 38 | Ayarlar: Temizleyici | 8.7 | 33 (`ReviewList`), 36 (çekirdek düzenlemesi bitsin) | 37, 39 | ajan |
| 39 | Eklenti: temizleyici kartı + hosted | 8.7 | 34 | 36, 37, 38 (en çok 3 birlikte) | ajan |
| 40 | Kapanış ve kabul | 8.8 | hepsi | — | ajan (1–7) + **kullanıcı (8–10)** |

**Sıra (varsayılan, tek ajan):** 1 → 2 → 3 → 4 → 5 → 6 → 7 → 8 → 9 → 10 → 11 → 12 → 13 → 14 → 15 → 16 → 17 → 18 → 19 →
20 → 21 → 22 → 23 → 24 → 25 → 26 → 27 → 28 → 29 → 30 → 31 → 32 → 33 → 34 → 35 → 36 → 37 → 38 → 39 → 40. G3'ün elle adımı
için kullanıcı yoksa Görev 22 `AppCenter` ile kapanır ve sıra sürer; kullanıcı sonra dener, `interactive` çıkarsa koordinatör
23 (yazma yolu), 25 (snap işleri), 26, 29, 32, 36–37 (snap yazmaları) için küçük bir izleyen görev açar (D50).

**Ayarlar şeridi kuralı:** `crates/ubikit-settings/src/{main,client,window,search}.rs` her ayarlar görevinde (13, 17, 27, 30,
33, 38) yalnız kendi bloğuyla değişir; bu altı görevden aynı anda en çok biri çalışır.

**Dosya sahipliği (paylaşılan dosyalar tek sahipli; sıralı sahipler soldan sağa):**

- `Makefile` → 1 → 2. `tests/tools/isolated-bus.sh`, `crates/ubikitd/tests/support/mod.rs` → 1 (sonrakiler yalnız kullanır). `tests/tools/fixtures.sh` → 40.
- `crates/ubikit-core/src/catalog.rs` → 2. `settings.rs`, `data/…gschema.xml`, `tests/schema_xml.rs`, `transfer.rs` → 3.
- `crates/ubikit-core/src/lib.rs` → 4 → 5 → 6 → 7 → 35. `monitor/procs.rs` → 5. `packages/mod.rs` → 9 → 12 → 18 → 20 → 23 → 24 → 26. `packages/snapd.rs` → 12 → 22 → 23. `packages/pk.rs` → 18 → 19. `packages/flatpak.rs` → 9 → 24. `cleaner/mod.rs` → 35 → 36.
- `crates/ubikitd/src/desktop/mod.rs`, `desktop/fake.rs`, `desktop/real.rs` → 8 → 9 → 10 → 11 → 15 → 21 → 23 → 24 (trait imzaları 8/9'dan sonra **değişmez**; yalnız gerçek uygulamalar bağlanır ve `used by Task` satırları silinir).
- `crates/ubikitd/src/metrics/{mod,procfs,fake}.rs` → 5 (procfs) → 10. `metrics/hub.rs` → 16. `testing.rs` → 8 → 10.
- `crates/ubikitd/src/features/mod.rs` → 8 → 10 → 12 → 15 → 16 → 25 → 26 → 29 → 32 → 36. `features/shared.rs` → 8 → 12 → 15. `features/test_support.rs` → 8 (sonrakiler kendi test modüllerinde yardımcı tanımlar). `features/cleaner.rs` → 36 → 37.
- `crates/ubikitd/src/features/package_installer.rs` → 21 (yalnız koşucu çağrısı). `crates/ubikitd/Cargo.toml` → 40.
- `crates/ubikitd/tests/dbus_api.rs` → 1. `crates/ubikitd/tests/dbus_appmgmt.rs` → 2 → 12 → 16 → 26 → 29 → 32 → 37 → 40 (her biri yalnız kendi testleri).
- `crates/ubikit-settings/src/{main,client,window,search}.rs` → 13 → 17 → 27 → 30 → 33 → 38. `i18n.rs` → 13. `app_mgmt/mod.rs` → 13 → 27 → 33. `app_mgmt/{columns,confirm,size}.rs` → 13; `job_banner.rs` → 27; `review_list.rs` → 33 (sonrakiler yalnız kullanır).
- `extension/…/panel/app-mgmt-model.js`, `panel/tool-cards.js`, `panel/tools-model.js`, `stylesheet.css`, `tests/extension/{app-mgmt-model,tools-model}.test.js` → 14 → 28 → 31 → 34 → 39 (her biri yalnız kendi sınıfı/satırı/seçici bloğu). `launcher/launcher-model.js`, `tests/extension/launcher-model.test.js` → 31 → 34 → 39. `icons/*` → oluşturan görev.
- `tests/vectors/review-may-trash.json` → 6; `leftover-match.json` → 7; `format-size.json` → 13 (14 yalnız okur); `unattended.json` → 26; `screenshot-names.json` → 35. `tests/fakes/flatpak` → 24. `tests/fixtures/cleaner-home.sh` → 36.
- `docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md` → 1. `docs/superpowers/specs/2026-11-28-ubikit-asama8-uygulama-yonetimi-design.md` → 18 (G1), 19 (G2), 22 (G3), 35 (G4); başka görev spec'i değiştirmez.
- `tools/proto/pk-probe.py` → 18 → 19; `snapd-auth.py` → 22; `g4-screenshots.sh` → 35.
- `po/`, `packaging/`, `README.md` → yalnız 40.

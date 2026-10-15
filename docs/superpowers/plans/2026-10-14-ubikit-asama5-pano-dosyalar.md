# Ubikit Aşama 5 (Pano/Dosyalar) Uygulama Planı

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `clipboard_files` grubundaki altı özelliği (`clipboard_history`, `paste_plain`, `url_cleaner`, `shelf`, `nautilus_cut_paste`, `package_installer`) Vorssaint davranışına en yakın biçimde uçtan uca kurulabilir hâle getirmek; Aşama 4'ü katalogda "Planlanmadı" olarak işaretlemek ve iki prototip kapısını (G1 çok MIME'lı pano, G2 sürüklerken açılan raf) kod yazılmadan önce kapatmak.

**Architecture:** Pano okuma/yazma, MIME sınıflandırma, sanal klavye ve hızlı pencere yalnızca GNOME Shell eklentisindedir (`clipboard/`, `history/`, `shelf/`); depolama, sınırlar, arama, hassas metin sezgisi, URL kuralları, otomatik temizleme kararı, Super+V devralma ve paket kurulumu `ubikit-core`'un saf fonksiyonları + `ubikitd` özellikleridir (yaklaşım A, D1). Büyük veri (görseller) D-Bus'a gömülmez, `$XDG_RUNTIME_DIR/ubikit/spool` üzerinden doğrulamalı geçer; masaüstü olayları (logind, ScreenSaver, Mutter, `toggle-message-tray`, PackageKit, bildirim eylemleri, raf etkinleştirme) `ubikitd::desktop` portlarının arkasındadır ve `UBIKIT_DESKTOP_FAKE=1` ile sahtelenir. Raf, D-Bus ile etkinleştirilen ayrı GTK4 süreci `ubikit-shelf`'tir; Dosyalar entegrasyonu tek dosyalık Nautilus Python eklentisidir; ayarlar uygulaması altı sayfa ve "Paket kur" penceresi kazanır.

**Tech Stack:** Aşama 2 yığını (Rust 1.85+ workspace, zbus 5.19, glib/gio 0.22, gtk4 0.11 `v4_14`, libadwaita 0.9 `v1_5`, serde/serde_json, thiserror 2, async-trait, async-channel 2, futures 0.3, tracing, gettext-rs 0.8, libc 0.2; GJS 1.80 ESM, ESLint 9) + **gdk-pixbuf 0.22** (`ubikitd`, görsel çevirme/küçük resim), yeni crate **`ubikit-shelf`** (gtk4 + libadwaita + zbus); Nautilus 4 API'li **python3-nautilus** eklentisi (Python 3.12, PyGObject); çalışma zamanı: PackageKit 1.2.8 (system bus), logind, `org.gnome.ScreenSaver`, `org.gnome.Mutter.DisplayConfig`, `org.freedesktop.Notifications`, `dpkg-deb`/`dpkg-query`/`dpkg`, `unsquashfs` (squashfs-tools).

**Spec:** `docs/superpowers/specs/2026-10-14-ubikit-asama5-pano-dosyalar-design.md` (bu planda `§n` o dokümanın bölümüdür). Davranış kaynağı: `docs/research/vorssaint-clipboard-files.md` (`R§n`). Stil referansı: `docs/superpowers/plans/2026-10-13-ubikit-asama2-sistem.md`.

## Global Constraints

Aşama 0–2'den (aynen geçerli):

- Hedef: Ubuntu 24.04 LTS, GNOME Shell 46.0, Mutter 14, Nautilus 46.4, Wayland (X11 en iyi çaba, test edilmez). `metadata.json` `shell-version` değişmez.
- Lisans GPL-3.0-or-later; yorum alabilen **her kaynak dosyanın ilk satırı** dile uygun yorumla `SPDX-License-Identifier: GPL-3.0-or-later` (Rust/JS `//`, Python/sh/Makefile/`.service.in` `#`, XML/CSS `<!-- -->`/`/* */`; `.py` dosyasında shebang yoksa ilk satır, varsa ikinci satır). JSON vektör dosyaları hariç.
- Kimlikler: uygulama `io.github.furkan.Ubikit`; D-Bus adı/arayüzü `io.github.furkan.Ubikit1`, nesne yolu `/io/github/furkan/Ubikit`; **yeni** raf uygulaması `io.github.furkan.Ubikit.Shelf`; eklenti UUID `ubikit@furkan.github.io`; gettext alanı `ubikit`; özellik şemaları `io.github.furkan.Ubikit.<id-kebab>` (`/io/github/furkan/Ubikit/features/<id-kebab>/`); kısayol anahtarları `ubikit-` önekli ve küresel benzersiz.
- Katalog ID'leri kalıcıdır; `installed-features` yalnızca `ubikitd` yazar; tek yazar kuralı: eklenti ayar **yazmaz** (yalnızca D-Bus eylemleri `set_recording`/`set_option`/`set_window_size` → daemon `ctx.set`), ayarlar uygulaması düz anahtarları doğrudan bağlar; daemon'un GNOME şemasına **tek** yazımı `org.gnome.shell.keybindings toggle-message-tray`'dir (§7.8).
- Eklenti ayar okumaz; tek istisnalar kısayol anahtarlarını `Main.wm.addKeybinding`'e vermek ve `…monitor` şemasını salt okumaktır. Eklentinin her tercihi özellik durum JSON'undan gelir (§15).
- D-Bus API sürümü **1** kalır (yalnızca eklemeler: altı özelliğin eylemleri, `GetCatalog`'da `planned`). `_` önekli eylemler yalnızca `Msg::Internal` ile gelir; dışarıdan `InvalidArgs("Bilinmeyen eylem: {}")`. Eksik/yanlış tipli argüman `InvalidArgs`, sayılar aralığa kırpılır; D-Bus'tan çıkan her hata metni oluşturulduğu yerde çevrilir.
- Servis tokio kullanmaz (GLib ana döngüsü + zbus `async-io`); runtime uzun işi `await` etmez; uzun işler `glib::spawn_future_local` + `_` iç eylemleri (`_image_ready`, `_save_done`, `_pk`, `_appimage`, `_session`, `_download`, `_notify_action`, `_autoclear`). **Tek iş parçacığı istisnası** görsel çözmedir: `gio::spawn_blocking` (D22).
- Yeni bağımlılık yalnızca `gdk-pixbuf = "0.22"` (workspace + `ubikitd`) ve yeni workspace üyesi `crates/ubikit-shelf`; SHA-256 `glib::Checksum`, UUID `glib::uuid_string_random()`; başka crate, URL ayrıştırıcı veya JS kütüphanesi eklenmez.
- Kaynak dil İngilizce; kullanıcıya görünen her dizgi çevrilebilir (Rust `gettext`/`ngettext`/statiklerde `n_()`, `{}` yer tutucuları `crate::i18n::fill`; JS `_()`/`ngettext()` + `%s`/`%d`; Python `_()`/`ngettext()`); §19 terim sözlüğü bağlayıcıdır; Türkçe çeviri **eksiksiz** olmalı ve `make check-po` geçmelidir.
- Ağ erişimi yok, telemetri yok; günlüklere ve hata iletilerine **pano/raf içeriği asla yazılmaz** (yalnızca tür, boyut, neden, kimlik); durum sinyalleri içerik taşımaz (tek istisna `latest.label`, ≤ 50 karakter + "…", yalnızca `topbar-preview = true`).
- PRIMARY seçimi asla okunmaz/kaydedilmez; otomatik temizleme CLIPBOARD ile birlikte PRIMARY'yi de boşaltır (D9). Ubikit'in kendi yazdığı pano kaynakları tamamen yok sayılır (D17).
- Commit mesajları İngilizce, Conventional Commits; her commit şu satırla biter: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Derleme bağımlılıkları kurulu; **uygulayıcı ajanlar `sudo`/`pkexec` çalıştırmaz**. `sudo apt install python3-nautilus`, `libfuse2t64`, polkit parolası, fiziksel uyandırma ve `sudo apt remove ubikit-test-pkg` adımlarını **kullanıcı** yapar; ajan yalnızca sonucu doğrular (§18, §25 "(elle)").

Aşama 5'e özgü sabitler (spec'ten birebir):

- Pano sınırları: `MAX_TEXT_CHARS = 1_000_000`; Shell metin okuma ≤ 4 MiB, `text/html` ≤ 64 KiB (URL temizleme için), dosya URI listesi ≤ 1 MiB ve `MAX_FILES = 100`; `MAX_RAW_IMAGE = 64 MiB`, `MAX_PNG = 16 MiB`, küçük resim ≤ 320×320; `TEXT_BUDGET = 64 MiB`, `STORE_CAP = 96 MiB`; pano okuma zaman aşımı 5 s (`Gio.Cancellable`).
- Zamanlar: geçmişten yapıştırma `popModal` → 120 ms → tuş; değiştirici bekleme 15 ms × en çok 100; düz yapıştırma geri yükleme 500 ms; yerel kip bağlama geri ekleme 150 ms; kayıt yazımı birleştirme 250 ms; hızlı pencere arama gecikmesi 60 ms, önizleme üzerine gelme 250 ms; URL kartı 150 ms; raf otomatik gizleme 5 s + 220 ms solma, `ubikit-shelf` boşta çıkış 60 s, hap genişleme 150 ms / küçülme 300 ms, sürükleme örnekleme 16 ms; spool artıkları 10 dk; İndirilenler kararlılığı 2 s (en çok 10 dk); iş sonucu durumda 10 dk; `--appimage-extract` 30 s.
- Raf sınırları: 200 yaprak, metin 200 000 karakter, yığın derinliği 4; kart 340×260 (en çok 340×420), hap 160×40, kutucuk 88×88. Sallama: 0,5 s pencere, ≥ 5 örnek, |dx| ≥ 6 px adımlı ≥ 3 yön değişimi, yatay yol > 220 px, kooldown 1 s (piksel × monitör ölçeği).
- Hızlı pencere: varsayılan 560×420, en küçük 560×300, önizleme +280×80, üstten ≥ 54 px; 50'şer sayfa (sona 5 satır kala), panel kartı 30'arlı ve en çok 260 px; `set_window_size` 560–4096 / 300–4096.
- Varsayılanlar ve aralıklar **§13 tablolarıdır** (ör. `save-history` **true** D3, `limit` 50 ∈ {0,20,50,100,250,500,1000,10000}, geçmiş kısayolu `['<Super>v']`, düz yapıştırma `['<Control><Shift>v']`, raf `['<Control><Alt><Super>d']`, `drop-zone-placement` `indicator|top-center`, `auto-clear-delay-seconds` 20 ∈ 5–3600, `topbar-preview-length` 20 ∈ 5–50); ön ayarlar değişmez (D10).
- Depolama: `~/.local/share/ubikit/` altı dizinler **0700**, dosyalar **0600**, atomik yazım (`<ad>.tmp-<pid>` → `fsync` → `rename` → dizin `fsync`), `O_NOFOLLOW` okuma, şifreleme yok (D7); bozuk kayıt `*.bad-<unix>` olarak kenara alınır (en çok 3). Paket yükleyicinin ürettikleri (`~/Applications`, `ubikit-appimage-*.desktop`, `~/.local/share/icons/ubikit-appimage/`) kaldırmada **asla** silinmez.
- Prototip kapıları: G1 sonucu `extension/ubikit@furkan.github.io/clipboard/source.js` sabitleriyle (`MULTI_MIME`, `CLEAR_BY_UNSET`, `FILES_MIMES`), G2 sonucu `ubikit_core::shelf::DND_SUPPORTED` ile kodlanır; ikisi de spec §4 ve §26'ya tek satırla yazılır. Kapı sonuçlanana kadar varsayılan F yolu / `dnd = "unsupported"`'tır. Prototip kodu `tools/proto/` altındadır, kurulmaz, `make check`'e girmez.
- Gerçek oturumda yapılan her iş (G1, G2, kabul) **dconf anlık görüntüsüyle başlar ve geri yüklemeyle biter**: `ubk_dconf_snapshot` / `ubk_dconf_restore` (`tests/clipboard/fixtures.sh`; o dosya yazılmadan önce eşdeğeri `dconf dump /org/gnome/shell/keybindings/ > $XDG_RUNTIME_DIR/ubk-dconf-keybindings.ini` ve `dconf dump /io/github/furkan/Ubikit/ > $XDG_RUNTIME_DIR/ubk-dconf-ubikit.ini`, geri yükleme `dconf reset -f <yol>` + `dconf load <yol> < <dosya>`).
- **Yalıtılmış testler:** otomatik testler özel D-Bus (`dbus-run-session`, `UBIKIT_TEST_BUS`), `GSETTINGS_BACKEND=memory` (süreçler arası kalıcılık gerekiyorsa `keyfile` + geçici `XDG_CONFIG_HOME`), geçici `HOME`/`XDG_DATA_HOME`/`XDG_STATE_HOME`/`XDG_CONFIG_HOME`/`XDG_RUNTIME_DIR`, gjs sahte panosu ve `UBIKIT_DESKTOP_FAKE=1` kullanır; gerçek panoya, gerçek dconf'a, gerçek PackageKit'e, kullanıcının `~/Downloads`'ına asla dokunmaz.
- **Ayarlar araması:** yeni her ayar satırı kararlı bir widget adı (`.name("<satır-kimliği>")`, §17.2–17.7 tablolarındaki kimlik) taşır ve `crates/ubikit-settings/src/search.rs` `ENTRIES`'e `SearchEntry {page, row, title, subtitle, keywords}` olarak eklenir (koşullu gizlenen satırlar dahil); `every_*` kayıt testleri altı sayfayı kapsar.
- **En çok 3 alt ajan aynı anda** çalışır (kullanıcı kuralı; daha fazlası Claude Code'u çökertiyor). Paralel görevler yalnızca kendi "Files" listesindeki yolları değiştirir; `git add` yalnızca kendi dosyalarıyla (asla `-A`/`.`); `.git/index.lock` hatasında 2 s bekleyip en çok 5 kez yeniden dener; komşu görevin dosyasındaki hatayı düzeltmez, raporlar; testleri kendi crate'iyle sınırlar (`cargo test -p <crate>`).
- **`po/` yalnızca son görevindir (Görev 23).** Önceki görevler `make check` yerine `cargo fmt --all --check`, ilgili crate'te `cargo clippy -p <crate> --all-targets -- -D warnings` + `cargo test -p <crate>`, gerekiyorsa `make test-extension` / `make test-python` çalıştırır; `po/`'da değişiklik olursa `git checkout -- po/` ile geri alır.
- Aşama 1–2 dersleri bağlayıcıdır: JS `replace` ikinci argümanı daima fonksiyon; saf JS modelleri (`*-model.js`, `classify.js`, `files.js`) hiçbir `gi://`/`resource:///` içe aktarmaz; GTK sayfaları alt öğelere yalnızca zayıf referans tutar, işleyici bağlandığı öğeyi yakalamaz, izleyiciler `destroy`'da durur; kullanıcı/sistem metni taşıyan `adw::ActionRow` başlığında `.use_markup(false)` `.title(..)`'dan önce; GNOME Shell 46 API'leri `gresource extract /usr/lib/gnome-shell/libshell-14.so` kaynaklarına karşı doğrulanır.

---

## Dosya yapısı

```
docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md   §3'e Aşama 4 bırakıldı notu (T2)
docs/superpowers/specs/2026-10-14-ubikit-asama5-pano-dosyalar-design.md  §4/§26 G1 (T1), G2 (T14) sonuç satırları

Cargo.toml / Cargo.lock                     + gdk-pixbuf (T3); + crates/ubikit-shelf üyesi (T16)
Makefile                                    test-python + pot Python adımı (T21); dbus_clipboard testi (T22)
data/io.github.furkan.Ubikit.gschema.xml    altı yeni özellik şeması (T2)
data/io.github.furkan.Ubikit.Shelf.service.in   ubikit-shelf D-Bus aktivasyonu (T15)
data/nautilus/ubikit-nautilus.py            Nautilus Python eklentisi: menüler, PNG yapıştırma, Rafa ekle, Ubikit ile kur (T21)

crates/ubikit-core/src/
  lib.rs                                    + text, unique_name, clipboard, url_clean, shelf, packages modülleri (T3)
  catalog.rs                                DROPPED_PHASES, Entry::planned, altı girdinin meta verisi (T2); G2 yedeği (T14); implemented (T22)
  runtime.rs                                GetCatalog JSON'unda "planned" (T2)
  settings.rs                               yeni anahtar sabitleri, schema_defaults, u32_range, str_choices, json_shape (T2)
  transfer.rs                               anahtar sayısı testleri (T2)
  text.rs                                   fold (search.rs'ten taşınır) + fold_with_map (T3)
  unique_name.rs                            "ad.png" → "ad 2.png"… (T3)
  url_clean.rs                              clean, Rules, yerleşik tablolar, site_key, validate_name, can_rewrite_html, rule_groups (T4)
  clipboard/mod.rs                          ItemKind, sınır sabitleri, LIMIT_CHOICES (T3 iskelet, T6)
  clipboard/prefs.rs                        HistoryPrefs::read (T6)
  clipboard/store.rs                        HistoryStore: record/dedupe/pin/move/delete/edit/clear_unpinned/use/retained (T6)
  clipboard/persist.rs                      history.json biçimi, toleranslı okuma, boyut tahmini, atomik yazım (T6)
  clipboard/search.rs                       rank + highlight_segments (T6)
  clipboard/sensitive.rs                    looks_sensitive (T6)
  clipboard/preview.rs                      liste önizlemesi, renk, üst bar kısaltması, JSON girintileme (T6)
  clipboard/batch.rs                        toplu yapıştırma yükü (T6)
  clipboard/autoclear.rs                    AutoClear durum makinesi (T7)
  clipboard/keybinding.rs                   TakeoverPlan: devralma / geri verme, hızlandırıcı normalleştirme (T7)
  clipboard/paste_rules.rs                  app_key (T6) + yerleşik/kullanıcı düz yapıştırma kuralları (T13)
  shelf/mod.rs                              ShelfStore, DND_SUPPORTED, başlık/ipucu (T3 iskelet, T14 sabit, T15)
  shelf/prefs.rs  shelf/persist.rs          ShelfPrefs::read, items.json (T15)
  packages/mod.rs  deb.rs  appimage.rs  downloads.rs   .deb meta verisi, AppImage ELF/squashfs/.desktop, aday süzgeci (T18)
crates/ubikit-core/tests/schema_xml.rs      yeni şemalar + <choices> (T2)

crates/ubikitd/
  Cargo.toml                                + gdk-pixbuf (T3); [package.metadata.deb] eklemeleri (T23)
  src/main.rs                               mod desktop (T3); --restore-keybindings (T7); bağlama (T22)
  src/app.rs  src/testing.rs                desk_* Testing işlemleri yönlendirmesi (T3)
  src/metrics/notify.rs                     FdoNotifier eylemli bildirim + ActionInvoked aboneliği (T3)
  src/desktop/mod.rs                        portlar: WallClock, SessionEvents, ForeignKeybindings, PackageKit, ActionNotifier, DesktopLauncher, ShelfApp, EnvProbe, Post; Desktop demeti (T3)
  src/desktop/fake.rs                       FakeDesktop + sahte duvar saati/zamanlayıcı + desk_* işlemleri (T3)
  src/desktop/spool.rs                      doğrulamalı spool okuma + süpürme (T3)
  src/desktop/images.rs                     gdk-pixbuf PNG çevirme, küçük resim, SHA-256 (T3)
  src/desktop/real.rs                       WallClock/EnvProbe/DesktopLauncher/ShelfApp gerçekleri (T3)
  src/desktop/logind.rs  screensaver.rs     PrepareForSleep, ActiveChanged, PowerSaveMode (T7)
  src/desktop/keybindings.rs                gio::Settings toggle-message-tray oku/yaz (T7)
  src/desktop/packagekit.rs                 CreateTransaction/SetHints/InstallFiles/Cancel + sinyaller (T19)
  src/features/mod.rs                       altı özelliğin pub mod satırları (T3); all() kaydı (T22)
  src/features/url_cleaner.rs               (T4)
  src/features/clipboard_history.rs         (T8)
  src/features/paste_plain.rs               (T13)
  src/features/shelf.rs                     (T15)
  src/features/nautilus_cut_paste.rs        (T21)
  src/features/package_installer.rs  downloads.rs  appimage_install.rs   (T19)
  tests/dbus_clipboard.rs                   altı özelliğin D-Bus entegrasyon testleri (T22)

crates/ubikit-shelf/                        yeni crate: main.rs, window.rs, tiles.rs, dnd.rs, client.rs, style.css (T16)

crates/ubikit-settings/src/
  main.rs  client.rs  window.rs  search.rs  yönlendirme + has_page + ENTRIES (her ayarlar görevi kendi bloğunu ekler)
  hub.rs  labels.rs                         "Planlanmadı" rozeti (T2)
  url_cleaner.rs                            URL Temizle sayfası (T4)
  app_picker.rs  shortcut_conflicts.rs      uygulama seçici, GNOME kısayol çakışması (T12)
  shortcut_row.rs                           çakışma uyarısı (T12)
  clipboard_history.rs                      Pano Geçmişi sayfası (T12)
  paste_plain.rs                            Düz Metin Olarak Yapıştır sayfası (T13)
  shelf.rs                                  Raf sayfası (T17)
  package_installer.rs  install_package.rs  request.rs   Paket Yükleyici sayfası, "Paket kur" penceresi, Request::InstallPackage (T20)
  nautilus_cut_paste.rs                     Dosyalar Kısayolları sayfası (T21)

extension/ubikit@furkan.github.io/
  extension.js                              ClipboardCore (T5), ShelfShell (T17) yaşam döngüsü
  clipboard/source.js                       G1 sabitleri (T1); MultiSource, writeClipboard, clearSelections (T5)
  clipboard/classify.js  files.js  spool.js  watcher.js  core.js   (T5)
  clipboard/paster.js                       Paster: hedef, değiştirici bekleme, sanal tuş, geçmişten yapıştırma (T9); pastePlain (T13)
  clipboard/paste-model.js                  appKey, TERMINAL_KEYS, pasteKey (T9); resolveRule, htmlToText, mediaTextIsFallback (T13)
  history/quick-window.js  quick-model.js  widgets.js   (T10)
  panel/tools-model.js  clipboard-card.js  url-card.js  topbar-extras.js   (T11; topbar raf düğmesi T17)
  panel/shelf-card.js                       (T17)
  panel/indicator.js                        Araçlar sekmesi kartları + üst bar ekleri (T11, T17)
  panel/model.js  shortcuts.js              üç yeni kısayol, shortcut_ready, kipler, suspend (T9)
  shelf/shelf-shell.js  drag-model.js       (T17)
  icons/ubikit-clipboard-symbolic.svg  ubikit-link-clean-symbolic.svg (T11); ubikit-shelf-symbolic.svg (T17)
  stylesheet.css                            .ubikit-quick-*/.ubikit-clip-* (T10), .ubikit-topbar-preview + kartlar (T11), .ubikit-shelf-* (T17)

tools/proto/multi-mime@ubikit/              G1 prototip eklentisi (T1)
tools/proto/shelf-dnd/  tools/proto/dnd-probe@ubikit/   G2 prototipleri (T14)
tests/clipboard/clip.py                     GTK4 pano yazma/okuma aracı (T1)
tests/clipboard/fixtures.sh                 ubk_* kabul yardımcıları (T23)
tests/extension/{classify,files,watcher,source}.test.js     (T5)
tests/extension/{paste-model,paster,shortcuts}.test.js      (T9; paste-model/paster T13 genişletir)
tests/extension/quick-model.test.js                         (T10)
tests/extension/tools-model.test.js                         (T11)
tests/extension/drag-model.test.js                          (T17)
tests/extension/fake-clipboard.js           FakeSelection, FakeClient, sahte saat/klavye (T5; T9 genişletir)
tests/nautilus/test_ubikit_nautilus.py      (T21)
tests/packages/make-test-deb.sh  make-test-appimage.sh   (T18)
tests/vectors/unique-names.json             (T3)
tests/vectors/url-clean.json                (T4)
tests/vectors/clipboard-mime.json           (T5)
tests/vectors/clipboard-sensitive.json  clipboard-search.json  clipboard-app-keys.json   (T6)
tests/vectors/shelf-shake.json              (T17)
packaging/install.sh  uninstall.sh  deb-assets.sh  debian/postrm   (T23)
po/POTFILES  po/tr.po  po/ubikit.pot  po/check-extraction.sh   (yalnızca T23: yeni dosyalar, Python denetimi, eksiksiz Türkçe)
```

---

## Görevler

### Task 1: G1 prototip kapısı — çok MIME'lı pano sahipliği

GNOME 46'da GJS `Meta.SelectionSource` alt sınıfıyla çok MIME'lı kaynağın çalışıp çalışmadığını geçici bir eklentiyle
gerçek oturumda ölçer (§4.1 ölçütleri 1–7) ve sonucu kalıcı sabitlere çevirir. Aşama 5'in **ilk görevidir** ve tek
başına çalışır; Görev 5, 9, 10 ve 13 (düz yapıştırma geri yüklemesi, toplu yapıştırma, ayar alt yazısı) bu görevin "G1 sonucu" satırına
göre S veya F yolunu uygular. Görsel ölçütler (2, 4) kullanıcıya gösterilir; dconf anlık görüntüsüyle başlar/biter (§25).

**Files:**
- Create: `tools/proto/multi-mime@ubikit/metadata.json`, `tools/proto/multi-mime@ubikit/extension.js` (kurulmaz)
- Create: `tests/clipboard/clip.py` (GTK4, `make check` dışı; §22.6)
- Create: `extension/ubikit@furkan.github.io/clipboard/source.js` (yalnızca SPDX + G1 sabit bloğu; gövdeyi Görev 5 yazar)
- Modify: `docs/superpowers/specs/2026-10-14-ubikit-asama5-pano-dosyalar-design.md` (§4.1 sonuna ve §26 "Prototip sonuçları"na "G1 sonucu: başarılı|başarısız — kanıt: …")

**Interfaces:**
- Consumes: —
- Produces (`clipboard/source.js`, değerleri ölçüm belirler):
  - `export const MULTI_MIME = true | false;` (ölçüt 1–5'in hepsi geçerse `true`)
  - `export const CLEAR_BY_UNSET = true | false;` (ölçüt 6: `selection.set_owner(type, null)` panoyu boşaltıyor mu; `false` → boş `text/plain;charset=utf-8` kendi kaynağıyla temizleme)
  - `export const FILES_MIMES = [...]` — S: `['x-special/gnome-copied-files', 'text/uri-list', 'text/plain;charset=utf-8']`; F: ölçüt 7'de Nautilus'un kabul ettiği tek MIME (ikisi de olursa `['x-special/gnome-copied-files']`)
- Produces (`tests/clipboard/clip.py` CLI): `--text TEXT`, `--html HTML TEXT`, `--png FILE`, `--files PATH...`, `--secret TEXT` (`x-kde-passwordManagerHint: secret` + metin), `--read` → stdout tek satır JSON `{"mimes": [s], "text": s|null, "html": s|null}`; pencere odak alınca yazar/okur, başka sahip gelince veya 30 s sonra çıkar; çıkış kodu 0/1.
- Produces (metin): spec §4.1 ve §26'da `G1 sonucu: başarılı — kanıt: <ölçüt 1–7 özetleri>` veya `G1 sonucu: başarısız — kanıt: …`; ölçüt 6 ve 7'nin gözlemleri aynı satırda.

<!-- BODY: Task 1 -->

### Task 2: Katalog, şemalar, "Planlanmadı" rozeti ve yol haritası notu

Aşama 4'ün bırakıldığını kataloğa (`DROPPED_PHASES`, `planned`) ve hub'a ("Planlanmadı" rozeti) işler, Aşama 0
spec'inin §3'üne karar notunu ekler (§2); altı özelliğin katalog meta verisini (§3 tablosu; `implemented` bu görevde
**değişmez**, Görev 22 açar) ve altı GSettings şemasını tüm anahtarlarıyla (§13) ekler. Görev 3 ile paralel çalışır.

**Files:**
- Modify: `crates/ubikit-core/src/catalog.rs` (`DROPPED_PHASES`, `Entry::planned`, altı girdinin `side`/`energy`/`permissions`/`support`/`panel_tab`/ad/açıklama; testler `phase_four_is_not_planned`, `clipboard_entries_match_phase_five`)
- Modify: `crates/ubikit-core/src/runtime.rs` (`GetCatalog` JSON'unda `"planned"`, ~:404; test)
- Modify: `crates/ubikit-core/src/settings.rs` (sabitler, `schema_defaults`, `u32_range`, `str_choices`, `json_shape`, testler)
- Modify: `crates/ubikit-core/src/transfer.rs` ve `crates/ubikitd/tests/dbus_api.rs` (anahtar sayısı beklentileri; yeni toplam = mevcut + 19 + 3 + 5 + 10 + 1 + 3 = mevcut + 41)
- Modify: `crates/ubikit-core/tests/schema_xml.rs` (altı şema, `drop-zone-placement` `<choices>`)
- Modify: `data/io.github.furkan.Ubikit.gschema.xml` (altı şema)
- Modify: `crates/ubikit-settings/src/hub.rs`, `crates/ubikit-settings/src/labels.rs`
- Modify: `docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md` (§3'e tek satır: "2026-10-14: Aşama 4 yapılmayacak; sıra 5 → 3 → 6 → 7 → 8 → 9 → 10.")

**Interfaces:**
- Consumes: mevcut `catalog::{CATALOG, Entry, find, schema_id}`, `settings::{SettingValue, JsonShape}`.
- Produces (`ubikit_core::catalog`): `pub const DROPPED_PHASES: &[u8] = &[4];` `impl Entry { pub fn planned(&self) -> bool }` (`!DROPPED_PHASES.contains(&self.phase)`); `paste_plain`/`url_cleaner` `Side::Both`; `url_cleaner` `panel_tab = Some(PanelTab::Tools)`; `package_installer` `permissions = &[Permission::Polkit]`, `support = Partial`; `nautilus_cut_paste` `Side::Daemon`, `Support::Partial`; `shelf` `Energy::Pointer`, `Support::Full`.
- Produces (GetCatalog JSON): her özellikte `"planned": bool`.
- Produces (`ubikit_core::settings`, şema kimlikleri `catalog::schema_id("<id>")`):
  - `clipboard_history`: `CH_SAVE_HISTORY="save-history"`, `CH_LIMIT="limit"`, `CH_SKIP_SENSITIVE="skip-sensitive"`, `CH_INCLUDE_IMAGES_FILES="include-images-files"`, `CH_IGNORED_APPS="ignored-apps"`, `CH_SHORTCUT_ENABLED="shortcut-enabled"`, `CH_SHORTCUT="ubikit-clipboard-history-shortcut"`, `CH_QUICK_PREVIEW="quick-preview"`, `CH_WINDOW_WIDTH="window-width"`, `CH_WINDOW_HEIGHT="window-height"`, `CH_TOPBAR_PREVIEW="topbar-preview"`, `CH_TOPBAR_PREVIEW_LENGTH="topbar-preview-length"`, `CH_SHOW_IN_PANEL="show-in-panel"`, `CH_AUTO_CLEAR_DELAY="auto-clear-delay"`, `CH_AUTO_CLEAR_DELAY_SECONDS="auto-clear-delay-seconds"`, `CH_AUTO_CLEAR_ON_SLEEP="auto-clear-on-sleep"`, `CH_AUTO_CLEAR_ON_SCREEN_OFF="auto-clear-on-screen-off"`, `CH_AUTO_CLEAR_ON_LOCK="auto-clear-on-lock"` (+ `enabled`)
  - `paste_plain`: `PP_SHORTCUT="ubikit-paste-plain-shortcut"`, `PP_APP_RULES="app-rules"`
  - `url_cleaner`: `UC_SHOW_IN_PANEL="show-in-panel"`, `UC_CUSTOM_PARAMETERS="custom-parameters"`, `UC_SITE_PARAMETERS="site-parameters"`, `UC_DISABLED_PARAMETERS="disabled-parameters"`
  - `shelf`: `SH_SHORTCUT_ENABLED="shortcut-enabled"`, `SH_SHORTCUT="ubikit-shelf-shortcut"`, `SH_SHAKE_TO_OPEN="shake-to-open"`, `SH_DROP_ZONE="drop-zone"`, `SH_DROP_ZONE_PLACEMENT="drop-zone-placement"`, `SH_EXCLUDED_APPS="excluded-apps"`, `SH_REMOVE_AFTER_DROP="remove-after-drop"`, `SH_CLOSE_AFTER_DROP="close-after-drop"`, `SH_CLEAR_ON_CLOSE="clear-on-close"`
  - `package_installer`: `PI_WATCH_DOWNLOADS="watch-downloads"`, `PI_TRASH_AFTER_INSTALL="trash-after-install"`; `nautilus_cut_paste` yalnızca `enabled`
  - Varsayılanlar §13 tablolarıdır; `u32_range`: `limit` (0, 10000), `window-width` (0, 4096), `window-height` (0, 4096), `topbar-preview-length` (5, 50), `auto-clear-delay-seconds` (5, 3600); `str_choices(shelf, "drop-zone-placement") = &["indicator", "top-center"]`; `json_shape(paste-plain, "app-rules") = Some(JsonShape::Object)`.
- Produces (`ubikit-settings`): `labels::unplanned() -> String` (`gettext("Not planned")`); hub satırı `implemented = false ∧ planned = false` → `dim-label` rozet, anahtar yok, satır duyarlı.

<!-- BODY: Task 2 -->

### Task 3: Çekirdek yardımcıları ve masaüstü portları — text, unique_name, iskeletler, FakeDesktop, spool, görseller

`text::fold`'u ayarlar aramasından çekirdeğe taşır ve `fold_with_map`'i ekler; `unique_name`'i ortak vektörlerle
yazar; Aşama 5'in tüm çekirdek ve daemon modül iskeletlerini açar; `ubikitd::desktop` portlarını, `FakeDesktop`'u
(`Testing` `desk_*` işlemleri, §15.8), doğrulamalı spool'u (§5.6) ve gdk-pixbuf görsel hattını (§7.2, D13, D22) kurar.
Görev 2 ile paralel; sonraki bütün Rust görevleri bu iskeletlere yazar.

**Files:**
- Modify: `Cargo.toml` (`gdk-pixbuf = "0.22"`), `crates/ubikitd/Cargo.toml` (`gdk-pixbuf.workspace = true`), `Cargo.lock`
- Modify: `crates/ubikit-core/src/lib.rs` (`pub mod clipboard; packages; shelf; text; unique_name; url_clean;`)
- Create: `crates/ubikit-core/src/text.rs`, `crates/ubikit-core/src/unique_name.rs`, `tests/vectors/unique-names.json`
- Modify: `crates/ubikit-settings/src/search.rs` (`fold` → `use ubikit_core::text::fold`; testleri `text.rs`'e taşınır)
- Create (iskelet: SPDX + `//!` satırı; `mod.rs`'ler `pub mod` satırlarıyla): `crates/ubikit-core/src/url_clean.rs`, `clipboard/{mod,prefs,store,persist,search,sensitive,preview,batch,autoclear,keybinding,paste_rules}.rs`, `shelf/{mod,prefs,persist}.rs`, `packages/{mod,deb,appimage,downloads}.rs`
- Create (iskelet): `crates/ubikitd/src/features/{url_cleaner,clipboard_history,paste_plain,shelf,nautilus_cut_paste,package_installer,downloads,appimage_install}.rs`, `crates/ubikitd/src/desktop/{logind,screensaver,keybindings,packagekit}.rs`
- Modify: `crates/ubikitd/src/features/mod.rs` (yalnızca `pub mod` satırları), `crates/ubikitd/src/main.rs` (`mod desktop;`)
- Create: `crates/ubikitd/src/desktop/{mod,fake,spool,images,real}.rs`
- Modify: `crates/ubikitd/src/metrics/notify.rs` (`FdoNotifier`'a `ActionNotifier` uygulaması)
- Modify: `crates/ubikitd/src/testing.rs`, `crates/ubikitd/src/app.rs` (`desk_*` yönlendirme, `Calls()` birleşimi; `Testing` masaüstü sahtesi etkinken de kaydedilir)

**Interfaces:**
- Consumes: `crate::metrics::{Ticker, TickHandle, Notifier}`, `crate::app::Msg::Internal {feature, action, args}`, `crate::launcher::{settings_args, open_settings}`.
- Produces (`ubikit_core::text`): `pub fn fold(text: &str) -> String` (davranış değişmez); `pub fn fold_with_map(text: &str) -> (String, Vec<usize>)` — `map[i]` katlanmış metnin `i`. baytının özgün bayt ofseti, `map.len() == folded.len() + 1`.
- Produces (`ubikit_core::unique_name`): `pub fn unique_name<S: AsRef<str>>(existing: &[S], name: &str) -> String` ("ad.png" → "ad 2.png" → "ad 3.png"; uzantısız; çok noktalıda son uzantı). Vektör biçimi: `[{"existing": [s], "name": s, "expected": s}]`.
- Produces (`ubikitd::desktop`):
  - `pub trait WallClock { fn now(&self) -> f64; }` (UNIX saniyesi)
  - `pub enum SessionEvent { Sleep, Resume, Lock, Unlock, ScreenOff, ScreenOn }` (`as_str`: `"sleep"|"resume"|"lock"|"unlock"|"screen_off"|"screen_on"`); `pub struct SessionWants { pub sleep: bool, pub lock: bool, pub screen: bool }`; `pub trait SessionEvents { fn watch(&self, wants: SessionWants, sink: Rc<dyn Fn(SessionEvent)>) -> WatchHandle; }`
  - `pub trait ForeignKeybindings { fn get(&self) -> Result<Vec<String>, String>; fn set(&self, value: &[String]) -> Result<(), String>; }` (yalnızca `toggle-message-tray`)
  - `pub enum PkEvent { Percentage(u32), Authorizing, Error { code: String, details: String }, Finished { success: bool } }`; `#[async_trait(?Send)] pub trait PackageKit { async fn available(&self) -> bool; async fn install_file(&self, path: &Path, hints: &[String], events: Rc<dyn Fn(PkEvent)>) -> Result<(), String>; fn cancel(&self); }`
  - `#[async_trait(?Send)] pub trait ActionNotifier { async fn notify_actions(&self, title: &str, body: &str, actions: &[(&str, &str)]) -> Result<u32, String>; fn on_action(&self, sink: Rc<dyn Fn(u32, String)>) -> WatchHandle; }`
  - `pub trait DesktopLauncher { fn install_package_window(&self, path: &Path) -> Result<(), String>; fn trash(&self, path: &Path) -> Result<(), String>; fn launch_desktop_file(&self, path: &Path) -> Result<(), String>; }`
  - `#[async_trait(?Send)] pub trait ShelfApp { async fn activate(&self, action: &str, param: Option<(String, i32, i32)>) -> Result<(), String>; }` (`org.freedesktop.Application.ActivateAction` → `io.github.furkan.Ubikit.Shelf`, `/io/github/furkan/Ubikit/Shelf`)
  - `pub trait EnvProbe { fn packagekit(&self) -> bool; fn unsquashfs(&self) -> bool; fn fuse2(&self) -> bool; fn userns_restricted(&self) -> bool; fn python_nautilus(&self) -> bool; }`
  - `pub trait Post { fn post(&self, action: &'static str, args: Value); }`, `pub struct ChannelPost` (`new(tx: async_channel::Sender<Msg>, feature: &'static str)`), `pub struct WatchHandle` (düşünce bağlantıyı keser; `WatchHandle::none()`, `WatchHandle::new(impl FnOnce())`)
  - `pub struct Desktop { pub clock: Rc<dyn WallClock>, pub timers: Rc<dyn Ticker>, pub session: Rc<dyn SessionEvents>, pub keybindings: Rc<dyn ForeignKeybindings>, pub packagekit: Rc<dyn PackageKit>, pub notifier: Rc<dyn ActionNotifier>, pub launcher: Rc<dyn DesktopLauncher>, pub shelf_app: Rc<dyn ShelfApp>, pub env: Rc<dyn EnvProbe> }`; `pub fn desktop_from_env(conn: &zbus::Connection) -> (Rc<Desktop>, Option<Rc<FakeDesktop>>)` gerçek portlar için Görev 7 (`session`, `keybindings`) ve Görev 19 (`packagekit`) tamamlanana kadar `real.rs`'teki `Unavailable*` uygulamalarını kullanır; Görev 22 son hâli bağlar.
  - `desktop::fake::FakeDesktop`: tüm portları uygular; `pub fn apply(&self, op: &Value) -> Result<(), String>` (§15.8 işlemleri: `desk_wall {unix}`, `desk_advance {ms}`, `desk_session {event}`, `desk_keybindings {value}`, `desk_pk {script}`, `desk_pk_available {value}`, `desk_notify_action {id, action}`, `desk_env {fuse2, userns_restricted, unsquashfs, python_nautilus}`); `pub fn calls(&self) -> Vec<Value>` kayıt biçimleri: `{"call":"notify","id":u,"title":s,"body":s,"actions":[[id,label]]}`, `{"call":"keybindings_set","value":[s]}`, `{"call":"pk_install","path":s,"hints":[s]}`, `{"call":"pk_cancel"}`, `{"call":"shelf_activate","action":s,"param":[s,i,i]|null}`, `{"call":"install_package_window","path":s}`, `{"call":"trash","path":s}`, `{"call":"launch_desktop_file","path":s}`; sahte `Ticker` sahte duvar saatine bağlıdır. Sahte yokken `desk_*` → `InvalidArgs`.
  - `desktop::spool`: `pub const SPOOL_TTL: Duration = 600 s`; `pub enum SpoolError { BadName, NotRegular, WrongOwner, Linked, TooLarge, Io(String) }`; `pub struct Spool { dir: PathBuf }` (`Spool::from_env()` = `$XDG_RUNTIME_DIR/ubikit/spool`, `Spool::new(dir)`); `pub fn take(&self, uuid: &str, max: u64) -> Result<Vec<u8>, SpoolError>` (ad regex'i §5.6, `O_RDONLY|O_NOFOLLOW|O_CLOEXEC`, `fstat` sahibi/`nlink == 1`/boyut, **her durumda** siler); `pub fn sweep(&self)`.
  - `desktop::images`: `pub struct ProcessedImage { pub png: Vec<u8>, pub thumb_png: Vec<u8>, pub width: u32, pub height: u32, pub sha256: String }`; `pub enum ImageError { Undecodable, TooLarge }`; `pub fn process(bytes: &[u8], mime: &str, max_png: usize) -> Result<ProcessedImage, ImageError>` (PNG değilse çevirir; küçük resim ≤ 320×320); `pub async fn process_blocking(bytes: Vec<u8>, mime: String, max_png: usize) -> Result<ProcessedImage, ImageError>` (`gio::spawn_blocking`).

<!-- BODY: Task 3 -->

### Task 4: URL temizleme — çekirdek, daemon özelliği ve ayarlar sayfası

Vorssaint `URLCleaning.clean` algoritmasını, yerleşik tabloları (31 genel ad + `utm_*`, 10 site), fark tabanlı
kullanıcı kurallarını ve HTML yeniden yazma koşulunu birebir uygular (§9.2–9.4, R§7); `url_cleaner` daemon özelliğini
(`clean`, durum §15.3) ve "URL Temizle" ayarlar sayfasını (§17.4) yazar. Kayıt (`all()`) Görev 22'dedir.

**Files:**
- Modify: `crates/ubikit-core/src/url_clean.rs`; Create: `tests/vectors/url-clean.json`
- Modify: `crates/ubikitd/src/features/url_cleaner.rs`
- Create: `crates/ubikit-settings/src/url_cleaner.rs`
- Modify: `crates/ubikit-settings/src/{main,client,window,search}.rs` (yalnızca `url_cleaner` bloğu: `mod`, `has_page`, yönlendirme, `ENTRIES` satırları `url-cleaner-*`)

**Interfaces:**
- Consumes: `settings::{UC_*}`, `catalog::schema_id("url_cleaner")`, `feature::{Feature, FeatureCtx, InvokeError}`.
- Produces (`ubikit_core::url_clean`):
  - `pub const BUILTIN_GLOBAL: &[&str]` (31 ad), `pub const UTM_PREFIX_RULE: &str = "utm_*"`, `pub const BUILTIN_SITES: &[(&str, &[&str])]` (10 site anahtarı)
  - `pub struct Rules { .. }`: `Rules::builtin()`, `Rules::from_lists(custom: &[String], site: &[String], disabled: &[String]) -> Rules`, `Rules::from_settings(b: &dyn SettingsBackend) -> Rules` (Aşama 2 §5.3 temizleme kuralı, `warn` bir kez), `fn counts(&self) -> (usize, usize)` (`rule_counts.global`, `.sites`)
  - `pub struct Cleaned { pub url: String, pub removed: Vec<String> }`; `pub fn clean(text: &str, rules: &Rules) -> Option<Cleaned>` (`None` = URL değil; `removed` boşsa değişmemiş)
  - `pub enum Outcome { NotAUrl, Unchanged, Rewritten, Removed }` + `fn as_str(&self) -> &'static str` (`"not_a_url"|"unchanged"|"rewritten"|"removed"`); `pub fn outcome(text: &str, rules: &Rules) -> (Outcome, Option<Cleaned>)`
  - `pub fn can_rewrite_html(html: &str, original: &str, cleaned: &str) -> bool`; `pub fn site_key(input: &str) -> Option<String>`; `pub fn validate_name(input: &str) -> Option<String>`
  - `pub struct RuleName { pub name: String, pub builtin: bool, pub enabled: bool }`; `pub struct RuleGroup { pub site: Option<String>, pub names: Vec<RuleName> }`; `pub fn rule_groups(rules: &Rules) -> Vec<RuleGroup>` (önce "Tüm siteler", `utm_*` önce)
- Produces (`ubikitd::features::url_cleaner`): `pub const ID = "url_cleaner"`; `pub struct UrlCleaner` (`UrlCleaner::new()`); eylem `clean {text: s, html?: s, auto?: b}` → `{changed: b, outcome: s, text?: s, removed: [s]}` (`auto: true ∧ changed` → `last_removed`, `last_cleaned_at` güncellenir), `retry`; durum `{show_in_panel: b, last_removed: [s], last_cleaned_at: u|null, rule_counts: {global: u, sites: u}}`.
- Produces (`ubikit-settings`): `url_cleaner::build(proxy: UbikitProxy<'static>) -> gtk::Widget`; satır adları `url-cleaner-enabled`, `url-cleaner-last`, `url-cleaner-clean-now`, `url-cleaner-show-in-panel`, `url-cleaner-rules`, `url-cleaner-add-name`, `url-cleaner-add-site`.

<!-- BODY: Task 4 -->

### Task 5: Eklenti pano çekirdeği — sınıflandırma, dosya listeleri, kaynak, spool, izleyici

Shell tarafındaki ortak pano katmanını kurar: saf `classifyMimes` ve dosya listesi biçimleri, G1 sonucuna göre
`MultiSource`/tek MIME yazma ve `clearSelections`, spool'a akıtma, `ClipboardWatcher`'ın tüm karar tablosu (§6.2:
kendi kaynağı, `concealed`, dışlanan uygulama, kayıt kapalı, URL temizleme önce, sonra geçmiş) ve `ClipboardCore`
yaşam döngüsü (§6). Gjs testleri sahte panoyla (§22.4).

**Files:**
- Modify: `extension/ubikit@furkan.github.io/clipboard/source.js` (Görev 1 sabitleri korunur)
- Create: `extension/ubikit@furkan.github.io/clipboard/{classify,files,spool,watcher,core}.js`
- Modify: `extension/ubikit@furkan.github.io/extension.js` (`ClipboardCore` oluştur/yok et)
- Create: `tests/vectors/clipboard-mime.json`, `tests/extension/fake-clipboard.js`, `tests/extension/{classify,files,source,watcher}.test.js`

**Interfaces:**
- Consumes: `MULTI_MIME`, `CLEAR_BY_UNSET`, `FILES_MIMES` (Görev 1); durumlar `clipboard_history {status, recording, include_images_files, ignored_apps, clear_seq}`, `url_cleaner {status}`; eylemler `clipboard_history record`/`cleared`, `url_cleaner clean` (§15.1, §15.3); `dbus/client.js` `invoke(feature, action, args) -> Promise<object>` ve durum dinleyicisi.
- Produces (`classify.js`, saf): `export function classifyMimes(mimes: string[]) -> {concealed: boolean, files: string|null, image: string|null, text: string|null, html: boolean, rewritable: boolean}`; `export const TEXT_MIMES`, `IMAGE_MIMES`, `X11_META_TARGETS = ['TARGETS','MULTIPLE','TIMESTAMP','SAVE_TARGETS']`. Vektör biçimi: `[{"mimes": [s], "expected": {…}}]`.
- Produces (`files.js`, saf): `parseCopiedFiles(text) -> {op: 'copy'|'cut', paths: string[]}|null`, `parseUriList(text) -> string[]|null` (tüm satırlar `file://` değilse `null`), `buildCopiedFiles(paths) -> string`, `buildUriList(paths) -> string`.
- Produces (`source.js`): `export class MultiSource` (`Meta.SelectionSource` alt sınıfı; `new MultiSource([{mime, bytes: GLib.Bytes}])`); `export function writeClipboard(payload) -> Promise<boolean>` — `payload`: `{kind:'text', text}` | `{kind:'image', path}` | `{kind:'files', paths}` | `{kind:'batch', text, html}` | `{kind:'snapshot', entries:[{mime, bytes}]}`; `export function clearSelections()`; `export function isOwnSource(source) -> boolean` (son 4 kaynak); `export function currentOwner() -> Meta.SelectionSource|null`.
- Produces (`spool.js`): `export function spoolTransfer(mime, maxBytes, cancellable) -> Promise<{uuid: string}|{tooLarge: true}>` (0700 dizin, `PRIVATE` 0600 dosya, `transfer_async` doğrudan dosyaya).
- Produces (`watcher.js`): `export class ClipboardWatcher { constructor({client, getStates, selection = global.display.get_selection(), appIdForFocus}); enable(); disable(); }`; `export function readMime(selection, mime, maxBytes, timeoutMs = 5000) -> Promise<Uint8Array|{tooLarge}|{timeout}>`; `export function focusAppId() -> string|null`.
- Produces (`core.js`): `export class ClipboardCore { constructor(client); destroy(); get paster(); onStatesChanged(states); }` — watcher `clipboard_history ∨ url_cleaner` çalışırken, `Paster` (Görev 9) `clipboard_history ∨ paste_plain` çalışırken kurulur; `clear_seq` artışında `clearSelections()` + `cleared {seq}`.
- Produces (test yardımcıları, `fake-clipboard.js`): `FakeSelection` (`owner-changed` yayar, `get_mimetypes`, `transfer_async` + gecikme/zaman aşımı enjeksiyonu), `FakeClient` (`calls: [{feature, action, args}]`, programlanabilir yanıtlar).

<!-- BODY: Task 5 -->

### Task 6: Pano geçmişi çekirdeği — depo, kalıcılık, tercihler, arama, hassas sezgi, önizleme, toplu yük

`clipboard_history`'nin bütün saf kurallarını `ubikit-core::clipboard` altında yazar: kayıt/yinelenen/sıra/kırpma
(§7.2), `history.json` biçimi ve toleranslı okuma (§14.1), Vorssaint puanlamalı arama + vurgu parçaları (§7.3, D19),
`looks_sensitive` (§7.4), önizleme/renk/üst bar/JSON (§7.5), toplu yük (§7.6) ve `app_key` (§6.2/5, ortak vektör).
Hepsi vektör testli; I/O yalnızca `persist.rs`'teki atomik yazım/okumadır.

**Files:**
- Modify: `crates/ubikit-core/src/clipboard/{mod,prefs,store,persist,search,sensitive,preview,batch}.rs`
- Modify: `crates/ubikit-core/src/clipboard/paste_rules.rs` (yalnızca `app_key`; kurallar Görev 13)
- Create: `tests/vectors/clipboard-sensitive.json`, `tests/vectors/clipboard-search.json`, `tests/vectors/clipboard-app-keys.json`

**Interfaces:**
- Consumes: `text::{fold, fold_with_map}` (Görev 3), `settings::CH_*` (Görev 2).
- Produces (`clipboard` / `mod.rs`): `pub enum ItemKind { Text, Image, Files }` (`as_str`: `"text"|"image"|"files"`); `pub const LIMIT_CHOICES: [u32; 8] = [0, 20, 50, 100, 250, 500, 1000, 10000]`; `MAX_TEXT_CHARS = 1_000_000`, `MAX_FILES = 100`, `MAX_RAW_IMAGE: u64 = 64 << 20`, `MAX_PNG: usize = 16 << 20`, `TEXT_BUDGET: usize = 64 << 20`, `STORE_CAP: usize = 96 << 20`; `pub enum SkipReason { Concealed, IgnoredApp, Paused, Empty, TooLarge, Unsupported, Timeout, Sensitive }` (`as_str`/`parse`).
- Produces (`prefs.rs`): `pub struct HistoryPrefs { pub save_history: bool, pub limit: u32, pub skip_sensitive: bool, pub include_images_files: bool, pub ignored_apps: Vec<String>, pub shortcut_enabled: bool, pub shortcut: Vec<String>, pub quick_preview: bool, pub window: (u32, u32), pub topbar_preview: bool, pub topbar_preview_length: u32, pub show_in_panel: bool, pub auto_clear: AutoClearPrefs }`; `pub struct AutoClearPrefs { pub delay: bool, pub seconds: u32, pub sleep: bool, pub screen_off: bool, pub lock: bool }`; `HistoryPrefs::read(b: &dyn SettingsBackend) -> HistoryPrefs` (`limit` seçenek dışı → 50, pencere 0/560–4096/300–4096 kuralı, liste temizleme ≤ 256).
- Produces (`store.rs`): `pub struct ImageMeta { pub file: String, pub thumb: String, pub sha256: String, pub width: u32, pub height: u32 }`; `pub enum Content { Text(String), Image(ImageMeta), Files(Vec<String>) }`; `pub struct Item { pub id: String, pub content: Content, pub copied_at: f64, pub pinned: bool, pub app_id: Option<String> }`; `pub enum Recorded { Added(String), Updated(String), Skipped(SkipReason) }`; `pub struct HistoryStore` ile `new(items: Vec<Item>)`, `items(&self) -> &[Item]`, `record(&mut self, content: Content, app_id: Option<String>, now: f64, new_id: impl FnOnce() -> String, prefs: &HistoryPrefs) -> Recorded`, `pin(&mut self, id: &str, pinned: bool) -> Result<(), StoreError>`, `move_item(&mut self, id: &str, delta: i32) -> Result<(), StoreError>`, `delete(&mut self, ids: &[String]) -> usize`, `edit(&mut self, id: &str, text: &str) -> Result<(), StoreError>`, `clear_unpinned(&mut self) -> usize`, `use_items(&mut self, ids: &[String], now: f64) -> Result<Vec<Item>, StoreError>` (tek sabitlenmemiş öğe en üste), `retain(&mut self, limit: u32) -> Vec<Item>` (düşenler; görsellerin süpürülmesi için), `counts(&self) -> (usize, usize)`; `pub enum StoreError { NotFound, NotText, Empty, TooLong, PinnedOverBudget, Unavailable }`.
- Produces (`persist.rs`): `pub const FORMAT = "ubikit-clipboard-history"`, `VERSION = 1`; `pub enum Loaded { Ok(Vec<Item>), Empty, SetAside { bad_path: PathBuf } }`; `pub fn load(dir: &Path) -> Loaded` (> 96 MiB, `version > 1`, bozuk JSON → `history.json.bad-<unix>`, en çok 3; sembolik bağ okunmaz); `pub fn save(dir: &Path, items: &[Item]) -> std::io::Result<()>` (0700/0600, atomik); `pub fn estimate_size(items: &[Item]) -> usize`; `pub fn sweep_images(dir: &Path, items: &[Item])`; `pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()>` (raf ve devralma dosyası da kullanır).
- Produces (`search.rs`): `pub struct Segment { pub t: String, pub m: bool }` (serde `{t, m}`); `pub fn tokens(query: &str) -> Vec<String>`; `pub fn rank(items: &[Item], query: &str, image_label: &dyn Fn(u32, u32) -> String) -> Vec<usize>` (eşleşen indeksler, puan azalan, eşitlikte görüntü sırası); `pub fn score(haystack: &str, pinned: bool, query: &str) -> Option<u32>`; `pub fn highlight_segments(text: &str, tokens: &[String]) -> Vec<Segment>`.
- Produces (`sensitive.rs`): `pub fn looks_sensitive(text: &str) -> bool`.
- Produces (`preview.rs`): `pub struct ListPreview { pub text: String, pub lines: usize, pub chars: usize }`; `pub fn list_preview(text: &str) -> ListPreview` (3 satır/300 karakter); `pub fn color_value(text: &str) -> Option<String>` (`#RRGGBB`); `pub fn topbar_label(content: &Content, length: u32, image_label: &dyn Fn(u32, u32) -> String, files_label: &dyn Fn(usize) -> String) -> String`; `pub fn pretty_json(text: &str) -> Option<String>` (≤ 256 KiB girdi, ≤ 1 MiB çıktı, anahtar sırası korunur).
- Produces (`batch.rs`): `pub struct BatchPayload { pub text: String, pub html: Option<String>, pub skipped_images: u32 }`; `pub enum Batch { Files(Vec<String>), Mixed(BatchPayload) }`; `pub fn build_batch(items: &[Item], image_png: &dyn Fn(&ImageMeta) -> Option<Vec<u8>>) -> Batch` (görsel varsa `html` = `<p>`/`<img src="data:image/png;base64,…">` ≤ 64 MiB; aşımda `html = None` ve `skipped_images` = görsel sayısı; G1 F yolunda `html`'i yok saymak Shell'in işidir).
- Produces (`paste_rules.rs`): `pub fn app_key(id: &str) -> String` (`.desktop` soneki atılır, küçük harf, kırpma). Vektör biçimi (JS ile ortak): `[{"input": s, "expected": s}]`.

<!-- BODY: Task 6 -->

### Task 7: Otomatik temizleme ve Super+V devralma — çekirdek durum makineleri, oturum ve kısayol portları

`AutoClear` duvar saatli durum makinesini (§7.7) ve `toggle-message-tray` devralma/geri verme planını (§7.8, D30)
saf olarak yazar; logind `PrepareForSleep`, `org.gnome.ScreenSaver.ActiveChanged`, Mutter `PowerSaveMode` ve
`org.gnome.shell.keybindings` gerçek portlarını ekler; `ubikitd --restore-keybindings` komutunu (§23) ekler.

**Files:**
- Modify: `crates/ubikit-core/src/clipboard/{autoclear,keybinding}.rs`
- Modify: `crates/ubikitd/src/desktop/{logind,screensaver,keybindings}.rs`
- Modify: `crates/ubikitd/src/main.rs` (`--restore-keybindings` dalı: servis başlatılmaz, çıkış kodu 0/1)

**Interfaces:**
- Consumes: `desktop::{SessionEvents, SessionEvent, SessionWants, ForeignKeybindings, WatchHandle}` (Görev 3), `metrics::sysbus` system bus bağlantısı, `clipboard::persist::write_private_atomic` (Görev 6).
- Produces (`clipboard::autoclear`): `pub struct AutoClear { pub last_change: f64, pub last_clear: Option<f64>, pub changed_since_clear: bool }`; `pub enum Trigger { Delay, Sleep, ScreenOff, Lock, Resume }`; `impl AutoClear { pub fn new(now: f64) -> Self; pub fn on_change(&mut self, now: f64); pub fn deadline(&self, prefs: &AutoClearPrefs) -> Option<f64>; pub fn on_trigger(&mut self, t: Trigger, now: f64, prefs: &AutoClearPrefs) -> bool; pub fn cleared(&mut self, now: f64); }` (`true` = temizle; `Resume`'da vadesi geçmiş gecikme temizler; değişiklik yoksa tetik tekrar etmez).
- Produces (`clipboard::keybinding`): `pub const SCHEMA = "org.gnome.shell.keybindings"`, `KEY = "toggle-message-tray"`; `#[derive(Serialize, Deserialize)] pub struct Snapshot { pub version: u32, pub schema: String, pub key: String, pub original: Vec<String>, pub applied: Vec<String>, pub removed: Vec<String> }`; `pub fn normalize_accel(a: &str) -> String` (`<Super>V` = `<Mod4>v` = `<Super>v`); `pub enum Plan { Nothing, Write { value: Vec<String>, snapshot: Option<Snapshot> } }`; `pub fn plan_apply(current: &[String], wanted: &[String], existing: Option<&Snapshot>) -> Plan`; `pub fn plan_restore(current: &[String], snapshot: &Snapshot) -> Vec<String>`; `pub fn snapshot_path() -> PathBuf` (`${XDG_STATE_HOME:-~/.local/state}/ubikit/keybinding-takeover.json`); `pub fn load_snapshot(path: &Path) -> Result<Option<Snapshot>, SetAside>`.
- Produces (`ubikitd::desktop`): `logind::LogindEvents`, `screensaver::ScreenEvents` (birlikte `SessionEvents` uygulayan `desktop::real::RealSession`'a bağlanır: tetik açıkken abone olur), `keybindings::GioKeybindings` (`ForeignKeybindings`; `gio::Settings::new(SCHEMA)`); `pub fn restore_keybindings(kb: &dyn ForeignKeybindings, path: &Path) -> Result<bool, String>` (anlık görüntü yoksa `Ok(false)`, yazım yok; başarıda dosyayı siler).
- Produces (CLI): `ubikitd --restore-keybindings` (gerçek `gio::Settings`; `GSETTINGS_BACKEND=keyfile` ile test edilebilir).

<!-- BODY: Task 7 -->

### Task 8: `clipboard_history` daemon özelliği

Depo, sınırlar, görsel hattı, spool, otomatik temizleme zamanlaması, devralma sırası (`shortcut_ready`), bildirim ve
250 ms birleştirilmiş kaydı tek özellikte birleştirir; §15.1 eylem tablosunun tamamını ve durum JSON'unu uygular
(`stop` geri verir, `shutdown` vermez). Testler `Runtime<MemoryBackend>` + `FakeDesktop` + geçici dizinlerle (§22.2).

**Files:**
- Modify: `crates/ubikitd/src/features/clipboard_history.rs`

**Interfaces:**
- Consumes: Görev 6'nın `HistoryStore`/`persist`/`search`/`preview`/`batch`/`sensitive`/`HistoryPrefs`; Görev 7'nin `AutoClear`, `keybinding::{plan_apply, plan_restore, Snapshot}`; Görev 3'ün `Desktop`, `Spool::take`, `images::process_blocking`, `Post`; daemon G1 sonucunu bilmez: toplu HTML yükü daima üretilir, Shell F yolunda yalnızca `text`'i yazar.
- Produces: `pub const ID = "clipboard_history"`; `pub struct ClipboardHistory` (`ClipboardHistory::new(desktop: Rc<Desktop>, post: Rc<dyn Post>, data_dir: PathBuf, spool: Spool)`).
- Produces (eylemler, §15.1): `record` `{kind:"text", text, app_id?}` | `{kind:"image", spool, mime, app_id?}` | `{kind:"files", paths, app_id?}` | `{kind:"skip", reason}` → `{outcome:"added"|"updated"|"skipped", reason?, id?}`; `list {query?, offset? = 0, limit? = 50 (1–200)}` → `{rev, total, items: [ListItem]}`; `get {id}` → `{item: FullItem}`; `use {ids}` → `{payload}`; `pin {id, pinned}`; `move {id, delta: -1|1}`; `delete {ids}`; `edit {id, text}`; `clear_unpinned {}` → `{removed}`; `set_recording {value}`; `set_option {name: "quick_preview", value}`; `set_window_size {width, height}`; `cleared {seq}`; `shortcut_status {ok}`; `retry`. İç: `_image_ready`, `_save_done`, `_session {event}`, `_autoclear`, `_takeover`.
- Produces (JSON biçimleri, §15.1.1): `ListItem` `{id, kind, pinned, copied_at, app_id, preview: [{t, m}], lines, chars, color}` | `{…, image: {thumb, width, height}}` | `{…, files: {count, names, missing}}`; `FullItem` `{id, kind:"text", text, json}` | `{id, kind:"image", path, width, height}` | `{id, kind:"files", paths, exists}`; `payload` `{kind:"text", text}` | `{kind:"image", path}` | `{kind:"files", paths}` | `{kind:"batch", text, html, skipped_images}`.
- Produces (durum): `{recording, limit, skip_sensitive, include_images_files, ignored_apps, counts: {pinned, recent}, rev, latest: {kind, label}|null, topbar_preview, show_in_panel, quick_preview, window: {width, height}, shortcut_enabled, shortcut, shortcut_ready, shortcut_error, takeover: {active, removed, remaining}|null, clear_seq, auto_clear: {delay, seconds, sleep, screen_off, lock}}`.
- Produces (bildirim): devralma ilk uygulandığında bir kez "Super+V now opens clipboard history" (`desktop.notifier.notify_actions(title, body, &[])`).

<!-- BODY: Task 8 -->

### Task 9: Eklenti `Paster` ve kısayol yöneticisi genişletmesi

Ön uygulamaya yapıştırma altyapısını kurar: hedef pencere, değiştirici bekleme, sanal klavye, Shift+Insert /
terminalde Ctrl+Shift+Insert (§6.4, D25) ve geçmişten yapıştırma akışı; `KEYBINDINGS`'e üç yeni kısayolu, eylem
kiplerini, `shortcut_ready` koşulunu ve `ShortcutManager.suspend`'i ekler (§16.1). `pastePlain` Görev 13'tedir.

**Files:**
- Create: `extension/ubikit@furkan.github.io/clipboard/{paster,paste-model}.js`
- Modify: `extension/ubikit@furkan.github.io/clipboard/core.js` (`Paster` yaşam döngüsü)
- Modify: `extension/ubikit@furkan.github.io/panel/model.js`, `extension/ubikit@furkan.github.io/shortcuts.js`
- Create: `tests/extension/{paste-model,paster,shortcuts}.test.js`; Modify: `tests/extension/fake-clipboard.js` (sahte sanal klavye, sahte saat, sahte işaretçi maskesi)

**Interfaces:**
- Consumes: `writeClipboard`, `currentOwner`, `isOwnSource` (Görev 5); `tests/vectors/clipboard-app-keys.json` (Görev 6); durumlar `clipboard_history {shortcut_enabled, shortcut_ready}`, `paste_plain {shortcut_enabled, shortcut_ready}`, `shelf {shortcut_enabled, shortcut_ready}`.
- Produces (`paste-model.js`, saf): `export const TERMINAL_KEYS` (§6.4 listesi); `export function appKey(id) -> string` (Rust `app_key` ile ortak vektör); `export function pasteKey(purposeIsTerminal: boolean, key: string) -> 'shift-insert'|'ctrl-shift-insert'`; `export function parseAccelerator(accel) -> {mods: string[], key: string}|null`.
- Produces (`paster.js`): `export class Paster { constructor({seat, clock, focusWindow}); rememberTarget() -> Meta.Window|null; async pasteToTarget(target) -> boolean; async waitForModifiersReleased(); sendAccelerator(accel); async pasteFromHistory(target, payload) -> boolean; destroy(); }` (`popModal` sonrası 120 ms; hedef yoksa zil, içerik panoda).
- Produces (`panel/model.js`): `KEYBINDINGS` girdileri `{feature, key, schema, modes}` — `clipboard_history`/`ubikit-clipboard-history-shortcut`/`io.github.furkan.Ubikit.clipboard-history`/`NORMAL|OVERVIEW`, `paste_plain`/`ubikit-paste-plain-shortcut`/`io.github.furkan.Ubikit.paste-plain`/`NORMAL`, `shelf`/`ubikit-shelf-shortcut`/`io.github.furkan.Ubikit.shelf`/`NORMAL|OVERVIEW` (mevcut ses girdileri `NORMAL` + eski davranış); `wantedKeybindings(states)` koşulu `running ∧ shortcut_enabled ∧ (shortcut_ready ?? true)`.
- Produces (`shortcuts.js`): `ShortcutManager.suspend(key: string, ms: number)`; `_activate(feature)` yönlendirmesi: `clipboard_history` → `QuickWindow.toggle()` (Görev 10'un `ClipboardCore.quickWindow`'u), `paste_plain` → `Paster.pastePlain()` (Görev 13), `shelf` → `invoke('shelf', 'toggle', {reason: 'shortcut', x, y})`; genel bakıştayken önce genel bakış kapanır.

<!-- BODY: Task 9 -->

### Task 10: Eklenti hızlı pencere (Super+V)

`St` tabanlı modal hızlı pencereyi yazar (§16.2): arama, bölümler, sayfalama, satır içerikleri (vurgu parçaları,
renk örneği, küçük resim, dosya simgeleri), Ctrl+1…9 rozetleri, sağ tık menüsü, önizleme bölmesi + düzenleme,
toplu seçim alt çubuğu, boş durumlar, boyutlandırma tutamacı ve §16.2 tuş tablosunun tamamı (saf `keyAction`).

**Files:**
- Create: `extension/ubikit@furkan.github.io/history/{quick-window,quick-model,widgets}.js`
- Modify: `extension/ubikit@furkan.github.io/clipboard/core.js` (`quickWindow` alanı), `extension/ubikit@furkan.github.io/stylesheet.css` (`.ubikit-quick-*`, `.ubikit-clip-*`)
- Create: `tests/extension/quick-model.test.js`

**Interfaces:**
- Consumes: `clipboard_history` eylemleri `list`, `get`, `use`, `pin`, `move`, `delete`, `edit`, `clear_unpinned`, `set_recording`, `set_option`, `set_window_size` ve durum alanları `rev`, `recording`, `quick_preview`, `window`, `counts`, `status` (Görev 8); `Paster.rememberTarget()`, `Paster.pasteFromHistory()` (Görev 9); `writeClipboard` (Görev 5); `MULTI_MIME` (F'de `batch.html` yazılmaz; `html !== null ∨ skipped_images > 0` → OSD "Images were skipped in the batch paste").
- Produces (`quick-model.js`, saf): `export function keyAction(event: {key, ctrl, alt, shift, navigatedWithArrows, hasSelection, searchEmpty, preedit}) -> {action: string, index?: number}|null` (eylemler: `up`, `down`, `paste`, `copy`, `toggle-select`, `paste-nth`, `pin`, `delete`, `toggle-preview`, `clear-selection`, `close`, `select-all`, `copy-selection`); `export function rangeSelect(ids, anchorId, targetId) -> string[]`; `export function nthBadges(visibleIds) -> Map<id, 'Ctrl+n'>`; `export function timeLabel(copiedAt: number, now: GLib-free {y,m,d,h,min,weekday}) -> {kind: 'time'|'yesterday'|'weekday'|'date', …}`; `export function sections(items, searching) -> [{title: 'pinned'|'recent'|null, items}]`.
- Produces (`quick-window.js`): `export class QuickWindow { constructor({client, paster, getState}); toggle(); open(); close(); destroy(); get isOpen(); }`.
- Produces (`widgets.js`): `HistoryRow`, `PreviewPane`, `FooterBar`, `SearchHighlight` (`St` sınıfları; `GObject.registerClass`).

<!-- BODY: Task 10 -->

### Task 11: Eklenti Araçlar sekmesi — pano ve URL kartları, üst bar son kopya önizlemesi

Araçlar sekmesinde sabit sıralı (Pano, URL, Raf) kart çerçevesini, pano geçmişi kartını (§16.3; tıklama yalnızca
kopyalar), URL temizle kartını (§16.4) ve Ubikit düğmesinin içindeki son kopya etiketini (§16.6) yazar; iki yeni
simgeyi ekler. Raf kartı ve üst bar raf düğmesi Görev 17'dedir.

**Files:**
- Create: `extension/ubikit@furkan.github.io/panel/{tools-model,clipboard-card,url-card,topbar-extras}.js`
- Create: `extension/ubikit@furkan.github.io/icons/ubikit-clipboard-symbolic.svg`, `extension/ubikit@furkan.github.io/icons/ubikit-link-clean-symbolic.svg`
- Modify: `extension/ubikit@furkan.github.io/panel/indicator.js` (Araçlar sekmesi kartları, `topbar-extras` kutusu göstergelerden önce), `extension/ubikit@furkan.github.io/stylesheet.css` (`.ubikit-topbar-preview`, kart sınıfları)
- Create: `tests/extension/tools-model.test.js`

**Interfaces:**
- Consumes: `clipboard_history` durum `{show_in_panel, recording, counts, rev, latest, shortcut}` + eylemler `list`, `pin`, `move`, `delete`, `clear_unpinned`, `set_recording`, `use`; `url_cleaner` durum `{show_in_panel}` + `clean {text}` → `{outcome, text, removed}`; `writeClipboard` (Görev 5); `QuickWindow.open()` (Görev 10); `formatAccelerator` (`panel/model.js`).
- Produces (`tools-model.js`, saf): `export const TOOL_CARDS = ['clipboard', 'url', 'shelf']`; `export function visibleToolCards(states, installed) -> string[]` (pano: `clipboard_history` kurulu ∧ `show_in_panel`; URL: `url_cleaner` kurulu ∧ `show_in_panel`; raf: `shelf` kurulu).
- Produces: `export class ClipboardCard`, `export class UrlCard` (`constructor({client, getState})`, `onMenuOpen()`, `onMenuClose()`, `destroy()`); `export class TopbarExtras { constructor({box, client, quickWindow}); update(states); destroy(); addShelfButton(button) }` (raf düğmesi için yuva; Görev 17 doldurur); `indicator.js`'te `registerToolCard(id, factory)` kayıt noktası.

<!-- BODY: Task 11 -->

### Task 12: Ayarlar — Pano Geçmişi sayfası, uygulama seçici, GNOME kısayol çakışması

"Pano Geçmişi" sayfasının dört grubunu (§17.2), ortak uygulama seçiciyi (§17.1) ve bilinen GNOME tuş bağlama
şemalarında çakışma aramasını + kaydedicideki uyarıyı (§7.8 "Çakışma arayüzü") yazar; devralma notunu durumdan
gösterir. `app_picker` ve `shortcut_conflicts` Görev 13 ve 17'de yeniden kullanılır.

**Files:**
- Create: `crates/ubikit-settings/src/{clipboard_history,app_picker,shortcut_conflicts}.rs`
- Modify: `crates/ubikit-settings/src/shortcut_row.rs` (çakışma uyarısı: "Yine de kullan")
- Modify: `crates/ubikit-settings/src/{main,client,window,search}.rs` (yalnızca `clipboard_history` bloğu ve yeni `mod` satırları; `ENTRIES` `clipboard-history-*`, `clipboard-auto-clear-*`)

**Interfaces:**
- Consumes: `settings::CH_*` (Görev 2), `clipboard::LIMIT_CHOICES`, `clipboard::paste_rules::app_key` (Görev 6); durum `clipboard_history {counts, takeover, shortcut_error, status}` + `clear_unpinned` (Görev 8); `live::{watch, invoke, status_banner, show_status}`.
- Produces (`clipboard_history`): `pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget`; satır adları §17.2 tablosu (`clipboard-history-enabled` … `clipboard-history-storage`).
- Produces (`app_picker`): `pub struct PickedApp { pub key: String, pub name: String, pub icon: Option<gio::Icon> }`; `pub fn pick_app(parent: &impl IsA<gtk::Widget>, exclude: &[String], on_pick: impl Fn(PickedApp) + 'static)`; `pub fn app_display(key: &str) -> (String, Option<gio::Icon>)`; saf `pub fn key_for_desktop_id(id: &str) -> String` (= `app_key`).
- Produces (`shortcut_conflicts`): `pub const KNOWN_SCHEMAS: [&str; 5]` (`org.gnome.shell.keybindings`, `org.gnome.desktop.wm.keybindings`, `org.gnome.mutter.keybindings`, `org.gnome.mutter.wayland.keybindings`, `org.gnome.settings-daemon.plugins.media-keys`); `pub struct Conflict { pub schema: String, pub key: String, pub summary: String }`; `pub fn find_conflict(accel: &str, bindings: &[(String, String, Vec<String>)]) -> Option<Conflict>` (saf; `(schema, key, değerler)`); `pub fn read_bindings() -> Vec<(String, String, Vec<String>)>` (gio; `toggle-message-tray` devralma için atlanır).
- Produces (`shortcut_row`): mevcut `shortcut_row(..)` kaydetmeden önce `find_conflict` çağırır; uyarı metni "This shortcut is used by GNOME for “{}”. Use it anyway?".

<!-- BODY: Task 12 -->

### Task 13: Düz metin olarak yapıştır — kurallar, daemon özelliği, ayarlar sayfası, `Paster.pastePlain`

`paste_plain`'i uçtan uca yazar: yerleşik + kullanıcı uygulama kuralları (§8.2), durumda çözülmüş tabloyu yayınlayan
daemon özelliği (§15.2), "Düz Metin Olarak Yapıştır" sayfası (§17.3; alt yazı G1 sonucuna göre sabit seçilir) ve
eklentide yerel kip (`suspend` + hızlandırıcı) ile genel kip (anlık görüntü → düz metin → tuş → 500 ms geri yükleme;
S: tüm MIME'lar, F: yalnızca metin) akışı (§8.3).

**Files:**
- Modify: `crates/ubikit-core/src/clipboard/paste_rules.rs` (Görev 6'nın `app_key`'i korunur)
- Modify: `crates/ubikitd/src/features/paste_plain.rs`
- Create: `crates/ubikit-settings/src/paste_plain.rs`; Modify: `crates/ubikit-settings/src/{main,client,window,search}.rs` (yalnızca `paste_plain` bloğu)
- Modify: `extension/ubikit@furkan.github.io/clipboard/{paster,paste-model}.js`, `tests/extension/{paste-model,paster}.test.js`

**Interfaces:**
- Consumes: `app_key` (Görev 6), `settings::{PP_SHORTCUT, PP_APP_RULES}`, `app_picker::pick_app` (Görev 12), `Paster` temeli + `ShortcutManager.suspend` (Görev 9), `classifyMimes`, `readMime`, `writeClipboard({kind:'text'|'snapshot'})`, `currentOwner` (Görev 5), `MULTI_MIME` (Görev 1).
- Produces (`clipboard::paste_rules`): `pub enum Mode { Native(String), Generic }`; `pub enum RuleSource { Builtin, User }`; `pub struct Rule { pub app: String, pub mode: Mode, pub source: RuleSource }`; `pub fn builtin_rules() -> Vec<Rule>` (tarayıcılar ve `TERMINAL_KEYS` → `<Control><Shift>v`; `libreoffice-{writer,calc,impress,draw}` → `<Control><Alt><Shift>v`); `pub fn parse_user_rules(json: &str) -> Vec<Rule>` (≤ 64 girdi, değer `generic` | `native:<hızlandırıcı>`); `pub fn read(b: &dyn SettingsBackend) -> Vec<Rule>` (kullanıcı yerleşiğin üstüne yazar); `pub fn to_json(rules: &[Rule]) -> Value` (`[{app, mode: "native"|"generic", accel, source: "builtin"|"user"}]`); `pub fn encode_user_rules(rules: &[(String, Mode)]) -> String`.
- Produces (`ubikitd::features::paste_plain`): `pub const ID = "paste_plain"`; `PastePlain::new()`; durum `{shortcut_enabled: true, shortcut, shortcut_ready: true, shortcut_error, restore_delay_ms: 500, rules: [..]}`; eylemler `shortcut_status {ok}`, `retry`.
- Produces (`paste-model.js`): `export function resolveRule(rules, key) -> {mode: 'native', accel}|{mode: 'generic'}`; `export function htmlToText(html) -> string`; `export function mediaTextIsFallback(text) -> boolean`.
- Produces (`paster.js`): `Paster.pastePlain(rules) -> Promise<void>` (tek uçuşta; ikinci basış yok sayılır).
- Produces (`ubikit-settings`): `paste_plain::build(proxy) -> gtk::Widget`; satırlar `paste-plain-enabled`, `paste-plain-shortcut`, `paste-plain-app-rules`.

<!-- BODY: Task 13 -->

### Task 14: G2 prototip kapısı — sürükleme sırasında açılan raf penceresi

Wayland'de bir içerik sürüklemesi başladıktan sonra eşlenen GTK4 penceresinin bırakmayı alıp alamadığını, `drag-begin`
/`drag-end` ve `SELECTION_DND` MIME'larının görünürlüğünü ve işaretçi örneklemesini ölçer (§4.2 ölçütleri 1–5). Raf
bölümünün **ilk görevidir**, tek başına ve gerçek oturumda (dconf anlık görüntüsüyle) çalışır; sonucu
`DND_SUPPORTED` sabitine ve başarısızlıkta kataloğa (`support = partial`, `energy = idle`) işler.

**Files:**
- Create: `tools/proto/shelf-dnd/{Cargo.toml,src/main.rs}` (workspace dışı, `cargo run --manifest-path`), `tools/proto/dnd-probe@ubikit/{metadata.json,extension.js}`
- Modify: `crates/ubikit-core/src/shelf/mod.rs` (yalnızca sabit: `pub const DND_SUPPORTED: bool = …;`)
- Modify (yalnızca G2 başarısızsa): `crates/ubikit-core/src/catalog.rs` (`shelf` `Support::Partial`, `Energy::Idle`; `clipboard_entries_match_phase_five` beklentisi)
- Modify: `docs/superpowers/specs/2026-10-14-ubikit-asama5-pano-dosyalar-design.md` (§4.2 ve §26 "G2 sonucu: …")

**Interfaces:**
- Consumes: — (gerçek oturumda Nautilus, Firefox, Google Chrome, gnome-text-editor).
- Produces: `ubikit_core::shelf::DND_SUPPORTED: bool` (durumda `dnd: "supported"|"unsupported"`); spec satırı "G2 sonucu: başarılı|başarısız — kanıt: <ölçüt 1–5>"; başarılıysa ölçülen gecikme (eşleme ≤ 300 ms) ve imleç altına taşıma yöntemi (`move_frame` ilk karede) Görev 17'nin kullandığı değerler olarak satırda kayıtlıdır.

<!-- BODY: Task 14 -->

### Task 15: Raf deposu ve `shelf` daemon özelliği

Raf ağacını (200 yaprak, metin 200 000 karakter, derinlik 4), `items.json` kalıcılığını, `(dev, ino)` ile yer
değiştirme ve "Bağlı değil" kuralını, sabitleme/temizleme/`dropped_out` kurallarını (§10.6, §14.2) çekirdekte; §15.4
eylemlerini, `ShelfApp` ile D-Bus aktivasyonunu ve G2'ye bağlı durum alanlarını daemon'da uygular; Shelf D-Bus hizmet
dosyasını ekler.

**Files:**
- Modify: `crates/ubikit-core/src/shelf/{mod,prefs,persist}.rs` (`DND_SUPPORTED` Görev 14'ündür, korunur)
- Modify: `crates/ubikitd/src/features/shelf.rs`
- Create: `data/io.github.furkan.Ubikit.Shelf.service.in` (`[D-BUS Service]`, `Name=io.github.furkan.Ubikit.Shelf`, `Exec=@BINDIR@/ubikit-shelf --gapplication-service`)

**Interfaces:**
- Consumes: `DND_SUPPORTED` (Görev 14), `settings::SH_*` (Görev 2), `persist::write_private_atomic` (Görev 6), `Spool::take` + `desktop::ShelfApp` + `Post` (Görev 3).
- Produces (`ubikit_core::shelf`): `pub const MAX_LEAVES = 200`, `MAX_TEXT_CHARS = 200_000`, `MAX_DEPTH = 4`; `pub enum NodeKind { File { path: String, dev: u64, ino: u64 }, Text(String), Link(String), Image { file: String }, Gif { file: String }, Batch(Vec<Node>) }`; `pub struct Node { pub id: String, pub kind: NodeKind, pub pinned: bool, pub added_at: f64 }`; `pub enum NewItem { File(PathBuf), Text(String), Link(String), Image(Vec<u8>), Gif(Vec<u8>) }`; `pub enum ShelfError { Limit, TextTooLong, TooLarge, Depth, NotFound }` (`reason()`: `"limit"|"text_too_long"|"too_large"|"depth"`); `pub struct ShelfStore` ile `add(&mut self, items: Vec<Node>, target: Option<&str>) -> Result<usize, ShelfError>`, `remove(&mut self, ids: &[String])`, `pin(&mut self, id, pinned)`, `group(&mut self, ids: &[String], target: &str) -> Result<(), ShelfError>`, `clear(&mut self) -> Vec<Node>`, `dropped_out(&mut self, ids: &[String], remove_after_drop: bool) -> Vec<Node>`, `leaf_count(&self) -> usize`, `nodes(&self) -> &[Node]`; `pub struct Mounts` + `pub fn resolve_file(node, mounts: &Mounts) -> FileStatus { Exists, Moved(PathBuf), Unmounted, Gone }`; `pub fn title(node: &Node) -> TitleSpec` (dosya adı / `Image` / `Gif` / host / ilk satırın ilk 48 karakteri; çeviri arayüzde).
- Produces (`shelf::prefs` / `persist`): `ShelfPrefs::read(b) -> ShelfPrefs { shortcut_enabled, shortcut, shake_to_open, drop_zone, drop_zone_placement, excluded_apps, remove_after_drop, close_after_drop, clear_on_close }`; `persist::{load(dir) -> Loaded, save(dir, nodes)}` (`format: "ubikit-shelf"`, `version: 1`; bozuk → `items.json.bad-<unix>`).
- Produces (`ubikitd::features::shelf`): `pub const ID = "shelf"`; `Shelf::new(desktop: Rc<Desktop>, post: Rc<dyn Post>, data_dir: PathBuf, spool: Spool)`; eylemler `open`/`toggle {reason: "shortcut"|"panel"|"shake"|"drop_zone"|"files", x?, y?}` → `ShelfApp::activate("show"|"toggle", Some((reason, x, y)))`, `close {}` → `"hide"`, `drag_ended {}` → `"drag-ended"`, `report_visible {visible}`, `add {items: [{kind:"file", path}|{kind:"text", text}|{kind:"link", url}|{kind:"image"|"gif", spool}], target?}` → `{added}` / `Failed` + `reason`, `list {}` → `{rev, items: [ShelfNode]}`, `remove {ids}`, `pin {id, pinned}`, `group {ids, target}`, `clear {}`, `dropped_out {ids}`, `shortcut_status {ok}`, `retry`; `ShelfNode` = `{id, kind, pinned, title_parts, path?, url?, text?, image?: s, exists: b, mounted: b, children?: [ShelfNode], counts?: {images, files, notes, links}}`.
- Produces (durum, §15.4): `{rev, count, pinned_count, visible, shortcut_enabled, shortcut, shortcut_ready, shortcut_error, dnd, shake_to_open, drop_zone, drop_zone_placement, excluded_apps, remove_after_drop, close_after_drop, clear_on_close}` (`dnd = "unsupported"` → `shake_to_open = drop_zone = false`).

<!-- BODY: Task 15 -->

### Task 16: `ubikit-shelf` GTK4 uygulaması

D-Bus ile etkinleştirilen raf penceresini yeni crate olarak yazar (§10.2–10.4): GApplication eylemleri, kart/hap
boyutları, başlık çubuğu, `FlowBox` kutucukları ve yığınlar, seçim ve sağ tık menüsü, `DropTargetAsync` MIME
önceliği ve spool yazımı, `DragSource` + `dropped_out`, otomatik gizleme ve 60 s boşta çıkış. Veriyi yalnızca
daemon'dan okur (D14).

**Files:**
- Modify: `Cargo.toml` (`members += "crates/ubikit-shelf"`), `Cargo.lock`
- Create: `crates/ubikit-shelf/Cargo.toml`, `crates/ubikit-shelf/src/{main,window,tiles,dnd,client,i18n}.rs`, `crates/ubikit-shelf/src/style.css`

**Interfaces:**
- Consumes: `shelf` eylemleri ve `ShelfNode` biçimi + durum `{rev, visible, remove_after_drop, close_after_drop, clear_on_close}` (Görev 15); spool sözleşmesi §5.6 (yazar: `$XDG_RUNTIME_DIR/ubikit/spool/<uuid>`, 0700/0600).
- Produces (süreç): `adw::Application` kimliği `io.github.furkan.Ubikit.Shelf`, `--gapplication-service`, `set_inactivity_timeout(60_000)`; eylemler `show(s,i,i)`, `hide`, `toggle(s,i,i)`, `drag-ended`; pencere başlığı "Shelf", CSS sınıfı `.ubikit-shelf`, `.ubikit-shelf-pill`; görünürlük değişiminde `report_visible {visible}`.
- Produces (`client.rs`): `pub struct Client` (`connect() -> Result<Client, String>`, `invoke(feature, action, args: Value) -> Result<Value, String>`, `state(feature) -> Result<Value, String>`, `on_state(feature, f: impl Fn(Value))`).
- Produces (`dnd.rs`, saf kısımlar birim testli): `pub enum Dropped { Files(Vec<PathBuf>), Gif(Vec<u8>), Image(Vec<u8>), Link(String), Text(String) }`; `pub fn pick_format(mimes: &[&str]) -> Option<&'static str>` (öncelik dosya > GIF > görsel > bağlantı > metin); `pub fn link_from_text(text: &str) -> Option<String>`; `pub fn write_spool(bytes: &[u8]) -> std::io::Result<String>` (uuid).
- Produces (`window.rs`): `pub enum Shape { Card, Pill }`; kart 340×260→420, hap 160×40; hap `enter`'dan 150 ms sonra karta genişler, `leave`'den 300 ms sonra küçülür (D29).

<!-- BODY: Task 16 -->

### Task 17: Eklenti raf entegrasyonu ve Raf ayarlar sayfası

Eklentide raf penceresini bulup konumlandıran, sürüklemeyi algılayan (G2 başarılıysa sallama ve bırakma alanı) ve
üst bar raf düğmesini/panel kartını sunan `ShelfShell`'i (§10.5, §16.5) ve saf `ShakeDetector`'ı yazar; "Raf" ayarlar
sayfasını (§17.5; `dnd = unsupported` iken sallama/bırakma satırları gizli + dürüst not) ekler.

**Files:**
- Create: `extension/ubikit@furkan.github.io/shelf/{shelf-shell,drag-model}.js`, `extension/ubikit@furkan.github.io/panel/shelf-card.js`, `extension/ubikit@furkan.github.io/icons/ubikit-shelf-symbolic.svg`
- Modify: `extension/ubikit@furkan.github.io/extension.js` (`ShelfShell`), `extension/ubikit@furkan.github.io/panel/{indicator,topbar-extras}.js` (raf kartı kaydı, raf düğmesi), `extension/ubikit@furkan.github.io/stylesheet.css` (`.ubikit-shelf-*`)
- Create: `tests/vectors/shelf-shake.json`, `tests/extension/drag-model.test.js`
- Create: `crates/ubikit-settings/src/shelf.rs`; Modify: `crates/ubikit-settings/src/{main,client,window,search}.rs` (yalnızca `shelf` bloğu)

**Interfaces:**
- Consumes: `shelf` durumu ve `open`/`toggle`/`drag_ended`/`clear` eylemleri (Görev 15); G2 satırındaki konumlandırma değerleri (Görev 14); `registerToolCard`, `TopbarExtras.addShelfButton` (Görev 11); `appKey` (Görev 9); `app_picker::pick_app`, `shortcut_conflicts` (Görev 12).
- Produces (`drag-model.js`, saf): `export class ShakeDetector { constructor({windowMs = 500, minSamples = 5, minStep = 6, minReversals = 3, minPath = 220, cooldownMs = 1000, scale = 1}); push(x, y, tMs) -> boolean; reset(); }`; `export function isContentDrag(mimes) -> boolean`; `export function clampToWorkArea(rect, area) -> {x, y}`; `export function shakeAnchor(x, y) -> {x: x - 170, y: y + 16}`. Vektör biçimi: `[{"scale": n, "samples": [[x, y, t]], "expected": [b]}]`.
- Produces (`shelf-shell.js`): `export class ShelfShell { constructor({client, getStates, indicatorAnchor}); enable(); disable(); }` — `window-created`'da `get_gtk_application_id() === 'io.github.furkan.Ubikit.Shelf'`; `move_frame(true, x, y)`, `make_above()`, `stick()`; `Main.xdndHandler` `drag-begin`/`drag-end` + 16 ms örnekleme yalnızca içerik sürüklemesinde.
- Produces (`shelf-card.js`): `export class ShelfCard` ("Rafı aç" → `open {reason: "panel"}`, "Tümünü temizle" → `clear {}`).
- Produces (`ubikit-settings`): `shelf::build(proxy) -> gtk::Widget`; satırlar §17.5 tablosu (`shelf-enabled` … `shelf-dnd-note`).

<!-- BODY: Task 17 -->

### Task 18: Paket çekirdeği — `.deb` meta verisi, AppImage çözümleme, İndirilenler süzgeci, test fikstürleri

`package_installer`'ın saf kurallarını yazar: `dpkg-deb -f`/`dpkg-query` çıktısı çözümleme, mimari uyumu ve kurulu
sürüm sınıflandırması (§12.3), AppImage sihirli baytları, ELF32/64 bölüm başlığı sonu ofseti, `.desktop` yeniden
yazma ve slug (§12.5), aday süzgeci ve kararlılık durum makinesi (§12.2); test sırasında `.deb` ve sentetik AppImage
üreten betikleri (§22.3) ekler.

**Files:**
- Modify: `crates/ubikit-core/src/packages/{mod,deb,appimage,downloads}.rs`
- Create: `tests/packages/make-test-deb.sh`, `tests/packages/make-test-appimage.sh` (çıktı dizini argümanla; `--electron` çeşidi)

**Interfaces:**
- Consumes: — (saf; dış araç çıktıları metin olarak verilir).
- Produces (`packages`): `pub enum PackageKind { Deb, AppImage }`; `pub fn kind_for_name(name: &str) -> Option<PackageKind>` (büyük/küçük harf duyarsız).
- Produces (`packages::deb`): `pub struct DebInfo { pub package: String, pub version: String, pub architecture: String, pub maintainer: String, pub size_kib: u64, pub summary: String }`; `pub fn parse_control_fields(output: &str) -> Result<DebInfo, String>`; `pub enum Installed { None, Same, Older, Newer }` (`as_str`: `"none"|"same"|"older"|"newer"`); `pub fn parse_query_status(output: &str) -> Option<(bool, String)>`; `pub fn classify_installed(installed: Option<&str>, candidate: &str, compare: &dyn Fn(&str, &str) -> std::cmp::Ordering) -> Installed`; `pub fn arch_ok(arch: &str, native: &str, foreign: &[String]) -> bool`.
- Produces (`packages::appimage`): `pub fn appimage_type(head: &[u8]) -> Option<u8>` (`\x7fELF` + `AI\x01|AI\x02`); `pub fn squashfs_offset(elf: &[u8]) -> Result<u64, String>` (`e_shoff + e_shentsize × e_shnum`, 32/64 bit LE); `pub fn slug(stem: &str, taken: &dyn Fn(&str) -> bool) -> String`; `pub struct DesktopRewrite { pub exec_path: PathBuf, pub icon_path: Option<PathBuf> }`; `pub fn rewrite_desktop(embedded: Option<&str>, stem: &str, r: &DesktopRewrite) -> String` (§12.5 madde 5 alan kuralları); `pub fn root_listing_is_electron(listing: &str) -> bool`.
- Produces (`packages::downloads`): `pub fn is_candidate(name: &str, size: u64, is_regular: bool) -> bool`; `pub struct Stability` (`new(size, mtime, now_ms)`, `fn observe(&mut self, size: u64, mtime: i64, now_ms: u64) -> StabilityVerdict`); `pub enum StabilityVerdict { Stable, Wait(u64), GiveUp }` (2 s adım, 10 dk sınır); `pub struct Seen` (`fn first_time(&mut self, path: &Path, size: u64, mtime: i64) -> bool`).
- Produces (betikler): `make-test-deb.sh <outdir>` → `<outdir>/ubikit-test-pkg_1.0_all.deb`; `make-test-appimage.sh <outdir> [--electron]` → `<outdir>/Test.AppImage` (tür 2, `test.desktop` `Name=Ubikit Test`, `test.png`, `.DirIcon`; Electron'da `chrome-sandbox`); `mksquashfs` yoksa çıkış kodu 77 (atlandı).

<!-- BODY: Task 18 -->

### Task 19: `package_installer` daemon özelliği — PackageKit, İndirilenler izleme, AppImage kurulumu, eylemli bildirimler

`.deb` için PackageKit `InstallFiles` portunu (§12.4), `GFileMonitor` tabanlı İndirilenler izlemeyi ve "Kur"/"Yok say"
bildirimini (§12.2, D26), `unsquashfs` / `--appimage-extract` ile AppImage masaüstü entegrasyonunu (§12.5, D23) ve
§15.6 eylem/durum sözleşmesini yazar. Ajan polkit parolası gerektiren hiçbir adımı çalıştırmaz; testler sahte
PackageKit betiğiyle.

**Files:**
- Modify: `crates/ubikitd/src/desktop/packagekit.rs`
- Modify: `crates/ubikitd/src/features/{package_installer,downloads,appimage_install}.rs`

**Interfaces:**
- Consumes: `packages::*` (Görev 18), `desktop::{PackageKit, PkEvent, ActionNotifier, DesktopLauncher, EnvProbe, Post, WallClock}` (Görev 3), `settings::{PI_WATCH_DOWNLOADS, PI_TRASH_AFTER_INSTALL}`.
- Produces (`desktop::packagekit`): `pub struct PkClient` (`PackageKit` uygulaması; system bus `org.freedesktop.PackageKit` `CreateTransaction` → `Transaction.SetHints(["interactive=true", "locale=<LANG>"])` → `InstallFiles(0, [path])`; `Percentage`, `ErrorCode`, `Finished` → `PkEvent`; `Cancel()`).
- Produces (`features::downloads`): `pub struct DownloadsWatch` (`start(dir: &Path, sink: Rc<dyn Fn(PathBuf)>) -> Result<Self, String>`; `WATCH_MOVES`; olaylar `Created`/`ChangesDoneHint`/`MovedIn`/`Renamed`; kararlılık zamanlayıcısı `desktop.timers`); başlangıç taraması yok.
- Produces (`features::appimage_install`): `pub async fn inspect_appimage(path: &Path, env: &dyn EnvProbe) -> Result<Value, String>`; `pub async fn install_appimage(path: &Path, home: &Path) -> Result<AppImageResult, String>` (`AppImageResult { target: PathBuf, desktop_file: PathBuf, icon_found: bool }`; `unsquashfs -o <ofset> -l` / `-d <geçici> -f`; yedek `--appimage-extract` 30 s, yalnızca onay sonrası).
- Produces (`features::package_installer`): `pub const ID = "package_installer"`; `PackageInstaller::new(desktop: Rc<Desktop>, post: Rc<dyn Post>)`; eylemler `inspect {path}` → `{info}` (deb: `{kind:"deb", package, version, architecture, maintainer, size_kib, summary, installed, installed_version, arch_ok, installable, reason}`; AppImage: `{kind:"appimage", type, size, name, target, exists, electron, fuse2, userns_restricted, installable, reason}`), `install {path, trash_download?}` (tek iş; aksi `Failed("Another installation is in progress.")`), `cancel {}` (yalnızca `preparing`/`authorizing`), `request_install {path}` → `DesktopLauncher::install_package_window`, `refresh_env {}`, `retry`; iç `_pk`, `_appimage`, `_download`, `_notify_action`.
- Produces (durum, §15.6): `{watch_downloads, downloads: s|null, trash_after_install, env: {packagekit, unsquashfs, fuse2, userns_restricted}, job: {id, path, kind, name, version, phase: "preparing"|"authorizing"|"installing"|"done"|"failed", percent, message, desktop_file}|null}` (iş bitince 10 dk ya da yeni işe kadar).
- Produces (bildirimler): "Package downloaded" / "{} — install it?" eylemler `install`→"Install", `dismiss`→"Ignore"; sonuç "Installed: {}" (+ AppImage'da `open`→"Open") / "Could not install: {}"; polkit reddi "Permission was not granted; nothing was changed.".

<!-- BODY: Task 19 -->

### Task 20: Ayarlar — Paket Yükleyici sayfası ve "Paket kur" penceresi

`--install-package=<yol>` isteğini (`Request::InstallPackage`), tekil örnekte yeni yola yönlenen 420 px "Paket kur"
penceresini (`inspect` → bilgiler, uyarılar, "Kur" devre dışı nedenleri, ilerleme, sonuç, AppImage "Aç"; §12.3) ve
"Paket Yükleyici" sayfasını (§17.7) yazar. Pencerenin görünüm modeli saf ve testlidir (§22.5).

**Files:**
- Create: `crates/ubikit-settings/src/{package_installer,install_package}.rs`
- Modify: `crates/ubikit-settings/src/request.rs` (`Request::InstallPackage(PathBuf)` ayrıştırma + test), `crates/ubikit-settings/src/{main,client,window,search}.rs` (yalnızca `package_installer` bloğu ve istek yönlendirmesi)

**Interfaces:**
- Consumes: `package_installer` eylemleri `inspect`, `install`, `cancel`, `refresh_env` ve durum `job`/`env` (Görev 19); `nautilus_cut_paste` durumu (Dosyalar eklentisi satırı; yoksa "kurulu değil").
- Produces (`request`): `pub enum Request { Wizard, Page(String), InstallPackage(PathBuf) }`; `--install-package=<yol>` ayrıştırması.
- Produces (`install_package`): `pub fn present(app: &adw::Application, proxy: UbikitProxy<'static>, path: PathBuf)`; saf `pub struct InstallView { pub title: String, pub rows: Vec<(String, String)>, pub warnings: Vec<String>, pub install_enabled: bool, pub disabled_reason: Option<String> }`; `pub fn view_for(info: &Value) -> InstallView`; `pub fn job_text(job: &Value) -> String` ("Preparing…", "Waiting for permission…", "Installing… %d%%", "Installed: %s", "Could not install: %s").
- Produces (`package_installer`): `pub fn build(proxy) -> gtk::Widget`; satırlar `package-installer-enabled`, `package-installer-watch`, `package-installer-trash`, `package-installer-choose`, `package-installer-appimage-dir`, `package-installer-requirements`.

<!-- BODY: Task 20 -->

### Task 21: Dosyalar kısayolları — Nautilus Python eklentisi, daemon özelliği, ayarlar sayfası

Tek dosyalık Nautilus 4 Python eklentisini (§11.1–11.3: "Panodaki görseli buraya yapıştır", "Rafa ekle", "Ubikit
ile kur"; yalnızca önbellekli zaman uyumsuz D-Bus, her geri çağrı `try/except`) ve saf yardımcılarının birim
testlerini, ince `nautilus_cut_paste` daemon özelliğini (§11.4, §15.5) ve "Dosyalar Kısayolları" sayfasını (§17.6)
yazar; `make test-python` ve `pot` Python adımını ekler.

**Files:**
- Create: `data/nautilus/ubikit-nautilus.py`, `tests/nautilus/test_ubikit_nautilus.py`
- Modify: `crates/ubikitd/src/features/nautilus_cut_paste.rs`
- Create: `crates/ubikit-settings/src/nautilus_cut_paste.rs`; Modify: `crates/ubikit-settings/src/{main,client,window,search}.rs` (yalnızca `nautilus_cut_paste` bloğu)
- Modify: `Makefile` (`test-python: python3 -m unittest discover -s tests/nautilus`; `check` bağımlılığı; `pot`'a `xgettext --language=Python --keyword=_ --keyword=ngettext:1,2 -j` adımı, girdi `$(filter %.py,$(shell cat po/POTFILES))`)

**Interfaces:**
- Consumes: `tests/vectors/unique-names.json` (Görev 3), `tests/vectors/clipboard-mime.json` alt kümesi (Görev 5); D-Bus `Invoke("shelf", "add"|"open", …)` (Görev 15), `Invoke("package_installer", "request_install", {path})` (Görev 19), `Invoke("nautilus_cut_paste", "hello", {version})`; `GetState` ve `FeatureStateChanged`.
- Produces (Python, saf): `EXTENSION_VERSION = 1`; `menu_items_for(state: dict, kind: str, *, folder_local_writable: bool = False, clipboard_formats: list[str] = (), files: list[dict] = ()) -> list[str]` (öğe kimlikleri `"paste-image"`, `"add-to-shelf"`, `"install"`); `pasted_image_name(now: time.struct_time, existing: list[str]) -> str`; `is_installable(name: str) -> bool`; `unique_name(existing, name) -> str` (Rust ile aynı vektörler); sınıf `UbikitMenuProvider(GObject.GObject, Nautilus.MenuProvider)`.
- Produces (`ubikitd::features::nautilus_cut_paste`): `pub const ID = "nautilus_cut_paste"`; `NautilusCutPaste::new(env: Rc<dyn EnvProbe>, home: PathBuf)`; eylemler `hello {version: u}`, `refresh {}`, `retry`; durum `{python_nautilus: "installed"|"missing", extension_file: "installed"|"missing", extension_seen: b, extension_outdated: b}` (`EXPECTED_EXTENSION_VERSION = 1`).
- Produces (`ubikit-settings`): `nautilus_cut_paste::build(proxy) -> gtk::Widget`; satırlar `nautilus-cut-paste-enabled`, `nautilus-extension`, `nautilus-paste-image`, `nautilus-add-to-shelf`, `nautilus-rename-note`; "Dosyalar'ı yeniden başlat" → `nautilus -q` (onaylı).
- Produces (Makefile): hedef `test-python`; `check: lint test test-extension test-python check-po`.

<!-- BODY: Task 21 -->

### Task 22: Servis bağlama ve D-Bus entegrasyon testleri

Altı özelliği gerçek ve sahte `Desktop` ile `features::all()`'a kaydeder, kataloğu `implemented = true` yapar
(`implemented_set_matches_phase_five`), `Testing`'i masaüstü sahtesiyle bağlar ve `crates/ubikitd/tests/dbus_clipboard.rs`'te
§22.3'ün dokuz senaryosunu özel bus'ta çalıştırır (devralma için `GSETTINGS_BACKEND=keyfile` + `--restore-keybindings`).

**Files:**
- Modify: `crates/ubikit-core/src/catalog.rs` (altı girdiye `.done()`, `implemented_set_matches_phase_two` → `implemented_set_matches_phase_five`)
- Modify: `crates/ubikitd/src/features/mod.rs` (`all()` kaydı), `crates/ubikitd/src/main.rs`, `crates/ubikitd/src/app.rs` (`Desktop` kurulumu, `Built` alanı `desktop_fake`), `crates/ubikitd/src/desktop/real.rs` (gerçek portların son bağlanışı)
- Create: `crates/ubikitd/tests/dbus_clipboard.rs`; Modify: `crates/ubikitd/tests/support/mod.rs` (desktop sahtesi ortamı), `Makefile` (`test` hedefine `--test dbus_clipboard`)

**Interfaces:**
- Consumes: Görev 4, 7, 8, 13, 15, 19, 21'in özellik kurucuları; `desktop_from_env` + `FakeDesktop` (Görev 3); `restore_keybindings` (Görev 7); fikstür betikleri (Görev 18).
- Produces: `features::all(conn, tx) -> Built` altı yeni özellikle; `Built { …, desktop_fake: Option<Rc<FakeDesktop>> }`; `ubikitd`'yi `UBIKIT_DESKTOP_FAKE=1` + geçici XDG dizinleriyle başlatan `support::spawn_daemon_with_desktop_fake(env: &[(&str, &str)])`; GetCatalog'da altı özellik `implemented: true`, kurulabilir.

<!-- BODY: Task 22 -->

### Task 23: Kapanış — çeviriler, paketleme, kabul yardımcıları ve kabul çalıştırması

Bütün yeni kaynakları `po/POTFILES`'a ekler, `po/check-extraction.sh`'i Python'a genişletir ve Türkçe çeviriyi §19
sözlüğüyle **eksiksiz** yapar (`make check-po`); `install.sh`/`uninstall.sh`/`deb-assets.sh`/`postrm`/cargo-deb
meta verisini §23'e göre günceller (`--restore-keybindings` sırası, `pkill -x ubikit-shelf`, AppImage ürünlerine
dokunmama); `tests/clipboard/fixtures.sh`'i yazar ve §25 kabulünü dconf anlık görüntüsüyle çalıştırır ("(elle)"
adımlar kullanıcıya bırakılır).

**Files:**
- Modify: `po/POTFILES`, `po/ubikit.pot`, `po/tr.po`, `po/check-extraction.sh`
- Modify: `packaging/install.sh`, `packaging/uninstall.sh`, `packaging/deb-assets.sh`, `packaging/debian/postrm`, `crates/ubikitd/Cargo.toml` (`[package.metadata.deb]`: `/usr/bin/ubikit-shelf`, Shelf hizmet dosyası, `/usr/share/nautilus-python/extensions/ubikit-nautilus.py`; `depends += libgdk-pixbuf-2.0-0`; `recommends += python3-nautilus, packagekit, squashfs-tools`; `suggests += libfuse2t64`)
- Create: `tests/clipboard/fixtures.sh`
- Modify: `README.md` (Aşama 5 özellikleri ve elle kurulacak isteğe bağlı paketler)

**Interfaces:**
- Consumes: tüm görevler.
- Produces (`fixtures.sh`, `source` edilir): `ubk_invoke FEATURE ACTION JSON`, `ubk_state FEATURE`, `ubk_dconf_snapshot`, `ubk_dconf_restore`, `ubk_copy_text TEXT`, `ubk_copy_html HTML TEXT`, `ubk_copy_png FILE`, `ubk_copy_files PATH...`, `ubk_copy_secret TEXT`, `ubk_clip_read`, `ubk_hist [QUERY]` (`list` → `jq`).
- Produces (kurulum): `~/.local/bin/ubikit-shelf`, `~/.local/share/dbus-1/services/io.github.furkan.Ubikit.Shelf.service`, `~/.local/share/nautilus-python/extensions/ubikit-nautilus.py` (0644); `python3-nautilus` yoksa yalnızca bilgi satırı; kaldırmada `~/.local/bin/ubikitd --restore-keybindings` ikili silinmeden önce.

<!-- BODY: Task 23 -->

---

## Görev bağımlılıkları ve paralellik

| Görev | Başlık | Önce bitmesi gerekenler | Birlikte çalışabilir (≤ 3 aynı anda) |
|---|---|---|---|
| 1 | G1 prototip kapısı | — | — (tek başına, gerçek oturum) |
| 2 | Katalog, şemalar, "Planlanmadı", yol haritası notu | 1 | 3 |
| 3 | Çekirdek yardımcıları + masaüstü portları | 1 | 2 |
| 4 | URL temizleme (çekirdek + daemon + ayarlar) | 2, 3 | 5, 6, 7, 18 |
| 5 | Eklenti pano çekirdeği | 1, 2 | 4, 6, 7, 18 |
| 6 | Pano geçmişi çekirdeği | 2, 3 | 4, 5, 18 |
| 7 | Otomatik temizleme + devralma + oturum/kısayol portları | 3, 6 (`write_private_atomic`) | 4, 5, 9, 18 |
| 8 | `clipboard_history` daemon özelliği | 6, 7 | 9, 18, 19, 21 |
| 9 | Eklenti `Paster` + kısayol yöneticisi | 5, 6 (app-key vektörleri) | 7, 8, 18 |
| 10 | Eklenti hızlı pencere | 8 (JSON sözleşmesi), 9 | 12, 18, 19, 21 |
| 11 | Eklenti Araçlar sekmesi + üst bar önizlemesi | 4, 10 | 12, 18, 19, 21 |
| 12 | Ayarlar: Pano Geçmişi, app_picker, çakışmalar | 6, 8 | 10, 11, 18, 19 |
| 13 | Düz metin yapıştırma uçtan uca | 9, 12 | 11, 18, 19 |
| 14 | G2 prototip kapısı | 3 | — (tek başına, gerçek oturum) |
| 15 | Raf deposu + `shelf` daemon özelliği | 2, 3, 6, 14 | 18, 19, 21 |
| 16 | `ubikit-shelf` uygulaması | 15 | 17, 19, 21 |
| 17 | Eklenti raf + Raf ayarlar sayfası | 11, 12, 14, 15 | 16, 19 |
| 18 | Paket çekirdeği + fikstürler | 3 | 4–13, 15–17, 19 (bağımsız) |
| 19 | `package_installer` daemon özelliği | 3, 18 | 8, 10–13, 15–17 |
| 20 | Ayarlar: Paket Yükleyici + "Paket kur" penceresi | 19 | 15, 16, 18 |
| 21 | Dosyalar kısayolları (Python + daemon + ayarlar) | 2, 3, 5 (MIME vektörü) | 8, 10, 15, 16, 19 |
| 22 | Servis bağlama + D-Bus entegrasyon testleri | 4, 7, 8, 13, 15, 19, 21 | 16, 17, 20 |
| 23 | Kapanış: çeviriler, paketleme, kabul | hepsi | — (tek başına) |

**Önerilen dalgalar (her dalga en çok 3 görev; dalga sonunda kapsamlı denetim):** 5.0: T1 → T2 ∥ T3. 5.1: T4 ∥ T5 ∥ T6.
5.2: T7 ∥ T9 ∥ T18 → T8 ∥ T21 → T10 ∥ T12 ∥ T19. 5.3: T11 ∥ T13 → T20. 5.4: T14 (tek başına) → T15 → T16 ∥ T17.
5.7: T22 → T23. Koordinatör, "Birlikte çalışabilir" sütununu ve aşağıdaki sahiplik kurallarını
birlikte gözeterek sırayı değiştirebilir; G1 ve G2 her zaman tek başına koşar.

**Ayarlar şeridi kuralı:** `crates/ubikit-settings/src/{main,client,window,search}.rs` her ayarlar görevinde (4, 12,
13, 17, 20, 21) yalnızca kendi özelliğinin bloğuyla değişir; bu altı görevden **aynı anda en çok biri** çalışır
(birleşme çatışmasını önlemek için). Görev 2'nin `hub.rs`/`labels.rs` değişikliği bu kurala girmez.

**Dosya sahipliği (paylaşılan dosyalar tek sahipli; sıralı sahipler parantezde):**

- `data/io.github.furkan.Ubikit.gschema.xml`, `crates/ubikit-core/src/{settings,transfer,runtime}.rs`, `crates/ubikit-core/tests/schema_xml.rs`, `crates/ubikitd/tests/dbus_api.rs`, `crates/ubikit-settings/src/{hub,labels}.rs`, `docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md` → Görev 2.
- `crates/ubikit-core/src/catalog.rs` → Görev 2 (meta veri) → Görev 14 (yalnızca G2 başarısızsa `shelf`) → Görev 22 (`.done()`).
- `crates/ubikit-core/src/lib.rs`, `crates/ubikit-core/src/text.rs`, `unique_name.rs`, bütün iskelet dosyalarının **oluşturulması**, `crates/ubikitd/src/desktop/{mod,fake,spool,images}.rs`, `crates/ubikitd/src/{testing,app}.rs` (Testing), `crates/ubikitd/src/metrics/notify.rs`, kök `Cargo.toml` (`gdk-pixbuf`) → Görev 3; `desktop/mod.rs` trait imzaları sonradan **değişmez** (gerekirse rapor edilir, koordinatör karar verir).
- `crates/ubikitd/src/desktop/real.rs` → Görev 3 → Görev 22. `crates/ubikitd/src/main.rs` → Görev 3 → Görev 7 (`--restore-keybindings`) → Görev 22. `crates/ubikitd/src/features/mod.rs` → Görev 3 (`pub mod`) → Görev 22 (`all()`). `crates/ubikitd/src/app.rs` → Görev 3 → Görev 22.
- `crates/ubikit-core/src/clipboard/mod.rs` → Görev 3 (iskelet) → Görev 6. `clipboard/paste_rules.rs` → Görev 6 (`app_key`) → Görev 13. `crates/ubikit-core/src/shelf/mod.rs` → Görev 3 → Görev 14 (`DND_SUPPORTED`) → Görev 15.
- Kök `Cargo.toml`/`Cargo.lock` → Görev 3 → Görev 16 (`members`). `crates/ubikitd/Cargo.toml` → Görev 3 → Görev 23 (deb meta verisi). `Makefile` → Görev 21 (`test-python`, `pot` Python) → Görev 22 (`dbus_clipboard`).
- `extension/…/clipboard/source.js` → Görev 1 (sabitler; sonradan değişmez) → Görev 5 (gövde). `clipboard/core.js` → Görev 5 → Görev 9 → Görev 10. `clipboard/paster.js`, `paste-model.js` ve testleri → Görev 9 → Görev 13. `tests/extension/fake-clipboard.js` → Görev 5 → Görev 9.
- `extension/…/extension.js` → Görev 5 → Görev 17. `panel/model.js`, `shortcuts.js` → Görev 9. `panel/indicator.js`, `panel/topbar-extras.js` → Görev 11 → Görev 17. `stylesheet.css` → Görev 10 → Görev 11 → Görev 17 (her biri yalnızca kendi seçici bloğu).
- `tests/vectors/*.json` → onu oluşturan görev (Görev 3, 4, 5, 6, 17); tüketenler değiştirmez.
- `docs/superpowers/specs/2026-10-14-ubikit-asama5-pano-dosyalar-design.md` → Görev 1 (G1 satırları) ve Görev 14 (G2 satırları); başka görev spec'i değiştirmez.
- `po/`, `packaging/`, `README.md`, `tests/clipboard/fixtures.sh` → yalnızca Görev 23. `tools/proto/` → Görev 1 ve 14.

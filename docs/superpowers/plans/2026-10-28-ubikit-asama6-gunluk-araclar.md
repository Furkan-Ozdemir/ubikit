# Ubikit Aşama 6 (Günlük araçlar) Uygulama Planı

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `tools` grubundaki dört özelliği (`quick_launcher`, `quick_toggles`, `cleaning_mode`, `scratchpad`) Vorssaint davranışına en yakın biçimde uçtan uca kurulabilir hâle getirmek; planlanmayan ve Ubuntu'da desteklenmeyen 27 katalog girdisini her kullanıcı yüzeyinden gizlemek; iki prototip kapısını (G1 modal kapmanın tuş kapsamı, G2 görünür ekranda tıklama engeli) ve GtkSourceView derleme kontrolünü (B1) ilgili kod yazılmadan önce kapatmak.

**Architecture:** Arayüz GNOME Shell eklentisinde (ortak `ui/modal-surface.js` iskeleti üzerinde hızlı panel ve temizleme kaplaması; Kontroller sekmesinde ve hızlı panelde aynı `TogglesView`; karalama penceresinin yerleşimi), tercih ve veri `ubikitd`'de (dört yeni `Feature`, çöp/dosya seçici/uygulama etkinleştirme portları `desktop/` arkasında, `FakeDesktop` ile sahtelenir). Karalama defteri D-Bus ile etkinleştirilen ayrı GTK4 süreci `ubikit-scratchpad`'dir; not deposunun tek yazarı daemon'dur. Saf kurallar (görünürlük, sıra temizliği, çıkarma planı, belge kuralları, biçim işaretleri, Markdown) `ubikit-core`'da; Shell'e bağlı mantık enjekte edilen `env` nesneleriyle gjs'te sınanır.

**Tech Stack:** Aşama 5 yığını (Rust 1.85+ workspace, zbus 5.19, glib/gio 0.22, gtk4 0.11 `v4_14`, libadwaita 0.9 `v1_5`, gdk-pixbuf 0.22, serde/serde_json, thiserror 2, async-trait, async-channel 2, futures 0.3, tracing, gettext-rs 0.8, libc 0.2; GJS 1.80 ESM, ESLint 9) + **`sourceview5 0.11.2`** (yalnızca B1 geçerse, `ubikit-scratchpad`'de isteğe bağlı özellik) ve yeni crate **`ubikit-scratchpad`** (gtk4 + libadwaita + zbus). Çalışma zamanı: gvfs çöp arka ucu (`trash:///`), UDisks2 (Aşama 2 çıkarma yolu), `org.gtk.gtk4.Settings.FileChooser` / `org.gtk.Settings.FileChooser`, Mutter RemoteDesktop/ScreenCast (yalnızca prototiplerde, özel veriyolunda).

**Spec:** `docs/superpowers/specs/2026-10-28-ubikit-asama6-gunluk-araclar-design.md` (bu planda `§n` o dokümanın bölümü, `Dn` karar günlüğü satırıdır). Davranış kaynağı: `docs/research/vorssaint-daily-tools.md` (`R§n`). Stil referansı: `docs/superpowers/plans/2026-10-14-ubikit-asama5-pano-dosyalar.md`. Uygulayıcı hem bu planın kendi görevini hem spec'in andığı bölümleri okur; uzun satır/metin tabloları (ayar satırları §15.2–15.5, terim sözlüğü §17, kabul §23) spec'te kalır ve görev o tabloyu adıyla bağlar.

## Global Constraints

Aşama 0–5'ten (aynen geçerli):

- Hedef: Ubuntu 24.04 LTS, GNOME Shell 46.0, Mutter 14, Nautilus 46, GTK 4.14.5, libadwaita 1.5.0, Wayland (X11 en iyi çaba, test edilmez). `metadata.json` `shell-version` değişmez.
- Lisans GPL-3.0-or-later; yorum alabilen **her kaynak dosyanın ilk satırı** dile uygun yorumla `SPDX-License-Identifier: GPL-3.0-or-later` (Rust/JS `//`, Python/sh/Makefile/`.service.in` `#`, XML/CSS `<!-- -->`/`/* */`; shebang varsa ikinci satır). JSON vektör dosyaları hariç.
- Kimlikler: uygulama `io.github.furkan.Ubikit`; D-Bus adı/arayüzü `io.github.furkan.Ubikit1`, nesne yolu `/io/github/furkan/Ubikit`; raf `io.github.furkan.Ubikit.Shelf`; **yeni** karalama uygulaması `io.github.furkan.Ubikit.Scratchpad` (nesne yolu `/io/github/furkan/Ubikit/Scratchpad`); eklenti UUID `ubikit@furkan.github.io`; gettext alanı `ubikit`; özellik şemaları `io.github.furkan.Ubikit.<id-kebab>` (`/io/github/furkan/Ubikit/features/<id-kebab>/`); kısayol anahtarları `ubikit-` önekli ve küresel benzersiz.
- Katalog ID'leri kalıcıdır, asla yeniden kullanılmaz/adlandırılmaz; `installed-features` yalnızca `ubikitd` yazar. **Tek yazar kuralı:** eklenti ayar **yazmaz** (Aşama 5 eylemleri + bu aşamada `quick_launcher.set_layout`, `cleaning_mode.report_active`, `scratchpad.set_geometry` → daemon `ctx.set` ya da daemon'un durum dosyası); ayarlar uygulaması düz anahtarları doğrudan bağlar. Daemon'un GNOME/GTK şemalarına yazdığı yalnızca iki yer vardır: Aşama 5'in `org.gnome.shell.keybindings toggle-message-tray`'i ve bu aşamanın `org.gtk.gtk4.Settings.FileChooser show-hidden` + `org.gtk.Settings.FileChooser show-hidden` (yalnızca `set_hidden_files` kullanıcı eylemiyle; kaldırmada geri alınmaz, D6).
- Eklenti ayar okumaz; tek istisnalar kısayol anahtarlarını `Main.wm.addKeybinding`'e vermek ve `…monitor` şemasını salt okumaktır. Eklentinin her tercihi özellik durum JSON'undan gelir (§13).
- D-Bus API sürümü **1** kalır (yalnızca eklemeler ve `GetCatalog`'dan gizli girdilerin çıkması, §2.3). `_` önekli eylemler yalnızca `Msg::Internal` ile gelir; dışarıdan `InvalidArgs("Bilinmeyen eylem: {}")`. Eksik/yanlış tipli argüman `InvalidArgs`, sayılar aralığa kırpılır; çalışmayan özelliğe çağrı `NotRunning`; D-Bus'tan çıkan her hata metni oluşturulduğu yerde çevrilir.
- Servis tokio kullanmaz (GLib ana döngüsü + zbus `async-io`); runtime uzun işi `await` etmez; uzun işler `glib::spawn_future_local` (testlerde `QueueSpawner`) + `_` iç eylemleri: `_count`, `_trash`, `_eject`, `_hidden` (quick_toggles), `_saved`, `_activated` (scratchpad). Yeni iş parçacığı yok.
- Yeni bağımlılık yalnızca `sourceview5 = "0.11.2"` (`features = ["v5_12", "gtk_v4_14"]`, `ubikit-scratchpad`'in isteğe bağlı `sourceview` özelliği arkasında; B1 sonucu varsayılan özelliği belirler) ve yeni workspace üyesi `crates/ubikit-scratchpad`; Markdown/Unicode crate'i yok (D19); UUID `glib::uuid_string_random()`; JS kütüphanesi eklenmez.
- Kaynak dil İngilizce; kullanıcıya görünen her dizgi çevrilebilir (Rust `gettext`/`ngettext`/statiklerde `n_()`, `{}` yer tutucuları `crate::i18n::fill`; JS `_()`/`ngettext()` + `%s`/`%d`); §17 terim sözlüğü bağlayıcıdır ("Çöp", "Hızlı eylemler", "Temizleme modu", "Karalama defteri", hitap "siz"); Türkçe çeviri **eksiksiz** olmalı ve `make check-po` geçmelidir.
- Ağ erişimi yok, telemetri yok. Günlüklere ve hata iletilerine **not metni, sekme adı ve basılan tuş asla yazılmaz** (yalnızca eylem, sekme sayısı, bayt boyutu, hata türü; tuş adı yalnızca `tools/proto/` prototiplerinde). Durum sinyalleri not metni ve sekme adı taşımaz; not metni yalnızca `scratchpad.load` dönüşündedir.
- **Gizli girdiler (§2, D1, D27):** `!catalog::Entry::visible()` olan 27 girdi (§2.1) hiçbir kullanıcı yüzeyinde görünmez: Özellik Merkezi, ayar araması, sihirbaz, ön ayarlar, üst bar paneli, eklenti, hızlı panel. Kimlikleri katalogda saklı kalır (`catalog::find` bulur), `SetInstalled`/`SetEnabled`/`Invoke` `NotImplemented` döner, içe aktarmada `skipped`'e düşer; ad/açıklama msgid'leri çevrili kalır (D28). Yeni kod gizli bir kimliği listelemez, göstermez, önermez. Dynamic Island'ın 13 `island*` kimliği katalogdan silindi (Görev 3b, 2026-11-27); `catalog::RETIRED_IDS`'tedir, yeniden kullanılmaz, çağrılar `UnknownFeature` döner.
- Commit mesajları İngilizce, Conventional Commits; her commit şu satırla biter: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- **Uygulayıcı ajanlar `sudo`/`pkexec` çalıştırmaz, paket kurmaz, polkit penceresi tetiklemez.** B1'in `sudo apt install libgtksourceview-5-dev` adımını **kullanıcı** yapar: `pkg-config --exists gtksourceview-5` başarısızsa ajan durur ve BLOCKED raporlar; kullanıcı kurmamayı seçerse §4.3 yedeği (GtkTextView) uygulanır (Görev 13). Fiziksel tuş/dokunmatik yüzey/fare ölçütleri, USB bellek takma, oturumu kapatıp açma ve kabulde kendi Çöpünü boşaltma da kullanıcı adımıdır; ajan yalnızca sonucu ölçer (§4, §16, §23 "(elle)").

Aşama 6'ya özgü sabitler (spec'ten birebir):

- Hızlı panel (§7): 420 px × ölçek, köşe 22 px, 3 sütun, 46 px ikon kutusu, 8 px yeşil nokta, 130 ms solma (Hareketi azalt açıksa animasyonsuz); konum imlecin monitörü, yatay orta, merkez alttan 0,62, her kenardan ≥ 16 px × ölçek; ilk 9 görünür kutucukta 1–9 rozeti; başlatma gecikmeleri `clipboard_history` 120 ms, `cleaning_mode` 150 ms, `scratchpad` ve `shelf` 100 ms; Araçlar kartı → panel 100 ms; `item-order`/`hidden-items` en çok 64 kimlik.
- Hızlı eylemler (§8): satır sırası sabit Çöp, Diskler, Gizli dosyalar (D5); hata görünürlüğü 2,4 s; UDisks2 erişilemezse sonraki çıkarmalar 30 s boyunca hemen `Failed` (Aşama 2 `UDISKS_RETRY`); disk dışlama listesi tektir: `io.github.furkan.Ubikit.monitor-disk eject-excluded` (D7).
- Temizleme modu (§9): Esc×5 (`UNLOCK_PRESSES = 5`), iki Esc arası ≤ 6000 ms (`PRESS_WINDOW_MS`), otomatik tekrar sayılmaz, başka her tuş sıfırlar; fare bırakma bekleme 15 ms aralıkla en çok 5000 ms (`RELEASE_WAIT_MS`, sentetik bırakma yok); `auto-unlock-minutes` 5 ∈ 1–60 (dışı okurken 5; kapatılamaz, D13); kalan süre metni dakikada bir; kart/hızlı panel → kilit 150 ms; siyah kipte 64 px simge, 12 px noktalar (dolu beyaz, boş %30 beyaz); görünür kipte kök `rgba(0,0,0,0.01)`, HUD 280 px, 6 px noktalar; bitiş nedenleri `button`, `escape`, `timeout`, `locked`, `session`, `disabled`, `grab_failed`.
- Karalama defteri (§10, §11.4): en çok 12 sekme, ad ≤ 40 Unicode skaler, belge (JSON) ≤ 16 MiB, debounce 800 ms, gizlerken anında kayıt, süreç boşta 60 s sonra çıkar; pencere 380×300, en küçük 280×220, merkez alttan 0,58, kenar ≥ 16 px; `set_geometry` genişlik 280–8192 / yükseklik 220–8192'ye kırpılır; geometri boyut/konum değişimi bittikten 500 ms sonra ve gizlenirken gönderilir; `text-size` 13 ∈ 10–22; `background-opacity` 0 ∈ 0–100, 5'in katına yuvarlanır, GTK'da `alpha(@window_bg_color, 0.85 + 0.15 × v/100)` (D23); `retention` `never` | `day` (86 400 s) | `week` (604 800 s) | `month` (2 592 000 s), yalnızca özellik başlarken ve `load`'da (D25); "Kopyalandı" 1,5 s.
- Kısayollar (D8, §14.1): hızlı panel `['<Control><Super>v']` (`shortcut-enabled` **true**), karalama defteri `['<Control><Alt><Super>n']` (`shortcut-enabled` **false**); kipler `NORMAL | OVERVIEW`; `shortcut_ready` her ikisinde hep `true`. `cleaning_mode` ve `quick_toggles` kısayol almaz.
- Araçlar sekmesi kart sırası (D26): `['clipboard', 'url', 'shelf', 'scratchpad', 'cleaning', 'launcher']`; her kart özellik kurulu ∧ `show_in_panel` iken görünür.
- Depolama (§12): `~/.local/share/ubikit/` altı dizinler **0700**, dosyalar **0600**, izinler her yazımda yeniden uygulanır; atomik yazım `clipboard::persist::write_private_atomic` (`<ad>.tmp-<pid>` → `fsync` → `rename` → dizin `fsync`), okuma `clipboard::persist::read_private` (`O_NOFOLLOW | O_NONBLOCK`); not dosyası `~/.local/share/ubikit/scratchpad/pads.json`, yazım geri okunarak doğrulanır; **okunamayan not dosyası asla üzerine yazılmaz ve kendiliğinden kenara alınmaz**, `pads.json.bad-<unix>` yalnızca kullanıcının "Kenara al" eylemiyle oluşur ve budanmaz (D17); tek yeni durum dosyası `${XDG_STATE_HOME:-~/.local/state}/ubikit/scratchpad-geometry.json` (0600, ayar değil, dışa aktarılmaz, `--purge` siler).
- Prototip kapıları (§4): G1 sonucu `extension/ubikit@furkan.github.io/cleaning/capabilities.js` `MEDIA_KEYS_BLOCKED`, `MEDIA_KEYS_VIA_INJECTION` ve Rust aynası `ubikit_core::cleaning::MEDIA_KEYS_BLOCKED`; G2 sonucu `capabilities.js` `VISIBLE_MODE` ve `ubikit_core::cleaning::VISIBLE_MODE`; B1 sonucu `crates/ubikit-scratchpad/Cargo.toml`'daki `default` özellik kümesi. Üçü de spec §4 ve §25'e tek satırla yazılır ("G1 sonucu: başarılı/başarısız — kanıt: …"). Kapı sonuçlanana kadar güvenli varsayılan: `MEDIA_KEYS_BLOCKED = false`, `MEDIA_KEYS_VIA_INJECTION = false`, `VISIBLE_MODE = false`, GtkTextView. Prototip kodu `tools/proto/` altındadır, kurulmaz, `make check`'e girmez.
- **Gerçek oturumda yapılan her iş** (G1/G2 Part B, kabul) **dconf anlık görüntüsüyle başlar, geri yükleme ve özdeş döküm denetimiyle biter**: Görev 24'ten önce `. tests/clipboard/fixtures.sh && ubk_dconf_snapshot` + `dconf dump /org/gtk/gtk4/settings/file-chooser/ > $XDG_RUNTIME_DIR/ubk-dconf-fc4.ini` + `dconf dump /org/gtk/settings/file-chooser/ > $XDG_RUNTIME_DIR/ubk-dconf-fc3.ini`; bitişte `ubk_dconf_restore` (iki dosya seçici dizini de aynı `_ubk_dconf_sync` ile) ve her dizin için yeniden alınan dökümün `cmp` ile özdeş olduğu gösterilir. Görev 24'ten sonra `tests/tools/fixtures.sh` (`ubk_dconf_snapshot` / `ubk_dconf_restore` + `ubk_notes_backup` / `ubk_notes_restore`).
- **Yalıtılmış testler:** otomatik testler özel D-Bus (`dbus-run-session`, `UBIKIT_TEST_BUS`), `GSETTINGS_BACKEND=memory`, geçici `HOME`/`XDG_DATA_HOME`/`XDG_STATE_HOME`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME`/`XDG_RUNTIME_DIR`, `UBIKIT_DESKTOP_FAKE=1` (`FakeDesktop` + `Testing` `desk_*`) ve sahte sistem kaynakları kullanır. **Spec'teki `UBIKIT_SYSTEM_FAKE=1` yazımı bu depoda `UBIKIT_SYSTEM_SOURCE=fake` + `UBIKIT_SYSTEM_FAKE_FIXTURE=<json>`'dur** (`features/mod.rs::system_sources`). Hiçbir test gerçek Çöpe, gerçek diske/bağlamaya, gerçek dconf/GSettings'e, kısayollara, panoya, sese, güce ya da kullanıcının not dosyasına dokunmaz; gerçek oturuma sentetik girdi gönderilmez; gerçek Çöp boşaltılmaz, gerçek disk çıkarılmaz; gnome-shell/pipewire yeniden başlatılmaz; oturum kapatılmaz.
- **Ayarlar araması:** yeni her ayar satırı kararlı bir widget adı (`.name("<satır-kimliği>")` ya da `set_widget_name("…")`, §15.2–15.5 tablolarındaki kimlik) taşır ve `crates/ubikit-settings/src/search.rs` `ENTRIES`'e `SearchEntry {page, row, title, subtitle, keywords}` olarak eklenir (koşullu gizlenen satırlar dahil, §15.6); `page_source` yeni sayfayı kaydeder; `every_*` testleri dört sayfayı kapsar.
- **En çok 3 alt ajan aynı anda** çalışır (kullanıcı kuralı; daha fazlası Claude Code'u çökertiyor; kapı şeridi de bir ajan sayılır). Paralel görevler yalnızca kendi "Files" listesindeki yolları değiştirir; `git add` yalnızca kendi dosyalarıyla (asla `-A`/`.`/`commit -a`); `.git/index.lock` hatasında 2 s bekleyip en çok 5 kez yeniden dener; komşu görevin dosyasındaki hatayı düzeltmez, raporlar; testleri kendi crate'iyle sınırlar (`cargo test -p <crate>`).
- **`po/` yalnızca son görevindir (Görev 24).** Önceki görevler `make check` yerine `cargo fmt --all --check`, ilgili crate'te `cargo clippy -p <crate> --all-targets -- -D warnings` + `cargo test -p <crate>`, gerekiyorsa `make test-extension` ve `npx --no-install eslint extension tests/extension` çalıştırır; D-Bus testleri için `make schemas` + Görev 3'te yazılı `dbus-run-session` satırı; `po/`'da değişiklik olursa `git checkout -- po/` ile geri alır; `make check-po`/`make pot` çalıştırmaz.
- Aşama 1–5 dersleri bağlayıcıdır: JS `replace` ikinci argümanı daima fonksiyon; saf JS modelleri (`*-model.js`, `unlock.js`, `capabilities.js`) hiçbir `gi://`/`resource:///` içe aktarmaz; **gjs testlerinin içe aktardığı Shell tarafı sınıflar (`ModalSurface`, `CleaningMode`, `LauncherController`, `ScratchpadShell`) `resource:///`, `gi://St`, `gi://Clutter` içe aktarmaz; Shell'e bağlı her çağrı yapıcıya verilen `env` nesnesinden gelir** (gerçeği `ui/shell-env.js`, `cleaning/shell-env.js` kurar; Aşama 5 `shellPasterEnv` deseni); GTK sayfaları alt öğelere yalnızca zayıf referans tutar, işleyici bağlandığı öğeyi yakalamaz, izleyiciler `destroy`'da durur; kullanıcı/sistem metni taşıyan satırlar `plain::row`/`plain::expander` ile kurulur; GNOME Shell 46 API'leri `gresource extract /usr/lib/gnome-shell/libshell-14.so <yol>` kaynaklarına karşı doğrulanır; uygulama başlatma `launcher::spawn_scoped` ya da `AppActivator` ile, `ubikitd`'den doğrudan GUI süreci başlatılmaz; `FakeDesktop` saatleri: `desk_wall` yalnız duvar saatini, `desk_advance` ikisini birden ilerletir.

## Review Focus

Spec'in ima ettiği ama hiçbir spec testinin yoklamadığı, kullanıcıyı en olası ısıracak beş girdi/durum (en olası önce). Her satırın testi sahibi görevin adımlarına eklendi.

1. **Eski zaman uyumsuz sonuçlar:** `refresh`'in `_count`'u bir `empty_trash`/`eject_all` bittikten sonra gelirse ya da özellik durdurulup yeniden başladıktan sonra eski bir `_count`/`_trash`/`_eject` gelirse, satır eski sayıyı göstermemeli → her iş bir belirteç taşır, yalnızca son belirteç uygulanır (Görev 10: `stale_count_after_empty_is_ignored`, `results_after_restart_are_dropped`).
2. **Daemon yeniden başlangıcı ve eklentinin yeniden etkinleşmesi boyunca `open_seq`/`lock_seq`:** servis kaybolup döndüğünde (durum haritası boşalır, sayaç 0'dan başlar) hiçbir panel açılmamalı ve kilit kurulmamalı, sonraki gerçek istek ise çalışmalı (Görev 6: `follow_seq_survives_service_restart`; Görev 8: `restart_does_not_lock_and_the_next_request_does`).
3. **Bekleyen yerel iş varken söküm:** temizleme `start()` fare bırakmasını beklerken ya da hızlı panel bir aracın başlatma gecikmesindeyken `disable()`/`destroy()` gelirse sonradan hiçbir kilit kurulmamalı, hiçbir araç açılmamalı (Görev 8: `destroy_while_waiting_for_release_never_locks`; Görev 22: `close_during_launch_delay_launches_nothing_after_destroy`).
4. **Kayıt beklerken pencerenin kapanması ve daemon'un erişilemez olması:** gizleme/odak kaybı/SIGTERM anında kaydedilmemiş metin varsa ve gönderim başarısızsa pencere gizlenmemeli, metin bellekte kalmalı, bant görünmeli (Görev 17: `unsent_text_blocks_hiding`, `failed_flush_keeps_text_for_retry`).
5. **Panel açıkken özellik durumunun değişmesi:** düzenleme modu açıkken ya da seçili kutucuk varken bir özellik kaldırılır/`error`'a düşerse seçim kaybolmamalı, sınır dışına taşmamalı, ölü kutucuk kalmamalı, düzenleme modu sürmeli (Görev 22: `tile_removed_while_open_keeps_edit_mode_and_clamps_selection`).

---

## Dosya yapısı

Görev numaraları parantezde; birden çok görev değiştiriyorsa sıra soldan sağa. "Plan kararı" işaretli dosyalar spec §5'te yoktur: Shell'e bağlı mantığı gjs'te sınanabilir tutmak ya da tek sorumluluk için eklendi.

```
docs/superpowers/specs/2026-10-28-ubikit-asama6-gunluk-araclar-design.md   §4.1/§25 G1 (T1), §4.2/§25 G2 (T2), §4.3/§25 B1 (T13)
docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md                   §3 karar notu zaten var (satır 80); T3 yalnızca doğrular

Cargo.toml / Cargo.lock                     + crates/ubikit-scratchpad üyesi, + sourceview5 workspace bağımlılığı (T13); Cargo.lock (T13 → T17)
Makefile                                    dbus-run-session satırına --test dbus_tools (T24)
data/io.github.furkan.Ubikit.gschema.xml    dört yeni şema (T4)
data/io.github.furkan.Ubikit.Scratchpad.service.in   D-Bus etkinleştirme (T16)

crates/ubikit-core/src/
  lib.rs                                    + cleaning (T1), toggles (T10), scratchpad (T14), quick_launcher (T20)
  catalog.rs                                DROPPED_PHASES/DROPPED_IDS, planned/visible, visible(), dört girdi + .done() (T3)
  presets.rs                                `windows` kaldırılır (T3)
  runtime.rs                                catalog_json: yalnız görünür girdiler, dolu gruplar (T3)
  transfer.rs                               reserved_ids_are_skipped_on_import (T3); anahtar sayıları (T4)
  settings.rs                               QL_/QT_/CM_/SP_ sabitleri, schema_defaults, u32_range, str_choices (T4)
  cleaning.rs                               MEDIA_KEYS_BLOCKED (T1), VISIBLE_MODE (T2), sabitler + CleaningPrefs (T7)
  toggles.rs                                TogglesPrefs, eject_candidates/eject_plan/eject_summary, trash_outcome (T10)
  scratchpad/mod.rs  retention.rs  persist.rs   Document/Pad kuralları, Retention, pads.json (T14)
  scratchpad/marks.rs  markdown.rs          biçim işaretleri, önizleme blokları (T15; `pub mod` satırları T15)
  quick_launcher.rs                         ITEMS, ItemKind, clean_layout, LauncherPrefs (T20)
crates/ubikit-core/tests/schema_xml.rs      dört şema, `retention` <choices> (T4)

crates/ubikitd/src/
  desktop/mod.rs                            Trash, FileChooserPrefs, AppActivator portları; Desktop alanları; desktop_from_env (T5)
  desktop/trash.rs  filechooser.rs          gerçek gio uygulamaları (T5)
  desktop/real.rs                           ZbusShelfApp → ZbusAppActivator (T5)
  desktop/fake.rs                           sahte çöp/show-hidden/etkinleştirme + desk_trash/desk_show_hidden/desk_show_hidden_fail (T5)
  features/shelf.rs                         shelf_app → apps.activate(SHELF_APP_ID, …) (T5)
  features/monitor_disk.rs                  eject_message/unreachable_text pub(crate) (T10)
  features/mod.rs                           cleaning_mode (T7), quick_toggles (T10), scratchpad (T16), quick_launcher (T20)
  features/cleaning_mode.rs                 (T7)
  features/quick_toggles.rs                 (T10)
  features/scratchpad.rs                    (T16)
  features/quick_launcher.rs                (T20)
crates/ubikitd/tests/
  dbus_api.rs                               GetCatalog sayıları/gizli girdiler (T3)
  dbus_clipboard.rs                         nautilus_rename artık yok (T3); app_activate çağrı adı (T5)
  dbus_tools.rs                             (T3 oluşturur: katalog; T7, T10, T16, T20 kendi bölümlerini ekler)
crates/ubikitd/Cargo.toml                   [package.metadata.deb] varlıklar/depends/recommends (T24)

crates/ubikit-settings/src/
  client.rs                                 Catalog::parse savunma süzgeci (T3); has_page (T9, T12, T19, T21)
  hub.rs  labels.rs                         Unsupported/NotPlanned ve unplanned() silinir (T3)
  search.rs                                 gizli kimlik testi (T3); dört sayfanın ENTRIES + page_source (T9, T12, T19, T21)
  main.rs  window.rs                        mod + yönlendirme (T9, T12, T19, T21)
  cleaning_mode.rs                          (T9)
  quick_toggles.rs                          (T12)
  monitor/features.rs                       excluded_drives_group() dışarı alınır (T12)
  scratchpad.rs                             (T19)
  quick_launcher.rs                         (T21)
  mic_mute.rs output_switcher.rs clipboard_history.rs paste_plain.rs shelf.rs   OTHERS += karalama kısayolu (T19), hızlı panel kısayolu (T21)

crates/ubikit-scratchpad/                   yeni crate (T13 iskelet + B1; T17 uygulama)
  Cargo.toml                                [features] sourceview (B1'e göre default) (T13)
  src/main.rs  window.rs  editor.rs  format_bar.rs  preview.rs  export.rs  client.rs  i18n.rs  style.css   (T17)
  src/logic.rs                              SaveQueue, should_hide, export_name, opacity_alpha (T17; plan kararı)

extension/ubikit@furkan.github.io/
  extension.js                              CleaningMode (T8), ScratchpadShell (T18), LauncherPanel (T23)
  ui/surface-model.js                       place, insideBox, followSeq (T6)
  ui/modal-surface.js                       ModalSurface (T6)
  ui/shell-env.js                           shellModalEnv(), describeKey, accelOf (T6; plan kararı)
  history/quick-window.js                   ModalSurface'a geçer (T6)
  cleaning/capabilities.js                  G1 (T1), G2 (T2) sabitleri
  cleaning/unlock.js                        UnlockCounter (T8)
  cleaning/cleaning-mode.js                 CleaningMode + activeCleaningMode() (T8)
  cleaning/overlay.js  cleaning/shell-env.js   St kaplama görünümü; gerçek env (T8; plan kararı)
  toggles/toggles-model.js  toggles-view.js (T11)
  scratchpad/scratchpad-model.js            windowFrame, isScratchpadWindow (T18; plan kararı)
  scratchpad/scratchpad-shell.js            (T18)
  launcher/launcher-model.js                (T22)
  launcher/launcher-controller.js  active.js   denetleyici + etkin panel yuvası (T22; plan kararı)
  launcher/launcher-panel.js  hosted.js     (T23)
  panel/tool-cards.js                       registerToolCard/toolCardFactory kaydı indicator.js'ten taşınır (T8; plan kararı) → T11, T18, T23 kayıt ekler
  panel/cleaning-card.js (T8)  scratchpad-card.js (T18)  launcher-card.js (T23)
  panel/tools-model.js                      TOOL_CARDS altı kart (T8)
  panel/model.js                            visibleFeatures (T3); KEYBINDINGS + ACTIVATIONS: scratchpad (T18), quick_launcher (T23)
  panel/indicator.js                        görünür katalog (T3); tool-cards.js'e geçiş (T8); Kontroller sekmesi TogglesView (T11)
  shortcuts.js                              'scratchpad' (T18), 'launcher' (T23) etkinleştirmeleri
  icons/ubikit-cleaning-symbolic.svg (T8)  ubikit-toggles-symbolic.svg (T11)  ubikit-scratchpad-symbolic.svg (T18)  ubikit-launcher-symbolic.svg (T23)
  stylesheet.css                            .ubikit-cleaning-* (T8), .ubikit-toggle-* (T11), .ubikit-scratchpad-card (T18), .ubikit-launcher-* (T23)

tools/proto/cleaning-grab@ubikit/           G1/G2 prototip eklentisi (T1; T2 yalnızca ölçer)
tools/proto/g6-headless.sh                  yalıtılmış başsız kabuk başlatıcısı (T1)
tools/proto/g6-input.py                     Mutter RemoteDesktop/ScreenCast girdi sürücüsü, yalnızca özel veriyolu (T1)
tests/extension/harness.js                  FakeMain, FakeGrab, FakeActor, FakeTimers (T6)
tests/extension/surface-model.test.js  modal-surface.test.js   (T6)
tests/extension/unlock.test.js  cleaning-mode.test.js           (T8)
tests/extension/toggles-model.test.js                           (T11)
tests/extension/scratchpad-model.test.js                        (T18)
tests/extension/launcher-model.test.js  launcher-controller.test.js   (T22)
tests/extension/run.js  tools-model.test.js  shortcuts.test.js  (T3; T8; T18, T23)
tests/vectors/cleaning-unlock.json          (T7)
tests/vectors/launcher-grid.json            (T22)
tests/vectors/scratchpad-marks.json         (T15)
tests/tools/fixtures.sh                     ubk_* kabul yardımcıları (T24)
packaging/install.sh  uninstall.sh  deb-assets.sh   (T24)
README.md                                   derleme bağımlılığı (T24)
po/POTFILES  po/tr.po  po/ubikit.pot        (yalnızca T24)
.superpowers/sdd/phase6-acceptance.md       kabul kaydı (T24)
```

## İngilizce kaynak metinleri (plan kararı)

Spec'in yalnızca Türkçesini verdiği metinlerin msgid'leri; görevler bunları birebir kullanır, Türkçesi spec'teki metindir
(Görev 24 `po/tr.po`'ya yazar). §17 terim sözlüğündeki msgid'ler oradan alınır.

| msgid (İngilizce) | Türkçe (spec) | Kullanan |
|---|---|---|
| `The Trash isn't available in this session` | Çöp bu oturumda kullanılamıyor | T11 |
| `%d item in the Trash could not be removed.` / `%d items in the Trash could not be removed.` | Çöpteki %d öğe silinemedi. | T10 |
| `Could not change the hidden files setting: {}` | Gizli dosyalar ayarı değiştirilemedi: {} | T10 |
| `All actions are hidden. You can show them again in Settings.` | Tüm eylemler gizli. Ayarlarda yeniden gösterebilirsiniz. | T11 |
| `Settings` | Ayarlar | T11 |
| `Shown actions` / `Choose which actions the Controls tab and the quick panel show.` | Gösterilen eylemler / Kontroller sekmesinde ve hızlı panelde hangi eylemlerin görüneceğini seçin. | T12 |
| `On GNOME 46 clicks can't be blocked safely while the screen stays visible, so the screen goes dark while you clean.` | GNOME 46'da ekran görünürken tıklamalar güvenle engellenemiyor; ekran temizlik sırasında kararır. | T9 |
| `Ctrl+Alt+F1–F12 (console switching) and the power button can't be blocked. Switching to a console ends cleaning mode.` | Ctrl+Alt+F1–F12 (konsol değiştirme) ve güç düğmesi engellenemez. Konsol değiştirilirse temizleme modu kendiliğinden kapanır. | T9 |
| `Volume, brightness and media keys still work while locked.` | Ses, parlaklık ve medya tuşları kilitliyken de çalışır. | T8, T9 |
| `minutes` | dakika | T9 |
| `Lock keyboard now` (kart düğmesi ve ayar satırı aynı msgid) | Klavyeyi şimdi kilitle | T8, T9 |
| `Could not open the scratchpad: {}` | Karalama defteri açılamadı: {} | T16 |
| `You can keep up to %d scratchpad.` / `You can keep up to %d scratchpads.` (daemon `Failed`, `ngettext`; arayüz ipucu noktasız §17 msgid'i) | En çok %d karalama defteri tutabilirsiniz. | T16 |
| `The last scratchpad can't be closed.` (daemon `Failed`; arayüz bu yolu göstermez) | Son karalama defteri kapatılamaz. | T16 |
| `Scratchpad` bağlamlı (`pgettext("tool", "Scratchpad")`; katalog adı "Scratchpad" → "Karalama Defteri" ile aynı İngilizce olduğundan) | Karalama defteri | T17, T18 |
| `This note is too large; the last change was not saved.` | Bu not çok büyük; son değişiklik kaydedilmedi. | T17 |
| `Scratchpad is not installed` | Karalama defteri kurulu değil | T17 |
| `The unreadable file is kept as pads.json.bad-<time> and you start with an empty scratchpad.` | Okunamayan dosya pads.json.bad-<zaman> adıyla saklanır ve boş bir defterle başlanır. | T17 |
| `%d scratchpad` / `%d scratchpads` | %d karalama defteri | T18 |
| `Open scratchpad` (kart düğmesi ve ayar satırı aynı msgid; Türkçesi "Karalama defterini aç") | Karalama defterini aç | T18, T19 |
| `Install tools from the Features hub…` | Özellik Merkezi'nden araç kurun… | T23 |
| `On` (etkin kutucuğun erişilebilir adı eki) | Açık | T23 |

---

## Görevler

### Task 1: G1 prototip kapısı — `Shell.ActionMode.NONE` modal kapmasının tuş kapsamı

Ölçüm görevi (§4, §4.1, D35); TDD uygulanmaz, kanıt ölçüm günlüğüdür. İki parçalıdır: **Part A** uygulayıcı ajan
yalıtılmış başsız kabukta ölçer; **Part B** gerçek oturumdadır ve **koordinatör + kullanıcı** tarafından yapılır (ajan
gerçek oturuma eklenti kurmaz, girdi göndermez, oturumu kapatmaz). Sonuç kaydı (Step 8) Part B'den sonra aynı
uygulayıcının sürdürülmesiyle (SendMessage) yapılır. Prototip G2'nin "visible" kipini de taşır (Görev 2 yalnızca ölçer).

**Files:**
- Create: `tools/proto/cleaning-grab@ubikit/metadata.json` (`uuid` `cleaning-grab@ubikit`, `shell-version` `["46"]`, açıklama "Prototype for Phase 6 spec §4.1/§4.2. Not installed by make install.")
- Create: `tools/proto/cleaning-grab@ubikit/extension.js`
- Create: `tools/proto/g6-headless.sh` (`tools/proto/g1-nested.sh` kalıbı; `chmod +x`)
- Create: `tools/proto/g6-input.py` (`chmod +x`)
- Create: `extension/ubikit@furkan.github.io/cleaning/capabilities.js`
- Create: `crates/ubikit-core/src/cleaning.rs`; Modify: `crates/ubikit-core/src/lib.rs` (`pub mod cleaning;`)
- Modify (Step 8): spec §4.1 (bölüm sonuna tek satır) ve §25 "Prototip sonuçları" G1 maddesi

**Interfaces:**
- Produces (`cleaning/capabilities.js`, saf, içe aktarma yok): `export const MEDIA_KEYS_BLOCKED`, `export const MEDIA_KEYS_VIA_INJECTION` (Step 8'e kadar ikisi de `false`) ve `export const GESTURES_BLOCKED` (ölçüt 4; Step 8'e kadar `false` — plan kararı: §4.1'in "4 başarısız" satırının kodlandığı sabit); Görev 2 aynı dosyaya `export const VISIBLE_MODE` ekler.
- Produces (`ubikit_core::cleaning`): `pub const MEDIA_KEYS_BLOCKED: bool` (capabilities.js ile aynı değer; eşitlik Görev 7'nin vektörüyle denetlenir). Görev 7 bu dosyaya ekler, bu sabiti değiştirmez.
- Produces (prototip D-Bus, yalnızca `tools/proto`): oturum veriyolunda ad `io.github.furkan.UbikitProbe`, nesne `/io/github/furkan/UbikitProbe`, arayüz `io.github.furkan.UbikitProbe`:
  `Lock(s mode, u seconds) → (b keyboard, u seat_state)` (mode `black`|`visible`; seconds ≤ 60'a kırpılır, dolunca kendiliğinden `popModal`), `Unlock()`, `Events() → s` (JSON dizi: `{t_ms, type: "key"|"button"|"scroll"|"touch", key, repeated}`; `key` = `Clutter.keyval_name`, yalnızca kilit sürerken), `Clear()`, `Cycle(u n) → u` (n kez kap/bırak; KEYBOARD içeren kapma sayısı), `SetSuppressAccelerators(b on)` (yedek A ölçümü: `InjectionManager` ile `Main.shellDBusService._emitAcceleratorActivated` sarılır, kilit sürerken düşürür), `SetSwipes(b on)` (`Main.wm._workspaceAnimation._swipeTracker.enabled` ve `Main.overview._swipeTracker.enabled`), `Screenshot(s path) → b` (Shell içinden `Shell.Screenshot` ile tüm ekranın PNG'si; yalnızca `$UBK_PROTO_WORK` altına yazar, aksi `false`).
- Produces (`tools/proto/g6-headless.sh WORKDIR EXT_DIR… [-- SYSTEM_UUID…]`): `--headless --virtual-monitor 1280x800`, `dbus-run-session`, geçici `HOME`/`XDG_*` (WORKDIR altında), `GSETTINGS_BACKEND=keyfile` ve keyfile'da `enabled-extensions` = verilen UUID'ler; `WORKDIR/env.sh` yazar (`DBUS_SESSION_BUS_ADDRESS`, `WAYLAND_DISPLAY`, `XDG_RUNTIME_DIR`, `UBK_PROTO_WORK`), kabuk çıkana kadar bekler. WORKDIR `/tmp/ubk-g6.XXXXXX` (AF_UNIX 108 bayt sınırı; Aşama 5 G1 raporu).
- Produces (`tools/proto/g6-input.py`): `key <keysym>[+<keysym>…]`, `hold <keysym> <ms>`, `type <text>`, `move <x> <y>`, `click <x> <y> [left|right]`, `dclick <x> <y>`, `drag <x1> <y1> <x2> <y2>`, `scroll <x> <y> <steps>`; Mutter `org.gnome.Mutter.RemoteDesktop` oturumu + mutlak işaretçi için `org.gnome.Mutter.ScreenCast` `RecordMonitor` akışı. **Koruma:** `UBK_PROTO_WORK` yoksa ya da `DBUS_SESSION_BUS_ADDRESS` `$UBK_PROTO_WORK/env.sh`'taki değerle aynı değilse çıkış kodu 2 ile hiçbir şey göndermeden çıkar (gerçek oturuma sentetik girdi gidemez).

- [ ] **Step 1: Prototipi yaz**

`extension.js` (GNOME 46 ESM, `Extension` alt sınıfı): `Lock` tam ekran tepkili `St.Widget` (`Main.uiGroup`'un en üstünde, `global.stage` boyu, `black` → `background-color: #000`, `visible` → `rgba(0,0,0,0.01)` + sağ üstte 280 px HUD ve "Kilidi aç" `St.Button` → `Unlock`), `Main.pushModal(actor, {actionMode: Shell.ActionMode.NONE})`, `grab.get_seat_state()` döndürür; kökte `key-press-event`, `key-release-event`, `button-press-event`, `button-release-event`, `scroll-event`, `touch-event` kaydedilip `Clutter.EVENT_STOP` döner (HUD düğmesi hariç). `disable()` açık kilidi bırakır, D-Bus adını ve enjeksiyonu geri alır. Prob kilit sürerken `Main.overview` `showing` ve `Main.screenshotUI` görünürlüğünü de günlüğe yazar (`overview showing`, `screenshot ui shown`). Her satır `console.log('Ubikit G6 probe: …')`.

- [ ] **Step 2: Sözdizimi denetimleri**

Run: `sh -n tools/proto/g6-headless.sh && python3 -m py_compile tools/proto/g6-input.py && python3 -c 'import json; json.load(open("tools/proto/cleaning-grab@ubikit/metadata.json"))' && echo ok`
Expected: `ok`

- [ ] **Step 3: Part A — yalıtılmış kabuğu başlat (ajan)**

Önce dört dizinin dökümü (`/io/github/furkan/Ubikit/`, `/org/gnome/shell/`, `/org/gtk/gtk4/settings/file-chooser/`, `/org/gtk/settings/file-chooser/`) `$XDG_RUNTIME_DIR/ubk-g6-before-<n>.ini` dosyalarına. Sonra arka planda:
`tools/proto/g6-headless.sh /tmp/ubk-g6.XXXXXX tools/proto/cleaning-grab@ubikit -- ubuntu-dock@ubuntu.com`
`. WORK/env.sh` ile oturuma bağlanıp içinde `gnome-text-editor` (Wayland), `nautilus` (Wayland) ve `google-chrome --ozone-platform=x11 --user-data-dir=$UBK_PROTO_WORK/chrome` (XWayland) başlatılır.
Expected: `WORK/shell.log`'da "Ubikit G6 probe: enabled"; `gdbus introspect --session --dest io.github.furkan.UbikitProbe --object-path /io/github/furkan/UbikitProbe` arayüzü listeler.

- [ ] **Step 4: Part A — ölçütleri ölç (ajan)**

§4.1 ölçütleri, yalnızca yalıtılmış oturumda:
1. `Lock black 60` → dönen `seat_state & KEYBOARD(=2)` ≠ 0; odaktaki gnome-text-editor ve Chrome'a `g6-input.py type 'abcdefghijklmnopqrstuvwxyz0123'` → editör içeriği/Chrome adres çubuğu değişmez (kilit sonrası pencere başlığı ve `Events` 30 `key` kaydı).
2. Kabuğun kendi bağlamaları: `key Super_L`, `key Alt_L+Tab`, `key Print`, `key Super_L+l` → `shell.log`'da probun `overview showing` / `screenshot ui shown` satırı yok ve kilit öncesi/sonrası `Screenshot` aynı. gsd'ye giden (Ctrl+Alt+T, Ctrl+Alt+Del) ve Ubikit kısayolları yalıtılmış oturumda yoktur → Part B.
5. `hold Escape 1500` → ilk olay `repeated: false`, sonrakiler `repeated: true`; `key Shift_L`, `key Control_L`, `key Super_L` `key` olayı olarak gelir.
6. `Unlock` sonrası `type xyz` editöre ulaşır; `Cycle 20` → `20`; `WORK/shell.log`'da yeni `JS ERROR` yok (öncesi/sonrası sayım).
Kanıt satırları rapora (ham `Events` JSON'u dahil); 3 ve 4 fiziksel aygıt gerektirir → Part B.

- [ ] **Step 5: Part A — kapat ve yalıtımı doğrula (ajan)**

Kabuk durdurulur (`kill` yalnızca WORK'ün `gnome-shell` PID'ine). dört dizinin dökümü Step 3'tekilerle `cmp` edilir.
Expected: çıktı yok (özdeş); `pgrep -f "$UBK_PROTO_WORK"` boş. Prototip commit'lenir:
```bash
git add tools/proto/cleaning-grab@ubikit tools/proto/g6-headless.sh tools/proto/g6-input.py
git commit -m "chore(proto): add the Phase 6 cleaning grab probe and isolated shell tools

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```
Rapor: Part A sonuçları + Part B için Step 6 yönergesi. Ajan burada durur (DONE_WITH_CONCERNS, "Part B bekliyor"); `capabilities.js`, `cleaning.rs`, `lib.rs` henüz yazılmaz.

- [ ] **Step 6: Part B — gerçek oturum (koordinatör + kullanıcı; ajan değil)**

1. `. tests/clipboard/fixtures.sh && ubk_dconf_snapshot` + iki dosya seçici dizininin dökümü (Global Constraints).
2. `cp -r tools/proto/cleaning-grab@ubikit ~/.local/share/gnome-shell/extensions/`; **kullanıcı** oturumu kapatıp açar (Wayland'de yeni eklenti ancak böyle görünür); `gnome-extensions enable cleaning-grab@ubikit`.
3. Önce değerler: `wpctl get-volume @DEFAULT_AUDIO_SINK@`; `gdbus call --session --dest org.gnome.SettingsDaemon.Power --object-path /org/gnome/SettingsDaemon/Power --method org.freedesktop.DBus.Properties.Get org.gnome.SettingsDaemon.Power.Screen Brightness`; çalan bir MPRIS oynatıcının `PlaybackStatus`'u.
4. `gdbus call … --method io.github.furkan.UbikitProbe.Lock black 60`; **kullanıcı (elle)**: gnome-text-editor ve Chrome'a 30 karakter yazar; Super, Alt+Tab, Super+L, Ctrl+Alt+T, PrtSc, Ctrl+Alt+Del, Super+V, Ctrl+Alt+Super+M; ses artır/azalt/sessiz, parlaklık artır/azalt, oynat/sonraki, klavye arka ışık tuşu; 3 ve 4 parmak jestleri.
5. Sonra değerler (3. adımla aynı komutlar) ve `Events`. Bir değer değiştiyse kullanıcı eski değere döndürür; ölçüt 3 başarısızsa `SetSuppressAccelerators true` ile 4. adımın medya kısmı tekrarlanır (yedek A ölçümü); ölçüt 4 başarısızsa `SetSwipes false` ile jestler tekrarlanır.
6. `journalctl --user -b _COMM=gnome-shell --since "-10 min" | grep -c "JS ERROR"` öncesi/sonrası.
7. `gnome-extensions disable cleaning-grab@ubikit`; `rm -r ~/.local/share/gnome-shell/extensions/cleaning-grab@ubikit`; `ubk_dconf_restore`; `/io/github/furkan/Ubikit/`, `/org/gnome/shell/`, `/org/gtk/gtk4/settings/file-chooser/`, `/org/gtk/settings/file-chooser/` dökümleri anlık görüntüyle `cmp` → özdeş olmalı.
Koordinatör sonuçları uygulayıcıya iletir.

- [ ] **Step 7: Sonucu §4.1 tablosuna göre seç**

| Ölçülen | `MEDIA_KEYS_BLOCKED` | `MEDIA_KEYS_VIA_INJECTION` | Görev 8/9'a etkisi |
|---|---|---|---|
| Hepsi geçti (S) | `true` | `false` | Yalnızca VT/güç notu |
| Yalnız 3 başarısız, yedek A geçti | `true` | `true` | Görev 8 Step 7a (enjeksiyon) uygulanır |
| Yalnız 3 başarısız, yedek A da başarısız (yedek B) | `false` | `false` | Görev 8/9 medya notu satırları gösterilir |
| 4 başarısız (tek başına ya da 3 ile) | 3'e göre | 3'e göre | `GESTURES_BLOCKED = false` (aksi `true`); Görev 8 Step 7b (jest izleyicileri) uygulanır; jestler §24'e bilinen fark olarak yazılır |
| 1, 2, 5 ya da 6 başarısız | — | — | **Dur:** BLOCKED; kullanıcıya dönülür (yedek yok) |

- [ ] **Step 8: Kaydet (Part B sonrası, uygulayıcı sürdürülerek)**

`capabilities.js`:
```js
// SPDX-License-Identifier: GPL-3.0-or-later
// G1/G2 results (Phase 6 spec §4.1, §4.2). Pure constants, no imports.
export const MEDIA_KEYS_BLOCKED = <Step 7>;
export const MEDIA_KEYS_VIA_INJECTION = <Step 7>;
export const GESTURES_BLOCKED = <Step 7>;
```
`crates/ubikit-core/src/cleaning.rs`: modül belgesi + `pub const MEDIA_KEYS_BLOCKED: bool = <Step 7>;`. Spec §4.1 sonuna ve §25 G1 maddesinin yerine tek satır: `G1 sonucu: başarılı|başarısız — kanıt: <ölçüt başına bir yan cümle; Part A/B ayrımı; dconf özdeş>`.

- [ ] **Step 9: Denetle ve commit**

Run: `cargo test -p ubikit-core && cargo clippy -p ubikit-core --all-targets -- -D warnings && cargo fmt --all --check && npx --no-install eslint extension && grep -c "G1 sonucu: başar" docs/superpowers/specs/2026-10-28-ubikit-asama6-gunluk-araclar-design.md`
Expected: testler geçer, uyarı yok, son sayı ≥ 2.

```bash
git add extension/ubikit@furkan.github.io/cleaning/capabilities.js crates/ubikit-core/src/cleaning.rs \
  crates/ubikit-core/src/lib.rs docs/superpowers/specs/2026-10-28-ubikit-asama6-gunluk-araclar-design.md
git commit -m "chore(proto): close the G1 cleaning-mode key grab gate

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 2: G2 prototip kapısı — "Ekranı görünür tut" kipinde tıklama engeli

Görev 1'in prototipiyle (`Lock visible`) §4.2 ölçütleri. Part A/B ayrımı ve güvenlik kuralları Görev 1'deki gibidir; Part B
Görev 1 Part B ile aynı gerçek oturum oturumunda yapılabilir (tek oturum kapatıp açma).

**Files:**
- Modify: `extension/ubikit@furkan.github.io/cleaning/capabilities.js` (`VISIBLE_MODE` satırı)
- Modify: `crates/ubikit-core/src/cleaning.rs` (`VISIBLE_MODE`)
- Modify: spec §4.2 sonu ve §25 G2 maddesi

**Interfaces:**
- Consumes: Görev 1 prototipi, `g6-headless.sh`, `g6-input.py`.
- Produces: `export const VISIBLE_MODE` (capabilities.js), `pub const VISIBLE_MODE: bool` (`ubikit_core::cleaning`); Görev 7 durumda `keep_screen_visible`'ı, Görev 9 ayar satırını buna göre seçer.

- [ ] **Step 1: Part A — tıklama ölçütleri (ajan, yalıtılmış kabuk)**

Görev 1 Step 3'teki gibi başlat; ek olarak `ubikit@furkan.github.io` (depodan kopya; servis yoksa menü "servis kapalı" gösterir, yeter) ve `ubuntu-dock@ubuntu.com` etkin; `notify-send` ile bir bildirim balonu (özel veriyolunda). `Lock visible 60` sonra her pencere için (gnome-text-editor, Nautilus, Chrome) `click`, `click … right`, `dclick`, `drag`, `scroll`; üst bar, Ubikit göstergesi, bildirim balonu ve dock için `click`.
Expected (§4.2 ölçüt 1–4): her eylem `Events`'te kaplamaya ulaşmış görünür (`button`/`scroll`); eylemlerden önce ve sonra alınan `Screenshot` görüntüleri HUD dışındaki bölgede piksel olarak aynıdır (editörde imleç/seçim yok, Nautilus'ta seçim ve bağlam menüsü yok, Chrome kaydırma konumu aynı, menü/balon/dock açılmadı); `Unlock` sonrası aynı `click` editörde imleci taşır (pozitif kontrol); HUD "Kilidi aç" `click` ile kilit biter.
Aynısını `Lock black 60` ile pencere tıklamaları için tekrarla (siyah kipte tıklama engeli de aynı kapmaya dayanır).

- [ ] **Step 2: Part A — yalıtımı doğrula ve dur (ajan)**

Görev 1 Step 5'in aynısı. Expected: dconf özdeş, artık süreç yok. Rapor + Part B yönergesi; DONE_WITH_CONCERNS "Part B bekliyor".

- [ ] **Step 3: Part B — gerçek oturum (koordinatör + kullanıcı)**

Görev 1 Step 6 (1, 2, 7. adımlar) içinde: `Lock visible 60`, **kullanıcı (elle)** fiziksel fare ve dokunmatik yüzeyle ölçüt 1–3'ü tekrarlar, gözle ölçüt 4.

- [ ] **Step 4: Sonucu seç ve kaydet**

Tüm ölçütler geçti → `VISIBLE_MODE = true`. Görünür kipte herhangi bir tıklama/kaydırma bir pencereye ulaştı → `VISIBLE_MODE = false` (yedek: `keep-screen-visible` şemada kalır, ayarlarda gizli ve etkisiz, kaplama hep siyah). **Siyah kipte** bir tıklama pencereye ulaştıysa → Görev 1'in "1, 2, 5 ya da 6 başarısız" satırı: BLOCKED, kullanıcıya dönülür.
`capabilities.js`'e `export const VISIBLE_MODE = <sonuç>;`, `cleaning.rs`'e `pub const VISIBLE_MODE: bool = <sonuç>;`; spec §4.2 sonuna ve §25 G2 maddesine `G2 sonucu: başarılı|başarısız — kanıt: …` satırı.

- [ ] **Step 5: Denetle ve commit**

Run: `cargo test -p ubikit-core && cargo fmt --all --check && npx --no-install eslint extension && grep -c "G2 sonucu: başar" docs/superpowers/specs/2026-10-28-ubikit-asama6-gunluk-araclar-design.md`
Expected: geçer; sayı ≥ 2.

```bash
git add extension/ubikit@furkan.github.io/cleaning/capabilities.js crates/ubikit-core/src/cleaning.rs \
  docs/superpowers/specs/2026-10-28-ubikit-asama6-gunluk-araclar-design.md
git commit -m "chore(proto): close the G2 visible-screen click blocking gate

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 3: Yol haritası, katalog görünürlüğü ve dört girdinin meta verisi

§2 görünürlük kuralını tek süzgeç noktasına (`Entry::visible`, `catalog_json`) ve istemcilerin savunma süzgeçlerine
işler; §3 tablosunu katalog girdilerine yazar ve dört özelliği `.done()` yapar (çalışma zamanında kurulabilirlik ayrıca
daemon `Feature` kaydı ister — `Runtime::installable` — bu yüzden özellik görevlerinden önce açılması zararsızdır; plan
kararı). D-Bus entegrasyon test dosyasını kurar.

**Files:**
- Modify: `crates/ubikit-core/src/catalog.rs` (sabitler, `Entry::planned/visible`, `visible()`, §3 dört girdi, testler)
- Modify: `crates/ubikit-core/src/presets.rs` (`windows` silinir; test)
- Modify: `crates/ubikit-core/src/runtime.rs` (`catalog_json`; `catalog_json_describes_everything` güncellenir)
- Modify: `crates/ubikit-core/src/transfer.rs` (yalnızca yeni test)
- Modify: `crates/ubikit-settings/src/client.rs` (`Catalog::parse` süzgeci; `parses_the_core_catalog`)
- Modify: `crates/ubikit-settings/src/hub.rs`, `crates/ubikit-settings/src/labels.rs`, `crates/ubikit-settings/src/search.rs` (yalnızca test)
- Modify: `extension/ubikit@furkan.github.io/panel/model.js`, `extension/ubikit@furkan.github.io/panel/indicator.js` (yalnızca katalog alımı), `tests/extension/run.js`
- Modify: `crates/ubikitd/tests/dbus_api.rs` (`catalog_and_api_version`), `crates/ubikitd/tests/dbus_clipboard.rs` (yalnızca `nautilus_rename` satırı, ~:129)
- Create: `crates/ubikitd/tests/dbus_tools.rs`
- Verify only: `docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md` satır 80'deki "Karar (2026-10-28)" notu (yoksa ekle)

**Interfaces:**
- Produces (`ubikit_core::catalog`): `pub const DROPPED_PHASES: &[u8] = &[3, 4, 10];` `pub const DROPPED_IDS: &[&str] = &["radial_menu", "command_bar", "wallpaper"];` `impl Entry { pub fn planned(&self) -> bool; pub fn visible(&self) -> bool }` ve `pub fn visible() -> impl Iterator<Item = &'static Entry>` — gövdeler §2.2'deki kod bloğunun aynısı. `find()` değişmez.
- Produces (§3): `quick_launcher` `Side::Both`; `quick_toggles` `Support::Partial`; `cleaning_mode` `Side::Both`; dört girdinin ad/açıklaması §3 tablosundaki İngilizce metin; dördü `.done()`.
- Produces (`GetCatalog` JSON): `features` yalnızca `visible()` girdiler (her birinde `"planned": true`), `groups` yalnızca görünür girdisi olan gruplar (`clipboard_files`, `sound`, `energy_display`, `tools`, `monitor`), `presets` `essential`, `battery`.
- Produces (`ubikit-settings`): `Catalog::parse` `planned == false` ya da `support == "none"` girdileri, ardından boş kalan grupları ve tüm özellikleri atılan ön ayarları atar. `hub::availability` yalnızca `Installable` / `ComingSoon(u8)` döndürür; `labels::unplanned` yoktur.
- Produces (eklenti, `panel/model.js`): `export function visibleFeatures(catalog)` → `(catalog?.features ?? []).filter(f => f.planned !== false && f.support !== 'none')`; `buildPanelModel` bunu kullanır; `indicator.js` alınan kataloğu bir kez `{...catalog, features: visibleFeatures(catalog)}` olarak saklar (sonraki tüm `this._catalog.features` tüketicileri görünür kümeyi görür).
- Produces (`crates/ubikitd/tests/dbus_tools.rs`): `mod support;` + `fn start_tools(home: &FakeHome, system_fixture: &str) -> (Daemon, zbus::blocking::Connection)` (`spawn_daemon_with_desktop_fake`'e `home.env()` + `("UBIKIT_SYSTEM_SOURCE", "fake")`, `("UBIKIT_SYSTEM_FAKE_FIXTURE", system_fixture)` verir). Sonraki görevler bu dosyaya yalnızca kendi `#[test]` bloklarını ekler.
- **D-Bus test komutu** (bu ve sonraki görevler; Makefile satırı Görev 24'te): `make schemas && dbus-run-session -- sh -c 'UBIKIT_TEST_BUS="$DBUS_SESSION_BUS_ADDRESS" cargo test -p ubikitd --test dbus_api --test dbus_clipboard --test dbus_tools -- --test-threads=1'`

- [ ] **Step 1: Katalog testlerini yaz**

`catalog.rs` `mod tests`: `PHASE_FOUR` ve `phase_four_is_not_planned` silinir; `implemented_set_matches_phase_five` → `implemented_set_matches_phase_six` (aynı liste, katalog sırasıyla `keep_awake`'ten sonra `"quick_launcher", "quick_toggles", "cleaning_mode", "scratchpad"`, ardından `monitor_*`; `nautilus_rename` uygulanmamış kalır).

```rust
    /// §2.1, every reason group in table order.
    const HIDDEN: [&str; 40] = [
        "switcher", "dock_preview", "dock_click", "window_maximizer", "window_layout", "auto_quit",
        "spaces_order", "quit_window_protection",
        "scroll_inverter", "scroll_horizontal", "focus_follows_mouse", "smooth_scroll", "linear_scroll",
        "mouse_acceleration", "mouse_navigation", "mouse_button_shortcuts", "middle_click",
        "mouse_click_debounce", "keyboard_debounce", "text_snippets", "super_key",
        "island", "island_calendar", "island_notifications", "island_gestures", "island_timer",
        "island_accessories", "island_lyrics", "island_queue", "island_live_equalizer", "island_downloads",
        "island_agents", "island_watch", "island_mascot",
        "radial_menu", "command_bar", "wallpaper",
        "nautilus_rename", "music_block", "extra_brightness",
    ];

    #[test]
    fn hidden_entries_are_reserved() {
        assert_eq!(DROPPED_PHASES, &[3, 4, 10]);
        assert_eq!(DROPPED_IDS, &["radial_menu", "command_bar", "wallpaper"]);
        let mut hidden: Vec<_> = CATALOG.iter().filter(|e| !e.visible()).map(|e| e.id).collect();
        let mut expected = HIDDEN.to_vec();
        hidden.sort();
        expected.sort();
        assert_eq!(hidden, expected);
        for id in HIDDEN {
            assert!(!find(id).unwrap().implemented, "{id}");
        }
        assert_eq!(visible().count(), 37);
        for preset in crate::presets::PRESETS {
            for id in preset.features {
                assert!(find(id).unwrap().visible(), "{} lists {id}", preset.id);
            }
        }
    }

    #[test]
    fn tools_entries_match_phase_six() {
        let expected = [
            ("quick_launcher", Side::Both, Support::Full, Some(PanelTab::Tools), "Quick Panel",
             "A floating panel with your favorite tools, summoned by a shortcut from anywhere."),
            ("quick_toggles", Side::Both, Support::Partial, Some(PanelTab::Controls), "Quick Toggles",
             "One-click actions like emptying the Trash and ejecting disks."),
            ("cleaning_mode", Side::Both, Support::Full, Some(PanelTab::Tools), "Cleaning Mode",
             "Locks the keyboard so you can clean safely."),
            ("scratchpad", Side::Both, Support::Full, Some(PanelTab::Tools), "Scratchpad",
             "Floating pads for short-lived notes."),
        ];
        for (id, side, support, tab, name, description) in expected {
            let e = find(id).unwrap();
            assert_eq!((e.side, e.energy, e.support, e.panel_tab), (side, Energy::Idle, support, tab), "{id}");
            assert!(e.permissions.is_empty(), "{id}");
            assert_eq!((e.name, e.description), (name, description), "{id}");
            assert!(e.visible() && e.implemented && e.phase == 6, "{id}");
        }
    }
```
`dynamic_island_is_the_last_phase`, `every_group_has_features`, `ids_are_unique_snake_case` (77) değişmez.

- [ ] **Step 2: Çalıştır, başarısız olduğunu gör**

Run: `cargo test -p ubikit-core catalog::`
Expected: FAIL — `visible`/`DROPPED_IDS` tanımsız (derleme hatası).

- [ ] **Step 3: Katalog, ön ayar ve `catalog_json`'u uygula**

`catalog.rs`: §2.2 kod bloğu (yorum: "Roadmap phases the user decided not to build (Phase 5 spec §2, Phase 6 spec §2)"); §3 girdileri. `presets.rs`: `windows` girdisi silinir; `presets_reference_existing_features` → `presets_reference_visible_features` (`PRESETS.len() == 2`, her özellik `catalog::find(id).unwrap().visible()`). `runtime.rs::catalog_json`: `features` `catalog::visible()` üzerinden, `groups` `Group::ALL` içinden en az bir görünür girdisi olanlar.

- [ ] **Step 4: Çekirdek testlerini güncelle ve ekle**

`runtime.rs`: `catalog_json_describes_everything` grup sayısı 5, ön ayar 2, özellik `visible().count()`; `window_layout`/`window_maximizer`/`scroll_inverter`/`quit_window_protection` blokları "listede yok" iddiasına döner. Yeni:

```rust
    #[test]
    fn catalog_json_lists_only_visible_entries_and_groups() {
        let (rt, _) = runtime();
        let c = rt.catalog_json(&|s: &str| s.to_string());
        let ids: Vec<&str> = c["features"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap()).collect();
        assert_eq!(ids.len(), 37);
        for hidden in ["window_layout", "island", "wallpaper", "nautilus_rename", "scroll_inverter"] {
            assert!(!ids.contains(&hidden), "{hidden}");
        }
        let groups: Vec<&str> = c["groups"].as_array().unwrap().iter().map(|g| g["id"].as_str().unwrap()).collect();
        assert_eq!(groups, ["clipboard_files", "sound", "energy_display", "tools", "monitor"]);
        assert!(c["features"].as_array().unwrap().iter().all(|f| f["planned"] == true));
        let presets: Vec<&str> = c["presets"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
        assert_eq!(presets, ["essential", "battery"]);
    }

    #[test]
    fn reserved_ids_are_not_implemented() {
        let (mut rt, _) = runtime();
        assert_eq!(block_on(rt.set_installed("wallpaper", true)), Err(RuntimeError::NotImplemented("wallpaper".into())));
        assert_eq!(block_on(rt.invoke("island", "toggle", json!({}))).map(|_| ()),
                   Err(RuntimeError::NotImplemented("island".into())));
    }
```
`transfer.rs`:

```rust
    #[test]
    fn reserved_ids_are_skipped_on_import() {
        let b = MemoryBackend::with_defaults();
        let text = json!({"format": FORMAT, "version": VERSION, "keys": {
            "io.github.furkan.Ubikit/installed-features":
                ["keep_awake", "window_layout", "island", "wallpaper", "nautilus_rename"]}}).to_string();
        let installable = |id: &str| crate::catalog::find(id).is_some_and(|e| e.visible() && e.implemented);
        let plan = plan_import(&b, &text, &installable).unwrap();
        assert_eq!(plan.installed, Some(vec!["keep_awake".to_string()]));
        for id in ["window_layout", "island", "wallpaper", "nautilus_rename"] {
            assert!(plan.skipped.contains(&format!("io.github.furkan.Ubikit/installed-features:{id}")), "{id}");
        }
    }
```

Run: `cargo test -p ubikit-core`
Expected: PASS (`hidden_entries_are_reserved`, `tools_entries_match_phase_six`, `implemented_set_matches_phase_six`, `catalog_json_lists_only_visible_entries_and_groups`, `reserved_ids_are_not_implemented`, `reserved_ids_are_skipped_on_import`, `presets_reference_visible_features` dahil).

- [ ] **Step 5: Ayarlar uygulaması — süzgeç, hub, etiketler, arama (test önce)**

`client.rs` testleri: `parses_the_core_catalog` → grup 5, ön ayar 2, özellik 37. Yeni `parse_drops_hidden_entries_of_older_services`: üç özellikli eski biçimli JSON (`a` `planned: false`, `b` `support: "none"`, `c` normal; `a` ve `b` yalnız `windows_dock` grubunda, `c` `tools`'ta; ön ayar `old` yalnızca `a`'yı içerir, `essential` `c`'yi) → `features == ["c"]`, `groups == ["tools"]`, `presets == ["essential"]`.
`hub.rs`: `rows_show_install_coming_soon_not_planned_or_unsupported` → `rows_show_install_or_coming_soon` (`feature("full", true, …)` → `Installable`; `feature("partial", false, …, 7)` → `ComingSoon(7)`).
`labels.rs` testinden `unplanned` satırı silinir.
`search.rs` `items_cover_pages_hub_features_and_rows_of_shown_pages` sonuna:

```rust
        for hidden in ["window_layout", "island", "wallpaper", "nautilus_rename", "extra_brightness"] {
            let row = format!("feature:{hidden}");
            assert!(!items.iter().any(|i| i.row.as_deref() == Some(row.as_str())), "{hidden}");
        }
```
Uygula: `Catalog::parse` süzgeci; `hub.rs`'te `Unsupported`/`NotPlanned` dalları ve "Not available on Ubuntu" rozeti; `labels::unplanned`.
Run: `cargo test -p ubikit-settings && cargo clippy -p ubikit-settings --all-targets -- -D warnings`
Expected: PASS, uyarı yok.

- [ ] **Step 6: Eklenti süzgeci (test önce)**

`tests/extension/run.js`'e (içe aktarma listesine `visibleFeatures`):

```js
test('visibleFeatures drops entries an older service still lists', () => {
    const old = {features: [
        {id: 'keep_awake', planned: true, support: 'full'},
        {id: 'scroll_inverter', planned: false, support: 'full'},
        {id: 'window_maximizer', planned: true, support: 'none'},
        {id: 'mixer', support: 'full'},
    ]};
    eq(visibleFeatures(old).map(f => f.id), ['keep_awake', 'mixer']);
    eq(visibleFeatures(null), []);
});

test('the panel never shows a hidden entry, even installed', () => {
    const old = {features: [
        {id: 'keep_awake', name: 'Keep Awake', panel_tab: 'controls', installed: true, implemented: true,
            planned: true, support: 'full', state: {status: 'running'}},
        {id: 'super_key', name: 'Super Key', panel_tab: 'controls', installed: true, implemented: true,
            planned: false, support: 'full', state: {status: 'running'}},
    ]};
    const m = buildPanelModel(old, new Map(), 'controls', healthy);
    eq(m.rows.map(r => r.id), ['keep_awake']);
    eq(m.tabs.find(t => t.id === 'controls').count, 1);
});
```
Run: `GIO_USE_VFS=local gjs -m tests/extension/run.js` → FAIL (`visibleFeatures` yok); uygula; tekrar → PASS; `npx --no-install eslint extension tests/extension` → temiz.

- [ ] **Step 7: D-Bus testleri**

`dbus_api.rs::catalog_and_api_version`: özellik sayısı `ubikit_core::catalog::visible().count()`, grup 5, ön ayar 2; `switcher` `features`'ta yok, `state(&p, "switcher")` hâlâ `{"status": "stopped"}`. `dbus_clipboard.rs` ~:129: `nautilus_rename` için "listede yok" iddiası. Yeni `dbus_tools.rs` (başlık yorumu: "Phase 6 end-to-end tests (spec §19.3) … `make test` runs them; a plain `cargo test` skips them."):

```rust
#[test]
fn catalog_hides_reserved_entries_and_imports_skip_them() {
    guard!();
    let home = FakeHome::new("tools-catalog");
    let (_daemon, conn) = start_tools(&home, "{}");
    let p = proxy(&conn);
    let c = catalog(&p);
    let ids: Vec<&str> = c["features"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 37);
    for e in ubikit_core::catalog::CATALOG.iter().filter(|e| !e.visible()) {
        assert!(!ids.contains(&e.id), "{}", e.id);
    }
    let groups: Vec<&str> = c["groups"].as_array().unwrap().iter().map(|g| g["id"].as_str().unwrap()).collect();
    assert_eq!(groups, ["clipboard_files", "sound", "energy_display", "tools", "monitor"]);
    let presets: Vec<&str> = c["presets"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(presets, ["essential", "battery"]);
    assert_eq!(error_name(p.set_installed("window_layout", true).unwrap_err()), format!("{ERR}.NotImplemented"));
    let report: serde_json::Value = serde_json::from_str(&p.import_settings(&serde_json::json!({
        "format": "ubikit-settings", "version": 1,
        "keys": {"io.github.furkan.Ubikit/installed-features": ["window_layout", "island"]}}).to_string()).unwrap()).unwrap();
    let skipped = report["skipped"].as_array().unwrap();
    for id in ["window_layout", "island"] {
        assert!(skipped.iter().any(|s| s == &format!("io.github.furkan.Ubikit/installed-features:{id}")), "{id}");
    }
}
```
(`proxy`, `catalog`, `error_name`, `FakeHome` `support`'tadır; dışa aktarma `format`/`version` değerleri `ubikit_core::transfer::{FORMAT, VERSION}`'dur.)
Run: D-Bus test komutu → Expected: üç dosyanın testleri PASS.

- [ ] **Step 8: Doğrula ve commit**

Run: `cargo fmt --all --check && cargo clippy -p ubikit-core -p ubikitd --all-targets -- -D warnings && grep -n "Karar (2026-10-28)" docs/superpowers/specs/2026-10-12-ubikit-asama0-design.md`
Expected: temiz; not satırı bulunur.

```bash
git add crates/ubikit-core/src/{catalog,presets,runtime,transfer}.rs crates/ubikit-settings/src/{client,hub,labels,search}.rs \
  extension/ubikit@furkan.github.io/panel/{model,indicator}.js tests/extension/run.js \
  crates/ubikitd/tests/{dbus_api,dbus_clipboard,dbus_tools}.rs
git commit -m "feat(catalog): hide unplanned and unsupported entries and describe the Phase 6 tools

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 4: GSettings şemaları ve ayar sabitleri

§11'in dört şemasını tüm anahtarlarıyla ekler; `schema_defaults`, `u32_range`, `str_choices` (§11.5).

**Files:**
- Modify: `crates/ubikit-core/src/settings.rs`
- Modify: `data/io.github.furkan.Ubikit.gschema.xml`
- Modify: `crates/ubikit-core/tests/schema_xml.rs` (`retention` `<choices>`)
- Modify: `crates/ubikit-core/src/transfer.rs` (anahtar sayıları: 125 → 147, 124 → 146)

**Interfaces:**
- Consumes: Görev 3'ün `transfer.rs` testi (aynı şerit, sonra gelir).
- Produces (`ubikit_core::settings`; şema kimlikleri `catalog::schema_id("<id>")`, her şemada ayrıca `KEY_ENABLED` = `true`):
  - `quick_launcher`: `QL_SHORTCUT_ENABLED = "shortcut-enabled"` (true), `QL_SHORTCUT = "ubikit-quick-launcher-shortcut"` (`['<Control><Super>v']`), `QL_ITEM_ORDER = "item-order"` (`[]`), `QL_HIDDEN_ITEMS = "hidden-items"` (`[]`), `QL_SHOW_IN_PANEL = "show-in-panel"` (true)
  - `quick_toggles`: `QT_SHOW_EMPTY_TRASH = "show-empty-trash"`, `QT_SHOW_EJECT_DISKS = "show-eject-disks"`, `QT_SHOW_HIDDEN_FILES = "show-hidden-files"` (hepsi true)
  - `cleaning_mode`: `CM_KEEP_SCREEN_VISIBLE = "keep-screen-visible"` (false), `CM_AUTO_UNLOCK_MINUTES = "auto-unlock-minutes"` (5), `CM_SHOW_IN_PANEL = "show-in-panel"` (true)
  - `scratchpad`: `SP_SHORTCUT_ENABLED = "shortcut-enabled"` (**false**), `SP_SHORTCUT = "ubikit-scratchpad-shortcut"` (`['<Control><Alt><Super>n']`), `SP_RETENTION = "retention"` (`'never'`), `SP_CLOSE_ON_CLICK_OUTSIDE = "close-on-click-outside"` (true), `SP_BACKGROUND_OPACITY = "background-opacity"` (0), `SP_TEXT_SIZE = "text-size"` (13), `SP_SHOW_IN_PANEL = "show-in-panel"` (true)
  - `u32_range`: `cleaning_mode/auto-unlock-minutes` → `(1, 60)`; `scratchpad/background-opacity` → `(0, 100)`; `scratchpad/text-size` → `(10, 22)`. `str_choices(scratchpad, "retention")` → `&["never", "day", "week", "month"]`.

- [ ] **Step 1: Testi yaz**

`settings.rs` `mod tests`:

```rust
    #[test]
    fn phase_six_schemas_have_their_ranges_and_choices() {
        let id = catalog::schema_id;
        assert_eq!(u32_range(&id("cleaning_mode"), CM_AUTO_UNLOCK_MINUTES), Some((1, 60)));
        assert_eq!(u32_range(&id("scratchpad"), SP_BACKGROUND_OPACITY), Some((0, 100)));
        assert_eq!(u32_range(&id("scratchpad"), SP_TEXT_SIZE), Some((10, 22)));
        assert_eq!(str_choices(&id("scratchpad"), SP_RETENTION), Some(&["never", "day", "week", "month"][..]));
        let defaults = schema_defaults();
        let keys = |f: &str| defaults.iter().find(|(s, _)| *s == id(f)).map(|(_, k)| k.len());
        assert_eq!((keys("quick_launcher"), keys("quick_toggles"), keys("cleaning_mode"), keys("scratchpad")),
                   (Some(6), Some(4), Some(4), Some(8)));
    }
```
`schema_xml.rs`'te `<choices>` denetimi `retention`'ı da kapsar (mevcut `drop-zone-placement` döngüsünün yanına).

- [ ] **Step 2: Başarısız olduğunu gör**

Run: `cargo test -p ubikit-core phase_six_schemas`
Expected: FAIL (sabitler tanımsız).

- [ ] **Step 3: Sabitleri ve şemaları uygula**

`settings.rs` sabitleri, `schema_defaults` (dört yeni giriş, anahtarlar alfabetik değil Interfaces sırasıyla), `u32_range`, `str_choices`. `gschema.xml`: dört `<schema id="io.github.furkan.Ubikit.<kebab>" path="/io/github/furkan/Ubikit/features/<kebab>/">`; `auto-unlock-minutes` `<range min="1" max="60"/>`, `background-opacity` `<range min="0" max="100"/>`, `text-size` `<range min="10" max="22"/>`, `retention` `<choices>`; `<summary>`'ler İngilizce ve §15'teki başlıklarla aynı. `transfer.rs` sayıları 147 / 146.

- [ ] **Step 4: Doğrula**

Run: `make schemas && cargo test -p ubikit-core && cargo clippy -p ubikit-core --all-targets -- -D warnings && cargo fmt --all --check`
Expected: `glib-compile-schemas --strict` hatasız; `schema_xml_matches_defaults` ve yeni test PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/ubikit-core/src/settings.rs crates/ubikit-core/src/transfer.rs \
  crates/ubikit-core/tests/schema_xml.rs data/io.github.furkan.Ubikit.gschema.xml
git commit -m "feat(settings): add the Phase 6 tool schemas

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 5: Masaüstü portları — Çöp, dosya seçici `show-hidden`, uygulama etkinleştirme

§5.4 portlarını ve `FakeDesktop` karşılıklarını ekler; Aşama 5 `ShelfApp` portunu `AppActivator(app_id)` olarak
genelleştirir (D20).

**Files:**
- Modify: `crates/ubikitd/src/desktop/mod.rs` (üç trait, `Desktop` alanları `trash`, `file_chooser`, `apps`; `shelf_app` silinir; `desktop_from_env`; sabitler)
- Create: `crates/ubikitd/src/desktop/trash.rs` (`GioTrash`)
- Create: `crates/ubikitd/src/desktop/filechooser.rs` (`GioFileChooser`)
- Modify: `crates/ubikitd/src/desktop/real.rs` (`ZbusShelfApp` → `ZbusAppActivator`, `SHELF_PATH` silinir)
- Modify: `crates/ubikitd/src/desktop/fake.rs` (sahte çöp, show-hidden, etkinleştirme; `desk_trash`, `desk_show_hidden`, `desk_show_hidden_fail`; `snapshot_json`)
- Modify: `crates/ubikitd/src/features/shelf.rs` (yalnızca `activate()` ve testlerindeki çağrı biçimi)
- Modify: `crates/ubikitd/tests/dbus_clipboard.rs` (yalnızca `shelf_activate` iddiaları)

**Interfaces:**
- Consumes: Görev 3'ün `dbus_clipboard.rs` değişikliği (aynı dosya; Görev 3 commit'inden sonra başlar).
- Produces (`crate::desktop`):

```rust
pub const SHELF_APP_ID: &str = "io.github.furkan.Ubikit.Shelf";
pub const SCRATCHPAD_APP_ID: &str = "io.github.furkan.Ubikit.Scratchpad";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrashError { Unavailable, Failed(String) }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrashEmptied { pub removed: u32, pub failed: u32 }

#[async_trait(?Send)]
pub trait Trash {
    /// `trash::item-count` of trash:/// (every mounted volume's trash).
    async fn item_count(&self) -> Result<u64, TrashError>;
    /// Deletes each top-level item through trash:///, one after another; a
    /// failed item is counted and the rest go on.
    async fn empty(&self) -> Result<TrashEmptied, TrashError>;
}

pub trait FileChooserPrefs {
    /// `org.gtk.gtk4.Settings.FileChooser show-hidden`.
    fn show_hidden(&self) -> Result<bool, String>;
    /// Writes the GTK 4 key, then the GTK 3 one (D6).
    fn set_show_hidden(&self, value: bool) -> Result<(), String>;
    /// `changed::show-hidden` of the GTK 4 key, until the handle drops.
    fn watch(&self, sink: Rc<dyn Fn(bool)>) -> WatchHandle;
}

#[async_trait(?Send)]
pub trait AppActivator {
    /// org.freedesktop.Application.ActivateAction on `app_id` at its
    /// derived object path ("/" + dots → slashes).
    async fn activate(&self, app_id: &str, action: &str, param: Option<(String, i32, i32)>) -> Result<(), String>;
}
```
  `Desktop { …, pub trash: Rc<dyn Trash>, pub file_chooser: Rc<dyn FileChooserPrefs>, pub apps: Rc<dyn AppActivator>, … }`; `pub fn app_object_path(app_id: &str) -> String` (`real.rs`).
- Produces (`FakeDesktop`): sahte çöpte `item-1`…`item-N` adlı öğeler; `{"op":"desk_trash","count":N,"fail":["item-2"],"available":b}` (alanlar isteğe bağlı, verilmeyen değişmez); `{"op":"desk_show_hidden","value":b}` (değeri koyar ve izleyicilere bildirir); `{"op":"desk_show_hidden_fail","error":s|null}` (yalnızca bir sonraki yazımı başarısız kılar). `calls()` kayıtları: `{"call":"trash_empty","removed":[ad…],"failed":[ad…]}`, her şema için `{"call":"show_hidden_write","schema":"org.gtk.gtk4.Settings.FileChooser"|"org.gtk.Settings.FileChooser","value":b}`, `{"call":"app_activate","app":id,"action":a,"param":null|[reason,x,y]}`. `snapshot_json` += `"trash": {"count", "available"}`, `"show_hidden"`.
- Produces (gerçek): `GioTrash` (`gio::File::for_uri("trash:///")`; `query_info_future("trash::item-count", NONE)`; desteklenmiyorsa/özellik yoksa `Unavailable`; boşaltma `enumerate_children_future("standard::name", NOFOLLOW_SYMLINKS)` + `next_files_future` + her çocuk için sırayla `delete_future`). `GioFileChooser::new()` / `GioFileChooser::with_schemas([&str; 2])` — şemalar `gio::SettingsSchemaSource::default()` + `lookup(id, true)` ile aranır; eksik şema `Err("<id> is not installed")` (asla `gio::Settings::new` ile abort yok).

- [ ] **Step 1: Sahte port testlerini yaz (`fake.rs` `mod tests`)**

```rust
    #[test]
    fn fake_trash_counts_empties_and_keeps_what_fails() {
        let d = FakeDesktop::new();
        d.apply(&json!({"op": "desk_trash", "count": 3, "fail": ["item-2"]})).unwrap();
        assert_eq!(block_on(d.item_count()), Ok(3));
        assert_eq!(block_on(d.empty()), Ok(TrashEmptied { removed: 2, failed: 1 }));
        assert_eq!(block_on(d.item_count()), Ok(1));
        assert_eq!(d.calls(), vec![json!({"call": "trash_empty", "removed": ["item-1", "item-3"], "failed": ["item-2"]})]);
        d.apply(&json!({"op": "desk_trash", "available": false})).unwrap();
        assert_eq!(block_on(d.item_count()), Err(TrashError::Unavailable));
        assert_eq!(block_on(d.empty()), Err(TrashError::Unavailable));
    }

    #[test]
    fn fake_show_hidden_writes_both_schemas_and_reports_changes() {
        let d = FakeDesktop::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        let _watch = d.watch(Rc::new(move |v| sink.borrow_mut().push(v)));
        assert_eq!(d.show_hidden(), Ok(false));
        d.set_show_hidden(true).unwrap();
        assert_eq!(d.calls(), vec![
            json!({"call": "show_hidden_write", "schema": "org.gtk.gtk4.Settings.FileChooser", "value": true}),
            json!({"call": "show_hidden_write", "schema": "org.gtk.Settings.FileChooser", "value": true}),
        ]);
        d.apply(&json!({"op": "desk_show_hidden", "value": false})).unwrap();
        assert_eq!(*seen.borrow(), vec![true, false]);
        d.apply(&json!({"op": "desk_show_hidden_fail", "error": "read-only"})).unwrap();
        assert_eq!(d.set_show_hidden(true), Err("read-only".to_string()));
        assert_eq!(d.set_show_hidden(true), Ok(()));
    }

    #[test]
    fn fake_app_activator_records_the_app() {
        let d = FakeDesktop::new();
        block_on(d.activate(SCRATCHPAD_APP_ID, "toggle", None)).unwrap();
        assert_eq!(d.calls(), vec![json!({"call": "app_activate", "app": SCRATCHPAD_APP_ID, "action": "toggle", "param": null})]);
    }
```
`real.rs`: `app_object_path("io.github.furkan.Ubikit.Scratchpad") == "/io/github/furkan/Ubikit/Scratchpad"`. `filechooser.rs`: `GioFileChooser::with_schemas(["io.github.furkan.Ubikit.nope", "io.github.furkan.Ubikit.nope2"]).show_hidden().is_err()` (gerçek dconf'a dokunmaz).

- [ ] **Step 2: Başarısız olduğunu gör**

Run: `cargo test -p ubikitd desktop::`
Expected: FAIL (derleme: `Trash`/`TrashEmptied`/`AppActivator` yok).

- [ ] **Step 3: Portları, gerçek ve sahte uygulamaları yaz; çağıranları güncelle**

`features/shelf.rs::activate` → `self.desktop.apps.activate(SHELF_APP_ID, action, param)`; shelf testleri ve `dbus_clipboard.rs`'teki `"shelf_activate"` iddiaları `{"call": "app_activate", "app": "io.github.furkan.Ubikit.Shelf", …}` biçimine (ve `calls_of(t, "app_activate")`). `desktop_from_env` gerçekleri bağlar: `trash: Rc::new(trash::GioTrash)`, `file_chooser: Rc::new(filechooser::GioFileChooser::new())`, `apps: Rc::new(real::ZbusAppActivator::new(conn.clone()))`. Modül belgesi bu portları da sayar.

- [ ] **Step 4: Doğrula**

Run: `cargo test -p ubikitd && cargo clippy -p ubikitd --all-targets -- -D warnings && cargo fmt --all --check` ve D-Bus test komutu.
Expected: PASS (Aşama 5 raf testleri yeni çağrı adıyla dahil).

- [ ] **Step 5: Commit**

```bash
git add crates/ubikitd/src/desktop/{mod,trash,filechooser,real,fake}.rs crates/ubikitd/src/features/shelf.rs \
  crates/ubikitd/tests/dbus_clipboard.rs
git commit -m "feat(daemon): add trash, file chooser and app activation desktop ports

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 6: Ortak modal yüzey (`ui/modal-surface.js`) ve hızlı pencerenin geçişi

§6 ve D34: Aşama 5 hızlı penceresinin modal kodu ortak sınıfa çıkarılır; hızlı pencere davranışı ve testleri değişmez.
Shell API'leri `env` ile gelir; gerçeği `ui/shell-env.js` kurar (Global Constraints, Aşama 5 `shellPasterEnv` deseni).

**Files:**
- Create: `extension/ubikit@furkan.github.io/ui/surface-model.js`, `ui/modal-surface.js`, `ui/shell-env.js`
- Modify: `extension/ubikit@furkan.github.io/history/quick-window.js` (`open`/`close`/`_teardown` ModalSurface üzerinden; `accelOf`/`keyName` `ui/shell-env.js`'e taşınır)
- Modify: `tests/extension/harness.js` (`FakeMain`, `FakeGrab`, `FakeActor`, `FakeTimers`)
- Create: `tests/extension/surface-model.test.js`, `tests/extension/modal-surface.test.js`

**Interfaces:**
- Produces (`ui/surface-model.js`, saf):
  - `export const EDGE_MARGIN = 16;` `export const LAUNCHER_FROM_BOTTOM = 0.62;` `export const SCRATCHPAD_FROM_BOTTOM = 0.58;`
  - `export function place(work, size, fromBottom, scale)` → `{x, y}`: yatay orta; merkezin alttan uzaklığı `work.height × fromBottom`; her kenardan en az `EDGE_MARGIN × scale`; eksen başına `Math.max(lo, Math.min(Math.round(v), hi))` (alan küçükse `lo`, yani sol/üst kenar boşluğu kazanır).
  - `export function insideBox(box, x, y)` (`box = {x1, y1, x2, y2}`, kenarlar dahil).
  - `export function followSeq(lastSeq, state, field)` → `{seq, fire}`: `state?.status !== 'running'` ya da `state[field]` tam sayı değilse `{seq: null, fire: false}` (servis yok: taban unutulur); `lastSeq === null` → `{seq, fire: false}` (ilk görüş yalnızca kaydedilir); `seq > lastSeq` → `fire: true`; `seq <= lastSeq` → `fire: false` (yeniden başlayan daemon yeni tabandır). §13.5, D32, D41.
- Produces (`ui/modal-surface.js`; içe aktarma yalnızca `./surface-model.js`):
  ```js
  export class ModalSurface {
      constructor({env, actionMode, onKey = null, onOutsideClick = null, onClosed = null,
                   closeOnOverview = true, closeOnLock = true})
      open(root, content)   // → boolean; env.addToUi(root), env.pushModal(root, actionMode);
                            // env.hasKeyboard(grab) false → popModal + root.destroy(), false (onClosed çağrılmaz)
      close(reason)         // tekrar çağrılabilir; dinleyiciler, popModal, root.destroy(), onClosed(reason) bir kez
      get isOpen
  }
  ```
  Kök `key-press-event`: `env.preedit()` doğruysa `PROPAGATE` (IME, §6); değilse `onKey?.(env.describeKey(event))` true dönerse `STOP`. Kök `button-press-event`: `env.eventCoords(event)` `env.boxOf(content)` dışındaysa `onOutsideClick?.()`; her durumda `STOP`. `closeOnOverview` → `env.onOverviewShowing` ile `close('overview')`; `closeOnLock` → `env.onLocked` ile `close('locked')`.
- Produces (`ui/shell-env.js`, gerçek): `export function shellModalEnv()` → `{actionModes: {SYSTEM_MODAL, NONE}, addToUi, pushModal(actor, mode), popModal(grab), hasKeyboard(grab), onOverviewShowing(fn) → off, onLocked(fn) → off, preedit(), describeKey(event), eventCoords(event), boxOf(actor), bell(text), scale(), workAreaAt(monitorIndex), pointerMonitor(), propagate, stop}`; `export function describeKey(event)` → `{key, accel, ctrl, alt, shift, super, repeated, isModifier, timeMs}` (`key` = `Clutter.keyval_name`; `accel` = eski `accelOf`; `repeated` = `event.get_flags() & Clutter.EventFlags.FLAG_REPEATED`); `onLocked` = `Main.sessionMode` `updated` ∧ `Main.sessionMode.isLocked`; `pointerMonitor` = `global.display.get_current_monitor()`.
- Produces (`tests/extension/harness.js`): `export class FakeActor` (`connect(name, fn) → id`, `disconnect(id)`, `emit(name, …args)` → işleyicinin dönüşü, `destroy()`, `destroyed`), `export class FakeGrab` (`keyboard` alanı), `export class FakeMain` (yukarıdaki env biçiminde; kayıtlar `added`, `pushed: [{actor, mode}]`, `popped: [grab]`, `bells`; denetim `keyboard = false`, `showOverview()`, `lock()`, `setPreedit(b)`, `boxes: Map<actor, box>`), `export class FakeTimers` (`timeout(ms, fn) → id`, `clearTimeout(id)`, `nowMs()`, `advance(ms)` sıradaki zamanlayıcıları sırayla çalıştırır, `sleep(ms)` → Promise, `pending()` → bekleyen zamanlayıcı sayısı), `export function flush()` (bekleyen promise işlerini boşaltır).

- [ ] **Step 1: Saf model testleri**

`tests/extension/surface-model.test.js`:
```js
test('place centers horizontally and puts the center 62% up from the bottom', () => {
    eq(place({x: 0, y: 0, width: 1920, height: 1080}, {width: 420, height: 300}, LAUNCHER_FROM_BOTTOM, 1), {x: 750, y: 260});
    eq(place({x: 1920, y: 32, width: 1280, height: 768}, {width: 380, height: 300}, SCRATCHPAD_FROM_BOTTOM, 1), {x: 2370, y: 205});
});
test('place keeps 16 px times the scale from every edge', () => {
    eq(place({x: 0, y: 0, width: 400, height: 300}, {width: 420, height: 300}, 0.62, 1), {x: 16, y: 16});
    eq(place({x: 0, y: 0, width: 1000, height: 200}, {width: 300, height: 180}, 0.95, 2), {x: 350, y: 32});
});
test('insideBox includes the edges', () => {
    const b = {x1: 10, y1: 10, x2: 20, y2: 20};
    ok(insideBox(b, 10, 20)); ok(!insideBox(b, 9, 15)); ok(!insideBox(b, 15, 21));
});
test('follow_seq_survives_service_restart', () => {
    const run = (last, state) => followSeq(last, state, 'open_seq');
    eq(run(null, {status: 'running', open_seq: 5}), {seq: 5, fire: false});
    eq(run(5, {status: 'running', open_seq: 6}), {seq: 6, fire: true});
    eq(run(6, undefined), {seq: null, fire: false});
    eq(run(null, {status: 'running', open_seq: 0}), {seq: 0, fire: false});
    eq(run(0, {status: 'running', open_seq: 1}), {seq: 1, fire: true});
    eq(run(6, {status: 'running', open_seq: 0}), {seq: 0, fire: false});
    eq(run(3, {status: 'stopped', open_seq: 4}), {seq: null, fire: false});
});
```
(İkinci `place` beklentisi: merkez `32 + 768 × 0.42 = 354.56`, `y = round(354.56 − 150) = 205`; dördüncü: `y` alt sınırı `200 − 180 − 32 = −12` < üst sınır 32 → 32.)

- [ ] **Step 2: ModalSurface testleri**

`tests/extension/modal-surface.test.js` (FakeMain ile):
- `open pushes the modal with its action mode and adds the root` → `main.pushed[0].mode === main.actionModes.SYSTEM_MODAL`, `main.added` kökü içerir, `surface.isOpen`.
- `no keyboard in the grab: popped, destroyed, false, no onClosed` → `main.keyboard = false`; `open()` `false`; `popped.length === 1`; `root.destroyed`; `onClosed` çağrılmadı.
- `outside click reaches onOutsideClick, inside does not` → içerik kutusu `{0,0,100,100}`; `(150, 50)` bir çağrı, `(50, 50)` sıfır.
- `overview and lock close with their reasons unless disabled` → `showOverview()` → `onClosed('overview')`; ikinci yüzey `closeOnOverview: false, closeOnLock: false` ile açık kalır; `lock()` → `onClosed('locked')`.
- `keys go to onKey unless preedit` → `setPreedit(true)` iken `onKey` çağrılmaz ve dönüş `propagate`; değilken `onKey` bir kez, `true` → `stop`.
- `close is idempotent` → iki `close('x')` → `onClosed` bir kez, `popped.length === 1`.

- [ ] **Step 3: Başarısız olduğunu gör**

Run: `GIO_USE_VFS=local gjs -m tests/extension/surface-model.test.js; GIO_USE_VFS=local gjs -m tests/extension/modal-surface.test.js`
Expected: içe aktarma hatası (modüller yok).

- [ ] **Step 4: Uygula; hızlı pencereyi geçir**

Modüller ve `FakeMain` Interfaces'teki gibi. `QuickWindow`: yapıcıda `this._env = shellModalEnv()`; `open()` `_build` sonrası `this._surface = new ModalSurface({env, actionMode: env.actionModes.SYSTEM_MODAL, onOutsideClick: () => this.close(), onClosed: () => this._teardown()})` ve `if (!this._surface.open(this._root, this._window)) { this._teardown(); return; }`; `_teardown` artık `popModal` ve `this._root.destroy()` yapmaz (yüzey yapar), `Main.overview` `showing` aboneliği kaldırılır (yüzey kapatır; ekran kilidinde de kapanır — yeni, zararsız). Arka plan tıklaması, odak ve tuş işleme (`captured-event`) olduğu gibi kalır.

- [ ] **Step 5: Doğrula**

Run: `make test-extension && npx --no-install eslint extension tests/extension`
Expected: tüm gjs testleri (Aşama 5 `quick-model.test.js` dahil) PASS; lint temiz. Rapora "Manual checks remaining": Super+V hızlı penceresi gerçek oturumda açılır, Esc/dışarı tıklama kapatır (kabulde, Görev 24).

- [ ] **Step 6: Commit**

```bash
git add extension/ubikit@furkan.github.io/ui extension/ubikit@furkan.github.io/history/quick-window.js \
  tests/extension/harness.js tests/extension/surface-model.test.js tests/extension/modal-surface.test.js
git commit -m "refactor(extension): share the modal surface between Shell overlays

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 7: Temizleme modu çekirdeği ve daemon özelliği

§9.1, §11.3, §13.3, §19.2, §19.6.

**Files:**
- Modify: `crates/ubikit-core/src/cleaning.rs` (Görev 1/2 sabitlerine ek; onları değiştirmez)
- Create: `tests/vectors/cleaning-unlock.json`
- Create: `crates/ubikitd/src/features/cleaning_mode.rs`
- Modify: `crates/ubikitd/src/features/mod.rs` (`pub mod cleaning_mode;` + `all()` kaydı)
- Modify: `crates/ubikitd/tests/dbus_tools.rs` (yalnızca yeni test)

**Interfaces:**
- Consumes: `ubikit_core::cleaning::{MEDIA_KEYS_BLOCKED, VISIBLE_MODE}` (Görev 1, 2); `settings::{CM_KEEP_SCREEN_VISIBLE, CM_AUTO_UNLOCK_MINUTES, CM_SHOW_IN_PANEL}` (Görev 4); `crate::desktop::WallClock`.
- Produces (`ubikit_core::cleaning`):
  ```rust
  pub const UNLOCK_PRESSES: u32 = 5;
  pub const PRESS_WINDOW_MS: u64 = 6000;
  pub const RELEASE_WAIT_MS: u64 = 5000;
  pub const AUTO_UNLOCK_RANGE: std::ops::RangeInclusive<u32> = 1..=60;
  pub const AUTO_UNLOCK_DEFAULT: u32 = 5;
  pub const END_REASONS: [&str; 7] = ["button", "escape", "timeout", "locked", "session", "disabled", "grab_failed"];
  #[derive(Clone, Debug, PartialEq)]
  pub struct CleaningPrefs { pub keep_screen_visible: bool, pub auto_unlock_minutes: u32, pub show_in_panel: bool }
  impl CleaningPrefs { pub fn read(b: &dyn SettingsBackend) -> CleaningPrefs }
  ```
  `keep_screen_visible = VISIBLE_MODE && <anahtar>`; `auto_unlock_minutes` aralık dışıysa `AUTO_UNLOCK_DEFAULT` (anahtar yeniden yazılmaz, §11.5).
- Produces (`tests/vectors/cleaning-unlock.json`): `{"constants": {"UNLOCK_PRESSES", "PRESS_WINDOW_MS", "RELEASE_WAIT_MS", "AUTO_UNLOCK_MIN", "AUTO_UNLOCK_MAX", "AUTO_UNLOCK_DEFAULT"}, "capabilities": {"MEDIA_KEYS_BLOCKED", "VISIBLE_MODE"}, "cases": [{"name", "presses": [{"escape": b, "repeated": b, "t": ms}], "counts": [n…], "unlocked": [b…]}]}`. Durumlar (§19.6): beş hızlı Esc (`counts` 1..5, son `unlocked`); 5999 ms ve 6000 ms aralık diziyi sürdürür; 6001 ms yeni dizi (1); otomatik tekrar sayacı değiştirmez; araya giren `a` sayacı 0 yapar, sonraki Esc 1; değiştirici (`Shift_L`, `escape: false`) 0 yapar; Esc×4 + `a` + Esc×4 açmaz. Görev 8'in JS testi ve bu görevin Rust testi tüketir; başka görev değiştirmez.
- Produces (`crate::features::cleaning_mode`): `pub const ID: &str = "cleaning_mode";` `pub struct CleaningMode` `impl CleaningMode { pub fn new(clock: Rc<dyn WallClock>) -> Self }`; `all()`'da `Box::new(cleaning_mode::CleaningMode::new(desktop.clock.clone()))`.
- Produces (durum, §13.3): `keep_screen_visible`, `auto_unlock_minutes`, `show_in_panel`, `lock_seq` (süreç boyunca monoton; `stop` sıfırlamaz — plan kararı), `active`, `since` (UNIX s, `null`), `last_end` (`{reason, at}` | `null`). Eylemler: `lock` → `lock_seq + 1`; `report_active {active: b, reason?: s}` → `active: true` iken `since = clock.now()`; `false` iken `reason` `END_REASONS`'tan biri olmalı (yoksa `InvalidArgs`), `active = false`, `since = null`, `last_end = {reason, at: now}`; günlüğe yalnızca `cleaning mode started` / `cleaning mode ended: <reason>` (`tracing::info!`).

- [ ] **Step 1: Çekirdek testleri**

`cleaning.rs`:
```rust
    #[derive(serde::Deserialize)]
    struct Vector { constants: serde_json::Value, capabilities: serde_json::Value }

    #[test]
    fn constants_match_the_shared_vector() {
        let v: Vector = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/cleaning-unlock.json"))).unwrap();
        assert_eq!(v.constants["UNLOCK_PRESSES"], UNLOCK_PRESSES);
        assert_eq!(v.constants["PRESS_WINDOW_MS"], PRESS_WINDOW_MS);
        assert_eq!(v.constants["RELEASE_WAIT_MS"], RELEASE_WAIT_MS);
        assert_eq!(v.constants["AUTO_UNLOCK_MIN"], *AUTO_UNLOCK_RANGE.start());
        assert_eq!(v.constants["AUTO_UNLOCK_MAX"], *AUTO_UNLOCK_RANGE.end());
        assert_eq!(v.constants["AUTO_UNLOCK_DEFAULT"], AUTO_UNLOCK_DEFAULT);
        assert_eq!(v.capabilities["MEDIA_KEYS_BLOCKED"], MEDIA_KEYS_BLOCKED);
        assert_eq!(v.capabilities["VISIBLE_MODE"], VISIBLE_MODE);
    }

    #[test]
    fn prefs_clamp_minutes_and_follow_the_g2_result() {
        let mut b = MemoryBackend::with_defaults();
        let id = catalog::schema_id("cleaning_mode");
        assert_eq!(CleaningPrefs::read(&b).auto_unlock_minutes, 5);
        for raw in [0, 99] {
            b.set(&id, CM_AUTO_UNLOCK_MINUTES, SettingValue::U32(raw)).unwrap();
            assert_eq!(CleaningPrefs::read(&b).auto_unlock_minutes, 5, "{raw}");
        }
        b.set(&id, CM_AUTO_UNLOCK_MINUTES, SettingValue::U32(60)).unwrap();
        b.set(&id, CM_KEEP_SCREEN_VISIBLE, SettingValue::Bool(true)).unwrap();
        let p = CleaningPrefs::read(&b);
        assert_eq!((p.auto_unlock_minutes, p.keep_screen_visible), (60, VISIBLE_MODE));
    }
```
(`MemoryBackend::set` `SettingsBackend` trait'indendir ve aralık denetlemez; aralık dışı değer yazılabilir.)

- [ ] **Step 2: Daemon birim testleri** (`cleaning_mode.rs` `mod tests`; `paste_plain.rs`'teki `ctx(&b, &w)` deseni, `FakeDesktop` saati)

- `lock_counts_up` → iki `lock` → `lock_seq == 2`; dönüş durumu `active == false`.
- `report_active_records_start_and_end` → `desk_wall` 1000 → `report_active {active: true}` → `since == 1000.0`; 1060'ta `{active: false, reason: "escape"}` → `active == false`, `since == null`, `last_end == {"reason": "escape", "at": 1060.0}`.
- `report_active_validates` → `{}` → `InvalidArgs`; `{active: false, reason: "nope"}` → `InvalidArgs`; `{active: false}` → `InvalidArgs`; `{active: false, reason: "grab_failed"}` → Ok.
- `state_follows_prefs` → `auto-unlock-minutes = 99` → `auto_unlock_minutes == 5`; `show-in-panel = false` yansır; `keep_screen_visible == VISIBLE_MODE && true`.
- `stop_clears_the_lock_but_not_the_counter` → `lock`, `report_active {active: true}`, `stop` + `start` → `active == false`, `lock_seq == 1`.

- [ ] **Step 3: Başarısız olduğunu gör**

Run: `cargo test -p ubikit-core cleaning:: ; cargo test -p ubikitd cleaning_mode`
Expected: FAIL (derleme/eksik vektör).

- [ ] **Step 4: Vektörü, çekirdeği ve özelliği uygula; `all()`'a kaydet**

`capabilities` bloğu Görev 1/2'nin kaydettiği değerlerdir.

- [ ] **Step 5: D-Bus testi**

`dbus_tools.rs`:
```rust
#[test]
fn cleaning_mode_requests_and_reports_over_dbus() {
    guard!();
    let home = FakeHome::new("tools-cleaning");
    let (_daemon, conn) = start_tools(&home, "{}");
    let p = proxy(&conn);
    assert_eq!(feature(&catalog(&p), "cleaning_mode")["implemented"], true);
    p.set_installed("cleaning_mode", true).unwrap();
    let s = invoke(&p, "cleaning_mode", "lock", json!({}));
    assert_eq!(s["lock_seq"], 1);
    for key in ["keep_screen_visible", "auto_unlock_minutes", "show_in_panel", "active", "since", "last_end"] {
        assert!(s.get(key).is_some(), "{key}");
    }
    invoke(&p, "cleaning_mode", "report_active", json!({"active": true}));
    let s = invoke(&p, "cleaning_mode", "report_active", json!({"active": false, "reason": "button"}));
    assert_eq!(s["last_end"]["reason"], "button");
    assert_eq!(error_name(p.invoke("cleaning_mode", "report_active", "{}").unwrap_err()), format!("{ERR}.InvalidArgs"));
}
```
(`invoke(&p, feature, action, args) -> Value` yardımcı yoksa bu dosyada tanımlanır: `serde_json::from_str(&p.invoke(f, a, &args.to_string()).unwrap()).unwrap()`.)

- [ ] **Step 6: Doğrula**

Run: `cargo test -p ubikit-core && cargo test -p ubikitd && cargo clippy -p ubikit-core -p ubikitd --all-targets -- -D warnings && cargo fmt --all --check` ve D-Bus test komutu.
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add crates/ubikit-core/src/cleaning.rs tests/vectors/cleaning-unlock.json \
  crates/ubikitd/src/features/{cleaning_mode,mod}.rs crates/ubikitd/tests/dbus_tools.rs
git commit -m "feat(cleaning_mode): add the cleaning mode preferences and lock requests

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 8: Eklenti temizleme modu, kaplama ve Araçlar kartı

§9.2–9.5, §14.3–14.4, §16 "Temizleme modu", §19.4. Kilit Shell'de yereldir, hiçbir yere yazılmaz (D33).

**Files:**
- Create: `extension/ubikit@furkan.github.io/cleaning/unlock.js`, `cleaning/cleaning-mode.js`, `cleaning/overlay.js`, `cleaning/shell-env.js`
- Create: `extension/ubikit@furkan.github.io/panel/tool-cards.js` (indicator.js'teki `TOOL_FACTORIES`/`registerToolCard` ve üç Aşama 5 kaydı buraya taşınır + `cleaning`)
- Create: `extension/ubikit@furkan.github.io/panel/cleaning-card.js`
- Create: `extension/ubikit@furkan.github.io/icons/ubikit-cleaning-symbolic.svg` (16×16 sembolik, tek renk `#2e3436`)
- Modify: `extension/ubikit@furkan.github.io/panel/indicator.js` (yalnızca `tool-cards.js`'ten içe aktarma), `panel/tools-model.js` (`TOOL_CARDS`, `FEATURE_OF`), `extension.js`, `stylesheet.css` (`.ubikit-cleaning-*` bloğu)
- Create: `tests/extension/unlock.test.js`, `tests/extension/cleaning-mode.test.js`; Modify: `tests/extension/tools-model.test.js`

**Interfaces:**
- Consumes: `ModalSurface`, `followSeq`, `FakeMain`/`FakeTimers`/`flush` (Görev 6); `capabilities.js` (Görev 1, 2); `cleaning_mode` durumu ve eylemleri (Görev 7); `tests/vectors/cleaning-unlock.json` (Görev 7).
- Produces (`cleaning/unlock.js`, saf): §9.4 kod bloğu + `export const RELEASE_WAIT_MS = 5000;` `export const RELEASE_POLL_MS = 15;`. `press` kuralları §9.4 maddeleri.
- Produces (`cleaning/cleaning-mode.js`; içe aktarma yalnızca `../ui/modal-surface.js`, `../ui/surface-model.js`, `./unlock.js`, `./capabilities.js`):
  ```js
  export class CleaningMode {
      constructor({client, env})
      get active
      start(source)        // → Promise<boolean>; 'panel' | 'launcher' | 'settings'
      stop(reason)         // 'button' | 'escape' | 'timeout' | 'locked' | 'session'
      onStates(states)     // lock_seq artışı → start('settings'); kalıntı active:true düzeltmesi
      destroy()            // eşzamanlı; bekleyen start iptal, kilit varsa reason 'disabled'
  }
  export function activeCleaningMode()   // etkin örnek ya da null
  ```
  `env` = `shellModalEnv()` alanları + `{pointerButtonsHeld(), timeout(ms, fn) → id, clearTimeout(id), nowMs(), osd(iconName, text), closeUbikitSurfaces(), buildOverlay({visible, mediaNote, minutes, onUnlock}) → {root, content, setProgress(n), setRemaining(minutes), rebuild(), destroy()}, onSessionActive(fn) → off, onMonitorsChanged(fn) → off, suppressAccelerators() → restore, disableSwipes() → restore}`.
- Produces (`cleaning/shell-env.js`): `export function shellCleaningEnv({closeMenu})` — gerçek env; `pointerButtonsHeld` = `global.get_pointer()[2] & (BUTTON1_MASK…BUTTON5_MASK)`; `onSessionActive` = `LoginManager.getLoginManager().getCurrentSessionProxy()` `Active` özelliği (`g-properties-changed`); `onMonitorsChanged` = `Main.layoutManager` `monitors-changed`; `suppressAccelerators` = `InjectionManager.overrideMethod(Main.shellDBusService, '_emitAcceleratorActivated', …)` (yalnızca `MEDIA_KEYS_VIA_INJECTION`); `disableSwipes` = `Main.wm._workspaceAnimation._swipeTracker` ve `Main.overview._swipeTracker` `enabled = false` (yalnızca `!GESTURES_BLOCKED`); `closeUbikitSurfaces` = `clipboardCore()?.quickWindow?.close()` + `closeMenu()` (hızlı panel satırını Görev 23 ekler).
- Produces (`panel/tool-cards.js`): `export function registerToolCard(id, factory)`, `export function toolCardFactory(id)`, `export function hasToolCard(id)`; fabrika imzası Aşama 5'teki gibi `({client, extensionPath, getStates, closeMenu}) → {actor, update(), onMenuOpen(), onMenuClose(), destroy()}`.
- Produces (`panel/tools-model.js`): `TOOL_CARDS = ['clipboard', 'url', 'shelf', 'scratchpad', 'cleaning', 'launcher']`; `FEATURE_OF` += `scratchpad: 'scratchpad', cleaning: 'cleaning_mode', launcher: 'quick_launcher'`; `visibleToolCards` kuralı değişmez (raf dışında `show_in_panel === true`).

- [ ] **Step 1: Esc sayacı testi**

`tests/extension/unlock.test.js`: vektörün her `case`'i için yeni `UnlockCounter`, her basışta `press({isEscape, repeated, timeMs: t})` → `count` ve `unlocked` dizileri `counts`/`unlocked` ile eşit; `constants` JS sabitlerine eşit; `capabilities` `capabilities.js` değerlerine eşit (`readJson('tests/vectors/cleaning-unlock.json')`).

- [ ] **Step 2: CleaningMode testleri**

`tests/extension/cleaning-mode.test.js` (`runTests` ile async; env = `FakeMain` + `FakeTimers` + test dosyasında yerel sahteler: `osds`, `reports` (sahte `client.invoke` kaydı), `held` (işaretçi düğmesi), `overlays`, `emitSessionActive(b)`, `emitMonitorsChanged()`, `suppressCalls`/`swipeCalls` sayaçları):
- `grab without keyboard: no lock, bell, OSD, grab_failed` → `main.keyboard = false`; `await start('panel') === false`; `bells.length === 1`; `osds` `['dialog-warning-symbolic', 'Could not lock the keyboard']`; `reports` `[{active: false, reason: 'grab_failed'}]`; overlay yok edildi.
- `waits for the mouse button, at most 5 s` → `held = true`; `start` bekler; `advance(4985)` sonrası kilit yok; `held = false` + `advance(15)` → kilit; ikinci senaryoda düğme hiç bırakılmaz → `advance(5000)` sonrası yine kilitlenir.
- `five escapes unlock and report escape` → beş `key-press` (`describeKey` sahte: `{key: 'Escape', repeated: false, timeMs}`) → `active === false`, `reports` son öğe `{active: false, reason: 'escape'}`, `main.popped.length === 1`, overlay `setProgress` sırası `[1, 2, 3, 4, 5]`.
- `auto-repeat does not count, another key resets` → Esc, tekrarlı Esc ×3, Esc → ilerleme `[1, 1, 1, 1, 2]`; `a` → `0`.
- `safety timer unlocks with an OSD` → durum `auto_unlock_minutes: 1`; `advance(60000)` → `reason: 'timeout'`, OSD "Cleaning mode ended on its own"; `setRemaining` her 60 000 ms'de bir çağrıldı, kilitten sonra zamanlayıcı kalmadı (`timers.pending() === 0`).
- `screen lock ends it as locked; session loss as session` → `main.lock()` → `reason: 'locked'`; yeni kilitte `sessionActive(false)` → `reason: 'session'`.
- `lock_seq: first value only recorded, an increase locks` → `onStates` `{status: 'running', lock_seq: 3}` → kilit yok; `lock_seq: 4` → `start('settings')`.
- `restart_does_not_lock_and_the_next_request_does` (Review Focus 2) → `lock_seq` 3 → servis yok (`new Map()`) → `{lock_seq: 0}` → kilit yok → `{lock_seq: 1}` → kilit.
- `a stale active:true is corrected once` → kilit yokken `{active: true, lock_seq: 0}` → `reports` `[{active: false, reason: 'disabled'}]`; aynı durum yeniden gelince ikinci rapor yok.
- `destroy ends the lock synchronously as disabled` → kilitliyken `destroy()` → aynı tik içinde `popped.length === 1`, `reports` son `{active: false, reason: 'disabled'}`, `timers.pending() === 0`; düğme basılıyken bile bekleme yok.
- `destroy_while_waiting_for_release_never_locks` (Review Focus 3) → `held = true`, `start('panel')`, `destroy()`, `held = false`, `advance(6000)` → `main.pushed.length === 0`, start sözü `false` ile çözülür.
- `media keys and gestures follow the gate constants` → kilit sırasında `suppressAccelerators` çağrı sayısı `MEDIA_KEYS_VIA_INJECTION ? 1 : 0`, `disableSwipes` `GESTURES_BLOCKED ? 0 : 1`; açılınca geri alıcılar çağrıldı.
`tools-model.test.js`: `fixed card order` → altı kart; `cleaning` kartı `cleaning_mode` kurulu ∧ `show_in_panel` iken görünür.

- [ ] **Step 3: Başarısız olduğunu gör**

Run: `GIO_USE_VFS=local gjs -m tests/extension/unlock.test.js; GIO_USE_VFS=local gjs -m tests/extension/cleaning-mode.test.js`
Expected: içe aktarma hatası.

- [ ] **Step 4: `unlock.js` ve `cleaning-mode.js`'i uygula**

Akış §9.2'deki sırayla. Bitişte (`stop`) düğme basılıysa `RELEASE_POLL_MS` adımlarla en çok `RELEASE_WAIT_MS` beklenir; `destroy` beklemez. `report_active` `client.invoke('cleaning_mode', 'report_active', …, {quiet: true})`; hata yok sayılır (§18). `start` kilitliyken ya da beklerken ikinci kez çağrılırsa `false`. Kilit sürerken kökte her tuş `STOP` (onKey hep `true` döner). Kaplamadaki "Kilidi aç" → `stop('button')`.

- [ ] **Step 5: Kaplama görünümü**

`overlay.js`: `Main.uiGroup` üstünde `global.stage` boyu tepkili kök + monitör başına alt aktör (`Main.layoutManager.monitors`); siyah kip §9.3 ilk paragrafı (simge `ubikit-cleaning-symbolic` 64 px, başlık/alt yazı/5 nokta/"Unlock" kapsülü/"Only the Unlock button responds to the mouse."/"Unlocks on its own in %d minute(s)"; `mediaNote` doğruysa "Volume, brightness and media keys still work while locked."); görünür kip (`visible`) kök `rgba(0,0,0,0.01)` + her monitörün sağ üstünde, üst barın altında `.ubikit-cleaning-hud` (280 px, 6 px noktalar). "Unlock" düğmeleri dışında hiçbir alt aktör tepkili değildir. `rebuild()` monitör alt aktörlerini yeniden kurar. Metinler §17.

- [ ] **Step 6: Kart, kayıt ve yaşam döngüsü**

`tool-cards.js`'e taşıma (indicator.js davranışı aynı kalır) + `registerToolCard('cleaning', …)` → `CleaningCard`: başlık `ubikit-cleaning-symbolic` + "Cleaning mode", gövde "Press Escape 5 times to unlock", düğme "Lock keyboard now" → `closeMenu()`, 150 ms sonra `activeCleaningMode()?.start('panel')`. `extension.js`: `enable()`'da `this._cleaning = new CleaningMode({client, env: shellCleaningEnv({closeMenu: () => this._indicator?.menu.close()})})` ve durum dinleyicisi `onStates`; `disable()`'da **ilk iş** `this._cleaning?.destroy()`.

- [ ] **Step 7: G1 yedek dalları (yalnızca kapı sonucuna göre)**

7a — `MEDIA_KEYS_VIA_INJECTION === true`: `shellCleaningEnv.suppressAccelerators` enjeksiyonu kilit süresince etkin, `stop`/`destroy`'da geri alınır. 7b — `GESTURES_BLOCKED === false`: `disableSwipes` kilit süresince. İkisi de `false`/`true` ise dallar no-op kalır; testler Step 2'deki son durumu kapsar.

- [ ] **Step 8: Doğrula**

Run: `make test-extension && npx --no-install eslint extension tests/extension`
Expected: PASS, lint temiz. "Manual checks remaining": §23/9–12 (kabul, Görev 24).

- [ ] **Step 9: Commit**

```bash
git add extension/ubikit@furkan.github.io/cleaning/{unlock,cleaning-mode,overlay,shell-env}.js \
  extension/ubikit@furkan.github.io/panel/{tool-cards,cleaning-card,indicator,tools-model}.js \
  extension/ubikit@furkan.github.io/extension.js extension/ubikit@furkan.github.io/stylesheet.css \
  extension/ubikit@furkan.github.io/icons/ubikit-cleaning-symbolic.svg \
  tests/extension/{unlock,cleaning-mode,tools-model}.test.js
git commit -m "feat(extension): lock the keyboard for cleaning with an unlock button, Escape x5 and a safety timer

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 9: Ayarlar — "Temizleme Modu" sayfası

§15.1, §15.4, §15.6, §19.5.

**Files:**
- Create: `crates/ubikit-settings/src/cleaning_mode.rs`
- Modify: `crates/ubikit-settings/src/client.rs` (`has_page` += `cleaning_mode`), `main.rs` (`mod cleaning_mode;`), `window.rs` (yönlendirme kolu), `search.rs` (`ENTRIES` + `page_source`)

**Interfaces:**
- Consumes: `settings::{CM_*}` (Görev 4), `ubikit_core::cleaning::{VISIBLE_MODE, MEDIA_KEYS_BLOCKED, AUTO_UNLOCK_RANGE}` (Görev 1, 2, 7), `cleaning_mode.lock` (Görev 7), `live::{watch, send, shell, status_banner, show_status}`, `plain::row`.
- Produces: `pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget`; `pub fn visible_mode_rows() -> (bool, bool)` (= `(VISIBLE_MODE, !VISIBLE_MODE)`: `cleaning-mode-keep-visible` satırı, `cleaning-mode-visible-note` satırı); `pub fn limits_text() -> String` (§9.6 iki cümle; `!MEDIA_KEYS_BLOCKED` ise media cümlesi eklenir; msgid'ler "İngilizce kaynak metinleri" tablosu).
- Satırlar: §15.4 tablosundaki altı kimlik + `cleaning-mode-visible-note`; `cleaning-mode-auto-unlock` `adw::SpinRow` 1–60 adım 1, sonek etiketi "minutes"; `cleaning-mode-lock-now` düğmesi `live::send(proxy, "cleaning_mode", toast, "lock", json!({}))`. Arama anahtar sözcükleri her satırda "clean, keyboard, lock, wipe".

- [ ] **Step 1: Testleri yaz**

```rust
    #[test]
    fn rows_follow_the_g2_result() {
        assert_eq!(visible_mode_rows(), (ubikit_core::cleaning::VISIBLE_MODE, !ubikit_core::cleaning::VISIBLE_MODE));
    }

    #[test]
    fn limits_mention_media_keys_only_when_they_pass_through() {
        let text = limits_text();
        assert!(text.contains("power button"));
        assert_eq!(text.contains("media keys"), !ubikit_core::cleaning::MEDIA_KEYS_BLOCKED);
    }
```
`search.rs`: `page_source` kolu `"cleaning_mode" => include_str!("cleaning_mode.rs")`; `ENTRIES`'e yedi satır. Mevcut `every_*` testleri yeni sayfayı otomatik kapsar.

- [ ] **Step 2: Başarısız olduğunu gör**

Run: `cargo test -p ubikit-settings`
Expected: FAIL (`cleaning_mode` modülü yok; `every_feature_page_has_entries` `cleaning_mode` için).

- [ ] **Step 3: Sayfayı uygula**

Aşama 5 sayfa iskeleti (`mic_mute.rs`/`shelf.rs`): `schemas::open(&schema_id("cleaning_mode"))` yoksa `live::missing_settings()`; "Etkin" `adw::SwitchRow` `enabled`'a bağlı; diğer `b`/`u` anahtarları `settings.bind`; G2 satır seçimi `visible_mode_rows()`; bilgi satırları `plain::row`.

- [ ] **Step 4: Doğrula**

Run: `cargo test -p ubikit-settings && cargo clippy -p ubikit-settings --all-targets -- -D warnings && cargo fmt --all --check`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/ubikit-settings/src/{cleaning_mode,client,main,window,search}.rs
git commit -m "feat(settings): add the Cleaning Mode page

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 10: Hızlı eylemler çekirdeği ve daemon özelliği

§8.1–8.2, §13.2, §16 "Hızlı eylemler", §19.1 `toggles`, §19.2. Disk çıkarma Aşama 2 yolunu yeniden kullanır (D7);
`monitor_disk` kurulu olmasa da çalışır ve hub'ın örnekleme planına `watch` eklemez.

**Files:**
- Create: `crates/ubikit-core/src/toggles.rs`; Modify: `crates/ubikit-core/src/lib.rs` (`pub mod toggles;`)
- Modify: `crates/ubikitd/src/metrics/hub.rs` (birim okumasını `pub fn current_volumes(sys: &dyn SystemSource) -> Option<Vec<VolumeView>>` olarak dışarı al; hub onu çağırır)
- Modify: `crates/ubikitd/src/features/monitor_disk.rs` (`eject_message`, `unreachable_text` → `pub(crate)`; davranış aynı)
- Create: `crates/ubikitd/src/features/quick_toggles.rs`; Modify: `crates/ubikitd/src/features/mod.rs`
- Modify: `crates/ubikitd/tests/dbus_tools.rs`

**Interfaces:**
- Consumes: `ubikit_core::monitor::disk::{VolumeView, is_excluded}`, `monitor::prefs::clean_excluded`, `settings::{DISK_EJECT_EXCLUDED, QT_*}` (Görev 4), `desktop::{Trash, TrashError, TrashEmptied, FileChooserPrefs}` (Görev 5), `MetricsHub::{sources, now}`, `DiskService::eject`, `SourceError`.
- Produces (`ubikit_core::toggles`):
  ```rust
  pub struct TogglesPrefs { pub show_empty_trash: bool, pub show_eject_disks: bool, pub show_hidden_files: bool }
  impl TogglesPrefs { pub fn read(b: &dyn SettingsBackend) -> TogglesPrefs }
  /// ejectable ∧ ¬is_excluded (name, mount path or UUID, case-insensitive; an unlabeled
  /// volume's name is its mount's last path component, so that rule is covered too).
  pub fn eject_candidates<'a>(volumes: &'a [VolumeView], excluded: &[String]) -> Vec<&'a VolumeView>;
  #[derive(Clone, Debug, PartialEq)] pub struct EjectTarget { pub device: String, pub names: Vec<String> }
  /// One target per physical drive (key: the volume's `disks`, or its id when empty), in first-seen
  /// order; `device` is that drive's first candidate.
  pub fn eject_plan(candidates: &[&VolumeView]) -> Vec<EjectTarget>;
  #[derive(Clone, Debug, PartialEq)] pub enum EjectResult { Ejected, Gone, Failed(String) }
  #[derive(Clone, Debug, PartialEq)] pub struct EjectSummary { pub ok: bool, pub message: Option<String> }
  /// `Gone` (already ejected with its drive) is success; the first failure's text is kept.
  pub fn eject_summary(results: &[EjectResult]) -> EjectSummary;
  #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Outcome { Done, Failed }
  pub fn trash_outcome(removed: u32, failed: u32) -> Outcome;   // failed > 0 → Failed
  ```
- Produces (`crate::features::quick_toggles`): `pub const ID: &str = "quick_toggles";` `pub struct QuickToggles` `impl QuickToggles { pub fn new(desktop: Rc<Desktop>, hub: Rc<MetricsHub>, post: Rc<dyn Post>) -> Self; pub fn with_spawner(self, spawner: Rc<dyn Spawner>) -> Self }`; `all()`'da `Box::new(quick_toggles::QuickToggles::new(desktop.clone(), monitor.clone(), post(quick_toggles::ID)))`.
- Produces (durum, §13.2 birebir): `show_empty_trash`, `show_eject_disks`, `show_hidden_files`, `hidden_files`, `trash {available, count, busy, last}`, `eject {candidates, names, busy, last}`; `last = {outcome: "done"|"failed", removed?, failed?, message?, at}` (`at` = `desktop.clock.now()`).
- Produces (eylemler): `refresh`, `empty_trash {confirmed: true}`, `eject_all`, `set_hidden_files {value}`; iç eylemler `_count {gen, token, trash: {available, count}, eject: {candidates, names}}`, `_trash {gen, removed, failed, unavailable}`, `_eject {gen, ok, message, unreachable}`, `_hidden {value}` (dosya seçici izleyicisinden; plan kararı: spec'in iç eylem listesine eklenir). **Belirteç kuralı (Review Focus 1):** `gen` her `start`/`stop`'ta artar; `token` her `refresh`, `empty_trash` ve `eject_all` başlangıcında artar; `_count` yalnızca `gen` ve `token` güncelse, `_trash`/`_eject` yalnızca `gen` güncelse uygulanır; `_trash`/`_eject` sonrası kendiliğinden `refresh`.
- Kurallar: `empty_trash` `confirmed` `true` değilse `InvalidArgs`; `trash.available == false` iken `Failed(gettext("The Trash isn't available in this session"))`; meşgulken yok sayılır (durum döner). `eject_all` adaysızsa işlem yok; Aşama 2 gibi UDisks2 son 30 s içinde erişilemediyse `Failed(unreachable_text())`; sürücüler sırayla, `SourceError::NotFound` → `Gone`, diğer hata → `Failed(eject_message(&e))`. `set_hidden_files` hata → `Failed(fill(&gettext("Could not change the hidden files setting: {}"), &[&e]))`. Hata ayrıntısı `ngettext("%d item in the Trash could not be removed.", "%d items in the Trash could not be removed.", n)`. `refresh` çöp sayısını port üzerinden, birimleri `current_volumes(&*hub.sources().system)` ile okur (ikisi de aynı spawn edilmiş işte).

- [ ] **Step 1: Çekirdek testleri** (`toggles.rs` `mod tests`; `VolumeView` elle kurulur: `id`, `name`, `mount`, `internal`, `ejectable`, `disks`, `uuid`)

```rust
    #[test]
    fn candidates_skip_fixed_and_excluded_volumes() {
        let vols = [
            vol("/dev/sdb2", "System", "/", false, &["sdb"], None),
            vol("/dev/sdc1", "USB STICK", "/media/u/USB STICK", true, &["sdc"], Some("ABCD-1234")),
            vol("/dev/sdd1", "Backup", "/media/u/Backup", true, &["sdd"], None),
            vol("/dev/mmcblk0p1", "SD", "/media/u/SD", true, &["mmcblk0"], None),
        ];
        let ids = |ex: &[&str]| -> Vec<String> {
            let ex: Vec<String> = ex.iter().map(|s| s.to_string()).collect();
            eject_candidates(&vols, &ex).iter().map(|v| v.id.clone()).collect()
        };
        assert_eq!(ids(&[]), ["/dev/sdc1", "/dev/sdd1", "/dev/mmcblk0p1"]);
        assert_eq!(ids(&["usb stick"]), ["/dev/sdd1", "/dev/mmcblk0p1"]);
        assert_eq!(ids(&["abcd-1234"]), ["/dev/sdd1", "/dev/mmcblk0p1"]);
        assert_eq!(ids(&["/MEDIA/U/BACKUP"]), ["/dev/sdc1", "/dev/mmcblk0p1"]);
        assert_eq!(ids(&["sd"]), ["/dev/sdc1", "/dev/sdd1"]);
    }

    #[test]
    fn one_eject_per_drive() {
        let vols = [
            vol("/dev/sdc1", "A", "/media/u/A", true, &["sdc"], None),
            vol("/dev/sdc2", "B", "/media/u/B", true, &["sdc"], None),
            vol("/dev/sdd1", "C", "/media/u/C", true, &["sdd"], None),
        ];
        let c: Vec<&VolumeView> = vols.iter().collect();
        assert_eq!(eject_plan(&c), vec![
            EjectTarget { device: "/dev/sdc1".into(), names: vec!["A".into(), "B".into()] },
            EjectTarget { device: "/dev/sdd1".into(), names: vec!["C".into()] },
        ]);
    }

    #[test]
    fn a_volume_gone_with_its_drive_is_not_an_error() {
        assert_eq!(eject_summary(&[EjectResult::Ejected, EjectResult::Gone]), EjectSummary { ok: true, message: None });
        assert_eq!(eject_summary(&[EjectResult::Ejected, EjectResult::Failed("Device is busy".into()), EjectResult::Failed("x".into())]),
                   EjectSummary { ok: false, message: Some("Device is busy".into()) });
        assert_eq!((trash_outcome(3, 0), trash_outcome(1, 2), trash_outcome(0, 0)), (Outcome::Done, Outcome::Failed, Outcome::Done));
    }
```

- [ ] **Step 2: Daemon birim testleri** (`quick_toggles.rs`; `test_support::MonitorHarness` sahte sistem kaynakları + `FakeDesktop` + `RecordingPost` + `QueueSpawner`; gönderilen iç eylemler test tarafından `invoke` ile teslim edilir)

Fikstür (`metrics/fake.rs` `eject_removes_the_mount_or_fails_as_told` testindeki biçim): `mountinfo` `/` → `/dev/sdb2`, `/media/u/USB` → `/dev/sdc1`, `/media/u/USB2` → `/dev/sdc2`, `/media/u/C` → `/dev/sdd1`; `block_devices` `sdb` (iç: `removable: false`, `usb: false`) + `sdb2` (`parent: sdb`), `sdc` (`usb: true`) + `sdc1`/`sdc2` (`parent: sdc`, etiketler `USB`, `USB2`), `sdd` (`usb: true`) + `sdd1` (`parent: sdd`, etiket `C`); `statvfs` her bağlama `{blocks: 1000, bfree: 500, bavail: 500, frsize: 4096}`; `udisks` `{available: true, eject_fail: {"/dev/sdd1": "Device is busy"}}`.
- `refresh_reads_trash_and_candidates` → `desk_trash {count: 8}`; `refresh` dönüşü `trash.count == null`; spawner + `_count` teslimi sonrası `trash.count == 8`, `eject.candidates == 3`, `eject.names` üç ad.
- `empty_trash_needs_confirmation` → `{}` ve `{confirmed: false}` → `InvalidArgs`; desktop `calls()` boş.
- `partial_failure_is_reported_and_recounted` → `desk_trash {count: 3, fail: ["item-2"]}`; `empty_trash {confirmed: true}` → `trash.busy == true`; teslim sonrası `last == {outcome: "failed", removed: 2, failed: 1, message: "1 item in the Trash could not be removed.", at: …}`, `busy == false`, `RecordingPost`'ta yeni `_count` işi var.
- `second_empty_while_busy_is_ignored` → iki `empty_trash` → tek `trash_empty` çağrısı.
- `eject_all_once_per_drive_keeps_the_udisks_text` → sahte sistem çağrılarında `eject` `/dev/sdc1` ve `/dev/sdd1` (iki, üç değil); `last.outcome == "failed"`, `message == "Device is busy"`; `monitor_disk` başlatılmadı.
- `unreachable_udisks_fails_fast_for_30_s` → `udisks.available = false` → ilk `eject_all` `_eject unreachable` → ikinci `eject_all` `Failed("Cannot reach the disk service")`; `advance(30_000)` sonrası yeniden denenir.
- `hidden_files_writes_both_and_follows_outside_changes` → `set_hidden_files {value: true}` → iki `show_hidden_write`, `hidden_files == true`; `desk_show_hidden {value: false}` → `_hidden` gönderildi → teslim sonrası `false`.
- `hidden_files_write_failure` → `desk_show_hidden_fail {error: "read-only"}` → `Failed("Could not change the hidden files setting: read-only")`.
- `stale_count_after_empty_is_ignored` (Review Focus 1) → `desk_trash {count: 3}`; `refresh` (teslim edilmedi); `empty_trash`; spawner; `_trash` teslim; sonra eski `_count {count: 3}` teslim → `trash.count` 3 değil (yeni `_count` teslim edilince 0).
- `results_after_restart_are_dropped` → `refresh`; `stop` + `start`; eski `_count` teslim → `trash.count == null`.

- [ ] **Step 3: Başarısız olduğunu gör**

Run: `cargo test -p ubikit-core toggles:: ; cargo test -p ubikitd quick_toggles`
Expected: FAIL (modüller yok).

- [ ] **Step 4: Uygula**

`toggles.rs`, `current_volumes` çıkarımı (hub davranışı değişmez; mevcut hub testleri geçer), `pub(crate)` değişiklikleri, `QuickToggles` (`start`: tercihler + dışlama listesi (`clean_excluded`) + `hidden_files` okunur, `file_chooser.watch` kurulur; `stop`: izleyici bırakılır, meşgul bayrakları ve `last` temizlenir, `gen` artar; `settings_changed`: tercihler ve dışlama listesi yeniden okunur). `show-hidden` okunamazsa `hidden_files = false` ve bir kez `warn`.

- [ ] **Step 5: D-Bus testi** (`dbus_tools.rs`; `start_tools` fikstürü Step 2'nin sistemi)

`quick_toggles_empty_eject_and_hidden_files_over_dbus`: `implemented == true`; kur; `apply(desk_trash {count: 3})`; `refresh` → `trash.count == 3` ve `eject.candidates == 3` olana dek bekle; `empty_trash {}` → `{ERR}.InvalidArgs`; `{confirmed: true}` → `Calls()`'ta `trash_empty` `removed` üç ad; `eject_all` → sahte sistem `eject` çağrıları iki sürücü; `set_hidden_files {value: true}` → iki `show_hidden_write`; dışarıdan `_count`, `_trash`, `_eject`, `_hidden` → `{ERR}.InvalidArgs` (§19.3/6'nın bu özelliğe düşen kısmı).

- [ ] **Step 6: Doğrula ve commit**

Run: `cargo test -p ubikit-core && cargo test -p ubikitd && cargo clippy -p ubikit-core -p ubikitd --all-targets -- -D warnings && cargo fmt --all --check` ve D-Bus test komutu.
Expected: PASS (Aşama 2 `monitor_disk` ve hub testleri dahil).

```bash
git add crates/ubikit-core/src/{toggles,lib}.rs crates/ubikitd/src/metrics/hub.rs \
  crates/ubikitd/src/features/{monitor_disk,quick_toggles,mod}.rs crates/ubikitd/tests/dbus_tools.rs
git commit -m "feat(quick_toggles): empty the Trash, eject all disks and toggle hidden files

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 11: Eklenti `TogglesView` ve Kontroller sekmesi

§8.3–8.4, §14.2, §14.4, §19.4. Aynı sınıf Görev 23'te hızlı panelde barındırılır.

**Files:**
- Create: `extension/ubikit@furkan.github.io/toggles/toggles-model.js`, `toggles/toggles-view.js`
- Create: `extension/ubikit@furkan.github.io/icons/ubikit-toggles-symbolic.svg`
- Modify: `extension/ubikit@furkan.github.io/panel/indicator.js` (Kontroller sekmesinde `quick_toggles` satırı), `panel/tool-cards.js` (`registerToolCard('toggles', …)`; `TOOL_CARDS`'ta yok, yalnızca barındırma için), `stylesheet.css` (`.ubikit-toggle-*`)
- Create: `tests/extension/toggles-model.test.js`

**Interfaces:**
- Consumes: `quick_toggles` durumu/eylemleri (Görev 10); `panel/tool-cards.js` (Görev 8).
- Produces (`toggles/toggles-model.js`, saf):
  ```js
  export const FAIL_SHOW_MS = 2400;
  export const ROW_IDS = ['trash', 'eject', 'hidden'];
  export function initialUi()                       // {confirm: null, pending: {}, seen: {}}
  export function rowModels(state, ui, nowMs)       // → [{id, icon, title, subtitle, sensitive, confirming}] yalnızca görünür satırlar, ROW_IDS sırasıyla
  export function allHidden(state)                  // üç show_* de false
  export function onClick(ui, id, state)            // → {ui, call: null | {action, args}}
  export function onConfirm(ui)                     // → {ui, call: {action: 'empty_trash', args: {confirmed: true}}}
  export function onCancel(ui)                      // → ui
  export function noteResults(ui, state, nowMs)     // `trash.last`/`eject.last` başarısızlığını `at` değerine göre ilk görüldüğü an kaydeder
  ```
  `title`: `'empty-trash' | 'eject-all' | 'show-hidden' | 'hide-hidden'`; `icon`: `user-trash-symbolic`, `media-eject-symbolic`, `view-reveal-symbolic` (gizliyken) / `view-conceal-symbolic` (gösterilirken); `subtitle`: `{kind: 'items', count} | {kind: 'trash-empty'} | {kind: 'trash-unavailable'} | {kind: 'disks', count} | {kind: 'no-disks'} | {kind: 'working'} | {kind: 'failed', detail} | {kind: 'none'}` (öncelik: working → failed (≤ 2400 ms) → kullanılamıyor → sayı); duyarlılık §8.4 tablosu (+ `pending`/`busy` iken duyarsız).
- Produces (`toggles/toggles-view.js`): `export class TogglesView { constructor({client, extensionPath, getStates, closeMenu}); actor; update(); onMenuOpen(); onMenuClose(); destroy() }` — `onMenuOpen` bir kez `client.invoke('quick_toggles', 'refresh')`; satırlar `St.Button`, satır içi onay (başlık "Empty the Trash?", gövde "All items in the Trash will be removed. This can't be undone.", "Cancel" / yıkıcı "Empty the Trash"; Esc iptal), hepsi gizliyse "All actions are hidden. You can show them again in Settings." + "Settings" → `client.openSettings('quick_toggles')` + `closeMenu()`; başarısızlık görünürken 2400 ms sonra yeniden çizen tek zamanlayıcı (`destroy`'da kaldırılır); bildirim yok (§14.4). Metinler §8.4/§17 (`ngettext('%d item', '%d items', n)`, `ngettext('%d disk', '%d disks', n)`).
- Kontroller sekmesi: `model.rows`'ta `quick_toggles` geldiğinde bölüm başlığı "Quick toggles" + `TogglesView.actor`; görünüm sekme gösterilirken yaşar, menü açılınca ve sekme Kontroller ise `onMenuOpen`.

- [ ] **Step 1: Model testleri** (`tests/extension/toggles-model.test.js`)

```js
const base = {status: 'running', show_empty_trash: true, show_eject_disks: true, show_hidden_files: true,
    hidden_files: false, trash: {available: true, count: 8, busy: false, last: null},
    eject: {candidates: 1, names: ['USB STICK'], busy: false, last: null}};
test('rows, titles and subtitles follow the state', () => {
    const rows = rowModels(base, initialUi(), 0);
    eq(rows.map(r => r.id), ['trash', 'eject', 'hidden']);
    eq(rows[0].subtitle, {kind: 'items', count: 8}); ok(rows[0].sensitive);
    eq(rows[1].subtitle, {kind: 'disks', count: 1});
    eq([rows[2].title, rows[2].icon], ['show-hidden', 'view-reveal-symbolic']);
    const shown = rowModels({...base, hidden_files: true}, initialUi(), 0)[2];
    eq([shown.title, shown.icon], ['hide-hidden', 'view-conceal-symbolic']);
});
test('empty, unavailable and busy rows are insensitive', () => {
    const t = s => rowModels({...base, trash: {...base.trash, ...s}}, initialUi(), 0)[0];
    eq([t({count: 0}).subtitle.kind, t({count: 0}).sensitive], ['trash-empty', false]);
    eq([t({available: false}).subtitle.kind, t({available: false}).sensitive], ['trash-unavailable', false]);
    eq([t({busy: true}).subtitle.kind, t({busy: true}).sensitive], ['working', false]);
    const e = rowModels({...base, eject: {...base.eject, candidates: 0}}, initialUi(), 0)[1];
    eq([e.subtitle.kind, e.sensitive], ['no-disks', false]);
});
test('visibility follows show_* and all hidden is detected', () => {
    eq(rowModels({...base, show_eject_disks: false}, initialUi(), 0).map(r => r.id), ['trash', 'hidden']);
    ok(allHidden({...base, show_empty_trash: false, show_eject_disks: false, show_hidden_files: false}));
});
test('the Trash asks first; cancel does nothing; running ignores clicks', () => {
    let {ui, call} = onClick(initialUi(), 'trash', base);
    eq(call, null); ok(rowModels(base, ui, 0)[0].confirming);
    eq(onConfirm(ui).call, {action: 'empty_trash', args: {confirmed: true}});
    eq(onCancel(ui).confirm, null);
    eq(onClick(initialUi(), 'trash', {...base, trash: {...base.trash, busy: true}}).call, null);
    eq(onClick(initialUi(), 'eject', base).call, {action: 'eject_all', args: {}});
    eq(onClick(initialUi(), 'hidden', base).call, {action: 'set_hidden_files', args: {value: true}});
});
test('a failure shows for 2.4 s from when it is first seen, once', () => {
    const failed = {...base, trash: {...base.trash, last: {outcome: 'failed', message: '1 item in the Trash could not be removed.', at: 100}}};
    const ui = noteResults(initialUi(), failed, 1000);
    eq(rowModels(failed, ui, 3399)[0].subtitle, {kind: 'failed', detail: '1 item in the Trash could not be removed.'});
    eq(rowModels(failed, ui, 3400)[0].subtitle.kind, 'items');
    eq(rowModels(failed, noteResults(ui, failed, 9000), 9001)[0].subtitle.kind, 'items');
});
```

- [ ] **Step 2: Başarısız olduğunu gör, uygula, geçir**

Run: `GIO_USE_VFS=local gjs -m tests/extension/toggles-model.test.js` → FAIL (modül yok); modeli, görünümü, kaydı ve Kontroller sekmesi satırını uygula; tekrar → PASS.

- [ ] **Step 3: Doğrula ve commit**

Run: `make test-extension && npx --no-install eslint extension tests/extension`
Expected: PASS, temiz. "Manual checks remaining": §23/6–8 (kabul).

```bash
git add extension/ubikit@furkan.github.io/toggles extension/ubikit@furkan.github.io/icons/ubikit-toggles-symbolic.svg \
  extension/ubikit@furkan.github.io/panel/{indicator,tool-cards}.js extension/ubikit@furkan.github.io/stylesheet.css \
  tests/extension/toggles-model.test.js
git commit -m "feat(extension): show the quick toggles in the Controls tab

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 12: Ayarlar — "Hızlı Eylemler" sayfası ve ortak "Hariç Tutulan Sürücüler" satırı

§15.3, §15.6, §19.5; D7, D41 ("Sürücü Ekle…" adları `quick_toggles` durumundan).

**Files:**
- Create: `crates/ubikit-settings/src/quick_toggles.rs`
- Modify: `crates/ubikit-settings/src/monitor/features.rs` (`excluded_drives` → `pub fn excluded_drives_group`; çağıran tarafta `set_widget_name("monitor-eject-excluded")`)
- Modify: `crates/ubikit-settings/src/client.rs`, `main.rs`, `window.rs`, `search.rs`

**Interfaces:**
- Consumes: `settings::{QT_*, DISK_EJECT_EXCLUDED}`, `quick_toggles` durumu (`eject.names`) ve `refresh` (Görev 10), `monitor::features::{ejectable_names, follow}`.
- Produces (`monitor/features.rs`): `pub fn excluded_drives_group(settings: &gio::Settings, title: &str, subtitle: &str, candidates: Rc<dyn Fn() -> Vec<String>>) -> adw::ExpanderRow` (widget adı vermez; çağıran `set_widget_name` ile verir; başlık/alt yazı her sayfada kendi `gettext("Excluded Drives")` / `gettext("Drives on this list are never ejected by Eject All.")` literaliyle geçer — arama testi msgid'i sayfa kaynağında arar); `pub fn excluded_drives_schema() -> String` (= `schema_id("monitor_disk")`).
- Produces (`quick_toggles.rs`): `pub fn build(proxy) -> gtk::Widget`; `pub fn addable_names(names: &[String], excluded: &[String]) -> Vec<String>` (boş olmayan, büyük-küçük harf duyarsız tekil, dışlanmamış; sıra korunur). Sayfa açılınca bir kez `live::send(…, "refresh", json!({}))`. Satırlar §15.3 (beş kimlik; grup "Shown actions" + açıklaması); arama anahtar sözcükleri "trash, eject, disk, USB, hidden files, dotfiles".

- [ ] **Step 1: Testleri yaz**

```rust
    #[test]
    fn addable_names_skip_excluded_and_repeats() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(addable_names(&s(&["USB STICK", "Backup", "usb stick", " "]), &s(&["backup"])), s(&["USB STICK"]));
    }

    #[test]
    fn both_pages_use_the_one_exclusion_list() {
        assert_eq!(crate::monitor::features::excluded_drives_schema(), ubikit_core::catalog::schema_id("monitor_disk"));
        for source in [include_str!("quick_toggles.rs"), include_str!("monitor/mod.rs"), include_str!("monitor/features.rs")] {
            if source.contains("excluded_drives_group(&") {
                assert!(source.contains("excluded_drives_schema()"));
            }
        }
        assert!(include_str!("quick_toggles.rs").contains("excluded_drives_group(&"));
    }
```
`search.rs`: `page_source` kolu `"quick_toggles" => include_str!("quick_toggles.rs")`; beş giriş (`quick-toggles-eject-excluded` başlığı "Excluded Drives").

- [ ] **Step 2: Başarısız olduğunu gör, uygula, geçir**

Run: `cargo test -p ubikit-settings` → FAIL; uygula (Aşama 2 izleme sayfası davranışı değişmez: `monitor_disk` durumundan `ejectable_names`); tekrar → PASS.

- [ ] **Step 3: Doğrula ve commit**

Run: `cargo test -p ubikit-settings && cargo clippy -p ubikit-settings --all-targets -- -D warnings && cargo fmt --all --check`
Expected: PASS.

```bash
git add crates/ubikit-settings/src/{quick_toggles,client,main,window,search}.rs crates/ubikit-settings/src/monitor/features.rs
git commit -m "feat(settings): add the Quick Toggles page with the shared excluded drives list

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 13: B1 derleme kontrolü ve `ubikit-scratchpad` iskeleti

§4.3, D15. Karalama bölümünün ilk görevi; tek başına koşar. Ön koşul **kullanıcı adımıdır**:
`sudo apt install libgtksourceview-5-dev`.

**Files:**
- Modify: `Cargo.toml` (`members` += `"crates/ubikit-scratchpad"`; `[workspace.dependencies]` += `sourceview5 = { version = "0.11.2", features = ["v5_12", "gtk_v4_14"] }`), `Cargo.lock`
- Create: `crates/ubikit-scratchpad/Cargo.toml`, `crates/ubikit-scratchpad/src/main.rs` (B1 örneği; Görev 17 yerine gerçek uygulamayı koyar)
- Modify: spec §4.3 sonu ve §25 B1 maddesi

**Interfaces:**
- Produces (`crates/ubikit-scratchpad/Cargo.toml`): `[package] name = "ubikit-scratchpad"` (workspace sürüm/edisyon/lisans); bağımlılıklar `adw`, `gtk`, `gio`, `glib`, `glib-unix`, `gettext-rs`, `serde_json`, `zbus`, `futures-util`, `ubikit-core` (hepsi `.workspace = true`) ve `sourceview5 = { workspace = true, optional = true }`; `[features] sourceview = ["dep:sourceview5"]`, `default = ["sourceview"]` (B1 geçti) **ya da** `default = []` (yedek). Görev 17 kodu iki yolu `#[cfg(feature = "sourceview")]` ile derler; `--no-default-features` yedek yoldur.

- [ ] **Step 1: Ön koşulu denetle**

Run: `pkg-config --modversion gtksourceview-5`
Expected: `5.12.0` (ya da 5.12.x). **Başarısızsa dur:** hiçbir dosyayı değiştirme; BLOCKED raporla: "libgtksourceview-5-dev kurulu değil; kullanıcı `sudo apt install libgtksourceview-5-dev` çalıştırmalı ya da GtkTextView yedeğini seçmeli (§4.3)". Koordinatör kullanıcıya sorar; kurulursa görev baştan, yedek seçilirse Step 4'e `default = []` ile geçilir ve Step 3 atlanır.

- [ ] **Step 2: İskeleti yaz**

`main.rs` (~20 satır, SPDX + modül belgesi "B1 build check; replaced by the scratchpad app in Task 17"): `adw::Application` (`io.github.furkan.Ubikit.Scratchpad`), `activate`'te 380×300 pencere; `#[cfg(feature = "sourceview")]` `sourceview5::Buffer` + `sourceview5::View` + `sourceview5::SearchContext::new(&buffer, Some(&settings))` (`settings.set_search_text(Some("a"))`, `case_sensitive(false)`); aksi `gtk::TextView`.

- [ ] **Step 3: Derle (iki yol)**

Run: `cargo build -p ubikit-scratchpad && cargo build -p ubikit-scratchpad --no-default-features && cargo clippy -p ubikit-scratchpad --all-targets -- -D warnings`
Expected: ikisi de derlenir, uyarı yok. `sourceview5` sürüm çakışması (gtk4/glib) çıkarsa → yedek (`default = []`) ve kanıta hata satırı.

- [ ] **Step 4: Örneği yalıtılmış kabukta aç**

`tools/proto/g6-headless.sh /tmp/ubk-b1.XXXXXX tools/proto/cleaning-grab@ubikit` → `. WORK/env.sh` → `GSETTINGS_BACKEND=memory target/debug/ubikit-scratchpad &` → 3 s sonra süreç ayakta, stderr'de `Gtk-CRITICAL`/`panicked` yok, prob `Screenshot` görüntüsünde pencere var; kabuk kapatılır; Görev 1 Step 3'teki dört dizinin dökümü öncesiyle özdeş.

- [ ] **Step 5: Sonucu kaydet ve commit**

Spec §4.3 sonuna ve §25 B1 maddesine: `B1 sonucu: başarılı — kanıt: libgtksourceview-5-dev <sürüm>, sourceview5 0.11.2 (v5_12, gtk_v4_14) iki yolla derlendi; örnek yalıtılmış kabukta açıldı` ya da `B1 sonucu: başarısız (yedek: GtkTextView) — kanıt: …`.

Run: `cargo fmt --all --check && cargo build --workspace`
Expected: temiz.

```bash
git add Cargo.toml Cargo.lock crates/ubikit-scratchpad/Cargo.toml crates/ubikit-scratchpad/src/main.rs \
  docs/superpowers/specs/2026-10-28-ubikit-asama6-gunluk-araclar-design.md
git commit -m "build: add the ubikit-scratchpad crate and record the GtkSourceView check

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 14: Karalama çekirdeği — belge kuralları, kendiliğinden temizleme, kalıcılık

§10.5, §10.6 (dosya kuralları), §12.1, §19.1 `scratchpad` (`mod`, `retention`, `persist`); D17, D24, D25.

**Files:**
- Create: `crates/ubikit-core/src/scratchpad/mod.rs`, `scratchpad/retention.rs`, `scratchpad/persist.rs`
- Modify: `crates/ubikit-core/src/lib.rs` (`pub mod scratchpad;`)

**Interfaces:**
- Consumes: `clipboard::persist::{read_private, PrivateRead, write_private_atomic, ensure_private_dir}` (taşınmaz, içe aktarılır), `settings::{SP_*}` (Görev 4).
- Produces (`ubikit_core::scratchpad`):
  ```rust
  pub const MAX_PADS: usize = 12;
  pub const MAX_NAME_CHARS: usize = 40;
  pub const MAX_DOC_BYTES: usize = 16 * 1024 * 1024;
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct Pad { pub id: String, pub name: String, pub text: String, pub modified_at: Option<f64> }
  #[derive(Clone, Debug, PartialEq)]
  pub struct Document { pub pads: Vec<Pad>, pub selected_id: String }
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum PadError { Full, LastPad, UnknownId, EmptyName, TooLarge, NotPermutation }
  pub fn clean_name(raw: &str) -> String;
  pub fn default_name(template: &str, n: u32) -> String;          // template has one "%d"
  pub fn next_default_number(pads: &[Pad], template: &str) -> u32; // smallest unused n ≥ 1
  impl Document {
      pub fn fresh(id: String, template: &str) -> Document;         // one pad, default_name(1), selected
      pub fn create(&mut self, id: String, template: &str) -> Result<(), PadError>;   // appended, selected
      pub fn rename(&mut self, id: &str, raw: &str) -> Result<bool, PadError>;
      pub fn close(&mut self, id: &str) -> Result<(), PadError>;
      pub fn select(&mut self, id: &str) -> Result<bool, PadError>;
      pub fn save(&mut self, id: &str, text: &str, now: f64) -> Result<bool, PadError>;
      pub fn reorder(&mut self, ids: &[String]) -> Result<bool, PadError>;
      pub fn requires_close_confirmation(&self, id: &str) -> bool;  // text not empty
  }
  #[derive(Clone, Debug, PartialEq)]
  pub struct ScratchpadPrefs { pub shortcut_enabled: bool, pub shortcut: Vec<String>, pub retention: retention::Retention,
      pub close_on_click_outside: bool, pub background_opacity: u32, pub text_size: u32, pub show_in_panel: bool }
  impl ScratchpadPrefs { pub fn read(b: &dyn SettingsBackend) -> ScratchpadPrefs }
  ```
  `ScratchpadPrefs::read`: `retention` bilinmeyen → `Never`; `background_opacity` 0–100'e kırpılıp en yakın 5'in katına; `text_size` 10–22'ye kırpılır (§11.4, §11.5).
- `clean_name` kuralı (plan kararı, §19.1'in "birleşik işaret" maddesinin kodlanışı): Cc kontrol karakterleri ve yön denetimleri (U+202A–U+202E, U+2066–U+2069) atılır; boşluk dizileri tek boşluğa, baş/son kırpılır; 40 skalerden uzunsa ilk 40 alınır ve kesim bir birleşik işaret dizisini bölüyorsa (41. skaler U+0300–036F, U+1AB0–1AFF, U+1DC0–1DFF, U+20D0–20FF, U+FE00–FE0F, U+FE20–FE2F ya da U+200D ise) bölünen taban karakter işaretleriyle birlikte atılır.
- `save`: metin aynıysa `Ok(false)`, `modified_at` değişmez; farklıysa `persist::to_bytes` ile değişmiş belgenin boyu `MAX_DOC_BYTES`'ı aşarsa `Err(TooLarge)` ve belge değişmez; aksi `modified_at = Some(now)`, `Ok(true)`. `close`: seçili kapatılırsa sağdaki, yoksa soldaki seçilir.
- Produces (`scratchpad::retention`): `pub enum Retention { Never, Day, Week, Month }` + `parse(&str) -> Option<Retention>`, `as_str()`, `seconds() -> Option<u64>` (86 400 / 604 800 / 2 592 000); `pub fn apply(doc: &mut Document, retention: Retention, now: f64) -> usize` (boşaltılan sekme sayısı; `now − modified_at > seconds` olan sekmenin yalnızca metni boşalır; `modified_at` `None` ya da `> now` ise dokunulmaz).
- Produces (`scratchpad::persist`): `pub const FILE: &str = "pads.json";` `pub const FORMAT: &str = "ubikit-scratchpad";` `pub const VERSION: u64 = 1;` `pub enum Unreadable { Link, NotRegular, TooLarge, Io(std::io::ErrorKind), Utf8, Json, Format, Version, Shape }` `pub enum Loaded { Empty, Doc(Document), Unreadable(Unreadable) }` `pub fn load(dir: &Path) -> Loaded` `pub fn to_bytes(doc: &Document) -> Vec<u8>` (§12.1 biçimi) `pub fn write(dir: &Path, bytes: &[u8]) -> io::Result<()>` (`write_private_atomic` + `read_private` ile geri okuma; baytlar farklıysa `ErrorKind::InvalidData`) `pub fn set_aside(dir: &Path, now_unix: u64) -> io::Result<PathBuf>` (`pads.json` → `pads.json.bad-<unix>`, doluysa `…-1`, `…-2`; asla silmez ve budamaz).
- `load` kuralları: önce `fs::symlink_metadata`; yok → `Empty`; bağ → `Link`; normal dosya değil → `NotRegular`; sonra `read_private(path, MAX_DOC_BYTES as u64)` (`PrivateRead::TooLarge` → `TooLarge`, `Failed(e)` → `Io(e.kind())`, `NotRegular` → `NotRegular`, `Missing` (yarışta bağa dönmüş) → `Link`); UTF-8, JSON, `format == FORMAT`, `version == 1` (büyükse `Version`), `pads` dizisi ve her sekmede `id` (boş olmayan dizgi, tekil), `name`, `text` (dizgi), `modified_at` (sayı ya da `null`, alan bulunmalı) — herhangi biri bozuksa `Shape`; bilinmeyen alanlar yok sayılır; `pads: []` → `Empty` (kaybolacak not yok; plan kararı); geçersiz `selected_id` → ilk sekme; adlar bellekte `clean_name`'den geçer (dosya yeniden yazılmaz).

- [ ] **Step 1: Belge testleri** (`mod.rs`)

```rust
    const T: &str = "Scratchpad %d";

    #[test]
    fn names_are_cleaned_and_cut_without_half_characters() {
        assert_eq!(clean_name("  Alışveriş \t listesi\n "), "Alışveriş listesi");
        assert_eq!(clean_name(&"ğ".repeat(45)).chars().count(), 40);
        assert_eq!(clean_name(&format!("{}e\u{301}", "a".repeat(39))), "a".repeat(39));
        assert_eq!(clean_name(&format!("{}e\u{301}b", "a".repeat(38))), format!("{}e\u{301}", "a".repeat(38)));
        assert_eq!(clean_name("a\u{0}b\u{202e}c"), "abc");
        assert_eq!(clean_name(" \n "), "");
    }

    #[test]
    fn default_names_take_the_smallest_free_number() {
        let pads = [pad("a", "Scratchpad 1", ""), pad("b", "Scratchpad 3", ""), pad("c", "Shopping", "")];
        assert_eq!(next_default_number(&pads, T), 2);
        assert_eq!(default_name(T, 2), "Scratchpad 2");
    }

    #[test]
    fn twelve_pads_at_most_and_new_ones_are_selected() {
        let mut d = Document::fresh("p0".into(), T);
        for i in 1..12 { d.create(format!("p{i}"), T).unwrap(); }
        assert_eq!((d.pads.len(), d.selected_id.as_str(), d.pads[11].name.as_str()), (12, "p11", "Scratchpad 12"));
        assert_eq!(d.create("p12".into(), T), Err(PadError::Full));
    }

    #[test]
    fn rename_rejects_empty_names() {
        let mut d = Document::fresh("a".into(), T);
        assert_eq!(d.rename("a", "  "), Err(PadError::EmptyName));
        assert_eq!(d.pads[0].name, "Scratchpad 1");
        assert_eq!(d.rename("a", "Scratchpad 1"), Ok(false));
        assert_eq!(d.rename("nope", "x"), Err(PadError::UnknownId));
    }

    #[test]
    fn closing_selects_a_neighbor_and_keeps_the_last_pad() {
        let mut d = doc(&["a", "b", "c"], "b");
        d.close("b").unwrap();
        assert_eq!(d.selected_id, "c");
        d.close("c").unwrap();
        assert_eq!(d.selected_id, "a");
        assert_eq!(d.close("a"), Err(PadError::LastPad));
    }

    #[test]
    fn saving_the_same_text_changes_nothing() {
        let mut d = Document::fresh("a".into(), T);
        assert_eq!(d.save("a", "", 10.0), Ok(false));
        assert_eq!(d.pads[0].modified_at, None);
        assert_eq!(d.save("a", "x", 10.5), Ok(true));
        assert_eq!(d.pads[0].modified_at, Some(10.5));
    }

    #[test]
    fn a_document_over_16_mib_is_refused_and_left_as_is() {
        let mut d = Document::fresh("a".into(), T);
        d.save("a", "x", 1.5).unwrap();
        let overhead = persist::to_bytes(&d).len() - 1;
        assert_eq!(d.save("a", &"y".repeat(MAX_DOC_BYTES - overhead), 1.5), Ok(true));
        let before = d.clone();
        assert_eq!(d.save("a", &"z".repeat(MAX_DOC_BYTES - overhead + 1), 1.5), Err(PadError::TooLarge));
        assert_eq!(d, before);
    }

    #[test]
    fn reorder_needs_every_id_once() {
        let mut d = doc(&["a", "b", "c"], "a");
        assert_eq!(d.reorder(&ids(&["c", "a", "b"])), Ok(true));
        assert_eq!(d.reorder(&ids(&["a", "b"])), Err(PadError::NotPermutation));
        assert_eq!(d.reorder(&ids(&["a", "a", "b"])), Err(PadError::NotPermutation));
        assert!(!d.requires_close_confirmation("a"));
    }

    #[test]
    fn prefs_clamp_and_snap() {
        let mut b = MemoryBackend::with_defaults();
        let id = crate::catalog::schema_id("scratchpad");
        b.set(&id, SP_RETENTION, SettingValue::Str("yearly".into())).unwrap();
        b.set(&id, SP_TEXT_SIZE, SettingValue::U32(30)).unwrap();
        let read = |b: &MemoryBackend, v: u32| {
            let mut b = b.clone();
            b.set(&id, SP_BACKGROUND_OPACITY, SettingValue::U32(v)).unwrap();
            ScratchpadPrefs::read(&b).background_opacity
        };
        assert_eq!((read(&b, 103), read(&b, 42), read(&b, 43)), (100, 40, 45));
        let p = ScratchpadPrefs::read(&b);
        assert_eq!((p.retention, p.text_size), (retention::Retention::Never, 22));
        b.set(&id, SP_TEXT_SIZE, SettingValue::U32(5)).unwrap();
        assert_eq!(ScratchpadPrefs::read(&b).text_size, 10);
    }
```
(Yardımcılar `pad`, `doc`, `ids` test modülünde.)

- [ ] **Step 2: Temizleme testleri** (`retention.rs`)

`seconds_match_vorssaint` (`Day` 86 400, `Week` 604 800, `Month` 2 592 000, `Never` `None`; `parse`/`as_str` gidiş-dönüş, `parse("year") == None`); `old_pads_are_emptied_and_keep_their_names` (`now = 1_000_000.0`; `a` `now − 86 401` "x" → boşalır, adı ve `modified_at` aynı; `b` `now − 86 399` kalır; `c` `None` kalır; `d` `now + 10` kalır; `apply(Day) == 1`; `apply(Never) == 0`).

- [ ] **Step 3: Kalıcılık testleri** (`persist.rs`, geçici dizinler `std::env::temp_dir()/ubikit-scratchpad-<pid>-<ad>`)

- `round_trip_with_private_modes` → `write(dir, &to_bytes(&d))` → `load` `Doc(d)`; dosya modu `0o600`, dizin `0o700`.
- `unknown_fields_are_ignored_and_a_bad_selection_picks_the_first` → ek alanlı ve `selected_id: "zz"` dosya → `Doc`, `selected_id` ilk sekme.
- `unreadable_files_are_never_changed` → her biri için dosyayı yaz, `load` → beklenen `Unreadable`, ardından `fs::read` aynı baytlar: `version: 2` → `Version`; `format: "other"` → `Format`; `{` → `Json`; `[0xff, 0xfe]` → `Utf8`; sekmede `text` yok → `Shape`; `name: 5` → `Shape`; yinelenen `id` → `Shape`; `set_len(MAX_DOC_BYTES + 1)` → `TooLarge`.
- `links_and_fifos_are_unreadable_without_blocking` → `pads.json` başka dosyaya sembolik bağ → `Link`; `libc::mkfifo` ile FIFO → `NotRegular` (test 1 s içinde biter); dizin → `NotRegular`.
- `missing_or_empty_list_reads_as_empty` → dosya yok → `Empty`; `pads: []` → `Empty`.
- `set_aside_keeps_every_copy` → `set_aside(dir, 1700)` → `pads.json.bad-1700` içerik aynı, `pads.json` yok; yeniden yaz + aynı saniye → `pads.json.bad-1700-1`.
- `write_fails_in_a_read_only_folder` → dizin `0o500` → `write` `Err`; sonra `0o700` → `Ok`.

- [ ] **Step 4: Başarısız olduğunu gör, uygula, geçir**

Run: `cargo test -p ubikit-core scratchpad::` → FAIL (modül yok); uygula; tekrar → PASS.

- [ ] **Step 5: Doğrula ve commit**

Run: `cargo test -p ubikit-core && cargo clippy -p ubikit-core --all-targets -- -D warnings && cargo fmt --all --check`
Expected: PASS.

```bash
git add crates/ubikit-core/src/lib.rs crates/ubikit-core/src/scratchpad/{mod,retention,persist}.rs
git commit -m "feat(core): add the scratchpad document rules, retention and storage

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 15: Karalama çekirdeği — biçim işaretleri ve Markdown önizleme

§10.3 (biçim çubuğu, önizleme), §19.1 `marks`/`markdown`, §19.6; D19 (harici crate yok). Konumlar karakter (Unicode
skaler) sayısıdır, bayt değil.

**Files:**
- Create: `crates/ubikit-core/src/scratchpad/marks.rs`, `scratchpad/markdown.rs`
- Modify: `crates/ubikit-core/src/scratchpad/mod.rs` (yalnızca `pub mod marks; pub mod markdown;`)
- Create: `tests/vectors/scratchpad-marks.json`

**Interfaces:**
- Produces (`scratchpad::marks`):
  ```rust
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum Mark { Bold, Italic, Strike, Code, Heading, Bullet, Numbered, Quote, Link }
  impl Mark { pub fn parse(name: &str) -> Option<Mark> }   // "bold", "italic", "strike", "code", "heading", "bullet", "numbered", "quote", "link"
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub struct Edit { pub text: String, pub selection: (usize, usize) }
  pub fn apply(mark: Mark, text: &str, selection: (usize, usize)) -> Edit;
  ```
  Kurallar: **sarma** (`**`, `*`, `~~`, `` ` ``) — seçimin hemen dışı işaretle çevriliyse çözer (seçim iç metin kalır); seçimin kendisi işaretle başlayıp bitiyorsa (uzunluk ≥ 2 × işaret) içten çözer; aksi sarar (seçim iç metni izler); boş seçimde işaret çifti eklenir, imleç ortada. İtalik, dışı tam `**` olan (üçüncü `*` yok) seçimi kalın sayar ve sarar (`**x**` → `***x***`), `***x***` içindeki `x`'te çözer. **Satır önekleri** seçimin dokunduğu her satıra: `Bullet` `"- "`, `Numbered` `"1. "` (her satıra aynı önek; plan kararı), `Quote` `"> "` — hepsinde varsa kaldırır, aksi eksik olanlara ekler; `Heading` ilk satırın durumuna göre döngü `""` → `"# "` → `"## "` → `"### "` → `""` ve tüm satırlara aynı düzey; sonuç seçimi ilk satırın başından son satırın sonuna. **Bağlantı** `[seçim](url)`, sonuç seçimi `url` (boş seçimde `[](url)`; plan kararı).
- Produces (`scratchpad::markdown`):
  ```rust
  #[derive(Clone, Debug, PartialEq, Eq)] pub enum Style { Bold, Italic, Strike, Code, Link(String) }
  #[derive(Clone, Debug, PartialEq, Eq)] pub struct Run { pub start: usize, pub end: usize, pub style: Style }
  #[derive(Clone, Debug, PartialEq, Eq)] pub struct Inline { pub text: String, pub runs: Vec<Run> }
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub enum Block { Heading { level: u8, inline: Inline }, Item { ordered: Option<u32>, depth: u8, inline: Inline },
                   Quote { inline: Inline }, Code { text: String }, Rule, Paragraph { inline: Inline }, Blank }
  pub fn render(text: &str) -> Vec<Block>;   // satır tabanlı (her satır bir blok; çit içi tek Code bloğu)
  pub fn inline(text: &str) -> Inline;       // işaretler çıkarılır, runs çıkarılmış metne göre karakter konumları
  ```
  Başlık yalnızca 1–3 `#` + boşluk; liste `- `, `* `, `+ `, `<n>. `; derinlik baştaki boşluk / 2 (sekme = 2), en çok 3; ayraç `---`, `***`, `___` (yalnız, ≥ 3); kod çiti ```` ``` ```` (kapanmazsa sona kadar); `\` sonraki işaret karakterini düz yapar.
- Produces (`tests/vectors/scratchpad-marks.json`): `[{"name", "mark", "text", "selection": [s, e], "text_out", "selection_out": [s, e]}]`.

- [ ] **Step 1: Vektörü yaz**

En az şu durumlar (her biri bir nesne): dört sarma işareti için sar / dıştan çöz / içten çöz / boş seçim; `italic` `**x**` içinde ve `***x***` içinde; `heading` dört adım (`a` → `# a` → `## a` → `### a` → `a`); iki satıra `bullet` ekle ve kaldır; karışık (bir satırda var, birinde yok) `quote` → ikisine de eklenir; `numbered` üç satır; `link` seçimli (`see docs` seçimi `docs` → `see [docs](url)`, seçim `url`) ve boş seçimli; Türkçe çok baytlı metin: `"İğdır ğüşıöç"` içinde `ğüşıöç` (7..13) `bold` → `"İğdır **ğüşıöç**"`, seçim (9, 15).

- [ ] **Step 2: Testleri yaz**

`marks.rs`: `every_vector_case_matches` (vektörün her durumu için `apply(Mark::parse(mark).unwrap(), text, selection) == Edit {text_out, selection_out}`, hata iletisinde `name`).
`markdown.rs`:
```rust
    #[test]
    fn headings_stop_at_three() {
        assert!(matches!(&render("### c")[0], Block::Heading { level: 3, .. }));
        assert!(matches!(&render("#### d")[0], Block::Paragraph { inline } if inline.text == "#### d"));
        assert!(matches!(&render("#a")[0], Block::Paragraph { .. }));
    }
    #[test]
    fn lists_keep_depth_and_numbers() {
        let b = render("- a\n  - b\n    - c\n1. x\n7. z\n* s\n+ t");
        let items: Vec<(Option<u32>, u8)> = b.iter().filter_map(|x| match x {
            Block::Item { ordered, depth, .. } => Some((*ordered, *depth)), _ => None }).collect();
        assert_eq!(items, [(None, 0), (None, 1), (None, 2), (Some(1), 0), (Some(7), 0), (None, 0), (None, 0)]);
    }
    #[test]
    fn fenced_code_is_not_interpreted() {
        assert_eq!(render("```\n**not bold**\n```"), [Block::Code { text: "**not bold**".into() }]);
        assert_eq!(render("```\nopen"), [Block::Code { text: "open".into() }]);
    }
    #[test]
    fn rules_quotes_and_blanks() {
        assert_eq!(render("---\n***\n___\n--\n> q\n"), [Block::Rule, Block::Rule, Block::Rule,
            Block::Paragraph { inline: inline("--") }, Block::Quote { inline: inline("q") }, Block::Blank]);
    }
    #[test]
    fn inline_runs_use_character_positions() {
        let i = inline("a **b** *c* ~~d~~ `e` [f](http://x)");
        assert_eq!(i.text, "a b c d e f");
        assert_eq!(i.runs, [Run { start: 2, end: 3, style: Style::Bold }, Run { start: 4, end: 5, style: Style::Italic },
            Run { start: 6, end: 7, style: Style::Strike }, Run { start: 8, end: 9, style: Style::Code },
            Run { start: 10, end: 11, style: Style::Link("http://x".into()) }]);
        assert_eq!(inline("**İğdır**").runs, [Run { start: 0, end: 5, style: Style::Bold }]);
        assert_eq!(inline(r"\*x\*"), Inline { text: "*x*".into(), runs: vec![] });
        assert_eq!(inline("`**`").runs, [Run { start: 0, end: 2, style: Style::Code }]);
    }
```

- [ ] **Step 3: Başarısız olduğunu gör, uygula, geçir**

Run: `cargo test -p ubikit-core scratchpad::marks scratchpad::markdown` → FAIL; uygula; tekrar → PASS.

- [ ] **Step 4: Doğrula ve commit**

Run: `cargo test -p ubikit-core && cargo clippy -p ubikit-core --all-targets -- -D warnings && cargo fmt --all --check`
Expected: PASS.

```bash
git add crates/ubikit-core/src/scratchpad/{mod,marks,markdown}.rs tests/vectors/scratchpad-marks.json
git commit -m "feat(core): add scratchpad formatting marks and the Markdown preview parser

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 16: Karalama defteri daemon deposu ve D-Bus etkinleştirme dosyası

§10.2 (etkinleştirme, son çerçeve), §10.5–10.6, §12.2, §13.4, §16 "Karalama defteri", §19.2, §19.3/2, 4, 5, 6, 7; D16, D17, D36, D38.

**Files:**
- Create: `crates/ubikitd/src/features/scratchpad.rs`; Modify: `crates/ubikitd/src/features/mod.rs`
- Create: `data/io.github.furkan.Ubikit.Scratchpad.service.in` (`[D-BUS Service]`, `Name=io.github.furkan.Ubikit.Scratchpad`, `Exec=@BINDIR@/ubikit-scratchpad --gapplication-service`)
- Modify: `crates/ubikitd/tests/dbus_tools.rs`

**Interfaces:**
- Consumes: `ubikit_core::scratchpad::{*, retention, persist}` (Görev 14), `desktop::{AppActivator, SCRATCHPAD_APP_ID, WallClock}` (Görev 5), `clipboard::persist::{read_private, write_private_atomic}`, `paths::state_dir`.
- Produces: `pub const ID: &str = "scratchpad";` `pub struct Scratchpad` `impl Scratchpad { pub fn new(desktop: Rc<Desktop>, post: Rc<dyn Post>, data_dir: PathBuf, state_dir: Option<PathBuf>) -> Self; pub fn with_spawner(self, spawner: Rc<dyn Spawner>) -> Self }`; `all()`'da `data.join("scratchpad")` ve `state_dir(std::env::var_os("XDG_STATE_HOME"), Some(&glib::home_dir()))`.
- Produces (durum, §13.4 birebir; **metin ve sekme adı yok**): `rev`, `pad_count`, `writable`, `save_error`, `message`, `visible`, `shortcut_enabled`, `shortcut`, `shortcut_ready` (hep `true`), `shortcut_error`, `retention`, `close_on_click_outside`, `background_opacity`, `text_size`, `show_in_panel`, `geometry` (`{x, y, width, height, monitor}` | `null`).
- Produces (eylemler §13.4): `load` → durum + `"document": {"pads": [...], "selected_id"}` | `null` (önce `retention::apply`, boşaltma olduysa yazım); `save {id, text}`; `create` → + `"id"`; `rename {id, name}`; `close {id}`; `select {id}`; `reorder {ids}`; `reload`; `set_aside`; `open`/`toggle`/`hide`; `report_visible {visible}`; `set_geometry {x, y, width, height, monitor}`; `shortcut_status {ok}`. Hata eşlemesi: `writable == false` iken her değiştirici (`save`, `create`, `rename`, `close`, `select`, `reorder`) → `Failed(gettext("Your notes could not be opened. They were left unchanged."))`; `PadError::Full` → `Failed(ngettext("You can keep up to %d scratchpad.", "You can keep up to %d scratchpads.", 12))`; `LastPad` → `Failed(gettext("The last scratchpad can't be closed."))`; `TooLarge` → `Failed(gettext("This note is too large; the last change was not saved."))` (pencere bandı bu iletiyi gösterir; spec'teki `reason: "too_large"` iletinin kendisidir — plan kararı); `EmptyName`, `UnknownId`, `NotPermutation`, `set_aside` `writable == true` iken → `InvalidArgs`.
- İç eylemler: `_saved {gen, ok, error_kind?}` (yazım sonucu: `ok` → `save_error = false`, `message = null`; aksi `save_error = true`, `message = gettext("Your notes could not be saved. Copy them elsewhere before quitting.")`), `_activated {ok, error?}` (başarısız → `message = fill(gettext("Could not open the scratchpad: {}"), …)`, başarılı → etkinleştirme iletisi temizlenir; plan kararı: etkinleştirme zaman uyumsuz olduğundan `open` dönüşü `Failed` değil, sonuç `message`'tadır).
- **Yazım kuralı:** her belge değişiminde `rev += 1` ve `to_bytes` son yazılanla aynı değilse bekleyen yazım olarak saklanır; aynı anda tek yazım işi (`spawner`), iş başladığında bekleyen en son baytları `persist::write` ile yazar; `stop`/`shutdown` bekleyeni eşzamanlı yazar. Okunamayan durumda hiçbir yazım kuyruğa girmez (D17, D38); başarısız `reload` belleği bırakır.
- Geometri: `state_dir/scratchpad-geometry.json` (`read_private` en çok 4096 bayt; bozuk → `null`), `set_geometry` genişliği 280–8192, yüksekliği 220–8192'ye kırpar, `write_private_atomic` ile eşzamanlı yazar; `state_dir` `None` ise yalnızca bellekte tutar.
- Günlük: yalnızca eylem adı, `pad_count`, bayt boyu, hata türü (`tracing::warn!("cannot write the scratchpad: {:?}", e.kind())`).

- [ ] **Step 1: Birim testleri** (`scratchpad.rs` `mod tests`; `FakeDesktop`, `RecordingPost`, `QueueSpawner`, geçici `data_dir`/`state_dir`; `paste_plain.rs`'teki `ctx` deseni)

- `load_applies_retention` → dosyada `modified_at = wall − 2 gün` olan "x" ve yeni "y" sekmesi, `retention = day` → `load` belgesinde ilk metin `""`, ad aynı; dosya da güncellendi (spawner sonrası).
- `save_writes_and_bumps_rev_once_per_change` → `save {id, text: "a"}` → `rev` +1, spawner sonrası `pads.json` "a" içerir; aynı metinle ikinci `save` → `rev` aynı, yazım yok (dosya `mtime` değişmez).
- `an_unreadable_file_refuses_every_change_and_stays_byte_identical` → `pads.json` = `b"{garbage"`; `start`; `load` → `document: null`, `writable: false`; `save`, `create`, `rename`, `close`, `select`, `reorder` → `Failed` (ilk ileti); dosya baytları aynı.
- `set_aside_moves_the_file_and_starts_fresh` → yukarıdakinin ardından `set_aside` → `pads.json.bad-<wall>` var ve içerik aynı, `writable: true`, `pad_count: 1`; `writable: true` iken ikinci `set_aside` → `InvalidArgs`.
- `a_failed_reload_after_a_good_read_drops_the_copy` → iyi dosya + `load`; dosyayı boz; `reload` → `writable: false`, `load` `document: null`; ardından değiştiriciler `Failed`, dosya baytları bozuk hâliyle aynı.
- `write_errors_are_reported_and_recover` → `data_dir` `0o500`; `save` + spawner + `_saved` teslim → `save_error: true`; `0o700`; yeni `save` → `save_error: false`, dosya güncel.
- `create_rename_close_reorder_follow_the_rules` → 11 `create` → `pad_count == 12`, 12. `Failed`; `rename {name: " "}` → `InvalidArgs`; son sekmede `close` → `Failed`; `reorder` permütasyon değilse `InvalidArgs`.
- `too_large_is_refused` → `MAX_DOC_BYTES` aşan `save` → `Failed("This note is too large; the last change was not saved.")`, `rev` aynı.
- `open_toggle_hide_activate_the_app` → üç eylem → desktop `calls()` `app_activate` `app: "io.github.furkan.Ubikit.Scratchpad"`, `action` `show`/`toggle`/`hide`.
- `geometry_is_clamped_and_kept_in_the_state_file` → `set_geometry {x: -10, y: 5, width: 100, height: 99999, monitor: 1}` → `geometry == {x: -10, y: 5, width: 280, height: 8192, monitor: 1}`; dosya modu 0600; yeni `Scratchpad` aynı `state_dir` ile → `start` sonrası aynı `geometry`; dosya bozuksa `null`.
- `stop_flushes_the_pending_write` → `save` (spawner çalıştırılmadı) → `stop` → dosya yeni metni içerir.
- `state_carries_no_text_or_names` → "UBIKIT-SECRET-TEXT" kaydı ve "UBIKIT-SECRET-NAME" adı sonrası `serde_json::to_string(&state())` ikisini de içermez.

- [ ] **Step 2: Başarısız olduğunu gör, uygula, geçir**

Run: `cargo test -p ubikitd scratchpad` → FAIL; uygula; `all()`'a kaydet; tekrar → PASS.

- [ ] **Step 3: D-Bus testleri** (`dbus_tools.rs`)

- `scratchpad_store_over_dbus` (§19.3/4): kur; `load`; `create` × 11 → `pad_count == 12`, 13. `{ERR}.Failed`; `save`/`rename`/`reorder`/`close`; `home.path("data/ubikit/scratchpad/pads.json")` modu 0600, dizin 0700; `daemon.terminate()` + yeniden başlat (aynı `FakeHome`; şemalar `memory` olduğundan yeniden kur) → `load` aynı belge; dosyaya `b"{garbage"` yaz + yeniden başlat → `writable: false`, `sha256` aynı; `set_aside` → `pads.json.bad-*` var.
- `scratchpad_signals_carry_no_text` (§19.3/5): `FeatureStateChanged` sinyallerini toplayan bir alıcıyla `save {text: "UBIKIT-SECRET-TEXT"}` ve `rename {name: "UBIKIT-SECRET-NAME"}` → toplanan hiçbir sinyal gövdesinde iki dizge yok (en az bir `scratchpad` sinyali geldi).
- `phase_six_states_internal_actions_and_exports` (§19.3/2, 6, 7): dört özelliği kur → `quick_launcher` hariç (Görev 20 ekler) §13 alanlarının hepsi; `_saved`, `_activated`, `_count`, `_trash`, `_eject`, `_hidden` dışarıdan → `{ERR}.InvalidArgs`; `ExportSettings` çıktısında "UBIKIT-SECRET-TEXT" yok ve `io.github.furkan.Ubikit.scratchpad/retention` var; `retention = "yearly"` ve `auto-unlock-minutes = 99` içe aktarımı reddedilir (hata adı `transfer` reddiyle aynı).

- [ ] **Step 4: Doğrula ve commit**

Run: `cargo test -p ubikitd && cargo clippy -p ubikitd --all-targets -- -D warnings && cargo fmt --all --check` ve D-Bus test komutu.
Expected: PASS.

```bash
git add crates/ubikitd/src/features/{scratchpad,mod}.rs data/io.github.furkan.Ubikit.Scratchpad.service.in \
  crates/ubikitd/tests/dbus_tools.rs
git commit -m "feat(scratchpad): keep the notes in the daemon with safe reads and verified writes

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 17: `ubikit-scratchpad` GTK4 uygulaması

§10.2–10.4, §15.1 (güvenilmeyen metin), §18 karalama satırları, §19.7; D15, D16, D30. Görev 13'ün örnek `main.rs`'i
yerine gerçek uygulama gelir. Pencere kalıcı veri tutmaz; her değişiklik daemon'a gider.

**Files:**
- Modify: `crates/ubikit-scratchpad/src/main.rs`, `crates/ubikit-scratchpad/Cargo.toml` (yalnızca gerekirse bağımlılık özelliği), `Cargo.lock`
- Create: `crates/ubikit-scratchpad/src/{window,editor,format_bar,preview,export,client,i18n,logic}.rs`, `src/style.css`

**Interfaces:**
- Consumes: D-Bus sözleşmesi §13.4 (Görev 16), `ubikit_core::scratchpad::{marks, markdown, MAX_PADS, MAX_NAME_CHARS}` (Görev 14, 15); `ubikit-shelf/src/client.rs` ve `i18n.rs` deseni (zbus vekili, `on_restart`, `on_state`; `ubikit` metin alanı).
- Produces (`logic.rs`, saf, birim testli):
  ```rust
  pub const SAVE_DEBOUNCE_MS: u64 = 800;
  pub const COPIED_MS: u64 = 1500;
  pub const IDLE_EXIT_MS: u32 = 60_000;
  pub struct SaveQueue { /* pad id → (text, last edit ms); in-flight; failed */ }
  impl SaveQueue {
      pub fn new() -> Self;
      pub fn edit(&mut self, pad_id: &str, text: &str, now_ms: u64);       // the pad's 800 ms restarts
      pub fn due(&mut self, now_ms: u64) -> Vec<(String, String)>;         // pads idle ≥ 800 ms → in flight
      pub fn flush(&mut self) -> Vec<(String, String)>;                    // everything not yet confirmed, now
      pub fn sent(&mut self, pad_id: &str, ok: bool);                      // !ok → kept for the next flush
      pub fn has_unsaved(&self) -> bool;
      pub fn next_deadline(&self) -> Option<u64>;
  }
  pub fn should_hide(pinned: bool, dialog_open: bool, active: bool) -> bool;   // !active && !pinned && !dialog_open
  pub fn export_name(pad_name: &str, date: (i32, u32, u32)) -> String;        // "<name> yyyy-MM-dd.txt", '/' and NUL → '-'
  pub fn opacity_alpha(percent: u32) -> f64;                                  // 0.85 + 0.15 × min(percent, 100) / 100
  ```
- Produces (`client.rs`): `pub struct Client` + `connect()`, `invoke(feature, action, args) -> Result<Value, String>`, `state(feature)`, `open_settings(page)` (daemon `OpenSettings`), `on_restart(f)`, `on_state(feature, f)` (raf istemcisinin deseni; kod kopyalanır, crate'ler arası paylaşım yok).
- Produces (`main.rs`): `APP_ID = "io.github.furkan.Ubikit.Scratchpad"`; `adw::Application` + `set_inactivity_timeout(IDLE_EXIT_MS)`; parametresiz `show`, `hide`, `toggle` eylemleri; `activate` (elle başlatma) pencereyi açar; `glib_unix::signal_add_local(SIGTERM)` → bekleyen kayıtlar gönderilmeye çalışılır, sonra çıkış (§21).
- Davranış (spec'ten; uygulayıcı bağlar):
  - Pencere §10.2: dekorsuz `adw::ApplicationWindow`, sekme şeridi `gtk::WindowHandle` içinde, 380×300 / en küçük 280×220, `.ubikit-scratchpad` arka planı `opacity_alpha(background_opacity)`, metin boyutu `text_size` pt; `notify::is-active` false ∧ `should_hide(…)` → gizle; görünürlük değişiminde `report_visible`.
  - Arayüz §10.3: `adw::TabBar` + `adw::TabView` (başlıklar `TabPage::set_title`, düz metin), "+" `MAX_PADS`'ta duyarsız + `ngettext` ipucu, sürükleyerek sıralama → `reorder`, yeniden adlandırma `adw::AlertDialog` + `gtk::Entry` (`max_length(MAX_NAME_CHARS)`), dolu sekmeyi kapatma onayı (`body-use-markup = false`), eylem menüsü (Ayarlar → daemon `OpenSettings("scratchpad")`), iğne (başlangıç `!close_on_click_outside`), alt çubuk (Biçimlendirme, Önizleme, Tümünü kopyala + 1,5 s "Copied", Dosya olarak kaydet `gtk::FileDialog::save` önerilen ad `export_name`, Temizle `begin_user_action`/`end_user_action`).
  - Düzenleyici `editor.rs`: `#[cfg(feature = "sourceview")]` `sourceview5::View`/`Buffer`/`SearchContext` (büyük-küçük harf duyarsız), aksi `gtk::TextView` + `TextIter::forward_search`/`backward_search` (`CASE_INSENSITIVE`) + eşleşme `GtkTextTag`'i; sözcükten kaydırma; yer tutucu "Type anything. It saves by itself."; her değişiklikte `SaveQueue::edit`, tek zamanlayıcı `next_deadline`'a kurulur.
  - Biçim çubuğu `format_bar.rs` → `marks::apply` (karakter konumları ↔ `TextIter` ofsetleri), tek geri alma adımı; önizleme `preview.rs` → `markdown::render` blokları salt okunur `gtk::TextView`'e etiketlerle, bağlantı tıklaması `gtk::UriLauncher`; depolanan metne dokunmaz.
  - Klavye §10.4 (Ctrl+T 12'deyse zil `gtk::Widget::error_bell`, Ctrl+W, Ctrl+F/G/Shift+G, Esc: bul çubuğu → gizle, IME ön düzenlemesi öncelikli).
  - Bantlar (§10.6, §18): `document: null` → yalnızca "Your notes could not be opened. They were left unchanged." bandı + "Try again" (`reload` + `load`) + "Open folder" (`gtk::FileLauncher`, `~/.local/share/ubikit/scratchpad`) + "Set aside and start over" (onay metni "İngilizce kaynak metinleri" tablosu → `set_aside` + `load`); sekme şeridi ve düzenleyici boş ve duyarsız. `save_error` → "Your notes could not be saved. Copy them elsewhere before quitting."; `Failed` dönüşü → bandda dönen ileti; özellik `running` değil → "Scratchpad is not installed" boş durumu.
  - Gizleme kuralı (D16): gizlemeden önce `flush()` gönderilir; herhangi biri başarısızsa (bağlantı hatası, `NotRunning`, `Failed`) pencere **gizlenmez**, bant görünür, metin bellekte kalır.
  - Pencere başlığı `pgettext("tool", "Scratchpad")`; günlüğe not metni/sekme adı yazılmaz.

- [ ] **Step 1: `logic.rs` testlerini yaz**

```rust
    #[test]
    fn edits_are_saved_once_800_ms_after_the_last_one() {
        let mut q = SaveQueue::new();
        q.edit("a", "1", 0); q.edit("a", "12", 300); q.edit("a", "123", 600);
        assert!(q.due(1399).is_empty());
        assert_eq!(q.due(1400), vec![("a".to_string(), "123".to_string())]);
        assert_eq!(q.next_deadline(), None);
    }

    #[test]
    fn hiding_flushes_at_once() {
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0); q.edit("b", "y", 5);
        let mut sent = q.flush(); sent.sort();
        assert_eq!(sent, vec![("a".into(), "x".into()), ("b".into(), "y".into())]);
    }

    #[test]
    fn unsent_text_blocks_hiding() {
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0);
        for (id, _) in q.flush() { q.sent(&id, false); }
        assert!(q.has_unsaved());
    }

    #[test]
    fn failed_flush_keeps_text_for_retry() {
        let mut q = SaveQueue::new();
        q.edit("a", "x", 0);
        q.flush(); q.sent("a", false);
        assert_eq!(q.flush(), vec![("a".to_string(), "x".to_string())]);
        q.sent("a", true);
        assert!(!q.has_unsaved());
    }

    #[test]
    fn small_rules() {
        assert!(should_hide(false, false, false));
        assert!(!should_hide(true, false, false) && !should_hide(false, true, false) && !should_hide(false, false, true));
        assert_eq!(export_name("Alışveriş", (2026, 10, 28)), "Alışveriş 2026-10-28.txt");
        assert_eq!(export_name("a/b", (2026, 1, 2)), "a-b 2026-01-02.txt");
        assert_eq!((opacity_alpha(0), opacity_alpha(50), opacity_alpha(100), opacity_alpha(150)), (0.85, 0.925, 1.0, 1.0));
    }
```

- [ ] **Step 2: Başarısız olduğunu gör, `logic.rs`'i uygula, geçir**

Run: `cargo test -p ubikit-scratchpad` → FAIL (modül yok) → uygula → PASS.

- [ ] **Step 3: Uygulamayı yaz**

Interfaces'teki davranışlar; dosya başına tek sorumluluk (pencere/sekme şeridi `window.rs`, düzenleyici ve bul `editor.rs`, biçim `format_bar.rs`, önizleme `preview.rs`, dışa aktarma `export.rs`). Alt öğelere yalnızca zayıf referans; işleyiciler bağlandığı öğeyi yakalamaz.

- [ ] **Step 4: Derle ve iki yolu denetle**

Run: `cargo build -p ubikit-scratchpad && cargo build -p ubikit-scratchpad --no-default-features && cargo clippy -p ubikit-scratchpad --all-targets -- -D warnings && cargo test -p ubikit-scratchpad && cargo fmt --all --check`
Expected: derlenir, testler PASS, uyarı yok. (`--no-default-features` yedek yoludur; B1 başarısızsa varsayılan zaten odur.)

- [ ] **Step 5: Yalıtılmış duman denemesi**

Görev 13 Step 4'teki gibi yalıtılmış kabuk + `UBIKIT_DESKTOP_FAKE=1` ile özel veriyolunda `ubikitd` (geçici XDG) + `scratchpad` kurulu → `target/debug/ubikit-scratchpad` açılır, yazılan metin 1 s içinde `WORK/data/ubikit/scratchpad/pads.json`'da (`jq`); `ubikitd` durdurulup yazılınca bant görünür ve pencere `hide` ile gizlenmez (prob `Screenshot`). "Manual checks remaining": §23/13–16 (kabul).

- [ ] **Step 6: Commit**

```bash
git add crates/ubikit-scratchpad Cargo.lock
git commit -m "feat(scratchpad): add the scratchpad window with tabs, find, formatting and preview

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 18: Eklenti — karalama penceresinin yerleşimi, kısayolu ve Araçlar kartı

§10.2 (konum/boyut, `disable`/`enable`), §14.1, §14.3, §24 son madde; D30, D36, D39.

**Files:**
- Create: `extension/ubikit@furkan.github.io/scratchpad/scratchpad-model.js`, `scratchpad/scratchpad-shell.js`, `scratchpad/shell-env.js`
- Create: `extension/ubikit@furkan.github.io/panel/scratchpad-card.js`, `icons/ubikit-scratchpad-symbolic.svg`
- Modify: `extension/ubikit@furkan.github.io/panel/tool-cards.js` (`scratchpad` kaydı), `panel/model.js` (`KEYBINDINGS`, `ACTIVATIONS`), `shortcuts.js` (`case 'scratchpad'`), `extension.js`, `stylesheet.css` (`.ubikit-scratchpad-card`)
- Create: `tests/extension/scratchpad-model.test.js`; Modify: `tests/extension/shortcuts.test.js`, `tests/extension/tools-model.test.js`

**Interfaces:**
- Consumes: `scratchpad` durumu (`geometry`, `pad_count`, `shortcut_enabled`, `shortcut`, `show_in_panel`) ve `open`/`toggle`/`set_geometry` (Görev 16); `place`, `SCRATCHPAD_FROM_BOTTOM` (Görev 6); `tool-cards.js` (Görev 8).
- Produces (`scratchpad/scratchpad-model.js`, saf):
  ```js
  export const APP_ID = 'io.github.furkan.Ubikit.Scratchpad';
  export const DEFAULT_SIZE = {width: 380, height: 300};
  export const MIN_SIZE = {width: 280, height: 220};
  export const GEOMETRY_SETTLE_MS = 500;
  export function isScratchpadWindow(gtkAppId, wmClass)   // gtkAppId === APP_ID, yoksa wmClass === APP_ID
  export function windowFrame({geometry, workAreas, pointerMonitor, scale})
      // → {x, y, width, height, monitor}; geometry bir çalışma alanıyla kesişiyorsa o (MIN_SIZE'a büyütülür),
      //   aksi pointerMonitor alanında place(work, DEFAULT_SIZE × scale, SCRATCHPAD_FROM_BOTTOM, scale)
  export function scratchpadCardModel(state)               // → {running, padCount, shortcut: formatAccelerator|null}
  ```
- Produces (`scratchpad/scratchpad-shell.js`): `export class ScratchpadShell { constructor({client, getStates, env}); enable(); disable() }` — `env = {onWindowCreated(fn) → off, listWindows(), appIdOf(win), wmClassOf(win), onFirstFrame(win, fn), makeAbove(win), stick(win), activate(win), moveResize(win, frame), frameOf(win), onFrameChanged(win, fn) → off, onUnmanaged(win, fn) → off, workAreas(), pointerMonitor(), scale(), timeout, clearTimeout}`; ilk karede `makeAbove`, `stick`, `activate` (D41), `moveResize(windowFrame(...))`; çerçeve değişiminden `GEOMETRY_SETTLE_MS` sonra ve pencere bırakılırken son çerçeveyle `set_geometry` (`{quiet: true}`); `enable()` açık pencereyi `listWindows()`'ta bulur, `makeAbove`/`stick` uygular, **taşımaz**; `disable()` yalnızca sinyalleri ve zamanlayıcıları keser (pencereye dokunmaz). Gerçek env `scratchpad/shell-env.js` `export function shellScratchpadEnv()` (`global.display` `window-created`, `Meta.Window` `make_above`/`stick`/`move_resize_frame`/`get_frame_rect`, `size-changed`/`position-changed`, `unmanaged`, `Main.activateWindow`, `Main.layoutManager.getWorkAreaForMonitor`); `scratchpad-shell.js` `resource:///` içe aktarmaz.
- Produces (`panel/model.js`): `KEYBINDINGS` += `{feature: 'scratchpad', key: 'ubikit-scratchpad-shortcut', schema: 'io.github.furkan.Ubikit.scratchpad', modes: ['NORMAL', 'OVERVIEW']}`; `ACTIVATIONS.scratchpad = 'scratchpad'`; `shortcuts.js` `case 'scratchpad': this._afterOverview(() => this._client.invoke('scratchpad', 'toggle'))`.
- Produces (kart): başlık `ubikit-scratchpad-symbolic` + `pgettext('tool', 'Scratchpad')`; içerik `ngettext('%d scratchpad', '%d scratchpads', pad_count)` + kısayol açıksa biçimlenmiş kısayol; düğme "Open scratchpad" → `closeMenu()` + `client.invoke('scratchpad', 'open')`; hata `message` varsa kartta gösterilir (`St.Label`, düz metin).

- [ ] **Step 1: Testleri yaz**

`tests/extension/scratchpad-model.test.js`:
```js
const work = [{x: 0, y: 0, width: 1920, height: 1080}, {x: 1920, y: 0, width: 1280, height: 1024}];
test('the window is recognised by its app id, else its WM class', () => {
    ok(isScratchpadWindow(APP_ID, null)); ok(isScratchpadWindow(null, APP_ID)); ok(!isScratchpadWindow('org.gnome.Nautilus', APP_ID));
});
test('a saved frame that is still on screen is kept', () => {
    eq(windowFrame({geometry: {x: 2000, y: 100, width: 500, height: 400, monitor: 1}, workAreas: work, pointerMonitor: 0, scale: 1}),
        {x: 2000, y: 100, width: 500, height: 400, monitor: 1});
});
test('a frame off every screen is centered again on the pointer monitor', () => {
    eq(windowFrame({geometry: {x: 5000, y: 100, width: 380, height: 300, monitor: 2}, workAreas: work, pointerMonitor: 1, scale: 1}),
        {x: 2370, y: 280, width: 380, height: 300, monitor: 1});
});
test('no saved frame: 380×300 at 58% from the bottom; tiny frames grow to the minimum', () => {
    eq(windowFrame({geometry: null, workAreas: work, pointerMonitor: 0, scale: 1}), {x: 770, y: 304, width: 380, height: 300, monitor: 0});
    eq(windowFrame({geometry: {x: 10, y: 10, width: 100, height: 100, monitor: 0}, workAreas: work, pointerMonitor: 0, scale: 1}).width, 280);
});
```
(Beklentiler `place`'ten: merkez 1080 × 0,42 = 453,6 → `y = round(303.6) = 304`; 1024 × 0,42 = 430,08 → `y = round(280.08) = 280`; `x = 1920 + (1280 − 380) / 2 = 2370`.)
`ScratchpadShell` (aynı dosyada, sahte env): `enable re-applies above and stick without moving` → `listWindows` bir karalama penceresi → `makeAbove`/`stick` birer kez, `moveResize` hiç; `the frame is sent 500 ms after the last change` → iki değişim 200 ms arayla → `advance(499)` sonra çağrı yok, `advance(1)` sonra tek `set_geometry`; `disable leaves the window alone` → `disable()` sonrası env'de "unmake"/taşıma çağrısı yok, zamanlayıcı kalmadı.
`shortcuts.test.js`: `KEYBINDINGS` karalama girdisi ve `activationOf('scratchpad') === 'scratchpad'`; `wantedKeybindings` `shortcut_enabled: false` iken karalamayı dışarıda bırakır. `tools-model.test.js`: `scratchpad` kartı `show_in_panel` ile.

- [ ] **Step 2: Başarısız olduğunu gör, uygula, geçir**

Run: `GIO_USE_VFS=local gjs -m tests/extension/scratchpad-model.test.js` → FAIL → uygula (`extension.js`'te `ScratchpadShell` `enable`/`disable`, durum dinleyicisi) → `make test-extension` → PASS.

- [ ] **Step 3: Doğrula ve commit**

Run: `make test-extension && npx --no-install eslint extension tests/extension`
Expected: PASS, temiz. "Manual checks remaining": §23/13 yerleşim ve "eklenti kapalıyken açılır ama konumlanmaz" (§24, kabul).

```bash
git add extension/ubikit@furkan.github.io/scratchpad extension/ubikit@furkan.github.io/panel/{scratchpad-card,tool-cards,model}.js \
  extension/ubikit@furkan.github.io/{shortcuts,extension}.js extension/ubikit@furkan.github.io/stylesheet.css \
  extension/ubikit@furkan.github.io/icons/ubikit-scratchpad-symbolic.svg \
  tests/extension/{scratchpad-model,shortcuts,tools-model}.test.js
git commit -m "feat(extension): place and pin the scratchpad window, add its shortcut and Tools card

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 19: Ayarlar — "Karalama Defteri" sayfası

§15.5, §15.6, §16/5; kısayol çakışma uyarısı (Aşama 5 `shortcut_row`).

**Files:**
- Create: `crates/ubikit-settings/src/scratchpad.rs`
- Modify: `crates/ubikit-settings/src/client.rs`, `main.rs`, `window.rs`, `search.rs`
- Modify: `crates/ubikit-settings/src/{mic_mute,output_switcher,clipboard_history,paste_plain,shelf}.rs` (yalnızca `OTHERS` += `Other { schema: "scratchpad", key: SP_SHORTCUT }`)

**Interfaces:**
- Consumes: `settings::{SP_*, QL_SHORTCUT, MIC_SHORTCUT, SWITCHER_SHORTCUT, CH_SHORTCUT, PP_SHORTCUT, SH_SHORTCUT}`, `scratchpad.open` (Görev 16), `shortcut_row::{shortcut_row, Other}`.
- Produces: `pub fn build(proxy) -> gtk::Widget`; `pub const RETENTIONS: [&str; 4] = ["never", "day", "week", "month"];` `pub fn retention_index(value: &str) -> u32` (bilinmeyen → 0); `pub fn snap_opacity(value: f64) -> u32` (0–100'e kırpılır, en yakın 5'in katı). Satırlar §15.5'in on kimliği (`scratchpad-opacity` `gtk::Scale` 0–100 adım 5, uç işaretleri "Translucent"/"Opaque"; `scratchpad-text-size` `adw::SpinRow` 10–22; `scratchpad-storage` yolu `plain::row` ile + "Open folder" `gtk::FileLauncher`); sayfanın `OTHERS`'ı altı diğer Ubikit kısayolu (`QL_SHORTCUT` dahil). Arama anahtar sözcükleri "notes, notepad, memo, markdown, text" (kısayol satırları "keyboard, hotkey").

- [ ] **Step 1: Testler**

```rust
    #[test]
    fn retention_rows_map_to_the_schema_choices() {
        assert_eq!(RETENTIONS, ubikit_core::settings::str_choices(&ubikit_core::catalog::schema_id("scratchpad"), "retention").unwrap());
        assert_eq!((retention_index("week"), retention_index("yearly")), (2, 0));
    }

    #[test]
    fn opacity_snaps_to_steps_of_five() {
        assert_eq!((snap_opacity(42.0), snap_opacity(43.0), snap_opacity(-3.0), snap_opacity(140.0)), (40, 45, 0, 100));
    }
```
`search.rs`: `page_source` kolu + on giriş.

- [ ] **Step 2: Başarısız olduğunu gör, uygula, geçir**

Run: `cargo test -p ubikit-settings` → FAIL → uygula → PASS.

- [ ] **Step 3: Doğrula ve commit**

Run: `cargo test -p ubikit-settings && cargo clippy -p ubikit-settings --all-targets -- -D warnings && cargo fmt --all --check`
Expected: PASS.

```bash
git add crates/ubikit-settings/src/{scratchpad,client,main,window,search,mic_mute,output_switcher,clipboard_history,paste_plain,shelf}.rs
git commit -m "feat(settings): add the Scratchpad page

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 20: Hızlı panel çekirdeği ve daemon özelliği

§7.1–7.2, §11.1, §11.5, §13.1, §19.1 `quick_launcher`, §19.2; D9, D10.

**Files:**
- Create: `crates/ubikit-core/src/quick_launcher.rs`; Modify: `crates/ubikit-core/src/lib.rs`
- Create: `crates/ubikitd/src/features/quick_launcher.rs`; Modify: `crates/ubikitd/src/features/mod.rs`
- Modify: `crates/ubikitd/tests/dbus_tools.rs`

**Interfaces:**
- Consumes: `settings::{QL_*}` (Görev 4), `catalog::find`, `output_switcher::rejected_shortcut`.
- Produces (`ubikit_core::quick_launcher`):
  ```rust
  /// Vorssaint's default order (R§2.1) mapped to Ubikit ids, `shelf` last (D9). Ids of later phases are
  /// listed already; the extension's RUN table decides which can show.
  pub const ITEMS: [&str; 17] = ["keep_awake", "cleaner", "quick_toggles", "mic_mute", "screen_ocr", "color_picker",
      "clipboard_history", "cleaning_mode", "package_manager", "media_tools", "url_cleaner", "uninstaller",
      "screenshot", "screen_recorder", "camera_preview", "scratchpad", "shelf"];
  pub const MAX_LIST: usize = 64;
  #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum ItemKind { Toggle, Hosted, Launch }
  pub fn kind(id: &str) -> Option<ItemKind>;   // §7.2 "Tür" sütunu
  #[derive(Clone, Debug, Default, PartialEq, Eq)] pub struct Layout { pub order: Vec<String>, pub hidden: Vec<String> }
  #[derive(Clone, Debug, PartialEq, Eq)] pub struct Cleaned { pub layout: Layout, pub dropped: bool }
  pub fn clean_layout(order: &[String], hidden: &[String]) -> Cleaned;
  #[derive(Clone, Debug, PartialEq)]
  pub struct LauncherPrefs { pub shortcut_enabled: bool, pub shortcut: Vec<String>, pub show_in_panel: bool, pub layout: Cleaned }
  impl LauncherPrefs { pub fn read(b: &dyn SettingsBackend) -> LauncherPrefs }
  ```
  `clean_layout` algoritması (D10; spec metni sırayı belirler, gövde burada sabitlenir):
  ```rust
  let mut dropped = order.len() > MAX_LIST || hidden.len() > MAX_LIST;
  let mut out: Vec<String> = Vec::new();
  for id in order.iter().take(MAX_LIST) {
      if ITEMS.contains(&id.as_str()) && !out.contains(id) { out.push(id.clone()) } else { dropped = true }
  }
  for (i, id) in ITEMS.iter().enumerate() {
      if out.iter().any(|o| o == id) { continue; }
      let at = ITEMS[..i].iter().rev().find_map(|prev| out.iter().position(|o| o == prev)).map_or(0, |p| p + 1);
      out.insert(at, id.to_string());
  }
  // hidden: first MAX_LIST, only ITEMS ids, first occurrence kept; anything else sets `dropped`
  ```
- Produces (`crate::features::quick_launcher`): `pub const ID: &str = "quick_launcher";` `pub struct QuickLauncher` `impl QuickLauncher { pub fn new() -> Self }`; durum §13.1 birebir (`shortcut` = ilk hızlandırıcı, `shortcut_ready` hep `true`, `open_seq` süreç boyunca monoton, `order` her zaman `ITEMS`'in tam permütasyonu); `set_layout {order: [s], hidden: [s]}` (ikisi de dizgi dizisi değilse `InvalidArgs`) → `clean_layout` → `ctx.set(QL_ITEM_ORDER, …)`, `ctx.set(QL_HIDDEN_ITEMS, …)` ve durum hemen temizlenmiş düzeni gösterir; `open` → `open_seq + 1`; `shortcut_status {ok}` → `shortcut_error`. Ayardan okunan düzen `dropped` ise `tracing::warn!` özellik başına bir kez, anahtar yeniden yazılmaz (§11.5).

- [ ] **Step 1: Çekirdek testleri**

```rust
    fn s(v: &[&str]) -> Vec<String> { v.iter().map(|x| x.to_string()).collect() }
    fn is_permutation(order: &[String]) -> bool {
        let mut a = order.to_vec(); let mut b = s(&ITEMS); a.sort(); b.sort(); a == b
    }

    #[test]
    fn an_empty_layout_is_the_default_order() {
        let c = clean_layout(&[], &[]);
        assert_eq!((c.layout.order, c.layout.hidden, c.dropped), (s(&ITEMS), vec![], false));
    }

    #[test]
    fn unknown_and_repeated_ids_are_dropped() {
        let c = clean_layout(&s(&["shelf", "nope", "shelf", "window_layout"]), &s(&["nope", "mic_mute", "mic_mute"]));
        assert!(c.dropped);
        assert_eq!(c.layout.order[0], "shelf");
        assert_eq!(c.layout.hidden, s(&["mic_mute"]));
        assert!(is_permutation(&c.layout.order));
    }

    #[test]
    fn missing_items_follow_their_previous_neighbor() {
        let c = clean_layout(&s(&["shelf", "keep_awake", "scratchpad"]), &[]);
        assert_eq!(c.layout.order, s(&["shelf", "keep_awake", "cleaner", "quick_toggles", "mic_mute", "screen_ocr",
            "color_picker", "clipboard_history", "cleaning_mode", "package_manager", "media_tools", "url_cleaner",
            "uninstaller", "screenshot", "screen_recorder", "camera_preview", "scratchpad"]));
        assert!(!c.dropped);
    }

    #[test]
    fn lists_stop_at_64() {
        let mut long = vec!["shelf".to_string(); 70];
        long[66] = "keep_awake".into();
        let c = clean_layout(&long, &[]);
        assert!(c.dropped && is_permutation(&c.layout.order));
        assert_eq!(c.layout.order[0], "keep_awake");
    }

    #[test]
    fn items_are_visible_catalog_features() {
        for id in ITEMS { assert!(crate::catalog::find(id).unwrap().visible(), "{id}"); }
        assert!(!ITEMS.contains(&"window_layout"));
        assert_eq!((kind("keep_awake"), kind("url_cleaner"), kind("shelf"), kind("nope")),
                   (Some(ItemKind::Toggle), Some(ItemKind::Hosted), Some(ItemKind::Launch), None));
    }
```
(`lists_stop_at_64`: ilk 64 girdi yalnızca `shelf`; `keep_awake` sınırın ötesinde kaldığı için eksik sayılır ve önceki komşusu olmadığından başa girer.)

- [ ] **Step 2: Daemon testleri** (`paste_plain.rs` `ctx` deseni)

`set_layout_writes_the_cleaned_lists` → `{order: ["shelf", "nope"], hidden: ["mic_mute", "nope"]}` → `writes`'ta `item-order` 17 öğe ve ilk `shelf`, `hidden-items == ["mic_mute"]`; dönüş durumu aynı. `set_layout_validates` → `{order: "x", hidden: []}` ve `{}` → `InvalidArgs`. `open_counts_up` → iki `open` → `open_seq == 2`. `state_has_every_field` → §13.1 anahtarlarının tamamı; varsayılan `shortcut == "<Control><Super>v"`. `rejected_shortcut_is_reported` → `shortcut_status {ok: false}` → `shortcut_error == rejected_shortcut()`.

- [ ] **Step 3: Başarısız olduğunu gör, uygula, kaydet, geçir**

Run: `cargo test -p ubikit-core quick_launcher:: ; cargo test -p ubikitd quick_launcher` → FAIL → uygula, `all()`'a `Box::new(quick_launcher::QuickLauncher::new())` → PASS.

- [ ] **Step 4: D-Bus testi** (`dbus_tools.rs`)

`quick_launcher_layout_and_open_over_dbus`: `implemented == true`; kur; §13.1 alanlarının tamamı; `set_layout` (Step 2 girdisi) → `order[0] == "shelf"`, `order.len() == 17`, `hidden == ["mic_mute"]`; `open` → `open_seq == 1`. Görev 16'nın `phase_six_states_internal_actions_and_exports` testine `quick_launcher` alanları eklenir.

- [ ] **Step 5: Doğrula ve commit**

Run: `cargo test -p ubikit-core && cargo test -p ubikitd && cargo clippy -p ubikit-core -p ubikitd --all-targets -- -D warnings && cargo fmt --all --check` ve D-Bus test komutu.
Expected: PASS.

```bash
git add crates/ubikit-core/src/{quick_launcher,lib}.rs crates/ubikitd/src/features/{quick_launcher,mod}.rs \
  crates/ubikitd/tests/dbus_tools.rs
git commit -m "feat(quick_launcher): keep the quick panel layout and open requests in the daemon

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 21: Ayarlar — "Hızlı Panel" sayfası

§15.2, §15.6.

**Files:**
- Create: `crates/ubikit-settings/src/quick_launcher.rs`
- Modify: `crates/ubikit-settings/src/client.rs`, `main.rs`, `window.rs`, `search.rs`
- Modify: `crates/ubikit-settings/src/{mic_mute,output_switcher,clipboard_history,paste_plain,shelf,scratchpad}.rs` (yalnızca `OTHERS` += `Other { schema: "quick_launcher", key: QL_SHORTCUT }`)

**Interfaces:**
- Consumes: `settings::{QL_*, SP_SHORTCUT, …}` (Görev 4), `quick_launcher.open` (Görev 20; sayfa daemon özelliği olmadan da derlenir).
- Produces: `pub fn build(proxy) -> gtk::Widget`; `const OTHERS: &[Other]` = mic, switcher, clipboard, paste-plain, shelf, scratchpad kısayolları. Satırlar §15.2'nin altı kimliği; "Open quick panel" düğmesi `live::send(…, "quick_launcher", toast, "open", json!({}))`; `quick-launcher-edit-hint` bilgi satırı `plain::row`. Arama anahtar sözcükleri "launcher, tools, grid, palette" (kısayol satırları "keyboard, hotkey").

- [ ] **Step 1: Test**

```rust
    #[test]
    fn the_shortcut_is_checked_against_every_other_ubikit_shortcut() {
        let schemas: Vec<&str> = OTHERS.iter().map(|o| o.schema).collect();
        assert_eq!(schemas, ["mic_mute", "sound_output_switcher", "clipboard_history", "paste_plain", "shelf", "scratchpad"]);
    }
```
`search.rs`: `page_source` kolu + altı giriş. Diğer altı sayfanın `OTHERS`'ında `quick_launcher` girdisi bulunur (`include_str!` ile kaynakta `QL_SHORTCUT` aranır: `every_shortcut_page_knows_the_quick_panel_shortcut`).

- [ ] **Step 2: Başarısız olduğunu gör, uygula, geçir, commit**

Run: `cargo test -p ubikit-settings` → FAIL → uygula → `cargo test -p ubikit-settings && cargo clippy -p ubikit-settings --all-targets -- -D warnings && cargo fmt --all --check` → PASS.

```bash
git add crates/ubikit-settings/src/{quick_launcher,client,main,window,search,mic_mute,output_switcher,clipboard_history,paste_plain,shelf,scratchpad}.rs
git commit -m "feat(settings): add the Quick Panel page

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 22: Eklenti hızlı panel modeli ve denetleyicisi

§7.2–7.7 (kurallar), §19.4 `launcher-model.js` ve `LauncherPanel`, §19.6 `launcher-grid.json`. Görünümden bağımsız tüm
kararlar burada ve gjs'te sınanır; St görünümü Görev 23'tür.

**Files:**
- Create: `extension/ubikit@furkan.github.io/launcher/launcher-model.js`, `launcher/launcher-controller.js`, `launcher/active.js`
- Create: `tests/vectors/launcher-grid.json`
- Create: `tests/extension/launcher-model.test.js`, `tests/extension/launcher-controller.test.js`

**Interfaces:**
- Consumes: `followSeq` (Görev 6), `quick_launcher` durumu (Görev 20), `FakeTimers` (Görev 6).
- Produces (`launcher/launcher-model.js`, saf):
  ```js
  export const COLUMNS = 3;
  export const RUN = {
      keep_awake: {kind: 'toggle', action: 'toggle'}, mic_mute: {kind: 'toggle', action: 'toggle'},
      quick_toggles: {kind: 'hosted', card: 'toggles'}, url_cleaner: {kind: 'hosted', card: 'url'},
      clipboard_history: {kind: 'launch', delay: 120}, cleaning_mode: {kind: 'launch', delay: 150},
      scratchpad: {kind: 'launch', delay: 100}, shelf: {kind: 'launch', delay: 100},
  };
  export function available(id, features, states)    // RUN[id] ∧ katalog girdisi (görünür liste) implemented ∧ installed ∧ durum running|error
  export function tiles(layout, features, states)    // → [{id, name, badge: 1..9|null, dot, error}] order sırası, gizli ve uygun olmayanlar hariç
  export function hiddenChips(layout, features, states) // → [{id, name}] gizli ∧ uygun, order sırası
  export function gridIndex(index, key, count, columns = COLUMNS)
  export function keyAction(e)                        // e = {key, ctrl, alt, super, preedit, editing, isShortcut}
  export function escapeStep({hosted, options, editing}) // 'close-hosted' | 'close-options' | 'leave-edit' | 'hide'
  export function hideItem(layout, id)                // → layout
  export function restoreItem(layout, id)
  export function moveItem(layout, id, delta, visibleIds)   // görünür komşusuyla yer değiştirir; görünmeyenlerin yerleri korunur
  export function moveTo(layout, id, visibleIndex, visibleIds)
  export function dotOn(id, state)                    // keep_awake: state.active === true; mic_mute: state.muted === true
  export function launchDelay(id)                     // RUN[id].delay ?? null
  export function dismissesOnOutside({hosted, editing}) // !hosted && !editing
  export function hasOptions(id)                      // keep_awake, clipboard_history (D29)
  ```
  `gridIndex` gövdesi (Vorssaint `QuickToolsSupport.gridIndex`'in sabitlenmiş hâli):
  ```js
  export function gridIndex(index, key, count, columns = COLUMNS) {
      if (count <= 0)
          return -1;
      if (index < 0 || index >= count)
          return 0;
      const col = index % columns;
      switch (key) {
      case 'Left': return col === 0 ? index : index - 1;
      case 'Right': return col === columns - 1 || index === count - 1 ? index : index + 1;
      case 'Up': return index >= columns ? index - columns : index;
      case 'Down':
          if (index + columns < count)
              return index + columns;
          return Math.floor(index / columns) < Math.floor((count - 1) / columns) ? count - 1 : index;
      default: return index;
      }
  }
  ```
  `keyAction` dönüşleri: `null` | `{type: 'close'}` (`isShortcut`) | `{type: 'escape'}` | `{type: 'move', key}` | `{type: 'run-selected'}` | `{type: 'run-nth', n}` | `{type: 'move-tile', delta}` | `{type: 'hide-selected'}`. Kurallar §7.4 tablosu: `preedit` → `null`; Ctrl/Alt/Super basılıyken ızgara tuşları `null` (düzenleme modunda Alt+Left/Right → `move-tile` ∓1/±1); `Return`/`KP_Enter` ve `1`…`9`/`KP_1`…`KP_9` düzenleme modunda `null`; düzenleme modunda `Delete`/`BackSpace` → `hide-selected`.
- Produces (`launcher/launcher-controller.js`; içe aktarma yalnızca `./launcher-model.js`, `../ui/surface-model.js`):
  ```js
  export class LauncherController {
      constructor({client, view, getStates, getFeatures, openers, timers})
      // view: {render(model), showHosted(card), hideHosted(), close(), bell()}
      // model: {tiles, chips, selected, editing, hosted, options, empty: 'all-hidden'|'none-installed'|null}
      // openers: {quickWindow(), cleaning(source)}
      get isOpen
      open(); close(reason); toggle();
      onKey(e)            // → boolean (işlendi)
      activate(id); toggleEdit(); hide(id); restore(id); move(id, delta); dropAt(id, visibleIndex);
      onOutsideClick()    // → boolean (kapandı)
      onStates(states)    // kutucukları yerinde günceller; quick_launcher.open_seq artışı → open()
      destroy()           // bekleyen başlatma zamanlayıcıları dahil hepsini iptal eder
  }
  ```
  `activate`: uygun değilse zil; `error` ise `client.openSettings(id)` + kapat; düzenleme modunda `hasOptions` → seçenek kartını aç/kapa, aksi hiçbir şey; `toggle` → `client.invoke(id, 'toggle')` (panel açık kalır); `hosted` → `view.showHosted(card)`; `launch` → `close('launch')` + `timers.timeout(launchDelay(id), …)`: `clipboard_history` → `openers.quickWindow()`, `cleaning_mode` → `openers.cleaning('launcher')`, `scratchpad` → `client.invoke('scratchpad', 'open')`, `shelf` → `client.invoke('shelf', 'open', {reason: 'panel'})`. Düzen değişiklikleri iyimserdir: yerel düzen hemen çizilir, `client.invoke('quick_launcher', 'set_layout', layout)` dönüşündeki `order`/`hidden` esastır. Seçim: açılışta 0; kutucuk listesi değişince `Math.min(selected, tiles.length − 1)`.
- Produces (`launcher/active.js`): `export function setActiveLauncher(panel)`, `export function activeLauncherPanel()` (döngüsüz içe aktarma için yuva; `shortcuts.js` deseni).
- Produces (`tests/vectors/launcher-grid.json`): `[{"count", "index", "key", "expected"}]` — 8 kutucuk (son satır eksik) ve 9 kutucuk (tam) için her konumda dört yön; 1 kutucuk; geçersiz `index` (−1, `count`) → 0; `count` 0 → −1.

- [ ] **Step 1: Model testleri** (`launcher-model.test.js`)

- `grid moves match the shared vector` → vektörün her satırı `gridIndex(index, key, count) === expected`.
- `a tile needs its feature installed, implemented, running or failed, and a RUN entry` → `keep_awake` kurulu değil → yok; `implemented: false` → yok; `status: 'stopped'` → yok; `error` → `error: true` ile var; `screen_ocr` (RUN'da yok) kurulu bile olsa yok; katalogda olmayan kimlik yok.
- `badges are 1 to 9 over visible tiles; hidden tiles keep their saved place` → 10 uygun öğenin 2'si gizli → 8 kutucuk, rozetler `1..8`; `restoreItem` sonra gizli öğe `order`'daki yerinde döner.
- `green dot` → `dotOn('keep_awake', {active: true})`, `dotOn('mic_mute', {muted: true})`, diğerleri `false`.
- `the §7.4 key table` → tablonun her satırı için bir iddia (oklar, Return/KP_Enter, `1`/`KP_9`, Esc, kısayol → close, Ctrl+Left → null, düzenlemede Alt+Right → `move-tile +1`, Delete → `hide-selected`, preedit → null, düzenlemede `2` → null).
- `escape order` → `{hosted: true, options: true, editing: true}` → `close-hosted`; `{options: true, editing: true}` → `close-options`; `{editing: true}` → `leave-edit`; `{}` → `hide`.
- `moving keeps hidden and unavailable items in place` → `order = [a, h, b, u, c]` (h gizli, u uygun değil), `moveItem(layout, 'c', -1, ['a', 'b', 'c'])` → `[a, h, c, u, b]`.
- `launch delays and outside clicks` → `launchDelay('clipboard_history') === 120`, `'cleaning_mode'` 150, `'scratchpad'`/`'shelf'` 100, `'keep_awake'` null; `dismissesOnOutside({hosted: true})` false, `({editing: true})` false, `({})` true.

- [ ] **Step 2: Denetleyici testleri** (`launcher-controller.test.js`; sahte `client` (`invoke`/`openSettings` kaydı, `set_layout` yanıtı ayarlanabilir), sahte `view` (son `render` modeli, `showHosted` kaydı), `FakeTimers`)

- `tile actions call the right action or opener` → `keep_awake` → `invoke('keep_awake', 'toggle')`, açık kalır; `quick_toggles` → `showHosted('toggles')`; `url_cleaner` → `showHosted('url')`; `clipboard_history` → kapanır, `advance(119)` sonra `quickWindow` çağrılmadı, `advance(1)` sonra bir kez; `cleaning_mode` 150 ms → `cleaning('launcher')`; `scratchpad` 100 ms → `invoke('scratchpad', 'open')`; `shelf` → `invoke('shelf', 'open', {reason: 'panel'})`.
- `a failed feature opens its settings` → `status: 'error'` → `openSettings('mic_mute')` + kapanır.
- `outside clicks close unless hosted or editing` → üç durum.
- `layout changes are optimistic, the reply wins` → `hide('mic_mute')` → `invoke` yanıtlanmadan son `render` `mic_mute`'suz; `set_layout` argümanı `{order, hidden: ['mic_mute']}`; yanıt farklı bir `order` getirince model onu izler.
- `escape walks back one level at a time` → barındırılan → ızgara → düzenleme çıkışı → kapanış.
- `numbers run the nth tile` → `onKey({key: '2'})` ikinci kutucuğu çalıştırır.
- `open_seq opens the panel only on an increase` → ilk `open_seq: 4` açmaz; `5` açar.
- `close_during_launch_delay_launches_nothing_after_destroy` (Review Focus 3) → `activate('scratchpad')` → `destroy()` → `advance(200)` → `invoke('scratchpad', 'open')` yok.
- `tile_removed_while_open_keeps_edit_mode_and_clamps_selection` (Review Focus 5) → 8 kutucuk, düzenleme modu, seçim 7 → `onStates` içinde `shelf` kaldırıldı → 7 kutucuk, `selected === 6`, `editing === true`, `chips` `shelf` içermez.

- [ ] **Step 3: Başarısız olduğunu gör, uygula, geçir**

Run: `GIO_USE_VFS=local gjs -m tests/extension/launcher-model.test.js; GIO_USE_VFS=local gjs -m tests/extension/launcher-controller.test.js` → FAIL → uygula → `make test-extension` → PASS; `npx --no-install eslint extension tests/extension` temiz.

- [ ] **Step 4: Commit**

```bash
git add extension/ubikit@furkan.github.io/launcher/{launcher-model,launcher-controller,active}.js \
  tests/vectors/launcher-grid.json tests/extension/{launcher-model,launcher-controller}.test.js
git commit -m "feat(extension): add the quick panel model and controller

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 23: Eklenti hızlı panel görünümü, barındırılan araçlar, kısayol ve kart

§7.3, §7.5 (DnD, seçenek kartları), §7.6, §7.7, §14.1, §14.3; D11, D29.

**Files:**
- Create: `extension/ubikit@furkan.github.io/launcher/launcher-panel.js`, `launcher/hosted.js`
- Create: `extension/ubikit@furkan.github.io/panel/launcher-card.js`, `icons/ubikit-launcher-symbolic.svg`
- Modify: `extension/ubikit@furkan.github.io/panel/tool-cards.js` (`launcher` kaydı), `panel/model.js` (`KEYBINDINGS`, `ACTIVATIONS`), `panel/indicator.js` (yalnızca `DURATIONS` dışa aktarımı), `shortcuts.js` (`case 'launcher'`), `extension.js`, `cleaning/shell-env.js` (`closeUbikitSurfaces` += `activeLauncherPanel()?.close('cleaning')`), `stylesheet.css` (`.ubikit-launcher-*`)
- Modify: `tests/extension/shortcuts.test.js`, `tests/extension/tools-model.test.js`

**Interfaces:**
- Consumes: `LauncherController`, `launcher-model.js`, `active.js` (Görev 22); `ModalSurface`, `shellModalEnv`, `place`, `LAUNCHER_FROM_BOTTOM` (Görev 6); `toolCardFactory` (Görev 8, kayıtlar `toggles` Görev 11, `url` Aşama 5); `activeCleaningMode` (Görev 8); `clipboardCore().quickWindow` (Aşama 5); `sameAccelerator` (`clipboard/paste-model.js`).
- Produces (`launcher/launcher-panel.js`): `export class LauncherPanel { constructor({client, extensionPath, getStates, getCatalog}); open(); close(reason); toggle(); get isOpen; destroy() }` — `LauncherController`'ın `view`'ını St ile uygular; yapıcı `setActiveLauncher(this)`, `destroy` `setActiveLauncher(null)`. Görünüm §7.3: `St.BoxLayout.ubikit-launcher` 420 px × ölçek, köşe 22 px, `place(work, size, LAUNCHER_FROM_BOTTOM, scale)` imlecin monitöründe; `ModalSurface` `SYSTEM_MODAL`, `onOutsideClick` → `controller.onOutsideClick()`; `ease({opacity: 255, duration: 130})` (`St.Settings.get().enable_animations` false ise doğrudan); üst satır kapat / "Ubikit" / ayar (erişilebilir adlar "Close", "Edit"; barındırılan görünümde "Back" `go-previous-symbolic`); `Clutter.GridLayout` 3 sütun, kutucuk `St.Button.ubikit-launcher-tile` (46 px ikon kutusu = özelliğin panel kartı simgesi, ad 2 satır, rozet, 8 px `.ubikit-launcher-dot`; `error` kutucuk soluk + ipucu); erişilebilir ad ad + etkinse "On"; alt ipucu "Arrows navigate, Enter opens, 1 to 9 open directly" + "Esc"; boş durumlar "All tools are hidden. Use the tune button to add them back." / "Install tools from the Features hub…" (`client.openSettings('hub')`). Kısayol panel açıkken: `describeKey(event).accel` `sameAccelerator` ile `quick_launcher.shortcut`'a eşitse `isShortcut: true`. Kapalıyken hiçbir kutucuk aktörü bellekte kalmaz.
- Düzenleme modu §7.5: `list-remove-symbolic` "Hide" rozeti; `DND.makeDraggable(tile)` + ızgara `_delegate.handleDragOver`/`acceptDrop` → `controller.dropAt(id, index)` (ara yer göstergesi); "Add back" başlığı + `St.Button.ubikit-launcher-chip`; seçenek kartları: `keep_awake` → `DURATIONS` (indicator.js'ten `export`) → `client.invoke('keep_awake', 'activate', {minutes})`; `clipboard_history` → "Save clipboard history" anahtarı → `client.invoke('clipboard_history', 'set_recording', {value})`.
- Produces (`launcher/hosted.js`): `export function createHosted(card, {client, extensionPath, getStates, closePanel})` → `toolCardFactory(card)({client, extensionPath, getStates, closeMenu: closePanel})`; açılırken `onMenuOpen()`, ızgaraya dönüşte/kapanışta `onMenuClose()` + `destroy()`.
- Produces (`panel/model.js`): `KEYBINDINGS` += `{feature: 'quick_launcher', key: 'ubikit-quick-launcher-shortcut', schema: 'io.github.furkan.Ubikit.quick-launcher', modes: ['NORMAL', 'OVERVIEW']}`; `ACTIVATIONS.quick_launcher = 'launcher'`; `shortcuts.js` `case 'launcher': this._afterOverview(() => activeLauncherPanel()?.toggle())`.
- Produces (kart): `launcher` → başlık `ubikit-launcher-symbolic` + "Quick panel", içerik kısayol ipucu (`formatAccelerator`), düğme "Open quick panel" → `closeMenu()` + 100 ms sonra `activeLauncherPanel()?.open()`.
- `extension.js`: `LauncherPanel` `enable`'da (`openers`: `quickWindow: () => clipboardCore()?.quickWindow?.open()`, `cleaning: source => activeCleaningMode()?.start(source)`), durum dinleyicisi → `controller.onStates`; `disable`'da `destroy()`.

- [ ] **Step 1: Testleri güncelle**

`shortcuts.test.js`: hızlı panel `KEYBINDINGS` girdisi, kipler `['NORMAL', 'OVERVIEW']`, `activationOf('quick_launcher') === 'launcher'`; `wantedKeybindings` varsayılan durumda (`shortcut_enabled: true`) hızlı paneli içerir. `tools-model.test.js`: `launcher` kartı `quick_launcher` kurulu ∧ `show_in_panel` iken görünür; altı kart sırası.
Run: `GIO_USE_VFS=local gjs -m tests/extension/shortcuts.test.js` → FAIL.

- [ ] **Step 2: Uygula**

Interfaces'teki görünüm, barındırma, kart, kısayol ve yaşam döngüsü. GNOME 46 `dnd.js` (`makeDraggable`, `_delegate.handleDragOver`/`acceptDrop`) ve `St.Settings` API'leri `gresource extract /usr/lib/gnome-shell/libshell-14.so /org/gnome/shell/ui/dnd.js` ile doğrulanır.

- [ ] **Step 3: Doğrula ve commit**

Run: `make test-extension && npx --no-install eslint extension tests/extension`
Expected: PASS, temiz. "Manual checks remaining": §23/5 (kabul).

```bash
git add extension/ubikit@furkan.github.io/launcher/{launcher-panel,hosted}.js \
  extension/ubikit@furkan.github.io/panel/{launcher-card,tool-cards,model,indicator}.js \
  extension/ubikit@furkan.github.io/{shortcuts,extension}.js extension/ubikit@furkan.github.io/cleaning/shell-env.js \
  extension/ubikit@furkan.github.io/stylesheet.css extension/ubikit@furkan.github.io/icons/ubikit-launcher-symbolic.svg \
  tests/extension/{shortcuts,tools-model}.test.js
git commit -m "feat(extension): add the quick panel with editing, hosted tools and its shortcut

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 24: Kapanış — çeviriler, paketleme, Makefile, kabul yardımcıları ve kabul

§17, §21, §23; D40. Tek başına koşar. `po/` yalnızca bu görevindir. Kabul (Step 9) gerçek oturumdadır ve koordinatör +
kullanıcı tarafından yapılır; ajan "(elle)" adımlarını yapmaz.

**Files:**
- Modify: `po/POTFILES`, `po/tr.po`, `po/ubikit.pot`, `po/check-extraction.sh` (Rust `pgettext("…", "…")` literalleri de denetlenir)
- Modify: `Makefile` (`test` hedefindeki `dbus-run-session` satırı: `--test dbus_api --test dbus_monitor --test dbus_clipboard --test dbus_tools`)
- Modify: `packaging/install.sh`, `packaging/uninstall.sh`, `packaging/deb-assets.sh`, `crates/ubikitd/Cargo.toml` (`[package.metadata.deb]`), `README.md`
- Create: `tests/tools/fixtures.sh`
- Create (git'e girmez, `.superpowers/sdd/` yok sayılır): `.superpowers/sdd/phase6-acceptance.md`

**Interfaces:**
- Consumes: tüm önceki görevler; `tests/clipboard/fixtures.sh` (`ubk_dconf_snapshot`, `_ubk_dconf_sync`, `ubk_dconf_restore`), `tests/audio/pw-fixtures.sh` (`ubk_invoke`, `ubk_state`).
- Produces (`tests/tools/fixtures.sh`, `. tests/tools/fixtures.sh` ile kaynaklanır; `tests/clipboard/fixtures.sh`'i kaynaklar):
  - `ubk_dconf_snapshot` — Aşama 5'inkini çağırır + `dconf dump /org/gtk/gtk4/settings/file-chooser/ > $UBK_SNAP/ubk-dconf-fc4.ini`, `dconf dump /org/gtk/settings/file-chooser/ > $UBK_SNAP/ubk-dconf-fc3.ini`
  - `ubk_dconf_restore` — Aşama 5'inkini çağırır + iki dosya seçici dizini `_ubk_dconf_sync` ile; sonunda Ubikit, shell ve iki dosya seçici dizininin yeni dökümü anlık görüntüyle `cmp` edilir, fark varsa 1 döner
  - `ubk_trash_seed N` — `gio info -a trash::item-count trash:///` 0 değilse "Trash is not empty; empty it yourself first" yazıp 1 döner (kullanıcının çöpüne dokunmaz); aksi `$XDG_RUNTIME_DIR/ubk-trash-seed/` altında N küçük dosya oluşturup `gio trash` ile atar
  - `ubk_notes_backup` / `ubk_notes_restore` — `~/.local/share/ubikit/scratchpad` ↔ `$XDG_RUNTIME_DIR/ubk-notes-backup` (`cp -a`; yedek yoksa geri yükleme dizini siler; izinler korunur)
- Paketleme (§21): `install.sh` ikili listelerine `ubikit-scratchpad`; `data/io.github.furkan.Ubikit.Scratchpad.service.in` → `~/.local/share/dbus-1/services/io.github.furkan.Ubikit.Scratchpad.service` (`render`); `ubikit-scratchpad-symbolic.svg` → `~/.local/share/icons/hicolor/symbolic/apps/`; kurulum sonunda `pkill -x ubikit-scratchpad 2>/dev/null || true`; ön kontrol: `crates/ubikit-scratchpad/Cargo.toml` varsayılanı `sourceview` içeriyorsa ve `pkg-config --exists gtksourceview-5` başarısızsa "For the scratchpad: sudo apt install libgtksourceview-5-dev" yazıp 1 ile çıkar (kendisi kurmaz). `uninstall.sh`: `pkill -x ubikit-scratchpad`; ikili, hizmet dosyası, simge silinir; `--purge` notları da siler ve "Scratchpad notes were deleted." yazar (betik çıktıları İngilizcedir; plan kararı); `show-hidden` geri alınmaz. `deb-assets.sh` Scratchpad hizmet dosyasını işler. `Cargo.toml` deb: varlıklar `target/release/ubikit-scratchpad` → `usr/bin/`, `../../target/deb/io.github.furkan.Ubikit.Scratchpad.service` → `usr/share/dbus-1/services/`, simge → `usr/share/icons/hicolor/symbolic/apps/`; `depends` += `libgtksourceview-5-0` (yalnızca B1 geçtiyse); `recommends` += `gvfs`; `extended-description` dört aracı sayar. `README.md` derleme bölümü: `libgtksourceview-5-dev` (B1 geçtiyse) ve `--no-default-features` yedeği.

- [ ] **Step 1: POTFILES ve çıkarım denetimi**

`po/POTFILES`'a yeni çevrilebilir dizgi taşıyan her dosya: `crates/ubikitd/src/features/{quick_toggles,scratchpad}.rs`, `crates/ubikit-settings/src/{cleaning_mode,quick_toggles,scratchpad,quick_launcher}.rs`, `crates/ubikit-scratchpad/src/{main,window,editor,format_bar,preview,export}.rs`, `extension/ubikit@furkan.github.io/cleaning/{cleaning-mode,overlay}.js`, `toggles/toggles-view.js`, `launcher/launcher-panel.js`, `panel/{cleaning-card,scratchpad-card,launcher-card}.js` (dosyada çeviri çağrısı yoksa eklenmez; varsa eksik bırakılmaz — `grep -l "gettext\|_(\|ngettext\|pgettext\|n_(" <dosya>` ile doğrulanır). `check-extraction.sh`'e `pgettext("ctx", "msgid")` deseni.
Run: `make pot && po/check-extraction.sh`
Expected: hata yok; `grep -c 'msgid "Not planned"' po/ubikit.pot` → 0; `grep -c 'msgctxt "tool"' po/ubikit.pot` → 1.

- [ ] **Step 2: Türkçe çeviri**

`msgmerge --update po/tr.po po/ubikit.pot`; her yeni msgid'e spec'in Türkçesi (§15.2–15.5 tabloları, §17 terim sözlüğü, planın "İngilizce kaynak metinleri" tablosu, §3 katalog ad/açıklamaları); çoğul biçimler `msgstr[0]` (Türkçe tek biçim); bulanık girdi kalmaz; silinen msgid'ler (`Not planned`, `Not available on Ubuntu`, eski katalog açıklamaları) `#~` olarak bile tutulmaz.
Run: `make check-po`
Expected: `tr: N translated messages.` — "untranslated"/"fuzzy" yok.

- [ ] **Step 3: Makefile ve paketleme**

Interfaces'teki değişiklikler. Run: `sh -n packaging/install.sh && sh -n packaging/uninstall.sh && bash -n tests/tools/fixtures.sh && make deb`
Expected: sözdizimi temiz; `cargo deb` paket üretir; `dpkg-deb -c target/debian/ubikit_*.deb | grep -E "ubikit-scratchpad|Scratchpad.service|ubikit-scratchpad-symbolic"` üç satır; `dpkg-deb -f target/debian/ubikit_*.deb Depends` B1 sonucuna göre `libgtksourceview-5-0` içerir/içermez.

- [ ] **Step 4: Tam denetim**

Run: `make check`
Expected: lint (fmt, clippy `-D warnings`, eslint), `cargo test --workspace`, D-Bus testleri (`dbus_tools` dahil), `make test-extension`, `make test-python`, `make check-po` — hepsi geçer, uyarı yok; `git status` yalnızca bu görevin dosyalarını gösterir.

- [ ] **Step 5: Commit**

```bash
git add po/POTFILES po/tr.po po/ubikit.pot po/check-extraction.sh Makefile packaging/install.sh packaging/uninstall.sh \
  packaging/deb-assets.sh crates/ubikitd/Cargo.toml README.md tests/tools/fixtures.sh
git commit -m "chore: translate, package and wire up the Phase 6 tools

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

- [ ] **Step 6: Kabul — hazırlık (koordinatör + kullanıcı, gerçek oturum)**

`. tests/tools/fixtures.sh && ubk_dconf_snapshot && ubk_notes_backup`; `gio info -a trash::item-count trash:///` değeri kayda. **(elle)** kullanıcı kendi Çöpünü boşaltır (ya da `ubk_trash_seed` adımlarını atlamayı seçer). `make install` + kullanıcı oturumu yeniler (eklentinin yeni sürümü için).

- [ ] **Step 7: Kabul — §23 maddeleri 1–20**

§23'teki her madde sırayla; "(elle)" ve "(göz)" adımları kullanıcı yapar/bakar, ajan/koordinatör komut çıktısını ölçer (`ubk_invoke`, `ubk_state`, `jq`, `stat -c %a`, `gsettings get`, `dbus-monitor --session "sender='io.github.furkan.Ubikit1'"`, `pidstat -p $(pgrep -x ubikitd) 60 1`, `journalctl --user -b _COMM=gnome-shell`). Her madde için sonuç (✓/✗ + kanıt satırı) `.superpowers/sdd/phase6-acceptance.md`'ye. Başarısız madde → koordinatör bir düzeltme görevi açar (sahibi görev numarasıyla), bu görev tamamlanmış sayılmaz.

- [ ] **Step 8: Kabul — geri yükleme (madde 21)**

`ubk_dconf_restore && ubk_notes_restore` (`ubk_dconf_restore` `/io/github/furkan/Ubikit/`, `/org/gnome/shell/`, `/org/gtk/gtk4/settings/file-chooser/`, `/org/gtk/settings/file-chooser/` dökümlerini anlık görüntüyle `cmp` eder); `gio info -a trash::item-count trash:///` kabul öncesiyle aynı.
Expected: `cmp` çıktısı yok; çöp sayısı aynı. Sonuç kabul kaydına.

---

## Görev bağımlılıkları ve paralellik

Aynı anda **en çok 3 alt ajan** (kapı şeridi dahil). Dalgalar spec §22'dir; her dalga ilgili crate'lerin testleri ve
`make test-extension` temizken kapanır (`make check` yalnızca Görev 24'te, `po/` nedeniyle). Şerit içi görevler sırayla
koşar; şeritler arası sıra "Önce bitmesi gerekenler" sütunudur.

| Görev | Başlık | Dalga / şerit | Önce bitmesi gerekenler | Yürüten |
|---|---|---|---|---|
| 1 | G1 prototip kapısı (tuş kapsamı) | 6.0 / A | — | ajan (Part A) + koordinatör/kullanıcı (Part B) |
| 2 | G2 prototip kapısı (tıklama engeli) | 6.0 / A | 1 | ajan + koordinatör/kullanıcı |
| 3 | Katalog görünürlüğü + dört girdi | 6.0 / B | — | ajan |
| 4 | GSettings şemaları | 6.0 / B | 3 (`transfer.rs`) | ajan |
| 5 | Masaüstü portları | 6.0 / C | 3 (`dbus_clipboard.rs`) | ajan |
| 6 | Ortak modal yüzey + hızlı pencere | 6.1 / A | — | ajan |
| 7 | Temizleme çekirdeği + daemon | 6.1 / B | 1, 2, 4, 5 | ajan |
| 8 | Eklenti temizleme modu + kart | 6.1 / A | 1, 2, 6, 7 | ajan |
| 9 | Ayarlar: Temizleme Modu | 6.1 / C | 1, 2, 4, 7 (sabitler) | ajan |
| 10 | Hızlı eylemler çekirdeği + daemon | 6.2 / B | 4, 5 | ajan |
| 11 | Eklenti TogglesView + Kontroller | 6.2 / A | 8 (`tool-cards.js`), 10 | ajan |
| 12 | Ayarlar: Hızlı Eylemler | 6.2 / C | 4, 9 (ayarlar şeridi), 10 | ajan |
| 13 | B1 + `ubikit-scratchpad` iskeleti | 6.3 / tek | (kullanıcı: `libgtksourceview-5-dev`) | ajan |
| 14 | Karalama çekirdeği: belge, temizleme, kalıcılık | 6.3 / B | 4, 13 | ajan |
| 15 | Karalama çekirdeği: işaretler, Markdown | 6.3 / B | 14 | ajan |
| 16 | Karalama daemon deposu | 6.3 / B | 5, 15 | ajan |
| 17 | `ubikit-scratchpad` uygulaması | 6.3 / A | 13, 15 (16'nın D-Bus sözleşmesi spec §13.4'ten; duman denemesi 16'dan sonra) | ajan |
| 18 | Eklenti karalama yerleşimi + kart + kısayol | 6.3 / C | 6, 8, 16 | ajan |
| 19 | Ayarlar: Karalama Defteri | 6.3 / C | 4, 12 | ajan |
| 20 | Hızlı panel çekirdeği + daemon | 6.4 / B | 3, 4 | ajan |
| 21 | Ayarlar: Hızlı Panel | 6.4 / C | 19 | ajan |
| 22 | Eklenti hızlı panel modeli + denetleyici | 6.4 / A | 6 (durum sözleşmesi spec §13.1'den) | ajan |
| 23 | Eklenti hızlı panel görünümü + kısayol + kart | 6.4 / A | 8, 11, 18, 22 | ajan |
| 24 | Kapanış ve kabul | 6.5 / tek | hepsi | ajan (1–5) + koordinatör/kullanıcı (6–8) |

**Önerilen sıra (her satırda en çok 3 eşzamanlı):**
6.0: T1 ∥ T3 → T2 ∥ T4 ∥ T5. 6.1: T6 ∥ T7 → T8 ∥ T9. 6.2: T10 → T11 ∥ T12. 6.3: T13 (tek başına) → T14 ∥ T19 →
T15 → T16 ∥ T17 → T18. 6.4: T20 ∥ T21 ∥ T22 → T23. 6.5: T24.
Kapı görevlerinin Part B'si (gerçek oturum, kullanıcı oturumu kapatıp açar) şerit A'yı bekletir; Part A biter bitmez
B/C şeritleri sürer. G1 "1, 2, 5 ya da 6 başarısız" çıkarsa 6.1 dalgası başlamaz, kullanıcıya dönülür; diğer dalgalar
(6.2–6.4) temizleme modundan bağımsızdır, ancak Görev 11 `tool-cards.js`'i Görev 8'den aldığından o durumda taşıma
Görev 11'e geçer (koordinatör kararı).

**Ayarlar şeridi kuralı:** `crates/ubikit-settings/src/{main,client,window,search}.rs` her ayarlar görevinde (9, 12, 19,
21) yalnızca kendi bloğuyla değişir ve bu dört görevden **aynı anda en çok biri** çalışır. Görev 3'ün `client.rs`/`hub.rs`/
`labels.rs`/`search.rs` (yalnızca test) değişikliği 6.0'da tek başınadır.

**Dosya sahipliği (paylaşılan dosyalar tek sahipli; sıralı sahipler soldan sağa):**

- `crates/ubikit-core/src/catalog.rs`, `presets.rs`, `runtime.rs`, `crates/ubikitd/tests/dbus_api.rs`, `extension/…/panel/model.js` (`visibleFeatures`) → Görev 3. `panel/model.js` → 3 → 18 (`KEYBINDINGS`) → 23.
- `crates/ubikit-core/src/transfer.rs` → 3 (test) → 4 (sayılar). `settings.rs`, `data/…gschema.xml`, `tests/schema_xml.rs` → 4.
- `crates/ubikit-core/src/lib.rs` → 1 (`cleaning`) → 10 (`toggles`) → 14 (`scratchpad`) → 20 (`quick_launcher`). `cleaning.rs` → 1 → 2 → 7 (1/2'nin sabitlerini değiştirmez).
- `crates/ubikitd/src/desktop/*` → 5 (trait imzaları sonradan **değişmez**; gerekirse rapor edilir, koordinatör karar verir). `features/shelf.rs` → 5 (yalnızca `activate`). `features/mod.rs` → 7 → 10 → 16 → 20. `metrics/hub.rs`, `features/monitor_disk.rs` → 10.
- `crates/ubikitd/tests/dbus_clipboard.rs` → 3 → 5. `crates/ubikitd/tests/dbus_tools.rs` → 3 (oluşturur) → 7 → 10 → 16 → 20 (her biri yalnızca kendi testleri; 20, 16'nın toplu testine `quick_launcher` alanlarını ekler).
- `crates/ubikit-settings/src/{main,client,window,search}.rs` → 3 (client/search testleri) → 9 → 12 → 19 → 21. `monitor/features.rs` → 12. `{mic_mute,output_switcher,clipboard_history,paste_plain,shelf}.rs` `OTHERS` → 19 → 21; `scratchpad.rs` → 19 → 21 (`OTHERS`).
- Kök `Cargo.toml` → 13. `Cargo.lock` → 13 → 17. `crates/ubikit-scratchpad/**` → 13 (iskelet) → 17. `crates/ubikitd/Cargo.toml` → 24.
- `extension/…/ui/*` → 6. `history/quick-window.js` → 6. `tests/extension/harness.js` → 6 (sonraki görevler yalnızca kullanır; ek sahte gerekiyorsa kendi test dosyasında tanımlar).
- `extension/…/cleaning/capabilities.js` → 1 → 2 (başka görev değiştirmez). `cleaning/{unlock,cleaning-mode,overlay}.js` → 8. `cleaning/shell-env.js` → 8 → 23 (yalnızca `closeUbikitSurfaces` satırı).
- `extension/…/panel/tool-cards.js` → 8 (oluşturur) → 11 → 18 → 23. `panel/indicator.js` → 3 → 8 → 11 → 23 (yalnızca `DURATIONS` dışa aktarımı). `panel/tools-model.js` → 8. `extension.js` → 8 → 18 → 23. `shortcuts.js` → 18 → 23. `stylesheet.css` → 8 → 11 → 18 → 23 (her biri yalnızca kendi seçici bloğu). `icons/*` → oluşturan görev.
- `tests/vectors/cleaning-unlock.json` → 7; `launcher-grid.json` → 22; `scratchpad-marks.json` → 15 (tüketenler değiştirmez). `tests/extension/tools-model.test.js` → 8 → 18 → 23; `shortcuts.test.js` → 18 → 23; `run.js` → 3.
- `docs/superpowers/specs/2026-10-28-ubikit-asama6-gunluk-araclar-design.md` → 1 (G1 satırları), 2 (G2), 13 (B1); başka görev spec'i değiştirmez.
- `tools/proto/**` → 1 (2 ve 13 yalnızca çalıştırır).
- `po/`, `Makefile`, `packaging/`, `README.md`, `tests/tools/fixtures.sh` → yalnızca Görev 24.

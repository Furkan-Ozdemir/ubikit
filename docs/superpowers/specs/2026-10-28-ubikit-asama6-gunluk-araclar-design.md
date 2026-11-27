# Ubikit — Aşama 6 (Günlük araçlar) Tasarımı

- **Tarih:** 2026-10-28
- **Durum:** Onaylandı (kapsam ve ürün kararları kullanıcı tarafından 2026-10-28'de verildi; kararlar §25'te)
- **Önceki aşamalar:** [Aşama 0](2026-10-12-ubikit-asama0-design.md), [Aşama 1](2026-10-13-ubikit-asama1-ses-design.md),
  [Aşama 2](2026-10-13-ubikit-asama2-sistem-design.md), [Aşama 5](2026-10-14-ubikit-asama5-pano-dosyalar-design.md) —
  mimari, tek yazar kuralı, D-Bus API'si (`Invoke`/`GetState`, `FeatureStateChanged`), sahnelenmiş `ctx.set`
  yazmaları, `_` önekli iç eylemler, `Testing` nesnesi ve `desk_*` işlemleri, `desktop/` portları + `FakeDesktop`,
  `launcher::spawn_scoped`, `clipboard::persist::read_private`, kısayol yöneticisi (`shortcuts.js`), Araçlar sekmesi
  kart sözleşmesi (`registerToolCard`), `plain::row` yardımcısı, ayar arama dizini (`search.rs`) ve `make check-po`
  aynen geçerlidir; bu doküman yalnızca eklemeleri ve değişiklikleri tanımlar.
- **Davranış kaynağı:** [Vorssaint günlük araçlar araştırması](../../research/vorssaint-daily-tools.md) (Swift
  kaynaklarına atıflarla). Bu dokümanda `R§n` o araştırmanın bölüm numarasıdır.
- **Hedef:** Ubuntu 24.04, GNOME Shell 46.0, Mutter 14, Nautilus 46, GTK 4.14.5, libadwaita 1.5.0, Wayland. Kabul
  makinesinde doğrulananlar: `libgtksourceview-5-0` 5.12.0 **kurulu**, `libgtksourceview-5-dev` **kurulu değil**
  (aday 5.12.0-1build1); `gio info -a trash::item-count trash:///` çalışıyor (gvfs çöp arka ucu var);
  `org.gtk.gtk4.Settings.FileChooser show-hidden` ve `org.gtk.Settings.FileChooser show-hidden` (`b`) mevcut;
  `<Control><Super>v` ve `<Control><Alt><Super>n` hiçbir GNOME tuş bağlama şemasında yok (`<Super><Control>1…9`
  `open-new-window-application-*` için dolu).
- **İlke:** Orijinale en yakın sürüm. Vorssaint'in seçenekleri, varsayılanları, sınırları ve metinleri korunur;
  kullanıcının bilinçli olarak değiştirdiği her şey ve Linux'ta karşılığı olmayan her sapma §25'te tek satır
  gerekçeyle kayıtlıdır.

## 1. Amaç ve kapsam

Aşama 6, `tools` grubundaki dört özelliği kurulabilir hâle getirir:

| Katalog id | Vorssaint id | Ne yapar |
|---|---|---|
| `quick_launcher` | `quickLauncher` | Kısayolla (Ctrl+Super+V) her yerden açılan, kurulu Ubikit araçlarını 3 sütunlu ızgarada toplayan yüzer panel; 1–9 ile doğrudan açma, oklar, düzenleme modu (gizle / geri ekle / sürükleyerek sırala), satır içi seçenek kartları, bazı araçları panelin içinde barındırma |
| `quick_toggles` | `quickToggles` | GNOME Hızlı Ayarlar'da **olmayan** üç tek tık eylem: Çöpü boşalt (onaylı), Tüm diskleri çıkar, Gizli dosyaları göster/gizle |
| `cleaning_mode` | `cleaningMode` | Klavyeyi (medya/ses/parlaklık tuşları dahil) Shell modal kapmasıyla kilitler; tam siyah ekran ya da "Ekranı görünür tut" (ekran görünür, tıklamalar engelli); "Kilidi aç" düğmesi, Esc×5 ve güvenlik amaçlı süreli otomatik açılma |
| `scratchpad` | `scratchpad` | Ayrı GTK4 penceresinde (`ubikit-scratchpad`, D-Bus etkinleştirmeli) en çok 12 sekmeli, kendiliğinden kaydedilen düz metin + Markdown işaretli not defteri; isteğe bağlı kendiliğinden temizleme |

Ayrıca bu aşamada: **yol haritası ve katalog görünürlüğü değişikliği** (§2: Aşama 3 bırakıldı, Dynamic Island
kaldırıldı; Aşama 6'nın üç özelliği yapılmayacak; desteklenmeyen girdiler de gizlenir), iki **prototip kapısı** ve bir derleme kontrolü (§4),
Shell eklentisinde ortak **modal yüzey** modülü (§6), yeni `ubikit-scratchpad` ikilisi ve ayarlar uygulamasında dört
sayfa.

### Kapsam dışı (Aşama 6)

- **`radial_menu`, `command_bar`, `wallpaper`:** kullanıcı kararıyla yapılmayacak (§2). Kimlikleri katalogda
  saklıdır ama hiçbir kullanıcı yüzeyinde görünmez.
- **Aşama 3 (Pencereler)** özelliklerinin tamamı (§2). Dynamic Island (eski Aşama 10, `island*`) yol haritasından
  tamamen kaldırıldı (§2).
- `quick_toggles` için Vorssaint'in GNOME'da zaten bulunan ya da kullanıcının istemediği eylemleri: Karanlık/açık mod,
  Klavye ışığı, Mikrofonu sustur (Aşama 1 `mic_mute` var), Ekranı kilitle, Ekranı kapat, Ekran koruyucu, Masaüstü
  simgeleri (ding eklentisini kapatıp açmak), Gece ışığı, Rahatsız etmeyin, Wi-Fi, Bluetooth (R§11.3, D3). GNOME Hızlı
  Ayarlar menüsüne ayrı bir "Ubikit" düğmesi eklenmez (D4).
- `quick_launcher`'da Vorssaint'in Island içinde açılma dalı (R§0.7) ve Vorssaint'te panel içinde barındırılan ama
  Ubikit'te henüz olmayan araçlar (Homebrew/paket yöneticisi, medya, kaldırıcı, temizleyici; Aşama 7/8 geldikçe
  katılır, §7.2).
- `cleaning_mode` için Ctrl+Alt+F1…F12 (VT değiştirme) ve güç düğmesinin engellenmesi: Shell bunları göremez; dürüst
  not gösterilir, `power-button-action`'a dokunulmaz (§9.6, D12).
- `scratchpad` için zengin metin, eşzamanlı çok pencere, bulut/eşitleme, ayar dışa aktarımına not içeriğinin
  katılması (D18) ve arka planın bulanıklaştırılması (GNOME 46'da istemciye açık değil).
- GNOME dışı masaüstleri; X11 oturumu (en iyi çaba, test edilmez).

## 2. Yol haritası ve katalog görünürlüğü değişikliği

**Karar (2026-10-28):** Aşama 3 (Pencereler) yapılmayacak; Aşama 6'da yalnızca bu
dört özellik yapılır (`radial_menu`, `command_bar`, `wallpaper` yapılmayacak). Uygulama sırası **6 → 7 → 8 → 9** olur.
Aşama 0 spec'inin §3'üne aynı commit'te tek satırlık karar notu eklenir.

**Karar (2026-11-27):** Dynamic Island (eski Aşama 10, `island*`) tamamen kaldırıldı: `dynamic_island` grubu ve 13
girdisi katalogdan silinir, kimlikler emekliye ayrılır (`RETIRED_IDS`, §2.2) ve yeniden kullanılmaz. Bu kimlikleri
anan bir dışa aktarım dosyası hatasız içe aktarılır, kimlik `skipped`'e düşer (§2.3).

**Görünürlük kuralı (kullanıcı kararı, Aşama 5 §2'deki "Planlanmadı" rozetinin yerine geçer):** planlanmayan ve
Ubuntu'da desteklenmeyen hiçbir katalog girdisi kullanıcıya **hiçbir yerde** gösterilmez: Özellik Merkezi, ayar
araması, sihirbaz, ön ayarlar, üst bar paneli, eklenti, hızlı panel. Girdiler katalogda **saklı kimlik** olarak kalır
(ID'ler kalıcıdır, asla yeniden kullanılmaz/adlandırılmaz, Aşama 0 §4) ve ayar içe aktarımında hata üretmez.

### 2.1 Gizlenen girdiler (27)

| Neden | Girdiler |
|---|---|
| Aşama 3 bırakıldı (8) | `switcher`, `dock_preview`, `dock_click`, `window_maximizer`, `window_layout`, `auto_quit`, `spaces_order`, `quit_window_protection` |
| Aşama 4 bırakıldı (13, Aşama 5 §2) | `scroll_inverter`, `scroll_horizontal`, `focus_follows_mouse`, `smooth_scroll`, `linear_scroll`, `mouse_acceleration`, `mouse_navigation`, `mouse_button_shortcuts`, `middle_click`, `mouse_click_debounce`, `keyboard_debounce`, `text_snippets`, `super_key` |
| Aşama 6'dan çıkarıldı (3) | `radial_menu`, `command_bar`, `wallpaper` |
| `support = none` (3 ek; `window_maximizer`, `spaces_order` zaten Aşama 3'te) | `nautilus_rename`, `music_block`, `extra_brightness` |

Kalan **37** girdi görünür (katalogda toplam 64 girdi). `windows_dock` ve `mouse_keyboard` gruplarında görünür girdi
kalmaz; bu gruplar da gösterilmez.

### 2.2 Çekirdek (`ubikit-core::catalog`)

```rust
/// Roadmap phases the user decided not to build (Phase 5 spec §2, Phase 6 spec §2).
pub const DROPPED_PHASES: &[u8] = &[3, 4];
/// Single features dropped from a phase that is still built (Phase 6 spec §2).
pub const DROPPED_IDS: &[&str] = &["radial_menu", "command_bar", "wallpaper"];
/// Ids removed from the catalog for good (Dynamic Island, the old Phase 10,
/// removed 2026-11-27). Settings may still name them; they are never reused.
pub const RETIRED_IDS: &[&str] = &["island", "island_calendar", /* … 13 island* ids */ "island_mascot"];

impl Entry {
    /// Still on the roadmap: neither its phase nor the feature itself was dropped.
    pub fn planned(&self) -> bool { !DROPPED_PHASES.contains(&self.phase) && !DROPPED_IDS.contains(&self.id) }
    /// Shown to the user anywhere: planned and supported on Ubuntu.
    pub fn visible(&self) -> bool { self.planned() && self.support != Support::None }
}

/// The entries every user-facing surface lists, in catalog order.
pub fn visible() -> impl Iterator<Item = &'static Entry> { CATALOG.iter().filter(|e| e.visible()) }
```

- `catalog::find(id)` saklı kimlikleri de bulmaya devam eder (iç kullanım, içe aktarma, testler).
- Yeni katalog testi `hidden_entries_are_reserved` (eski `phase_four_is_not_planned`'ın yerine): §2.1 tablosundaki
  27 kimlik tam olarak `!visible()` olanlardır; hepsi `implemented = false`; görünür girdi sayısı 37; hiçbir ön ayar
  görünmeyen bir girdi içermez; `DROPPED_PHASES == [3, 4]`. `dynamic_island_is_the_last_phase` kaldırılır; yerine
  `retired_ids_are_never_reused`: `RETIRED_IDS` 13 `island*` kimliğidir ve hiçbir katalog girdisi bunlardan birini
  kullanmaz.

### 2.3 `GetCatalog` (D1)

- `Runtime::catalog_json` yalnızca `visible()` girdilerini `features` dizisine koyar; `groups` dizisi yalnızca en az bir
  görünür girdisi olan grupları içerir. **API sürümü 1 kalır:** girdilerin çıkması geriye uyumludur (istemciler
  özellikleri kimlikle arar ve bilinmeyeni yok sayar). `planned` alanı korunur ve döndürülen her girdide `true`'dur
  (Aşama 5 istemcileri için).
- `SetInstalled`/`SetEnabled`/`Invoke` saklı bir kimlikle çağrılırsa bugünkü gibi `NotImplemented` döner
  (`UnknownFeature` değil: kimlik bilinir ama sunulmaz). Emekli kimlikler (`RETIRED_IDS`) katalogda yoktur; onlarla
  çağrı, bilinmeyen her kimlik gibi `UnknownFeature` döner.
- **İçe aktarma:** `transfer::plan_import` saklı kimlikleri `installed-features` listesinden bugünkü gibi
  `skipped`'e (`installed-features:<id>`) alır; hata yok. Saklı özelliklerin GSettings şeması yoktur, dolayısıyla
  başka anahtar etkilenmez. Test: `reserved_ids_are_skipped_on_import` (`window_layout`, `wallpaper`, `nautilus_rename`
  ve emekli `island` → `skipped`, `Ok`; emekli özelliğin kendi anahtarı `io.github.furkan.Ubikit.island/enabled` da
  bilinmeyen anahtar olarak `skipped`).
- **Ön ayarlar:** `windows` ön ayarının dört özelliği de Aşama 3'tür; ön ayar `PRESETS`'ten **kaldırılır** (kalanlar:
  `essential`, `battery`). Kök şemadaki `last-preset = 'windows'` değeri geçerli kalır ve zararsızdır:
  `preset_offer::pending_offer` bilinmeyen ön ayarda zaten boş döner; sihirbaz yalnızca katalogdaki ön ayarları
  gösterir. `presets_reference_existing_features` → `presets_reference_visible_features` (2 ön ayar, her özellik
  `visible()`).

### 2.4 İstemciler

- **Ayarlar (`ubikit-settings`):** `client::Catalog::parse` savunma olarak `planned == false` ya da `support ==
  "none"` girdileri atar (eski/yeni sürüm karışımına karşı). `hub.rs`'te `Availability::Unsupported` ve
  `Availability::NotPlanned` dalları, `labels::unplanned()` ("Not planned") ve "Not available on Ubuntu" rozeti
  **silinir**; `availability()` yalnızca `Installable` / `ComingSoon(phase)` döndürür. Test
  `rows_show_install_coming_soon_not_planned_or_unsupported` → `rows_show_install_or_coming_soon`. Kullanılmayan
  msgid'ler `po/`dan düşer. Arama (`search::items`), sihirbaz, ön ayar teklifi ve kenar çubuğu katalogdan beslendiği
  için ek değişiklik gerekmez; `items_cover_pages_hub_features_and_rows_of_shown_pages` testine "gizli kimlik
  sonuçta yok" denetimi eklenir.
- **Eklenti:** `panel/model.js::buildPanelModel` ve tüm `catalog.features` tüketicileri ortak `visibleFeatures(catalog)`
  süzgecinden geçer (`f.planned !== false && f.support !== 'none'`); gjs testi eski biçimli katalogla bunu doğrular.
- `nautilus_cut_paste` sayfasındaki `nautilus-rename-note` bilgi satırı ("Dosyalar zaten F2 ile yeniden adlandırır.")
  kalır: bir katalog girdisi değil, sayfa içi bilgidir.
- Saklı girdilerin ad/açıklama msgid'leri `catalog.rs`'te `n_()` ile kalır ve çevrili kalır (`make check-po`
  eksiksizlik kuralı; ileride yeniden planlanırsa hazır olsunlar).

## 3. Katalog değişiklikleri

ID'ler değişmez. Ad/açıklamalar Vorssaint hub metinlerine (R§9, R§10) hizalanır; katalog adları mevcut katalog
gibi Başlık Düzenindedir (D21):

| id | `side` | `energy` | `permissions` | `support` | `panel_tab` | Ad (en / tr) | Açıklama (en / tr) | `implemented` |
|---|---|---|---|---|---|---|---|---|
| `quick_launcher` | **both** (shell idi) | idle | — | full | tools | Quick Panel / Hızlı Panel | A floating panel with your favorite tools, summoned by a shortcut from anywhere. / En sevdiğiniz araçları toplayan, her yerden kısayolla açılan yüzen bir panel. | **true** |
| `quick_toggles` | both | idle | — | **partial** (full idi) | controls | Quick Toggles / Hızlı Eylemler | One-click actions like emptying the Trash and ejecting disks. / Çöpü boşaltma ve diskleri çıkarma gibi tek tıklık eylemler. | **true** |
| `cleaning_mode` | **both** (shell idi) | idle | — | full | tools | Cleaning Mode / Temizleme Modu | Locks the keyboard so you can clean safely. / Güvenle temizleyebilmeniz için klavyeyi kilitler. | **true** |
| `scratchpad` | both | idle | — | full | tools | Scratchpad / Karalama Defteri | Floating pads for short-lived notes. / Kısa ömürlü notlar için yüzen defterler. | **true** |

- `quick_launcher` ve `cleaning_mode` → `both`: arayüz Shell'de, tercihleri ve durumları daemon'da (her uygulanmış
  özelliğin bir daemon `Feature`'ı olur; eklenti ayar okumaz, Aşama 0 §2, Aşama 5 §3).
- `quick_toggles` → `partial`: Vorssaint'in on eyleminden yalnızca üçü (GNOME'da olmayanlar) taşınır.
- `energy = idle` dördü için de doğrudur: hiçbiri boşta izleyici, zamanlayıcı ya da yoklama tutmaz (R§0.1, §20).
  `cleaning_mode` yalnızca kilit açıkken tuş olaylarını alır; kilit geçicidir.
- Hiçbiri izin rozeti almaz (Erişilebilirlik ve Finder Otomasyonu'nun Linux karşılığı yok; R§9).
- **Ön ayarlar değişmez** (§2.3 dışında): dört özellik `essential`'a eklenmez; kullanıcı açıkça kurar (D22).
- Katalog testleri: `implemented_set_matches_phase_five` → `implemented_set_matches_phase_six` (Aşama 5 kümesi +
  dört özellik); `tools_entries_match_phase_six` (yukarıdaki tablo: taraf, enerji, sekme, destek, izin, `visible()`).

## 4. Prototip kapıları ve derleme kontrolü

Yalnızca gerçek bilinmeyenler kapıyla kapatılır; Aşama 5'te kanıtlanmış desenler (modal St yüzey, D-Bus
etkinleştirmeli GTK4 penceresi + Shell konumlandırması, `trash:///`, GSettings yazımı) kapı değildir. Prototipler
`tools/proto/` altında kalır ve `make install` ile kurulmaz. Önce yalıtılmış iç içe/başsız kabukta (özel veriyolu,
geçici HOME/XDG, `GSETTINGS_BACKEND=keyfile`, Mutter RemoteDesktop ile sanal klavye/işaretçi; Aşama 5 G1/G2 düzeni),
sonra gerçek oturumda (dconf anlık görüntüsüyle, §23) çalıştırılır. Fiziksel tuş gerektiren ölçütler **(elle)**
işaretlidir: kullanıcı basar, ajan sonucu ölçer. Her kapının sonucu kapı görevinin commit'inde bu bölüme ve §25'e tek
satırla yazılır ("G1 sonucu: başarılı/başarısız — kanıt: …").

### 4.1 G1 — `Shell.ActionMode.NONE` modal kapmasının tuş kapsamı (`cleaning_mode` bölümünün ilk görevi)

Prototip: `tools/proto/cleaning-grab@ubikit/` geçici eklentisi; tam ekran tepkili `St.Widget` (`Main.uiGroup`'ta,
her monitörü kaplar) + `Main.pushModal(actor, {actionMode: Shell.ActionMode.NONE})`, 60 s sonra kendiliğinden
`popModal` (deney sırasında kilit içinde kalınmasın diye), alınan her `key-press-event`'i `keyval`, `FLAG_REPEATED` ve
zaman damgasıyla günlüğe yazar (içerik değil, tuş adı; deney verisi).

**Geçme ölçütleri (hepsi):**

1. `grab.get_seat_state() & Clutter.GrabState.KEYBOARD` sıfırdan farklı; odaktaki Wayland (gnome-text-editor) ve
   XWayland (Google Chrome) penceresine 30 karakter yazılırken hiçbiri ulaşmaz.
2. Super (`overlay-key`), Alt+Tab, Super+L, Ctrl+Alt+T, PrtSc, Ctrl+Alt+Del (gsd `logout`), Ubikit kısayolları
   (Super+V, Ctrl+Alt+Super+M) hiçbir şey yapmaz; genel bakış açılmaz.
3. **(elle)** XF86AudioRaiseVolume/LowerVolume/Mute, XF86MonBrightnessUp/Down, XF86AudioPlay/Next ve klavye arka ışık
   tuşu durum değiştirmez (`wpctl get-volume @DEFAULT_AUDIO_SINK@`, `gdbus call … org.gnome.SettingsDaemon.Power.Screen`
   parlaklığı ve MPRIS `PlaybackStatus` önce/sonra aynı); OSD görünmez.
4. **(elle)** 3/4 parmak dokunmatik yüzey jestleri çalışma alanı değiştirmez ve genel bakışı açmaz.
5. Basılı tutulan Esc'in ikinci ve sonraki olaylarında `event.get_flags() & Clutter.EventFlags.FLAG_REPEATED` dolu;
   değiştirici tuşlar (`Shift_L`, `Control_L`, `Super_L`) `key-press-event` olarak gelir.
6. `popModal`'dan sonra klavye odağı önceki pencereye döner ve yazma normal sürer; 20 kapma/bırakma döngüsünde
   `journalctl --user -b _COMM=gnome-shell` yeni hata göstermez.

**Sonuçlar:**

| Sonuç | Uygulama |
|---|---|
| Hepsi geçti (S) | §9 olduğu gibi; ayar sayfasında yalnızca VT/güç düğmesi notu |
| Yalnız 3 başarısız (medya/ses/parlaklık tuşları gsd'ye ulaşıyor) | **Yedek A:** kilit süresince Shell'in gsd'ye `AcceleratorActivated` ileten yöntemi (GNOME 46 `ui/shellDBus.js` `GnomeShell._emitAcceleratorActivated`) eklentinin enjeksiyon yardımcısıyla sarılır ve kilit açıkken sinyal düşürülür; kilit kapanınca/`disable()`'da geri alınır. Prototip aynı görevde yedeği de ölçer (ölçüt 3 tekrar). **Yedek B** (A da yetmezse): bu tuşlar engellenmez; ayar sayfasında ve kaplamada dürüst not "Ses, parlaklık ve medya tuşları kilitliyken de çalışır." (`MEDIA_KEYS_BLOCKED = false`) |
| 4 başarısız | Jestler bilinen fark olarak yazılır (kaplama zaten tıklamayı engeller; jest yalnız çalışma alanını değiştirir); `cleaning/cleaning-mode.js` `Main.wm` jest izleyicilerini (`_workspaceAnimation`/`SwipeTracker`) kilit süresince `enabled = false` yapmayı dener |
| 1, 2, 5 veya 6 başarısız | Özellik bu tasarımla yapılamaz; kapı görevi durur ve kullanıcıya döner (yedek yok; Shell dışı klavye kilidi Aşama 4 ile bırakılan evdev yolu demektir) |

Sonuç `extension/…/cleaning/capabilities.js` içinde `export const MEDIA_KEYS_BLOCKED = true|false` ve
`export const MEDIA_KEYS_VIA_INJECTION = true|false` sabitleriyle kodlanır; durum JSON'u bunları yansıtmaz (eklenti
sabiti), ayar sayfası metni aynı görevde sabit metin olarak seçilir.

G1 sonucu: başarılı — kanıt: Part A (yalıtılmış başsız kabuk, Mutter RemoteDesktop sanal girdi, kilitsiz pozitif kontrollerle) ve Part B (gerçek oturum, fiziksel aygıtlar, 2026-11-27) ayrı ayrı; 1 `Lock black` → `seat_state` 3 (KEYBOARD dolu); Part A'da gnome-text-editor ve Chrome'a (XWayland) 30 karakter ulaşmadı (ekran görüntüleri özdeş); Part B'de fiziksel klavyeyle basılan 159 tuş proba geldi, kullanıcıya göre hiçbir yere yazılmadı; 2 Part A'da Super, Alt+Tab, PrtSc, Super+L, Super+V, Ctrl+Alt+Super+M, Ctrl+Alt+T ve Ctrl+Alt+Del etkisiz (genel bakış, ekran görüntüsü arayüzü, kilit ekranı, odak değişimi yok; gsd ve Ubikit işleyicileri yalıtılmış kabukta yoktur); Part B'de kullanıcıya göre hiçbir uygulama, genel bakış, ekran görüntüsü, terminal, kilit ekranı ya da pano geçmişi açılmadı (gsd/Ubikit akordları olaylarda görünmüyor); 3 Part B'de AudioRaiseVolume/LowerVolume/Mute/Play proba geldi, ses 0.48 → 0.48, ekran parlaklığı 20 → 20, klavye ışığı 100 → 100, MPRIS `Playing` ve başlık aynı, `accelerator-activated … locked=true` satırı yok (AudioNext, parlaklık ve arka ışık tuşları olaylarda yok; onların dayanağı GNOME 46 `_filterKeybinding`'in NONE kipinde her bağlamayı süzmesi ve değişmeyen değerler); 4 kullanıcı kararı, ölçülmedi (`GESTURES_BLOCKED = true`; `SwipeTracker` NONE kipinde jest başlatmaz); 5 basılı Esc'te ilk olay `repeated: false`, sonrakiler `true` (A ve B), Shift/Ctrl/Alt/Super_R geldi; tek başına ya da akordu başlatan Super_L Part A'da mutter'ın overlay-key işlenmesince yutuldu, Part B'deki tek Super_L bir akordun içinde (tek basış gözlenmedi); 6 Part A'da `popModal` sonrası odak aynı pencerede ve yazma sürdü, `Cycle 20` → 20, `JS ERROR` 0 → 0; Part B'de `Cycle 20` → 20, `JS ERROR` 0 → 0; dconf dört dizin her iki parçada özdeş. Sonuç: `MEDIA_KEYS_BLOCKED = true`, `MEDIA_KEYS_VIA_INJECTION = false`; kabule (Görev 24) taşındı: tek Super basışı, Ctrl+Alt+T, Ctrl+Alt+Super+M, Ctrl+Alt+Del, AudioNext/parlaklık/arka ışık tuşları.

### 4.2 G2 — "Ekranı görünür tut": ekran görünürken tıklamaların engellenmesi (G1'den hemen sonra)

Prototip G1 eklentisinin ikinci kipi: kaplama saydam (`background-color: rgba(0,0,0,0.01)`; opaklığı 0 olan aktör
Clutter'da seçilmez, bu yüzden tam saydam yapılmaz), sağ üstte küçük HUD + "Kilidi aç" düğmesi.

**Geçme ölçütleri (hepsi):**

1. Sanal işaretçiyle gnome-text-editor (Wayland), Nautilus (Wayland) ve Google Chrome (XWayland) pencerelerine sol tık,
   sağ tık, çift tık, sürükleme ve tekerlek kaydırma hiçbir etki üretmez (metin imleci yerinde, seçim yok, kaydırma
   konumu aynı, bağlam menüsü yok).
2. Üst bar, Ubikit menüsü, bildirim baloncukları ve dock (Ubuntu Dock) tıklamaya tepki vermez.
3. HUD'daki "Kilidi aç" düğmesi tıklamayla çalışır; işaretçi hareket eder ve imleç görünür kalır.
4. Kaplama ekranın içeriğini değiştirmez (göz: video oynamaya devam eder, pencereler görünür).
5. **(elle)** Gerçek oturumda fiziksel fare/dokunmatik yüzey ile 1–3 tekrarlanır.

**Sonuçlar:** Başarılı → §9.3 olduğu gibi. Başarısız (herhangi bir tıklama/kaydırma bir pencereye ulaşıyor) →
**yedek:** `keep-screen-visible` anahtarı şemada kalır ama ayarlarda gösterilmez ve etkisizdir (durumda
`keep_screen_visible: false` yayınlanır); kaplama her zaman tam siyahtır (siyah kipte de tıklama engeli aynı kapmaya
dayanır, bu yüzden siyah kip ölçüt 1'i ayrıca geçmelidir — geçmezse G1'in "1, 2, 5 veya 6 başarısız" satırı
uygulanır: kapı görevi durur ve kullanıcıya dönülür).
Ayarlarda dürüst not: "GNOME 46'da ekran görünürken tıklamalar güvenle engellenemiyor; ekran temizlik sırasında
kararır." Sonuç `capabilities.js` `VISIBLE_MODE = true|false` ile kodlanır; aynı değer Rust'ta
`ubikit_core::cleaning::VISIBLE_MODE` sabitidir (daemon `keep_screen_visible`'ı buna göre yayınlar, ayarlar sayfası satırı
buna göre gösterir; ikisinin eşitliği ortak vektörle denetlenir; uygulayıcının kararı, koordinatör onaylı).

G2 sonucu: başarılı — kanıt: Part A (yalıtılmış başsız kabuk, Mutter RemoteDesktop sanal işaretçi, kilitsiz pozitif kontrollerle) ve Part B (gerçek oturum, fiziksel fare/dokunmatik yüzey, 2026-11-27) ayrı ayrı; 1 Part A'da `Lock visible` ve `Lock black` altında gnome-text-editor, Nautilus ve Chrome'a (XWayland) sol/sağ/çift tık, sürükleme ve 5 adım tekerlek kaydırma kaplamaya geldi (`button`/`scroll`), kilit öncesi ve açıldıktan sonraki ekran görüntüleri özdeş (kilitsiz aynı eylemler ekranı değiştirdi); 2 Part A'da üst bar (Etkinlikler, saat, sistem menüsü), kritik bildirim balonu ve kapatma düğmesi, Ubuntu Dock tıklamaları etkisiz (Ubikit göstergesi servis olmadığından yalıtılmış kabukta yoktu); 3 HUD "Kilidi aç" tıklaması kilidi hemen açtı (A ve B); 4 kilit sürerken ekran içeriği ayrıca ölçülmedi (Part A görüntüleri kilit öncesi ile açıldıktan sonrasını karşılaştırır); 5 Part B'de 30 fiziksel tıklama (18 sol, 12 sağ) kaplamaya geldi, kullanıcıya göre hiçbir şey tepki vermedi ("tamamdır çalışıyor"), olaylarda kaydırma yok; dconf dört dizin özdeş. Sonuç: `VISIBLE_MODE = true`; kabule (Görev 24) taşındı: görünür kipte fiziksel tekerlek ve dokunmatik yüzey kaydırması, Ubikit menüsü tıklaması, imlecin görünür kalması, kaplamanın ekranda hiçbir şey değiştirmemesi.

### 4.3 B1 — GtkSourceView 5 bağlaması (`scratchpad` bölümünün ilk görevi, prototip değil derleme kontrolü)

`ubikit-scratchpad` düzenleyicisi GtkSourceView 5'tir (D15). Ubuntu 24.04 paketleri: çalışma zamanı
`libgtksourceview-5-0` (5.12, kurulu), derleme `libgtksourceview-5-dev` (**kullanıcı elle kurar**: `sudo apt install
libgtksourceview-5-dev`; ajanlar sudo çalıştırmaz), dil/şema dosyaları `libgtksourceview-5-common`. Rust bağlaması:
gtk-rs topluluğunun `sourceview5` crate'inin `gtk4 0.11` / `glib 0.22` ile eşleşen sürümü (`v5_12` özelliği).

- **Geçer:** `cargo build -p ubikit-scratchpad` eşleşen `sourceview5` sürümüyle derlenir ve 20 satırlık örnek
  (`sourceview5::View` + `Buffer` + `SearchContext`) iç içe kabukta açılır → §10 olduğu gibi.
- **Geçmez** (eşleşen crate sürümü yok ya da çekirdek sürüm çakışması) → **yedek:** `gtk::TextView` + `gtk::TextBuffer`
  (`enable-undo` GTK 4'te yerleşik), arama `gtk::TextIter::forward_search`/`backward_search` (`CASE_INSENSITIVE`) +
  eşleşmeler için `GtkTextTag` vurgusu; kullanıcıya görünen davranış aynıdır (D15). Sonuç
  `crates/ubikit-scratchpad/Cargo.toml`'daki bağımlılıkla ve §25 satırıyla kaydedilir; `.deb` `depends`'i buna göre
  `libgtksourceview-5-0` içerir ya da içermez (§21).

B1 sonucu: başarılı — kanıt: libgtksourceview-5-dev 5.12.0 (`pkg-config --modversion gtksourceview-5`), `sourceview5 = "0.11.2"` (v5_12, gtk_v4_14; Cargo.lock 0.11.3, tek gtk4 0.11.5 / glib 0.22) iki yolla derlendi (`cargo build -p ubikit-scratchpad` ve `--no-default-features`, clippy `-D warnings` temiz); örnek (`View` + `Buffer` + `SearchContext`) yalıtılmış başsız kabukta (`tools/proto/g6-headless.sh`, `GSETTINGS_BACKEND=memory`) açıldı: 3 s sonra süreç ayakta, stderr'de `Gtk-CRITICAL`/`panicked` yok, prob `Screenshot` görüntüsünde pencere var; dconf dört dizin özdeş. Sonuç: `crates/ubikit-scratchpad/Cargo.toml` `default = ["sourceview"]`.

## 5. Mimari

### 5.1 Bölünme

```
┌──────────────────────────── gnome-shell (eklenti, GJS) ─────────────────────────────┐
│ ui/modal-surface   ortak modal iskelet: pushModal + kapma doğrulama + dışarı tıklama │
│                    + Esc + monitör seçimi + IME koruması (history/quick-window'dan)  │
│ launcher/          hızlı panel (St modal ızgara, düzenleme, barındırılan araçlar)     │
│ cleaning/          temizleme modu kaplaması, Esc×5 sayacı, güvenlik zamanlayıcısı     │
│ toggles/           Kontroller sekmesi satırları + hızlı panelde barındırılan görünüm  │
│ scratchpad/        karalama penceresini bulma/konumlandırma (Raf deseni)             │
│ panel/             Araçlar sekmesi kartları: Hızlı panel, Temizleme modu, Karalama   │
└─────────┬───────────────────────────────────────────────────────▲─────────────────┘
          │ Invoke / GetState (session bus)       FeatureStateChanged│
┌─────────▼───────────────────────────────────────────────────────┴─────────────────┐
│ ubikitd (Rust)  quick_launcher: sıra/gizli öğeler, açma isteği (open_seq)           │
│                 quick_toggles: Çöp (gio trash:///), disk çıkarma (UDisks2, Aşama 2   │
│                 eject yolu), gizli dosyalar (org.gtk.*.FileChooser show-hidden)      │
│                 cleaning_mode: tercihler, kilit isteği (lock_seq), etkinlik kaydı    │
│                 scratchpad: tek yazar not deposu, kendiliğinden temizleme            │
└───▲───────────────────────────────────────────────────────▲───────────────────────┘
    │ Invoke/GetState                                        │ ActivateAction (D-Bus etkinleştirme)
┌───┴───────────────────────────┐            ┌───────────────┴────────────────────────┐
│ ubikit-settings               │            │ ubikit-scratchpad (GTK4, ayrı süreç)    │
│ 4 sayfa + hub/arama değişikliği│            │ io.github.furkan.Ubikit.Scratchpad      │
└───────────────────────────────┘            │ AdwTabView + GtkSourceView (B1)         │
                                             └─────────────────────────────────────────┘
```

İlkeler (D2):

- **Arayüz Shell'de, tercih ve veri daemon'da.** Eklenti ayar okumaz/yazmaz (Aşama 0 §2); istisnaları kısayol
  anahtarlarını `Main.wm.addKeybinding`'e vermek, `…monitor` şemasını salt okumak ve kök şemanın `language`
  anahtarını salt okumaktır (§27). Hızlı panelin sıra/gizli listesi, temizleme modu tercihleri ve
  hızlı eylem görünürlükleri durum JSON'unda gelir, değişiklikler D-Bus eylemleriyle daemon'un `ctx.set`'i üzerinden
  yazılır (tek yazar kuralı).
- **Notlar tek yazarlıdır:** `ubikit-scratchpad` not dosyasına dokunmaz; her değişikliği daemon'a gönderir, daemon
  yazar (D16). Ayarlar uygulaması da not içeriğini okumaz.
- **Olay güdümlü, yoklama yok:** hiçbir özellik boşta zamanlayıcı, dosya izleyici veya yoklama tutmaz. Çöp sayısı ve
  çıkarılabilir disk sayısı yalnızca arayüz açılınca `refresh` ile okunur (Vorssaint: "satır çizilirken okunur",
  R§3.1); gizli dosyalar anahtarı yalnızca `GSettings::changed` sinyaliyle izlenir (sıfır maliyet).
- **Shell modal yüzeyleri ortak iskelettir** (§6): hızlı panel ve temizleme modu, Aşama 5 hızlı penceresinin modal
  kodunu çoğaltmaz.

### 5.2 Veri akışları

**Hızlı panel:** kısayol (`ubikit-quick-launcher-shortcut`) → `LauncherPanel.toggle()` (Shell, yerel; daemon'a
gidiş-dönüş yok) → ızgara durumdan (`quick_launcher.order/hidden` + katalog + özellik durumları) kurulur → kutucuk
eylemi: yerinde (`Invoke(keep_awake|mic_mute, …)`), barındırılan görünüm (hızlı eylemler, URL kartı) ya da kapat →
0,10–0,15 s → aracı aç (`QuickWindow.open()`, `CleaningMode.start()`, `Invoke(shelf|scratchpad, open, …)`). Düzenleme
modunda gizle/geri ekle/sırala → `Invoke(quick_launcher, set_layout, {order, hidden})`. Ayarlar "Hızlı paneli aç" →
`Invoke(quick_launcher, open)` → `open_seq` artar → eklenti yeni `open_seq`'te paneli açar.

**Hızlı eylemler:** Kontroller sekmesi ya da hızlı paneldeki görünüm açılınca `Invoke(quick_toggles, refresh)` →
daemon çöp sayısını (`trash::item-count`) ve aday diskleri (Aşama 2 `build_volumes` + `is_excluded`) okur → satırlar.
"Çöpü boşalt" → satır içi onay → `empty_trash {confirmed: true}` → `trash.busy` → `_trash` iç eylemiyle sonuç.
"Tüm diskleri çıkar" → `eject_all` → sürücü başına bir UDisks2 çıkarma (Aşama 2 `DiskService::eject`) → `_eject`.
"Gizli dosyalar" → `set_hidden_files {value}` → iki GTK anahtarı yazılır → `changed` sinyali → `hidden_files`.

**Temizleme modu:** panel kartı / hızlı panel → `CleaningMode.start()` (Shell, yerel) → fare düğmeleri bırakılana
kadar bekle (≤ 5 s) → kaplama + `pushModal(NONE)` → `Invoke(cleaning_mode, report_active, {active: true})`.
Ayarlar "Klavyeyi şimdi kilitle" → `Invoke(cleaning_mode, lock)` → `lock_seq` artar → eklenti kilitler. Açılış:
"Kilidi aç" / Esc×5 / güvenlik süresi / ekran kilidi / oturumun etkinliğini kaybetmesi → `popModal` →
`report_active {active: false, reason}`.

**Karalama defteri:** kısayol / panel kartı / hızlı panel → `Invoke(scratchpad, toggle|open)` → daemon
`org.freedesktop.Application.ActivateAction("toggle"|"show", [])` ile `io.github.furkan.Ubikit.Scratchpad`'i (D-Bus
etkinleştirme) gösterir → eklenti pencere eşlenince konumlandırır, `make_above()`, `stick()` → pencere `load` ile belgeyi
alır → her düzenlemeden 0,8 s sonra `save {id, text}` → daemon atomik yazar, `rev` artar.

### 5.3 Çekirdek (`ubikit-core`) eklemeleri

```
crates/ubikit-core/src/
  catalog.rs        DROPPED_PHASES = [3, 4], DROPPED_IDS, RETIRED_IDS, Entry::visible(), visible(); dört özellik
                    implemented; `dynamic_island` grubu ve 13 `island*` girdisi silinir;
                    side/support düzeltmeleri (§2, §3)
  presets.rs        `windows` ön ayarı kaldırılır (§2.3)
  runtime.rs        catalog_json yalnızca görünür girdiler ve dolu gruplar (§2.3)
  settings.rs       yeni sabitler + schema_defaults(), u32_range(), str_choices() (§11)
  quick_launcher.rs ITEMS (Vorssaint sırasıyla eşlenmiş kimlik listesi, §7.2), clean_layout(order, hidden) →
                    (order, hidden): bilinmeyen/yinelenen kimlikleri atar, eksikleri varsayılan sıradaki yerlerine
                    ekler; ItemKind {Toggle, Hosted, Launch}
  toggles.rs        TrashOutcome/EjectPlan saf yardımcıları: aday süzgeci (ejectable ∧ ¬is_excluded), sürücü başına
                    tekilleştirme, sonuç birleştirme ("aynı diskin ikinci birimi zaten gittiyse hata değil")
  cleaning.rs       AUTO_UNLOCK_RANGE = 1..=60, varsayılan 5; UNLOCK_PRESSES = 5, PRESS_WINDOW_MS = 6000,
                    RELEASE_WAIT_MS = 5000 (Shell'e durumda değil sabit olarak; JS ortak vektörle denetlenir, §19.6)
  scratchpad/
    mod.rs          Document {pads: Vec<Pad>, selected_id}, Pad {id, name, text, modified_at: Option<f64>};
                    MAX_PADS = 12, MAX_NAME_CHARS = 40, MAX_DOC_BYTES = 16 MiB; clean_name(), default_name(n),
                    create/rename/close/select/save kuralları, requires_close_confirmation()
    retention.rs    Retention {Never, Day, Week, Month} → saniye (86 400 / 604 800 / 2 592 000); apply(doc, now)
    persist.rs      pads.json biçimi (§12.1), toleranslı okuma, Loaded {Empty, Doc, Unreadable{reason}}, yaz + geri oku
    marks.rs        biçim işaretleri: wrap/unwrap (**, *, ~~, `), satır önekleri (# döngüsü, "- ", "1. ", "> "),
                    bağlantı ([seçim](url), "url" seçili) — (metin, seçim) → (metin, yeni seçim), UTF-8 güvenli
    markdown.rs     önizleme blokları: başlık 1–3, sırasız/sıralı liste (derinlikli), alıntı, kod bloğu, ayraç,
                    paragraf + satır içi kalın/italik/üstü çizili/kod/bağlantı aralıkları (karakter konumlarıyla)
```

- `clipboard::persist::read_private` **yeniden kullanılır**; not okuması için önce `fs::symlink_metadata` ile bağ ve
  normal olmayan dosya **okunamaz** sayılır (Aşama 5'teki "bağ = yok" kuralı notlara uygulanmaz, D17). Atomik yazma
  için `clipboard::persist::write_private_atomic` (`<ad>.tmp-<pid>` → `fsync` → `rename` → dizin `fsync`, 0600 dosya,
  0700 dizin) **yeniden kullanılır**; iki fonksiyon taşınmaz, `scratchpad::persist` onları içe aktarır.
- Markdown için harici crate yoktur (D19); saf ayrıştırıcı Vorssaint `markdownPreview` alt kümesini birebir kapsar.

### 5.4 Servis (`ubikitd`) modülleri

```
crates/ubikitd/src/
  desktop/
    mod.rs          Desktop'a üç port: Trash (item_count, empty), FileChooserPrefs (get/set/watch show-hidden),
                    ScratchpadApp (activate(action)); ShelfApp'in genelleştirilmesi: AppActivator(app_id) (D20)
    trash.rs        gio trash:///: query_info("trash::item-count"), enumerate_children + delete (sırayla, zaman uyumsuz)
    filechooser.rs  gio::Settings("org.gtk.gtk4.Settings.FileChooser") + ("org.gtk.Settings.FileChooser") show-hidden
    fake.rs         FakeDesktop'a: çöp sayısı/sonuç betiği, show-hidden değeri ve yazım kaydı, AppActivator çağrıları
  features/
    quick_launcher.rs  quick_toggles.rs  cleaning_mode.rs  scratchpad.rs
```

- `quick_toggles` disk çıkarma için Aşama 2'nin `MetricsHub` kaynaklarını (`sources().system` → `mountinfo`,
  `block_devices`, `statvfs`; `sources().disks` → `DiskService::eject`) ve `ubikit_core::monitor::disk::{build_volumes,
  is_excluded}`'ı **yeniden kullanır**; `monitor_disk` kurulu olmasa da çalışır (yalnızca kaynakları kullanır, hub'ın
  örnekleme planına `watch` eklemez). Dışlama listesi tektir: `io.github.furkan.Ubikit.monitor-disk eject-excluded`
  (Aşama 2'deki "Tümünü çıkar" ile aynı liste, D7).
- Uzun işler (çöp boşaltma, çıkarma, not yazımı + geri okuma) `glib::spawn_future_local` + gio zaman uyumsuz API'leri
  ile yapılır; sonuçlar `_trash`, `_eject`, `_count`, `_saved` iç eylemleriyle döner (Aşama 2 D26). Yeni iş parçacığı
  yok.
- Gerçek/sahte seçimi: `UBIKIT_DESKTOP_FAKE=1` → `FakeDesktop` + `Testing` `desk_*` işlemleri (§13.6); disk çıkarma
  testleri Aşama 2'nin `UBIKIT_SYSTEM_FAKE=1` fikstürünü (`udisks.eject_fail`) kullanır.

### 5.5 Eklenti dosyaları

```
extension/ubikit@furkan.github.io/
  extension.js              LauncherPanel, CleaningMode, ScratchpadShell'i başlatır/yok eder
  ui/
    modal-surface.js        ModalSurface (§6); history/quick-window.js buna geçirilir
    surface-model.js        saf: monitör seçimi, konum (%62/%58 alttan, ≥ 16 px kenar), dışarı tıklama testi
  launcher/
    launcher-panel.js       LauncherPanel (§7)
    launcher-model.js       saf: görünür kutucuklar, ızgara gezinmesi (gridIndex), tuş → eylem, Esc sırası,
                            düzenleme işlemleri (gizle, geri ekle, taşı), 1–9 rozetleri, etkin nokta
    hosted.js               barındırılan görünüm sözleşmesi + hızlı eylemler / URL kartı bağlayıcıları
  toggles/
    toggles-view.js         TogglesView: Kontroller sekmesinde ve hızlı panelde aynı üç satır (§8.4)
    toggles-model.js        saf: satır başlıkları/duyarlılık, durum makinesi (running/hata 2,4 s), onay adımı
  cleaning/
    cleaning-mode.js        CleaningMode (§9)
    unlock.js               saf: UnlockCounter (Esc×5, 6 s, otomatik tekrar yok, başka tuş sıfırlar)
    capabilities.js         G1/G2 sonuç sabitleri
  scratchpad/
    scratchpad-shell.js     ScratchpadShell: pencere bulma, konum/boyut hafızası (oturumluk), make_above, stick
  panel/
    launcher-card.js  cleaning-card.js  scratchpad-card.js   Araçlar sekmesi kartları (registerToolCard)
    tools-model.js          TOOL_CARDS += 'scratchpad', 'cleaning', 'launcher'
    model.js                KEYBINDINGS += 2; visibleFeatures(catalog) (§2.4)
  icons/ubikit-launcher-symbolic.svg  ubikit-cleaning-symbolic.svg  ubikit-scratchpad-symbolic.svg
         ubikit-toggles-symbolic.svg
  stylesheet.css            .ubikit-launcher-*, .ubikit-cleaning-*, .ubikit-toggle-*
```

### 5.6 Ayarlar ve karalama defteri bileşenleri

```
crates/ubikit-settings/src/
  quick_launcher.rs  quick_toggles.rs  cleaning_mode.rs  scratchpad.rs     dört sayfa (§15)
  hub.rs             Unsupported/NotPlanned dalları silinir (§2.4)
  monitor/features.rs  "Hariç tutulan sürücüler" grubu `excluded_drives_group()` olarak dışarı alınır (iki sayfa
                     kullanır)
crates/ubikit-scratchpad/src/
  main.rs      adw::Application("io.github.furkan.Ubikit.Scratchpad"), eylemler show/hide/toggle, 60 s boşta çıkış
  window.rs    ScratchpadWindow: başlık şeridi (sekmeler, +, eylem menüsü, iğne, kapat), uyarı bandı, alt çubuk
  editor.rs    sekme başına SourceView/TextView, 0,8 s debounce, bul çubuğu, metin boyutu, Temizle (tek geri alma)
  format_bar.rs  biçim çubuğu → ubikit_core::scratchpad::marks
  preview.rs   ubikit_core::scratchpad::markdown → GtkTextTag'li salt okunur görünüm
  export.rs    gtk::FileDialog.save → "<sekme adı> yyyy-MM-dd.txt"
  client.rs    ubikitd vekili (zbus): invoke/get_state/FeatureStateChanged (ubikit-shelf/client.rs deseni)
  style.css
data/io.github.furkan.Ubikit.Scratchpad.service.in   Exec=@BINDIR@/ubikit-scratchpad --gapplication-service
```

## 6. Ortak modal yüzey (`ui/modal-surface.js`)

Aşama 5 hızlı penceresindeki (`history/quick-window.js:open/_teardown`) modal kod ortak sınıfa çıkarılır (R§12.1
madde 1); hızlı pencere ona geçirilir, davranışı ve testleri değişmez.

```js
new ModalSurface({actionMode, onKey, onOutsideClick, onClosed})
  open(root)    // Main.uiGroup'a ekler, Main.pushModal(root, {actionMode}); KEYBOARD kapması yoksa geri alır, false
  close(reason) // popModal, kaynakları (GLib zamanlayıcıları, sinyaller) temizler, root'u yok eder, onClosed(reason)
  isOpen
```

- **Kapma doğrulaması:** `grab.get_seat_state() & Clutter.GrabState.KEYBOARD` sıfırsa yüzey açılmaz (başka bir
  istemci popup kapması tutuyor olabilir, R§11.1); çağıran zil çalar.
- **Monitör:** işaretçinin olduğu monitör (`global.display.get_current_monitor()`), çalışma alanı
  (`Main.layoutManager.getWorkAreaForMonitor`); ölçek `St.ThemeContext.get_for_stage(global.stage).scale_factor`.
  Konum `surface-model.js::place(work, size, fromBottom)`: yatay orta, merkez alttan `fromBottom` oranında (hızlı panel
  0,62, R§1), her kenardan en az 16 px × ölçek.
- **Dışarı tıklama:** kök aktörün `button-press-event`'inde koordinat içerik kutusunun dışındaysa
  `onOutsideClick()`; çağıran kapatıp kapatmayacağına karar verir.
- **IME:** `Main.inputMethod.hasPreedit()` doğruyken Esc ve Return dahil tüm tuşlar odaktaki giriş alanına bırakılır
  (R§1).
- **Genel bakış:** `Main.overview` `showing` → `close('overview')`. Ekran kilidi (`Main.sessionMode` `updated`,
  `isLocked`) → `close('locked')`.
- `disable()`'da açık yüzey kapanır (EGO kuralları).

`cleaning_mode` aynı sınıfı `actionMode: Shell.ActionMode.NONE` ile kullanır ama dışarı tıklama ve genel bakış
kurallarını kendisi tanımlar (§9.2); hızlı panel ve hızlı pencere `SYSTEM_MODAL` kullanır.

## 7. `quick_launcher` (Hızlı panel)

### 7.1 Vorssaint → Ubikit eşlemesi (R§2)

| Vorssaint | Varsayılan | Ubikit | GSettings (`io.github.furkan.Ubikit.quick-launcher`) |
|---|---|---|---|
| `quickLauncherShortcutEnabled` | true | Aynı | `shortcut-enabled (b)` |
| `quickLauncherShortcut` | ⌃⌘V | `<Control><Super>v` (GNOME ve Ubikit bağlamalarında boş, D8) | `ubikit-quick-launcher-shortcut (as)` |
| `quickLauncherItemOrder` | — | Aynı (kimlik listesi) | `item-order (as)` |
| `quickLauncherHiddenItems` | "" | Aynı | `hidden-items (as)` |
| `panelUtilityQuickLauncher` | true | Araçlar sekmesi kartı "Hızlı paneli aç" | `show-in-panel (b)` |
| 420 pt, köşe 22 pt, 3 sütun, 46 pt ikon kutusu, 0,13 s solma | — | Aynı (mantıksal piksel × ölçek) | — |
| Konum: imlecin ekranı, yatay orta, alttan %62, kenardan ≥ 16 pt | — | Aynı (§6) | — |
| İlk 9 kutucukta 1–9 rozeti; etkin araçta yeşil nokta | — | Aynı | — |
| İzin yok, varsayılan kurulu | — | İzin yok; kurulum isteğe bağlı (Ubikit kuralı) | — |

### 7.2 Öğeler (`ubikit_core::quick_launcher::ITEMS`)

Liste Vorssaint'in varsayılan sırasını (R§2.1) Ubikit kimliklerine eşler; Ubikit'e özgü `shelf` sona eklenir (D9).
Bir öğe ızgarada yalnızca **özellik katalogda görünür ∧ `implemented` ∧ kurulu ∧ durumu `running` ya da `error`**
iken ve eklentinin `launcher-model.js::RUN` tablosunda bir eylemi varken görünür. Özellik kaldırılınca öğe ızgaradan,
gizli listeden ve düzenleme modundan kaybolur (ölü düğme yok, R§1); kayıtlı sıradaki yeri korunur, yeniden kurulunca
aynı yere döner.

| Sıra | Ubikit id | Vorssaint | Tür | Eylem | Yeşil nokta |
|---|---|---|---|---|---|
| 1 | `keep_awake` | keepAwake | yerinde | `Invoke(keep_awake, toggle)`; panel açık kalır | `active` |
| 2 | `cleaner` (Aşama 8) | cleaner | barındırılan | Aşama 8 tanımlar | — |
| 3 | `quick_toggles` | toggles | barındırılan | §8.4 görünümü panelin içinde | — |
| 4 | `mic_mute` | micMute | yerinde | `Invoke(mic_mute, toggle)` | `muted` |
| 5 | `screen_ocr` (Aşama 7) | screenOCR | başlat | Aşama 7 | — |
| 6 | `color_picker` (Aşama 7) | colorPicker | başlat | Aşama 7 | — |
| 7 | `clipboard_history` | clipboard | başlat | kapat → 120 ms → `QuickWindow.open()` (hedef pencere, panelden önceki odak) | — |
| 8 | `cleaning_mode` | cleaning | başlat | kapat → 150 ms → `CleaningMode.start('launcher')` | — |
| 9 | `package_manager` (Aşama 8) | homebrew | barındırılan | Aşama 8 | — |
| 10 | `media_tools` (Aşama 7) | media | barındırılan | Aşama 7 | — |
| 11 | `url_cleaner` | urlCleaner | barındırılan | `UrlCard` (Araçlar sekmesi kart sözleşmesiyle, §7.6) | — |
| 12 | `uninstaller` (Aşama 8) | uninstaller | barındırılan | Aşama 8 | — |
| 13 | `screenshot` (Aşama 7) | screenshot | başlat | Aşama 7 | — |
| 14 | `screen_recorder` (Aşama 7) | screenRecorder | başlat | Aşama 7 | kayıt sürüyor |
| 15 | `camera_preview` (Aşama 7) | cameraPreview | başlat | Aşama 7 | — |
| 16 | `scratchpad` | scratchpad | başlat | kapat → 100 ms → `Invoke(scratchpad, open)` | — |
| 17 | `shelf` | — (Ubikit) | başlat | kapat → 100 ms → `Invoke(shelf, open, {reason: "panel"})` | — |

Aşama 6 sonunda görünebilenler: `keep_awake`, `quick_toggles`, `mic_mute`, `clipboard_history`, `cleaning_mode`,
`url_cleaner`, `scratchpad`, `shelf`. Gelecek aşamalar `RUN` tablosuna satır ekleyerek katılır (sıra zaten burada);
`window_layout` (Aşama 3, saklı) listede yoktur.

**Sıra temizliği** (`clean_layout`, daemon okurken; Aşama 2 §5.3 kuralı — anahtar yeniden yazılmaz, `warn` bir kez):
`ITEMS` dışı ve yinelenen kimlikler atılır; `ITEMS`'te olup kayıtlı sırada olmayanlar varsayılan sıradaki ilk önceki
komşularından hemen sonra eklenir (Vorssaint "sonradan eklenen öğe sona katılır" kuralının ızgarada aynı görünen,
gelecek aşamalara dayanıklı hâli, D10); `hidden-items` yalnızca `ITEMS` kimliklerini tutar. Durumda `order` her zaman
`ITEMS`'in tam permütasyonudur.

### 7.3 Panel (`launcher/launcher-panel.js`)

```
┌──────────────────────────────── 420 px ┐
│ [✕]              ◆ Ubikit         [⚙]  │
│ ┌──────────┐ ┌──────────┐ ┌──────────┐ │
│ │  [☕] •  │ │  [⏻]     │ │  [🎤]    │ │
│ │ Uyanık   │ │ Hızlı    │ │ Mikrofon │ │
│ │ tut    1 │ │ eylemler2│ │ sustur  3│ │
│ └──────────┘ └──────────┘ └──────────┘ │
│   …                                    │
│ Oklar gezinir, Enter açar, 1-9 doğrudan│
│ açar                              Esc  │
└────────────────────────────────────────┘
```

- `St.BoxLayout.ubikit-launcher` (420 px × ölçek, köşe 22 px, `Main.uiGroup`), `ModalSurface` `SYSTEM_MODAL`,
  `ease({opacity: 255, duration: 130})` ile gelir (Erişilebilirlik → Hareketi azalt açıksa animasyonsuz:
  `St.Settings.get().enable_animations`).
- Üst satır: sol `window-close-symbolic` (erişilebilir ad "Kapat"), ortada `ubikit-symbolic` + "Ubikit", sağ
  `ubikit-tune-symbolic`/`emblem-system-symbolic` ayar düğmesi (erişilebilir ad "Düzenle"; düzenleme modunu aç/kapa).
- Izgara: `St.Widget` + `Clutter.GridLayout`, 3 sütun; kutucuk `St.Button.ubikit-launcher-tile`: 46 px yuvarlak ikon
  kutusu (özelliğin sembolik simgesi; panel kartlarıyla aynı simge dosyaları) + ad (katalog adı, 2 satır, kısaltmalı);
  ilk 9 görünür kutucukta sağ altta 1–9 rozeti; yeşil nokta (`.ubikit-launcher-dot`, 8 px) yukarıdaki tablo koşulunda.
  Erişilebilir ad: ad + (etkinse) "Açık".
- Alt satır ipucu "Oklar gezinir, Enter açar, 1-9 doğrudan açar" + sağda "Esc" (R§10).
- Boş durum (görünür öğe yok ya da hepsi gizli): "Tüm araçlar gizli. Geri eklemek için ayar düğmesini kullanın."
  (R§10); hiç araç kurulu değilse "Özellik Merkezi'nden araç kurun…" düğmesi (`openSettings('hub')`).
- Özellik durumları değişince (`FeatureStateChanged`) kutucuklar yerinde güncellenir (seçim ve düzenleme korunur).

### 7.4 Klavye (`launcher-model.js::keyAction`, saf; R§2.2)

| Tuş | Eylem |
|---|---|
| ←/→/↑/↓ | Seçimi ızgarada taşır (`gridIndex`: satır sonunda sarmaz, son satır eksikse sütuna sıkıştırır; Vorssaint `QuickToolsSupport.gridIndex` birebir) |
| Return / KP_Enter | Seçili kutucuğu çalıştırır |
| 1…9 (üst sıra ve tuş takımı) | n'inci görünür kutucuğu çalıştırır |
| Esc | Sırayla: barındırılan aracı kapat → seçenek kartını kapat → düzenleme modundan çık → paneli gizle |
| Hızlı panel kısayolu | Paneli kapatır (`SYSTEM_MODAL` iken Mutter bağlaması çalışmaz; tuş panelde yakalanır, Aşama 5 hızlı penceresi gibi) |
| Ctrl/Alt/Super basılıyken ızgara tuşları | Yok sayılır (barındırılan aracın metin alanına kalır) |
| Düzenleme modunda Alt+←/Alt+→ | Seçili kutucuğu bir yer taşır (sürüklemenin klavye karşılığı, erişilebilirlik; D11) |
| Düzenleme modunda Delete / BackSpace | Seçili kutucuğu gizler |

Giriş yöntemi ön düzenlemesi sürerken tüm tuşlar alana aittir (§6).

### 7.5 Düzenleme modu (R§2.1)

- Ayar düğmesi düzenleme modunu açar: kutucuklarda kırmızı "−" rozeti (`list-remove-symbolic`, erişilebilir ad
  "Gizle"); tıklamak kutucuğu gizler. Kutucuk eylemleri çalışmaz.
- **Sürükle-bırak sıralama:** `imports.ui.dnd` (`DND.makeDraggable(tile)`; ızgara `handleDragOver`/`acceptDrop` ile
  hedef konumu hesaplar, ara yer göstergesi çizer). Sürükleme kendi iç modalını iter; panelin modalı yığında kalır.
- Altta "GERİ EKLE" başlığı ("Geri ekle", R§10) ve gizli öğelerin kapsülleri (`St.Button.ubikit-launcher-chip`,
  simge + ad); tıklamak öğeyi kayıtlı sıradaki yerine geri getirir.
- Her değişiklik hemen `Invoke(quick_launcher, set_layout, {order, hidden})` gönderir; daemon `clean_layout`'tan geçirip
  yazar ve durumu yayınlar. Eklenti iyimser güncelleme yapar; dönüşteki durum esastır.
- **Satır içi seçenek kartları** (`hasQuickOptions`, R§2.1; yalnızca düzenleme modunda kutucuğa tıklayınca, kutucuğun
  altında açılır):
  - `keep_awake`: "Uyanık tut" — Aşama 0 panelindeki süreler ("15 dakika boyunca", "1 saat boyunca", "3 saat boyunca",
    "Kapatılana kadar") → `Invoke(keep_awake, activate, {minutes})`. Kapak kapalıyken uyanık kalma ve Vorssaint'in
    15/30/60/120/240/480 dk listesi Ubikit `keep_awake`'te yok; mevcut süreler kullanılır (bilinen fark).
  - `clipboard_history`: "Pano geçmişini kaydet" anahtarı → `Invoke(clipboard_history, set_recording, {value})`.
    Sınır seçimi ayar uygulamasında kalır (eklenti ayar yazmaz; daemon'da sınır için eylem yok).
  - Mikrofon rozeti ve renk seçici seçenekleri Ubikit'te karşılıksız (mikrofon göstergesi Aşama 1 ayarında, renk
    seçici Aşama 7).

### 7.6 Barındırılan araçlar (`launcher/hosted.js`)

Vorssaint'te bazı araçlar ızgaranın yerine panelin içinde açılır (`hostedUtility`, R§2.1). Ubikit'te bu, Araçlar
sekmesi kart sözleşmesinin yeniden kullanımıdır: barındırılan görünüm `{actor, update(states), onMenuOpen(),
onMenuClose(), destroy()}` arayüzlü bir nesnedir ve `registerToolCard` fabrikası (`{client, extensionPath,
getStates, closeMenu}`) ile üretilir; `closeMenu` hızlı panelde "paneli kapat" anlamına gelir.

- `url_cleaner` → mevcut `UrlCard` (değişmeden).
- `quick_toggles` → `TogglesView` (§8.4), Kontroller sekmesiyle aynı sınıf.
- Barındırılan görünüm açıkken üst satırda "Geri" (`go-previous-symbolic`) görünür, ızgara gizlenir; Esc ve "Geri"
  ızgaraya döner. Açılırken `onMenuOpen()`, dönerken/kapanırken `onMenuClose()` + `destroy()`.
- Barındırılan görünüm açıkken ya da düzenleme modundayken **dışarı tıklama paneli kapatmaz**
  (`dismissesOnOutsideInteraction`, R§1); aksi durumda kapatır.

### 7.7 Açılış ve kapanış

- Açılış yolları: kısayol (`Shell.ActionMode.NORMAL | OVERVIEW`; genel bakıştaysa önce genel bakış kapanır), Araçlar
  sekmesi kartı "Hızlı paneli aç" (menü kapanır, 100 ms sonra panel), ayarlar sayfası düğmesi (`open_seq`, §13.1).
  Kısayol panel açıkken paneli kapatır (aç/kapa, R§2.2).
- Kapanış: Esc zinciri, kapat düğmesi, dışarı tıklama (§7.6 istisnasıyla), genel bakışın açılması, ekran kilidi,
  "başlat" türü bir kutucuk. Kapanışta `popModal`; kutucuk nesneleri yok edilir (kapalıyken bellekte ızgara yok).
- "Başlat" türü araçlar, panel kaybolduktan sonra (R§1: "panel görüntüye girmesin") 0,10–0,15 s gecikmeyle açılır;
  gecikme `launcher-model.js::launchDelay(id)` sabitidir.

## 8. `quick_toggles` (Hızlı eylemler)

### 8.1 Vorssaint → Ubikit eşlemesi (R§3, R§11.3)

| Vorssaint eylemi | Ubikit | Neden |
|---|---|---|
| Çöp Sepeti'ni boşalt (onaylı) | **Çöpü boşalt** (onaylı), daemon `gio` `trash:///` | GNOME'da tek tık yolu yok |
| Tüm diskleri çıkar | **Tüm diskleri çıkar**, daemon UDisks2 (Aşama 2 çıkarma yolu) | GNOME'da yalnız tek tek |
| Gizli dosyaları göster/gizle (Finder yeniden başlar) | **Gizli dosyaları göster/gizle**, `org.gtk.gtk4.Settings.FileChooser show-hidden` + `org.gtk.Settings.FileChooser show-hidden`; Nautilus 46 canlı dinler, yeniden başlatma yok | GNOME'da Hızlı Ayarlar'da yok (Nautilus'ta Ctrl+H) |
| Karanlık mod, Klavye ışığı, Ekranı kilitle | Yok | GNOME Hızlı Ayarlar'da var (D3) |
| Mikrofonu sustur | Yok (Aşama 1 `mic_mute` ayrı özellik, hızlı panelde ayrı kutucuk) | Tekrar olur |
| Masaüstü simgeleri, Ekranı kapat, Ekran koruyucu | Yok | Kullanıcı kararı (D3) |
| `panelToggle*` görünürlük anahtarları (hepsi true) | Üç eylem için aynı | `show-empty-trash`, `show-eject-disks`, `show-hidden-files (b)` |
| `panelToggleOrder` | Yok; sıra sabit: Çöp, Diskler, Gizli dosyalar (Vorssaint varsayılan sırası) | Üç satır için sıralama gereksiz (D5) |
| Disk dışlama listesi (ad/UUID/bağlama yolu/son bileşen, büyük-küçük harf duyarsız) | Aşama 2 `monitor-disk eject-excluded` listesi ve `is_excluded` eşlemesi (aynı kurallar) | Tek liste (D7) |
| Finder Otomasyonu izni | Yok | Linux'ta gerekmez |

Yüzeyler: üst bar paneli **Kontroller** sekmesi (`panel_tab = controls`) ve hızlı panelde barındırılan görünüm.
GNOME Hızlı Ayarlar menüsüne ekleme yapılmaz (D4).

### 8.2 Eylemler (daemon, `features/quick_toggles.rs`)

**Çöpü boşalt:**

- Sayı: `trash:///` üzerinde `query_info_future("trash::item-count")` (gvfs çöp arka ucu; tüm bağlı birimlerin
  `.Trash-$UID` dizinleri dahil). Yalnızca `refresh` ile okunur.
- Boşaltma: `enumerate_children_future("standard::name", NOFOLLOW_SYMLINKS)` → her üst düzey öğe için sırayla
  `delete_future` (çöp arka ucu öğeyi ve `.trashinfo`'sunu özyinelemeli siler; Nautilus "Çöpü Boşalt" ile aynı yol).
  Bir öğe silinemezse sonraki öğelere devam edilir; sonuç `{removed, failed}`.
- **Onay şart:** eylem `{confirmed: true}` olmadan `InvalidArgs` döner (aynı kullanıcının başka bir sürecinin yanlışlıkla
  çağırmasına karşı basit koruma; asıl onay arayüzdedir). Onay metni (R§10, "Çöp Sepeti" → GNOME terimi "Çöp"):
  başlık "Çöp boşaltılsın mı?", gövde "Çöpteki tüm öğeler kaldırılacak. Bu geri alınamaz.", düğmeler "İptal" /
  "Çöpü boşalt" (yıkıcı stil). Onay satır içidir (Kontroller sekmesinde ve hızlı panelde aynı `TogglesView`).
- `trash:///` desteklenmiyorsa (gvfs yok) satır duyarsız, alt yazı "Çöp bu oturumda kullanılamıyor".

**Tüm diskleri çıkar:**

- Adaylar: `build_volumes(mountinfo, block_devices, statvfs)` → `ejectable ∧ ¬is_excluded(v, eject-excluded)` (kök ve
  iç sabit diskler `ejectable = false`; ağ paylaşımları aday bağlamalara zaten girmez, Aşama 2). `refresh`'te sayılır.
- Çıkarma (`toggles::EjectPlan`): adaylar fiziksel sürücüye göre gruplanır, her sürücü için ilk birimle bir
  `DiskService::eject` (UDisks2: sürücüdeki tüm dosya sistemlerini ayırır, şifreli aygıtları kilitler, `Drive.Eject`,
  yoksa `PowerOff`; Aşama 2). Sürücüler sırayla işlenir. Aynı sürücünün ikinci birimi ilk çıkarmayla gitmişse hata
  sayılmaz (R§3.1). Meşgul birimde UDisks metni korunur ("Device is busy" → Aşama 2 `eject_message` çevirisi).
- `monitor_disk` kurulu olmasa da çalışır; kuruluysa onun durumu UDisks/mountinfo değişiminden sonra kendi yolu ile
  tazelenir (Aşama 2).
- Aşama 2'nin `monitor_disk` çıkarması da aynı kuralı kullanır (son inceleme R2, 2026-11-27): `eject_all` adayları
  `toggles::eject_candidates` + `eject_plan` ile sürücü başına bir kez çıkarır; tekil `eject`, sürücüsünde dışlanan
  bir birim bulunan birimi `Failed("Bu sürücüde hariç tutulan bir birim de var")` ile reddeder. Dışlanan bir birim
  hiçbir yoldan ayrılmaz.

**Gizli dosyaları göster/gizle:**

- Değer: `org.gtk.gtk4.Settings.FileChooser show-hidden`. Yazma iki anahtara birden yapılır (GTK4: Nautilus 46 ve GTK4
  dosya seçicileri; GTK3: eski dosya seçicileri). `org.gnome.nautilus.preferences show-hidden-files` eskimiştir, yazılmaz.
- Özellik çalışırken GTK4 anahtarının `changed::show-hidden` sinyali dinlenir (Nautilus'ta Ctrl+H de bu anahtarı
  değiştirir); durum `hidden_files` güncellenir. Başka izleme yok.
- Bu, kullanıcının bilerek yaptığı bir tercih değişikliğidir: kaldırmada/özellik kapatılınca **geri alınmaz** (D6).
  Daemon'un GNOME/GTK şemalarına yazdığı tek yerdir (Aşama 5 `toggle-message-tray` dışında) ve yalnızca kullanıcı
  eylemiyle olur.

### 8.3 Geri bildirim durum makinesi (`toggles-model.js`, saf; R§3.1)

- Eylem başına `idle → running → (idle | failed)`. `running` iken ikinci tık yok sayılır; satır "Çalışıyor…" alt yazısı
  ve duyarsız düğme gösterir.
- Başarı durumu hemen temizler (satırın kendisi geri bildirimdir: sayı 0 olur, başlık değişir); başarı sonrası
  `refresh` otomatik yapılır.
- Hata 2,4 s görünür ("Tamamlanamadı." + varsa ayrıntı, ör. "Çöpteki 2 öğe silinemedi." / UDisks metni), sonra
  `idle`'a döner.

### 8.4 Görünüm (`toggles/toggles-view.js`)

Kontroller sekmesinde `quick_toggles` satırı ve hızlı paneldeki barındırılan görünüm aynı sınıftır:

| Satır | Görünür koşulu | Başlık | Alt yazı | Duyarlı |
|---|---|---|---|---|
| Çöp (`user-trash-symbolic`) | `show_empty_trash` | "Çöpü boşalt" | "%d öğe" (`ngettext`) / "Çöp boş" | `count > 0` ∧ ¬`busy` |
| Diskler (`media-eject-symbolic`) | `show_eject_disks` | "Tüm diskleri çıkar" | "%d disk" (`ngettext`) / "Çıkarılacak disk yok" | `candidates > 0` ∧ ¬`busy` |
| Gizli dosyalar (`view-reveal-symbolic` / `view-conceal-symbolic`) | `show_hidden_files` | `hidden_files` false → "Gizli dosyaları göster", true → "Gizli dosyaları gizle" | — | her zaman |

- Görünüm açıldığında (menü açılınca Kontroller sekmesindeyse, ya da hızlı panelde barındırılınca) bir kez `refresh`;
  menü açık değilken ve panel kapalıyken hiçbir çağrı yapılmaz.
- Üç satır da gizliyse: "Tüm eylemler gizli. Ayarlarda yeniden gösterebilirsiniz." + "Ayarlar" düğmesi.
- Klavye: satırlar `St.Button`, Tab/ok gezinmesi; onay satırında Esc iptal eder.

## 9. `cleaning_mode` (Temizleme modu)

### 9.1 Vorssaint → Ubikit eşlemesi (R§4, R§11.4)

| Vorssaint | Varsayılan | Ubikit | GSettings (`io.github.furkan.Ubikit.cleaning-mode`) |
|---|---|---|---|
| HID olay musluğu: klavye, değiştiriciler, sistem tuşları (ses/parlaklık/medya/güç), kaydırma ve jestler yutulur | — | `Main.pushModal(overlay, {actionMode: NONE})`: tüm klavye Shell'e, Shell/gsd kısayolları eylem kipiyle susar (G1, §4.1); güç düğmesi ve VT değiştirme engellenemez (§9.6) | — |
| Fare hareketi ve tıklamaları geçer | — | İşaretçi hareket eder; **tıklamalar yalnızca "Kilidi aç" düğmesine** ulaşır (kaplama modal; kullanıcı kararı) | — |
| Erişilebilirlik izni yoksa kilitlemez | — | İzin yok; kapma alınamazsa kilitlemez (asla çıkışsız kilit yok) | — |
| Esc×5, otomatik tekrar sayılmaz, başka tuş sıfırlar, aralık ≤ 6 s | 5 / 6 s | Aynı (`cleaning/unlock.js`) | — |
| "Unlock" düğmesi | — | "Kilidi aç" düğmesi, her monitörde | — |
| Açma istenince gerçek fare bırakması beklenir, en çok 5 s | 5 s | Aynı (kilit başlarken de) | — |
| `cleaningModeKeepScreenVisible` | false | Aynı (G2'ye bağlı, §4.2) | `keep-screen-visible (b)` |
| `panelUtilityCleaning` | true | Araçlar sekmesi kartı | `show-in-panel (b)` |
| — | — | **Güvenlik amaçlı otomatik açılma** (kullanıcının onayladığı ekleme, D13) | `auto-unlock-minutes (u)`, varsayılan 5, aralık 1–60 |
| Oturum değişince mod kapanır; ekran değişince kaplamalar yeniden kurulur | — | Aynı (ekran kilidi, oturumun etkinliği, `monitors-changed`) | — |
| Kısayol yok | — | Aynı (kilitleme kısayolu yok; açılış yolları §9.5) | — |
| Kalıcılık yok | — | Aynı (mod hiçbir dosyaya yazılmaz; eklenti yeniden yüklenince/Shell çökünce kilit kalmaz) | — |

### 9.2 Kilit (`cleaning/cleaning-mode.js`)

- **Başlatma** `start(source)`: açık Ubikit modal yüzeyleri (hızlı panel, hızlı pencere) ve Ubikit menüsü kapatılır →
  fare düğmeleri basılıysa (`global.get_pointer()[2] & BUTTON_MASK`) bırakılana kadar 15 ms aralıkla en çok 5 s
  beklenir (Aşama 5 `Paster`'ın değiştirici bekleme döngüsünün aynısı); 5 s'de bırakılmazsa yine kilitlenir (sentetik
  bırakma üretilmez) → kaplama kurulur → `ModalSurface({actionMode: NONE})` açılır. Kapma `KEYBOARD` içermiyorsa kilit
  **kurulmaz**: kaplama kaldırılır, zil, OSD "Klavye kilitlenemedi" (`dialog-warning-symbolic`).
- **Kaplama:** `Main.uiGroup`'un en üstünde, tüm monitörleri kaplayan tek tepkili kök aktör (`global.stage` boyu),
  içinde monitör başına bir alt aktör. Kökte `button-press/release-event`, `scroll-event`, `touch-event` ve
  `key-press/release-event` her zaman `Clutter.EVENT_STOP` döner; yalnızca "Kilidi aç" düğmeleri tıklamaya yanıt verir.
- **Tuşlar:** her `key-press-event` `UnlockCounter.press({isEscape, repeated, timeMs})`'e verilir; sayaç 5'e ulaşınca
  kilit açılır. İlerleme noktaları her basışta güncellenir.
- **Güvenlik süresi:** başlarken tek seferlik `GLib.timeout_add_seconds(auto_unlock_minutes × 60)`; dolunca kilit
  açılır + OSD "Temizleme modu kendiliğinden kapandı". Kaplamadaki "Kilit %d dakika sonra kendiliğinden açılır"
  (`ngettext`) metni dakikada bir güncellenir (tek zamanlayıcı yalnızca kilit sürerken).
- **Kendiliğinden bitiş:** ekran kilidi (`Main.sessionMode` `updated` ∧ `isLocked`, örn. boşta kilit), oturumun
  etkinliğini kaybetmesi (Shell `misc/loginManager.js` oturum vekilinin `Active` özelliği `false`: VT değiştirme ya da
  hızlı kullanıcı değiştirme), eklentinin `disable()`'ı, Shell'in kendisinin genel bakışa/kilit ekranına geçmesi.
  `monitors-changed` → monitör alt aktörleri yeniden kurulur, kilit sürer.
- **Ekran kilidi ve eklentinin devre dışı kalması (koordinatör kararı):** eklentinin oturum kipi olmadığından GNOME her
  ekran kiliti başında `disable()` çağırır. Kilit sırasında hangi olay önce gözlenirse neden o olur: `sessionMode`
  `updated` ∧ `isLocked` önce gelirse `"locked"`, doğrudan `disable()` gelirse `"disabled"`; neden uydurulmaz.
  `disable()` yolu da `stop()`'un tamamını eşzamanlı çalıştırır (fare bırakma beklemesi atlanır: `popModal`, kaplama ve
  zamanlayıcılar kaldırılır, enjeksiyon geri alınır) ve `report_active {active: false, reason}`'u en iyi çabayla
  gönderir. Kilit açılınca `enable()` hiçbir kilit durumu taşımaz (`CleaningMode` yeni nesnedir, `active = false`);
  daemon'daki `active: true` kalıntısı ilk durum eşitlemesinde `report_active {active: false, reason: "disabled"}` ile
  düzeltilir; eski `lock_seq` yeniden kilitlemez (§13.5).
- **Bitiş** `stop(reason)`: istek fare yarıdayken (düğme basılı) geldiyse kök aktörün `button-release-event`'i ya da en
  çok 5 s beklenir (R§4.1); sonra `popModal` (klavye odağı önceki pencereye döner), kaplama yok edilir, zamanlayıcılar
  kaldırılır, `Invoke(cleaning_mode, report_active, {active: false, reason})`. `reason`: `"button"`, `"escape"`,
  `"timeout"`, `"locked"`, `"session"`, `"disabled"`.
- Kilitliyken Ubikit kısayolları ve hızlı panel zaten eylem kipi `NONE` ile tetiklenmez; Vorssaint'teki "askıya alınan
  özellikler" (debounce, dairesel menü…) Ubikit'te yoktur.

### 9.3 Görünüm

**Tam siyah (varsayılan):** her monitör `#000000`; ortada `ubikit-cleaning-symbolic` (64 px), başlık "Klavye temizlik
için kilitlendi", alt yazı "Kilidi açmak için Esc tuşuna 5 kez basın", 5 ilerleme noktası (12 px; dolan nokta beyaz,
boş nokta %30 beyaz), beyaz kapsül düğme "Kilidi aç", altında "Fareyle yalnızca Kilidi aç düğmesi çalışır." ve
"Kilit %d dakika sonra kendiliğinden açılır". `MEDIA_KEYS_BLOCKED = false` ise (G1 yedek B) bir satır daha: "Ses,
parlaklık ve medya tuşları kilitliyken de çalışır."

**Ekranı görünür tut** (`keep_screen_visible` ∧ `VISIBLE_MODE`): kök aktör `rgba(0,0,0,0.01)` (§4.2); her monitörün
sağ üstünde, üst barın altında küçük HUD (`.ubikit-cleaning-hud`, 280 px): başlık + alt yazı, 6 px noktalar,
"Kilidi aç" düğmesi, kalan süre. Ekran içeriği görünür ama tıklanamaz.

Metinler Vorssaint Türkçesinden (R§10), hitap "siz"; "Fare ve izleme dörtgeni çalışmaya devam eder" Ubikit'te
yanıltıcı olacağı için "Fareyle yalnızca Kilidi aç düğmesi çalışır." ile değiştirilir (D14).

### 9.4 Esc sayacı (`cleaning/unlock.js`, saf; Vorssaint `CleaningUnlockCounter` birebir)

```js
export const UNLOCK_PRESSES = 5;
export const PRESS_WINDOW_MS = 6000;
export class UnlockCounter {
  press({isEscape, repeated, timeMs}) // → {count, unlocked}
  reset()
}
```

- `repeated` (otomatik tekrar, `FLAG_REPEATED`) → yok sayılır, sayaç değişmez.
- Esc değil (değiştiriciler ve G1 yedek A'da düşürülen sistem tuşları dahil; Shell'e ulaşan her `key-press`) → sayaç 0.
- Esc ∧ önceki Esc'ten bu yana > 6000 ms → sayaç 1 (yeni dizi).
- Esc ∧ ≤ 6000 ms → sayaç + 1; 5'te `unlocked: true`.
- Sabitler Rust `ubikit_core::cleaning` ile ortak vektördür (`tests/vectors/cleaning-unlock.json`, §19.6).

### 9.5 Açılış yolları

- Araçlar sekmesi kartı "Klavyeyi şimdi kilitle" (menü kapanır, 150 ms sonra `start('panel')`).
- Hızlı panel kutucuğu (§7.2).
- Ayarlar sayfası "Klavyeyi şimdi kilitle" → `Invoke(cleaning_mode, lock)` → `lock_seq` + 1 → eklenti
  `FeatureStateChanged`'de bildiği değerden büyük `lock_seq` görünce `start('settings')`. Eklenti bağlandığında ilk
  gördüğü `lock_seq`'i yalnızca kaydeder (yeniden yüklemede eski istek kilitlemez).
- Kısayol yok (Vorssaint).

### 9.6 Engellenemeyenler (dürüst not)

Ayar sayfasında ve kabulde açıkça yazılır (D12): "Ctrl+Alt+F1–F12 (konsol değiştirme) ve güç düğmesi
engellenemez. Konsol değiştirilirse temizleme modu kendiliğinden kapanır." Güç düğmesi davranışı
(`org.gnome.settings-daemon.plugins.power power-button-action`) değiştirilmez: geçici GNOME ayarı yazmak çökme sonrası
geri yükleme yükü getirir (R§11.4).

## 10. `scratchpad` (Karalama defteri)

### 10.1 Vorssaint → Ubikit eşlemesi (R§6)

| Vorssaint | Varsayılan | Ubikit | GSettings (`io.github.furkan.Ubikit.scratchpad`) |
|---|---|---|---|
| `scratchpadShortcutEnabled` / `scratchpadShortcut` | **false** / ⌃⌥⌘N | false / `<Control><Alt><Super>n` (boş, D8) | `shortcut-enabled (b)`, `ubikit-scratchpad-shortcut (as)` |
| `scratchpadRetention` | `never` | Aynı; `never` \| `day` \| `week` \| `month` | `retention (s)` |
| `scratchpadCloseOnClickOutside` | true | Aynı (iğnenin başlangıç durumu; iğne oturumluktur) | `close-on-click-outside (b)` |
| `scratchpadBackgroundOpacity` | 0,0 (0…1, adım 0,05) | Aynı aralık ve adım; GTK'da bulanıklık olmadığından eşleme `alpha(@window_bg_color, 0.85 + 0.15 × v)` (D23) | `background-opacity (u)` 0–100 (yüzde, adım 5) |
| `scratchpadTextSize` | 13 (10…22) | Aynı | `text-size (u)` |
| `panelUtilityScratchpad` | true | Araçlar sekmesi kartı | `show-in-panel (b)` |
| En çok 12 sekme, ad ≤ 40 karakter, metin sınırsız | — | 12 / 40; belge (JSON) ≤ 16 MiB (D24) | — |
| 0,8 s debounce, gizlerken anında kayıt, 0700/0600, atomik + geri okuma | — | Aynı (pencere debounce eder, daemon yazar) | — |
| Okunamayan belge kaydetmeye yetki vermez | — | Aynı (§10.6) | — |
| Ayar yedeğine defter dahil | — | **Dahil değil** (Ubikit kuralı: veri ayar değildir, Aşama 5 §13.6; D18) | — |
| Yüzer panel, başlangıç 380×300, en küçük 280×220, konum: imlecin ekranı, yatay orta, alttan %58 | — | GTK4 penceresi, aynı boyutlar; konum/üstte tutma Shell'de (Raf deseni) | — |

### 10.2 Süreç ve pencere (`ubikit-scratchpad`)

- `adw::Application` kimliği `io.github.furkan.Ubikit.Scratchpad`, `--gapplication-service` ile D-Bus etkinleştirme;
  pencere gizlendikten 60 s sonra süreç çıkar (`set_inactivity_timeout`; çıkmadan önce bekleyen kayıt boşaltılır).
  GApplication eylemleri: `show`, `hide`, `toggle` (parametresiz). Eylemleri yalnızca daemon çağırır (Aşama 5
  `ShelfApp` → `AppActivator` genelleştirmesi, D20). Elle başlatılınca (`activate`) pencere açılır.
- Daemon'la tek bağlantısı zbus vekilidir (`client.rs`, `ubikit-shelf/src/client.rs` deseni); belgeyi `load` ile alır,
  kalıcı veri tutmaz (D16). Özellik `running` değilse pencere "Karalama defteri kurulu değil" boş durumunu gösterir.
- **Pencere:** `adw::ApplicationWindow`, sistem başlık çubuğu yok (`adw::HeaderBar` kullanılmaz; Raf gibi dekorsuz
  görünüm, köşeleri yuvarlatılmış); üstteki sekme şeridi `gtk::WindowHandle` içindedir: şerit tutamaçtır, arka plan
  sürüklenmez (R§6.1). Başlangıç 380×300, en küçük 280×220, kenarlardan yeniden boyutlandırılabilir. Arka plan
  `.ubikit-scratchpad` CSS'i `background-opacity`'den.
- **Konum ve boyut** (`scratchpad/scratchpad-shell.js`): eklenti `window-created`'da `get_gtk_application_id()` (yoksa
  `get_wm_class()`) `io.github.furkan.Ubikit.Scratchpad` olan pencereyi tutar; ilk karede `make_above()`, `stick()`
  (tüm çalışma alanları), pencereye odak (`Main.activateWindow`; koordinatör kararı) ve konum: daha önce açıldıysa son
  çerçeve, aksi imlecin monitöründe yatay orta, merkez alttan %58, kenardan ≥ 16 px (§6 `place`). Kaydedilen çerçeve
  hiçbir monitörün çalışma alanıyla kesişmiyorsa yeniden ortalanır (R§6.1). GNOME 46'da layer-shell yok; pencere
  Alt+Tab ve Etkinlikler'de görünebilir (bilinen fark).
- **Son çerçeve daemon'dadır (koordinatör kararı):** eklentinin oturum kipi yoktur, bu yüzden GNOME her ekran
  kilidinde eklentiyi devre dışı bırakıp yeniden etkinleştirir; eklenti belleğindeki konum kaybolurdu. Eklenti pencere
  gizlenirken (ve boyut/konum değişimi bittikten 500 ms sonra) `Invoke(scratchpad, set_geometry, {x, y, width, height,
  monitor})` gönderir; daemon bunu GSettings anahtarı olarak değil (tercih değil, çalışma durumu) durum dosyası
  `~/.local/state/ubikit/scratchpad-geometry.json` (0600, atomik) olarak saklar ve durumda `geometry` alanında
  yayınlar; eklenti konumu her açılışta buradan okur. Ekran kilitleri, eklenti/servis yeniden başlatmaları ve oturumlar
  arasında korunur (Vorssaint "uygulama çalıştığı sürece"den geniş; bilinen fark). Bozuk/eksik dosya → `geometry:
  null` (varsayılan konum).
- **`disable()`/`enable()`:** `disable()` yalnızca sinyal bağlantılarını ve zamanlayıcıları keser; açık karalama
  penceresinden `make_above`/`stick` **kaldırılmaz**, pencere yerinde kalır. `enable()`'da eklenti
  `global.display.list_all_windows()` içinde pencereyi yeniden bulur, `make_above()`/`stick()`'i yeniden uygular ve
  izlemeye devam eder (yeniden konumlandırmaz).
- **Dışarı tıklayınca kapan:** pencere `notify::is-active` → `false` olunca, iğne kapalıysa ve dışa aktarma/yeniden
  adlandırma/onay iletişimi açık değilse gizlenir (R§6.2 `dismissesOnOutsideClick`). Gizlerken bekleyen kayıt hemen
  gönderilir (`flushSave`). **Taşıma/boyutlandırma dışarı tıklama değildir (2026-11-27, kabul düzeltmesi):** Wayland'da
  Mutter'ın taşıma/boyutlandırma kapması klavye odağını dışarı tıklama gibi alır; pencere ikisini ayırt edemez. Eklenti
  `global.display` `grab-op-begin`/`grab-op-end`'i karalama penceresi için `Invoke(scratchpad, set_grab, {active})` ile
  daemon'a bildirir, daemon durumda `grabbed` yayınlar; pencere `grabbed` iken gizlenmez, kapma bitince odak hâlâ
  dışarıdaysa olağan 200 ms beklemeyi yeniden başlatır. Eklenti kapalıysa (§24) bu koruma yoktur.
- Durum bildirimi: pencere görünürlük değişince `Invoke(scratchpad, report_visible, {visible})` (toggle kararı için).

### 10.3 Arayüz (R§6.1)

```
┌───────────────────────────────────────────── 380 px ┐
│ [Karalama defteri 1] [Alışveriş] [+]   [⋯] [📌] [✕] │
├──────────────────────────────────────────────────────┤
│ ⚠ Notlarınız kaydedilemedi. Çıkmadan önce başka bir  │ (yalnız hatada)
│   yere kopyalayın.                                   │
│ Bir şeyler yazın. Kendiliğinden kaydedilir.           │
│                                                      │
├──────────────────────────────────────────────────────┤
│ [Aa] [👁] [⧉ Tümünü kopyala] [💾] [⌫ Temizle]         │
└──────────────────────────────────────────────────────┘
```

- **Sekme şeridi:** `adw::TabBar` + `adw::TabView` (libadwaita 1.5); sekmeye tıkla seç; çift tık veya sağ tık menüsü
  → "Karalama defterini yeniden adlandır" (`adw::AlertDialog` + `gtk::Entry`, en çok 40 karakter) / "Karalama
  defterini kapat". "+" düğmesi ("Yeni karalama defteri"); 12'ye ulaşınca duyarsız, ipucu "En çok %d karalama defteri
  tutabilirsiniz" (`ngettext`). Sekme sürükleyerek yeniden sıralanabilir (`AdwTabView` yerleşik; sıra `reorder`
  eylemiyle kaydedilir). Dolu bir sekmeyi kapatmak onay ister: "“%s” ve içindeki her şey silinsin mi?" [İptal]
  [Sil] (`requires_close_confirmation`: metin boş değilse). Tek sekme kaldıysa "kapat" yoktur (§10.5).
- **Eylem menüsü** (`view-more-symbolic`): "Yeni karalama defteri", "Yeniden adlandır", "Kapat", "Dosya olarak
  kaydet", "Ayarlar" (daemon'un mevcut `OpenSettings("scratchpad")` yöntemi → `ubikit-settings --page=scratchpad`).
- **İğne** (`view-pin-symbolic`): ipucu "Açık tut" / "Dışarı tıklayınca kapat"; başlangıç değeri
  `close-on-click-outside`'ın tersi; oturumluk.
- **Gövde:** düzenleyici (B1'e göre `sourceview5::View` ya da `gtk::TextView`), sözcükten kaydırma, metin boyutu
  `text-size` pt (CSS), yer tutucu "Bir şeyler yazın. Kendiliğinden kaydedilir." (R§10). Yazım denetimi yok
  (Vorssaint'te de yok).
- **Alt çubuk:** "Biçimlendirme" (`format-text-bold-symbolic`; biçim çubuğunu aç/kapa, her açılışta kapalı başlar),
  "Önizleme" ("Biçimlendirmeyi göster" / "Metni düzenle"; metin boşsa gizli), "Tümünü kopyala" (GDK panosuna; 1,5 s
  "Kopyalandı" ✓), "Dosya olarak kaydet" (`gtk::FileDialog.save`, önerilen ad "<sekme adı> yyyy-MM-dd.txt", UTF-8,
  pencere süreci yazar — kullanıcının seçtiği yol), "Temizle" (tüm metni siler; tek Ctrl+Z ile geri alınır:
  `begin_user_action`/`end_user_action`).
- **Biçim çubuğu** (`format_bar.rs` → `ubikit_core::scratchpad::marks`, R§6.1): Kalın `**`, İtalik `*`, Üstü çizili
  `~~`, Kod `` ` `` (seçimi sarar; seçim zaten sarılıysa çözer; seçim yoksa işaret çifti eklenir ve imleç arasına
  konur), Başlık (`# ` → `## ` → `### ` → önek yok döngüsü), Madde `- `, Numaralı `1. `, Alıntı `> ` (seçili her satıra;
  hepsinde varsa kaldırır), Bağlantı (`[seçim](url)`, "url" yer tutucusu seçili). Her işaret tek geri almadır.
- **Önizleme** (`preview.rs`): salt okunur `gtk::TextView`; `markdown::render` blokları `GtkTextTag`'lere (başlık
  1–3 ölçekli kalın, liste girintisi ve "•"/"1.", alıntı sol kenar + soluk, kod bloğu eş aralıklı arka planlı, ayraç
  ince çizgi; satır içi kalın/italik/üstü çizili/kod/bağlantı — bağlantı tıklanınca `gtk::UriLauncher`). Depolanan
  metni asla değiştirmez.

### 10.4 Klavye (R§6.2; ⌘ → Ctrl)

| Tuş | Eylem |
|---|---|
| Ctrl+T | Yeni sekme (12'deyse yutulur, zil) |
| Ctrl+W | Seçili sekmeyi kapat (onaylı); tek sekme kaldıysa pencereyi gizle |
| Ctrl+F / Ctrl+G / Ctrl+Shift+G | Bul çubuğu (`gtk::SearchBar`, büyük-küçük harf duyarsız; B1'e göre `SearchContext` ya da `forward_search`) / sonraki / önceki |
| Esc | Bul çubuğu açıksa kapatır; değilse pencereyi gizler (IME ön düzenlemesi önceliklidir) |
| Ctrl+Z / Ctrl+Shift+Z | Geri al / yinele (düzenleyici yerleşik) |
| Ctrl+Page Up/Down | Önceki/sonraki sekme (`AdwTabView` yerleşik) |
| Karalama defteri kısayolu | Aç/kapa (Shell → daemon `toggle`) |

### 10.5 Belge kuralları (`ubikit_core::scratchpad`, R§6.3)

- Belge en az bir sekme içerir. Boş/eksik dosya → tek sekme, ad `default_name(1)`.
- **Ad:** boşluklar tek boşluğa indirgenir, baştaki/sondaki atılır, 40 karakterden (Unicode skaler) uzunsa kesilir;
  boş ad → yeniden adlandırma reddedilir (`InvalidArgs`), eski ad kalır. Varsayılan ad "Karalama defteri %d" — en
  küçük kullanılmamış n (1, 2, …); oluşturulduğu andaki dilde saklanır (kullanıcı adıyla aynı alan).
- `create` 12'de `Failed("En çok 12 karalama defteri tutabilirsiniz.")`; `close` son sekmede `Failed` (arayüz bu yolu
  göstermez); kapatılan seçiliyse komşusu (sağdaki, yoksa soldaki) seçilir.
- `save {id, text}` → metin değişmişse `modified_at = now` (UNIX saniyesi, kesirli); aynıysa hiçbir şey yazılmaz.
  Serileştirilmiş belge 16 MiB'ı aşacaksa `Failed` (ileti metni "too large" hatasıdır; `Failed` yalnızca metin taşır), bellek ve dosya değişmez.
- **Kendiliğinden temizleme** (`retention::apply`, R§6.3): `retention ≠ never` iken her sekmeye ayrı uygulanır; son
  düzenlemesi süreden eski (`now − modified_at > süre`) sekmenin **metni boşaltılır**, sekme ve adı kalır,
  `modified_at` değişmez. `modified_at` yoksa ya da gelecekteyse (saat geri gitmişse) temizlenmez. Uygulandığı anlar:
  özellik başlarken ve her `load`'da (Vorssaint "açılışta"; boşta zamanlayıcı yok, D25). Temizleme bir kayıttır
  (aşağıdaki yazma kuralları).

### 10.6 Depo ve yazma (daemon, `features/scratchpad.rs`)

- Dosya `~/.local/share/ubikit/scratchpad/pads.json` (§12.1). Okuma: `symlink_metadata` bağ ya da normal olmayan dosya
  → **okunamaz**; aksi `read_private(path, MAX_DOC_BYTES)`; `Missing` → boş belge; `Bytes` → çöz.
- **Okunamayan belge asla üzerine yazılmaz** (R§6.3 `canSave`): dosya var ama okunamıyor (izin, G/Ç hatası, bağ, çok
  büyük, geçersiz UTF-8/JSON, `format` farklı, `version > 1`) → `writable = false`: tüm değiştirici eylemler
  `Failed("Notlarınız açılamadı. Olduğu gibi bırakıldı.")` döner, dosyaya dokunulmaz. Pencere kalıcı bant gösterir:
  "Notlarınız açılamadı. Olduğu gibi bırakıldı." (R§6.3 Vorssaint metni) + "Tekrar dene" (`reload`) + "Klasörü aç" +
  "Kenara al ve yeni başla" (`set_aside`, onaylı: "Okunamayan dosya pads.json.bad-<zaman> adıyla saklanır ve boş bir
  defterle başlanır."). **Pencere yalnızca bandı gösterir** (koordinatör kararı): sekme şeridi ve düzenleyici boş ve
  duyarsızdır; hiçbir not metni gösterilmez. Kenara alma yalnızca kullanıcı eylemiyle olur ve dosya silinmez (Aşama
  5'in otomatik kenara almasından farkı, D17).
- **"Yazılamaz ama notlar var" durumu yoktur** (koordinatör kararı): daha önce başarıyla okunmuş bir belgeden sonra
  `reload` (ya da servis yeniden başlangıcındaki okuma) başarısız olursa daemon son iyi bellek kopyasını sunmaya devam
  etmez; okunamaz duruma düşer (`load` → `document: null`, `writable: false`), bellekteki belgeyi bırakır ve dosyaya hiç
  yazmaz. Pencere bu durumda da yalnızca bandı gösterir.
- Tek tek bozuk sekme (alan eksik/yanlış tip) atılmaz: belge bütün olarak okunamaz sayılır (notlar kısmi okunup kısmi
  yazılırsa kayıp olur, D17). Bilinmeyen alanlar yok sayılır; `selected_id` geçersizse ilk sekme.
- **Yazma:** her değiştirici eylemden sonra belge serileştirilir; son yazılanla aynıysa yazılmaz (R§6.3); aksi
  `write_private_atomic` (0600, dizin 0700, izinler her yazımda yeniden uygulanır) → `read_private` ile geri okunup
  baytlar karşılaştırılır (R§6.3 "yazım atomik ve geri okunarak doğrulanır"). Pencere zaten 0,8 s debounce ettiği
  için daemon ek birleştirme yapmaz; yazım `_saved` ile tamamlanır, `rev` artar.
- **Yazma hatası** (disk dolu, izin, geri okuma uyuşmazlığı): bellekteki belge korunur, sonraki değişiklikte yeniden
  denenir; durumda `save_error: true` ve `message`; pencerede kalıcı bant "Notlarınız kaydedilemedi. Çıkmadan önce
  başka bir yere kopyalayın." (R§6.3). Başarılı yazım bandı kaldırır.
- **Dışarıdan değişen dosya asla üzerine yazılmaz** (son inceleme R3, 2026-11-27): her yazımdan önce `pads.json`'un
  o anki baytları daemon'un en son okuduğu ya da yazdığı baytlarla karşılaştırılır (`persist::write_checked`); farklıysa
  (ikinci bir daemon, eşitleme aracı, elle düzenleme; dosya silinmiş ya da bağ olmuşsa da) yazılmaz, bellek korunur,
  durumda `save_error: true, conflict: true` ve "Not dosyası Ubikit dışında değişti. Birleştirmek için Tekrar dene'ye
  basın." iletisi yayımlanır. Pencere bandı "Tekrar dene" + "Tümünü kopyala" sunar; `reload` bu durumda dosyayı okur
  (üzerine yazmaz) ve pencere §18 birleştirme kuralıyla kendi metnini "(kaydedilmemiş kopya)" olarak korur. Hiçbir
  taraf kaybolmaz; kenara alma kendiliğinden yapılmaz.
- `stop`/`shutdown` bekleyen yazımı eşzamanlı boşaltır. Pencere kapanırken (`hide`, süreç çıkışı) kendi debounce'unu
  boşaltır; daemon erişilemezse metin pencere belleğinde kalır ve bant "Notlarınız kaydedilemedi…" görünür, pencere
  gizlenmez (kayıp önleme, D16).

## 11. GSettings

Tüm yeni anahtarlar `schema_defaults()`'a ve `data/io.github.furkan.Ubikit.gschema.xml`'e eklenir
(`tests/schema_xml.rs` eşleşmeyi denetler). Çekirdeğin `KeyType` kümesi (`b`, `u`, `s`, `as`) değişmez. Şema
kimlikleri `io.github.furkan.Ubikit.<id-kebab>`, yollar `/io/github/furkan/Ubikit/features/<id-kebab>/`. Kısayol
anahtarları `ubikit-` önekli ve küresel olarak benzersizdir (Aşama 1 D21).

### 11.1 `io.github.furkan.Ubikit.quick-launcher`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `shortcut-enabled` | `b` | `true` | "Hızlı panel kısayolu" |
| `ubikit-quick-launcher-shortcut` | `as` | `['<Control><Super>v']` | Mutter tuş bağlama anahtarı |
| `item-order` | `as` | `[]` | `ITEMS` kimlikleri; `clean_layout` (§7.2), en çok 64 |
| `hidden-items` | `as` | `[]` | `ITEMS` kimlikleri, tekil, en çok 64 |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi kartı |

### 11.2 `io.github.furkan.Ubikit.quick-toggles`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `show-empty-trash` | `b` | `true` | "Çöpü boşalt" satırı |
| `show-eject-disks` | `b` | `true` | "Tüm diskleri çıkar" satırı |
| `show-hidden-files` | `b` | `true` | "Gizli dosyalar" satırı |

Disk dışlama listesi yeni anahtar değildir: `io.github.furkan.Ubikit.monitor-disk eject-excluded` (Aşama 2) okunur.

### 11.3 `io.github.furkan.Ubikit.cleaning-mode`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `keep-screen-visible` | `b` | `false` | G2 başarısızsa ayarlarda gizli, etkisiz |
| `auto-unlock-minutes` | `u` | `5` | `<range min="1" max="60"/>`; dışı → 5 (okurken) |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi kartı |

### 11.4 `io.github.furkan.Ubikit.scratchpad`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `shortcut-enabled` | `b` | `false` | Vorssaint varsayılanı (D8) |
| `ubikit-scratchpad-shortcut` | `as` | `['<Control><Alt><Super>n']` | Mutter tuş bağlama anahtarı |
| `retention` | `s` | `'never'` | `<choices>` `never`, `day`, `week`, `month` |
| `close-on-click-outside` | `b` | `true` | iğnenin başlangıç durumu |
| `background-opacity` | `u` | `0` | `<range min="0" max="100"/>`; 5'in katına yuvarlanır (okurken) |
| `text-size` | `u` | `13` | `<range min="10" max="22"/>` |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi kartı |

### 11.5 Doğrulama ve yazma

- `settings::u32_range` yeni `u` aralıklarını, `settings::str_choices` `retention`'ı döndürür; içe aktarma Aşama 0–2
  kurallarıyla reddeder. `quick_launcher::clean_layout` ve `Prefs::read` fonksiyonları Aşama 2 §5.3 temizleme kuralını
  uygular (izinli küme dışı → varsayılan; anahtar yeniden yazılmaz; `warn` bir kez).
- Yazanlar: ayarlar uygulaması düz anahtarları doğrudan bağlar (Aşama 1 deseni); eklenti yazmaları yalnızca D-Bus
  eylemleriyle (`set_layout`) daemon'un `ctx.set`'i üzerinden gider (tek yazar kuralı).
- Daemon'un GNOME/GTK şemalarına yeni tek yazımı `show-hidden` anahtarlarıdır (yalnızca kullanıcı eylemiyle, §8.2).
- Dışa aktarma bu anahtarların hepsini içerir; not içeriği ayar değildir, dışa aktarılmaz (D18).

### 11.6 `io.github.furkan.Ubikit` (kök şema, 2026-11-27 eki)

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `language` | `s` | `'system'` | `<choices>` `system`, `tr`, `en`; Ubikit'in dili (§27); dışa aktarılır; bilinmeyen değer `system` sayılır |

## 12. Depolama biçimleri

Ortak kural Aşama 5 §14 ile aynıdır: `~/.local/share/ubikit/` ve altındaki her dizin **0700**, her dosya **0600**;
izinler her yazımda yeniden uygulanır; yazım atomiktir; okuma bağı izlemez. Şifreleme yoktur (Vorssaint'te de yok).

### 12.1 Karalama defteri — `~/.local/share/ubikit/scratchpad/pads.json`

```json
{
  "format": "ubikit-scratchpad",
  "version": 1,
  "selected_id": "0f6e…",
  "pads": [
    {"id": "0f6e…", "name": "Karalama defteri 1", "text": "# Yapılacaklar\n- süt", "modified_at": 1761650000.25},
    {"id": "9a1c…", "name": "Alışveriş", "text": "", "modified_at": null}
  ]
}
```

- Dizi sırası sekme sırasıdır. `id` = `glib::uuid_string_random()`. `modified_at` UNIX saniyesi (kesirli) ya da `null`
  (hiç düzenlenmemiş).
- Okuma kuralları §10.6; `.bad-<unix>` kopyaları yalnızca kullanıcının "Kenara al" eylemiyle oluşur, kendiliğinden
  silinmez (Aşama 5'in "en çok 3" budamasından farkı: not kopyaları kullanıcının verisidir).
- Eski Vorssaint biçimlerinden taşıma yok (Linux'ta öncülü yok).

### 12.2 Diğerleri

Hızlı panel, hızlı eylemler ve temizleme modu dosya yazmaz. Tek yeni durum dosyası
`${XDG_STATE_HOME:-~/.local/state}/ubikit/scratchpad-geometry.json` (0600; `{"x", "y", "width", "height",
"monitor"}`; koordinatör kararı, §10.2); ayar değildir, dışa aktarılmaz, `--purge` siler.

## 13. D-Bus eylemleri ve durum JSON'u

API sürümü **1** kalır (yalnızca eklemeler ve `GetCatalog`'dan gizli girdilerin çıkması, §2.3). Aşama 5 §15 kuralları
geçerlidir: her eylem güncel durumu döndürür; "→" ile gösterilen alanlar yalnızca o dönüştedir; eksik/yanlış tipli
argüman → `InvalidArgs`; sayılar aralığa kırpılır; çalışmayan özelliğe çağrı → `NotRunning`; `_` önekli iç eylemler
dışarıdan çağrılamaz. **Hiçbir durum sinyali not metni taşımaz** (sinyaller oturum veriyolundaki her dinleyiciye
gider, §16).

### 13.1 `quick_launcher`

```json
{"status": "running", "shortcut_enabled": true, "shortcut": "<Control><Super>v", "shortcut_ready": true,
 "shortcut_error": null, "show_in_panel": true, "open_seq": 0,
 "order": ["keep_awake", "cleaner", "quick_toggles", "mic_mute", "…", "shelf"], "hidden": ["mic_mute"]}
```

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `set_layout` | `{order: [s], hidden: [s]}` | `clean_layout` → `item-order`, `hidden-items` yazılır |
| `open` | `{}` | `open_seq` + 1 (ayarlar "Hızlı paneli aç") |
| `shortcut_status` | `{ok: b}` | Aşama 1 → `shortcut_error` |
| `retry` | — | Aşama 0 |

### 13.2 `quick_toggles`

```json
{"status": "running", "show_empty_trash": true, "show_eject_disks": true, "show_hidden_files": true,
 "hidden_files": false,
 "trash": {"available": true, "count": 8, "busy": false, "last": null},
 "eject": {"candidates": 1, "names": ["USB STICK"], "busy": false, "last": null}}
```

`count`/`candidates` son `refresh`'in sonucudur (`null`: henüz okunmadı). `last`: `{outcome: "done"|"failed", removed?,
failed?, message?, at}`; arayüz 2,4 s sonra yok sayar (§8.3). `names` yalnızca birim adlarıdır (Aşama 2 durumu da
bunları yayınlıyor).

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `refresh` | `{}` | çöp sayısı + aday diskler zaman uyumsuz okunur (`_count`); dönüşte eski değerler |
| `empty_trash` | `{confirmed: true}` | `confirmed` yoksa `InvalidArgs`; çalışan iş varsa yok sayılır; `trash.busy` → `_trash` |
| `eject_all` | `{}` | aday yoksa işlem yok; UDisks2 erişilemiyorsa `Failed` (Aşama 2 `udisks_down` metni); `eject.busy` → `_eject` |
| `set_hidden_files` | `{value: b}` | iki GTK anahtarı yazılır; yazılamazsa `Failed("Gizli dosyalar ayarı değiştirilemedi: {}")` |
| `retry` | — | |

### 13.3 `cleaning_mode`

```json
{"status": "running", "keep_screen_visible": false, "auto_unlock_minutes": 5, "show_in_panel": true,
 "lock_seq": 0, "active": false, "since": null, "last_end": null}
```

`active`/`since` Shell'in bildirdiğidir (`since` UNIX saniyesi); `last_end`: `{reason, at}`.

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `lock` | `{}` | `lock_seq` + 1 (ayarlar "Klavyeyi şimdi kilitle") |
| `report_active` | `{active: b, reason?: "button"\|"escape"\|"timeout"\|"locked"\|"session"\|"disabled"\|"grab_failed"}` | yalnızca eklenti çağırır; günlüğe yalnızca başlangıç/bitiş ve neden yazılır |
| `retry` | — | |

### 13.4 `scratchpad`

```json
{"status": "running", "rev": 17, "pad_count": 2, "writable": true, "save_error": false, "message": null,
 "visible": false, "shortcut_enabled": false, "shortcut": "<Control><Alt><Super>n", "shortcut_ready": true,
 "shortcut_error": null, "retention": "never", "close_on_click_outside": true, "background_opacity": 0,
 "text_size": 13, "show_in_panel": true,
 "geometry": {"x": 770, "y": 380, "width": 380, "height": 300, "monitor": 0}, "grabbed": false}
```

`geometry` son kaydedilen pencere çerçevesidir (yoksa `null`; §10.2, durum dosyasından).

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `load` | `{}` | kendiliğinden temizleme uygulanır → `{rev, document: {pads: [{id, name, text, modified_at}], selected_id}}` (okunamazsa `document: null`) |
| `save` | `{id, text}` | §10.5; `writable = false` → `Failed`; 16 MiB aşımı → `Failed` (çok büyük iletisi) |
| `create` | `{}` | → `{id}`; 12'de `Failed` |
| `rename` | `{id, name}` | `clean_name`; boş → `InvalidArgs` |
| `close` | `{id}` | son sekmede `Failed` |
| `select` | `{id}` | `selected_id` |
| `reorder` | `{ids: [s]}` | tüm kimliklerin permütasyonu değilse `InvalidArgs` |
| `reload` | `{}` | dosya yeniden okunur (okunamaz banttaki "Tekrar dene") |
| `set_aside` | `{}` | yalnızca `writable = false` iken: `pads.json` → `pads.json.bad-<unix>` (boş ad bulunana kadar), boş belge |
| `open` / `toggle` / `hide` | `{}` | `AppActivator` ile `show` / `toggle` / `hide` (D-Bus etkinleştirme; çağrı hemen döner, etkinleştirme hatası durumun `message` alanına yazılır) |
| `report_visible` | `{visible: b}` | yalnızca `ubikit-scratchpad` çağırır → `visible` |
| `set_geometry` | `{x: i, y: i, width: u, height: u, monitor: u}` | yalnızca eklenti çağırır; boyut 280–8192 / 220–8192'ye kırpılır; durum dosyasına atomik yazılır → `geometry` |
| `set_grab` | `{active: b}` | yalnızca eklenti çağırır (§10.2 taşıma/boyutlandırma kapması) → `grabbed`; `report_visible {visible: false}` ve özellik başlangıcı sıfırlar |
| `shortcut_status` / `retry` | | |

Not metni yalnızca `load` dönüşündedir; `save` dönüşü metni geri göndermez. `rev` her belge değişiminde artar; açık
pencere başka bir kaynaktan değişiklik görmez (tek pencere), `rev` yalnızca tutarlılık denetimi içindir.

### 13.5 Ayarlar ve eklenti arasında istek iletme

Ayarlar uygulaması Shell ile doğrudan konuşamaz; "Hızlı paneli aç" ve "Klavyeyi şimdi kilitle" daemon durumundaki
sayaçla (`open_seq`, `lock_seq`) iletilir (Aşama 5 `clear_seq` deseni). Eklenti bağlanınca ilk gördüğü değeri kaydeder,
yalnızca artışa tepki verir. **Daemon yeniden başlayınca** sayaçlar 0'dan başlar; eklenti servisin yeniden
göründüğünü (sahip değişimi) görünce ilk durumdaki değeri yeni taban olarak alır, Aşama 5 `followClearSeq` ile aynı
(uygulayıcının kararı, koordinatör onaylı).

### 13.6 Test nesnesi eklemeleri (`UBIKIT_DESKTOP_FAKE=1`)

`Apply` yeni işlemleri:

```
{"op":"desk_trash","count":N,"fail":["ad",…],"available":b}     sahte çöp: sayı, silinemeyecek öğe adları, erişilebilirlik
{"op":"desk_show_hidden","value":b}                            dışarıdan show-hidden değişimi (Nautilus Ctrl+H benzetimi)
{"op":"desk_show_hidden_fail","error":s|null}                  sonraki yazım hatası
```

`Calls()` ayrıca şunları döndürür: çöp boşaltmaları (silinen adlar), `show-hidden` yazımları (iki şema, değer),
`AppActivator` çağrıları (`io.github.furkan.Ubikit.Scratchpad` `show`/`toggle`/`hide`). Disk çıkarma `UBIKIT_SYSTEM_FAKE`
fikstürünün `udisks.eject_fail` ve `calls` kaydıyla sınanır (Aşama 2). Not deposu testleri gerçek dosya sistemini
geçici `XDG_DATA_HOME` ile kullanır; sahte duvar saati (`desk_wall`) kendiliğinden temizlemeyi sürer.

## 14. GNOME Shell eklentisi arayüzü

### 14.1 Kısayollar (`shortcuts.js`, `panel/model.js::KEYBINDINGS`)

| Özellik | Anahtar (şema) | Koşul | Kipler | Etkinleştirme |
|---|---|---|---|---|
| `quick_launcher` | `ubikit-quick-launcher-shortcut` (`…quick-launcher`) | `running ∧ shortcut_enabled ∧ shortcut_ready` | NORMAL \| OVERVIEW | `launcher` → `LauncherPanel.toggle()` |
| `scratchpad` | `ubikit-scratchpad-shortcut` (`…scratchpad`) | `running ∧ shortcut_enabled ∧ shortcut_ready` | NORMAL \| OVERVIEW | `scratchpad` → `Invoke(scratchpad, toggle)` |

`cleaning_mode` ve `quick_toggles` kısayol almaz (Vorssaint). `shortcut_ready` her iki özellikte her zaman `true`'dur
(devralma yok). Genel bakıştayken hızlı panel kısayolu önce genel bakışı kapatır.

### 14.2 Kontroller sekmesi

`quick_toggles` kurulu iken Kontroller sekmesinde (Uyanık tut ve Mikrofon satırlarından sonra, katalog sırası) bir
"Hızlı eylemler" bölüm başlığı ve altında `TogglesView`'in üç satırı (§8.4). Menü açılınca, sekme Kontroller ise bir
kez `refresh`. Görünürlük `show_*` alanlarından.

### 14.3 Araçlar sekmesi kartları

`tools-model.js::TOOL_CARDS` = `['clipboard', 'url', 'shelf', 'scratchpad', 'cleaning', 'launcher']`: Aşama 5 kartları
yerinde kalır, yeni üç kart sabit sırayla arkalarına eklenir (D26). Her kart `registerToolCard` ile kaydedilir ve
özellik kurulu ∧ `show_in_panel` iken görünür:

| Kart | Başlık | İçerik | Düğme |
|---|---|---|---|
| `scratchpad` | `ubikit-scratchpad-symbolic` + "Karalama defteri" | "%d karalama defteri" (`ngettext`, `pad_count`) + kısayol ipucu (açıksa) | "Karalama defterini aç" → `Invoke(scratchpad, open)`, menü kapanır |
| `cleaning` | `ubikit-cleaning-symbolic` + "Temizleme modu" | "Kilidi açmak için Esc tuşuna 5 kez basın." | "Klavyeyi şimdi kilitle" → menü kapanır, 150 ms → `start('panel')` |
| `launcher` | `ubikit-launcher-symbolic` + "Hızlı panel" | kısayol ipucu ("Ctrl+Super+V") | "Hızlı paneli aç" → menü kapanır, 100 ms → panel |

### 14.4 OSD ve ses

- Kilit kurulamadı: zil + OSD "Klavye kilitlenemedi"; güvenlik süresi doldu: OSD "Temizleme modu kendiliğinden kapandı".
- Hızlı panelde çalışmayan kutucuk, 12. sekmeden sonra Ctrl+T: zil (`play_from_theme('bell', …)`).
- Hızlı eylemler bildirim göstermez; sonuç satırın kendisindedir (Vorssaint).

## 15. Ayarlar uygulaması

### 15.1 Yönlendirme ve ortak bileşenler

- `client::has_page` dört özellik için `true`; her biri kendi kenar çubuğu girdisi (Vorssaint'te `QuickToolsSettings`
  bölümleri ayrı başlıklar).
- Her sayfa "Etkin" `Adw.SwitchRow` ile başlar (Aşama 1). Düz `b`/`u`/`s` anahtarları GSettings'e doğrudan bağlanır.
- Kısayol satırları `shortcut_row.rs` kaydedicisini ve `shortcut_conflicts.rs` çakışma uyarısını kullanır (Aşama 5).
- **Güvenilmeyen metin** (disk/birim adları, katalog ve servis metni, hata iletileri) her zaman `plain::row` /
  `plain::expander` ile verilir (Pango işaretlemesi kapalı; Aşama 5 kuralı). Sekme adları ayarlar uygulamasında hiç
  gösterilmez; `ubikit-scratchpad`'de sekme adları `adw::TabPage::set_title` (düz metin) ve onay metni
  `adw::AlertDialog` gövdesi `body-use-markup = false` ile verilir.
- Hub: §2.4 değişiklikleri.

### 15.2 "Hızlı Panel" sayfası (`quick_launcher`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `quick-launcher-enabled` | Enabled → Etkin | `enabled` |
| `quick-launcher-open` | Open quick panel → Hızlı paneli aç | düğme (`Invoke(quick_launcher, open)`); alt yazı "A floating panel with your favorite tools, summoned by a shortcut from anywhere." → "En sevdiğiniz araçları toplayan, her yerden kısayolla açılan yüzen bir panel." |
| `quick-launcher-edit-hint` | Arrange tools → Araçları düzenle | bilgi: "Use the tune button to choose, hide and drag the tools around." → "Araçları seçmek, gizlemek ve sürüklemek için ayar düğmesini kullanın." (R§10) |
| `quick-launcher-shortcut-enabled` | Quick panel shortcut → Hızlı panel kısayolu | `shortcut-enabled` |
| `quick-launcher-shortcut` | Shortcut → Kısayol | kaydedici (`ubikit-quick-launcher-shortcut`) |
| `quick-launcher-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |

### 15.3 "Hızlı Eylemler" sayfası (`quick_toggles`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `quick-toggles-enabled` | Enabled → Etkin | `enabled`; alt yazı "One-click actions that GNOME's quick settings don't have, in the Controls tab and the quick panel." → "GNOME hızlı ayarlarında olmayan tek tıklık eylemler; Kontroller sekmesinde ve hızlı panelde." |
| `quick-toggles-show-empty-trash` | Empty the Trash → Çöpü boşalt | `show-empty-trash`; alt yazı "Always asks first. This can't be undone." → "Her zaman önce sorar. Bu geri alınamaz." |
| `quick-toggles-show-eject` | Eject all disks → Tüm diskleri çıkar | `show-eject-disks` |
| `quick-toggles-show-hidden-files` | Show or hide hidden files → Gizli dosyaları göster veya gizle | `show-hidden-files`; alt yazı "Files and file dialogs follow it right away." → "Dosyalar ve dosya seçme pencereleri hemen uyar." |
| `quick-toggles-eject-excluded` | Excluded Drives → Hariç Tutulan Sürücüler | Aşama 2 `monitor/features.rs` grubunun aynısı (`excluded_drives_group()`; "Sürücü Ekle…", satır başına "Kaldır"); alt yazı (mevcut msgid) "Drives on this list are never ejected by Eject All." ; disk adları `plain::row`. "Sürücü Ekle…" menüsünün adları bu sayfada `quick_toggles` durumundan (`eject.names`, `refresh` sonrası) gelir, `monitor_disk` kurulu olmasa da çalışır (uygulayıcının kararı, koordinatör onaylı) |

Grup: "Gösterilen eylemler" (açıklama "Kontroller sekmesinde ve hızlı panelde hangi eylemlerin görüneceğini seçin.").

### 15.4 "Temizleme Modu" sayfası (`cleaning_mode`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `cleaning-mode-enabled` | Enabled → Etkin | `enabled` |
| `cleaning-mode-lock-now` | Lock keyboard now → Klavyeyi şimdi kilitle | düğme (`Invoke(cleaning_mode, lock)`); alt yazı "Press Escape 5 times or click Unlock to unlock." → "Kilidi açmak için Esc tuşuna 5 kez basın ya da Kilidi aç'a tıklayın." |
| `cleaning-mode-keep-visible` | Keep screen visible → Ekranı görünür tut | `keep-screen-visible`; alt yazı "Shows a discreet indicator in the corner of the screen instead of blacking out content. Clicks stay blocked." → "İçeriği karartmak yerine ekranın köşesinde küçük bir gösterge gösterir. Tıklamalar yine engellenir."; G2 başarısızsa satır gizli, yerine `cleaning-mode-visible-note` (§4.2 notu) |
| `cleaning-mode-auto-unlock` | Unlock automatically after → Kilidi kendiliğinden aç | `Adw.SpinRow` 1–60, sonek "dakika"; alt yazı "A safety net in case the keyboard and mouse both stop responding." → "Klavye ve fare yanıt vermezse diye bir güvenlik önlemi." |
| `cleaning-mode-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |
| `cleaning-mode-limits` | What can't be blocked → Engellenemeyenler | bilgi: §9.6 metni; G1 yedek B'de ek cümle "Ses, parlaklık ve medya tuşları kilitliyken de çalışır." |

### 15.5 "Karalama Defteri" sayfası (`scratchpad`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `scratchpad-enabled` | Enabled → Etkin | `enabled` |
| `scratchpad-open` | Open scratchpad → Karalama defterini aç | düğme (`Invoke(scratchpad, open)`); alt yazı "Floating pads for short-lived notes." → "Kısa ömürlü notlar için yüzen defterler." |
| `scratchpad-shortcut-enabled` | Scratchpad shortcut → Karalama defteri kısayolu | `shortcut-enabled` |
| `scratchpad-shortcut` | Shortcut → Kısayol | kaydedici |
| `scratchpad-retention` | Clear on its own → Kendiliğinden temizle | `Adw.ComboRow`: Never → Hiçbir zaman / After a day unused → Bir gün kullanılmayınca / After a week unused → Bir hafta kullanılmayınca / After a month unused → Bir ay kullanılmayınca (R§10); alt yazı "Empties a pad's text, not the pad, when it opens." → "Defter açılırken yalnızca metni boşaltır, sekme kalır." |
| `scratchpad-close-outside` | Close when I click outside → Dışarı tıklayınca kapat | `close-on-click-outside`; alt yazı "The pin button changes this until the scratchpad closes." → "İğne düğmesi bunu defter kapanana kadar değiştirir." |
| `scratchpad-opacity` | Background → Arka plan | `Gtk.Scale` 0–100 adım 5, uç etiketleri "Translucent" → "Yarı saydam" / "Opaque" → "Opak" |
| `scratchpad-text-size` | Text size → Metin boyutu | `Adw.SpinRow` 10–22 |
| `scratchpad-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |
| `scratchpad-storage` | Storage location → Depolama konumu | "~/.local/share/ubikit/scratchpad" + "Klasörü aç"; alt yazı "Not encrypted; only your account can read it. Not included in settings export." → "Şifrelenmez; yalnızca sizin hesabınız okuyabilir. Ayar dışa aktarımına dahil değildir." |

### 15.6 Arama dizini (`search.rs`)

§15.2–15.5'teki **her satır** (koşullu gizlenen `cleaning-mode-keep-visible` / `cleaning-mode-visible-note` dahil)
`ENTRIES`'e `SearchEntry {page, row, title, subtitle, keywords}` olarak eklenir (başlık/alt yazı msgid'leri sayfanın
kullandığıyla aynı; satır widget adı = satır kimliği). `quick-toggles-eject-excluded` yeni bir satır kimliğidir (Aşama
2'deki `monitor-eject-excluded` ile aynı başlık, farklı sayfa). Anahtar sözcükler (msgid, virgüllü):

| Sayfa | Anahtar sözcükler |
|---|---|
| Hızlı panel | "launcher, tools, grid, palette" |
| Hızlı eylemler | "trash, eject, disk, USB, hidden files, dotfiles" |
| Temizleme modu | "clean, keyboard, lock, wipe" |
| Karalama defteri | "notes, notepad, memo, markdown, text" |
| Kısayol satırları | "keyboard, hotkey" (Aşama 5 ile aynı) |

Mevcut testler (`every_entry_names_a_real_page_and_a_unique_row`, `every_entry_matches_its_page_source`,
`every_named_row_of_a_settings_page_has_an_entry`, `every_feature_page_has_entries`) dört yeni sayfayı kapsar; ayrıca
§2.4'teki "gizli kimlik sonuçta yok" denetimi.

## 16. Gizlilik ve güvenlik

**Tehdit modeli** Aşama 5 §18 ile aynıdır: tek kullanıcılı masaüstü; 0700/0600 izinleri başka kullanıcılara karşı
korur; aynı kullanıcının süreçleri not dosyasını zaten okuyabilir ve oturum veriyolundan `load` çağırabilir (dosyayı
okumakla eşdeğer). Flatpak/sıkı snap uygulamaları `io.github.furkan.Ubikit1`'e varsayılan olarak ulaşamaz. Sınır
ayarlar sayfasında dürüstçe yazılır ("Şifrelenmez; yalnızca sizin hesabınız okuyabilir.").

**Karalama defteri:**

1. Not metni ağa çıkmaz; telemetri yok. Günlüklere **asla metin veya sekme adı yazılmaz**: yalnızca eylem, sekme
   sayısı, bayt boyutu, hata türü. Hata iletileri içerik alıntılamaz.
2. Durum sinyalleri metin ve sekme adı taşımaz (yalnızca `pad_count`, `rev`, bayraklar); metin yalnızca `load`
   dönüşündedir.
3. Okunamayan dosyanın üzerine hiçbir koşulda yazılmaz; bağ izlenmez; kenara alma yalnızca kullanıcı eylemiyle ve
   silmeden (§10.6). Yazım geri okunarak doğrulanır.
4. "Dosya olarak kaydet" yalnızca kullanıcının portal/`GtkFileDialog` ile seçtiği yola yazar; var olan dosyanın üzerine
   yazma onayını GTK iletişimi ister.
5. Ayar dışa aktarımı not içermez; `uninstall.sh --purge` `~/.local/share/ubikit` ile birlikte notları siler (kaldırma
   çıktısında yazılır).

**Hızlı eylemler:**

1. Çöp boşaltma geri alınamaz: her yüzeyde satır içi onay + D-Bus'ta `confirmed: true` şartı; Ubikit kendiliğinden
   (zamanlayıcıyla, uyarıyla) asla boşaltmaz. Silme `trash:///` üzerinden yapılır; Ubikit çöp dizinlerinde kendi yol
   hesabı yapmaz (bağ/yol kaçışı riski yok).
2. Disk çıkarma yalnızca `ejectable` (harici veri yolu ya da çıkarılabilir ortam, kök değil) ∧ dışlanmamış birimlerde;
   UDisks2'nin kendi polkit kuralları geçerlidir (yerel etkin oturumda parolasız). Ubikit `sudo`/`pkexec` çalıştırmaz.
3. `show-hidden` yazımı yalnızca kullanıcı eylemiyle; başka GTK/GNOME anahtarı yazılmaz.

**Temizleme modu:**

1. **Asla çıkışsız kilit yok:** kapma alınamazsa kilit kurulmaz; "Kilidi aç" düğmesi her monitörde ve her kipte
   çalışır; Esc×5; güvenlik süresi (1–60 dk) devre dışı bırakılamaz; ekran kilidi, oturum değişimi ve eklentinin
   kapatılması kilidi bitirir; mod kalıcı değildir (Shell yeniden başlarsa kilit yoktur).
2. Basılan tuşlar kaydedilmez (yalnızca sayaç; prototip dışında hiçbir `keyval` günlüğe yazılmaz).
3. Güç düğmesi ve VT değiştirme engellenemez; bu dürüstçe yazılır, GNOME güç ayarına dokunulmaz (§9.6).

**Hızlı panel:** hiçbir veri tutmaz (yalnızca sıra/gizli listesi); D-Bus üzerinden araç başlatma, kullanıcıya kısayol
ya da tıklama olmadan tetiklenebilen yeni bir yüzey açmaz (`open` yalnızca paneli gösterir).

**Ajan/geliştirme kuralı:** Uygulayıcı ajanlar `sudo`/`pkexec`/polkit gerektiren hiçbir adımı çalıştırmaz;
`libgtksourceview-5-dev` kurulumu, fiziksel tuş/dokunmatik yüzey/fare ölçütleri ve USB disk takma **kullanıcı
tarafından elle** yapılır (§4, §23'te işaretli).

## 17. Dil desteği

- Yeni metinler İngilizce kaynaklı; Rust `gettext`/`ngettext`, JS `_()`/`ngettext()`. Yeni dosyalar (`ubikit-scratchpad`
  kaynakları, eklentinin yeni modülleri, dört ayar sayfası) `po/POTFILES`'a; `po/check-extraction.sh` bunları da
  denetler. `ubikit-scratchpad` `ubikit` metin alanını `ubikit-shelf` gibi kullanır (`i18n.rs`). `make check-po` Türkçe
  çevirinin **eksiksiz** olmasını zorlar; §2.4'te silinen msgid'ler (`Not planned`, `Not available on Ubuntu`) düşer.
- Vorssaint'in Türkçe metinleri olduğu yerde onlar kullanılır (R§10); "Mac" → "bilgisayar", "⌘" → "Ctrl", "Finder" →
  "Dosyalar", "Çöp Sepeti" → "Çöp" (GNOME terimi), hitap "siz" (Vorssaint'in "bas" → "basın").
- Terim sözlüğü (bağlayıcı):

| İngilizce | Türkçe |
|---|---|
| Quick Panel / Quick panel / Open quick panel | Hızlı Panel / Hızlı panel / Hızlı paneli aç |
| Use the tune button to choose, hide and drag the tools around. | Araçları seçmek, gizlemek ve sürüklemek için ayar düğmesini kullanın. |
| All tools are hidden. Use the tune button to add them back. | Tüm araçlar gizli. Geri eklemek için ayar düğmesini kullanın. |
| Add back / Edit / Hide / Back / Close | Geri ekle / Düzenle / Gizle / Geri / Kapat |
| Arrows navigate, Enter opens, 1 to 9 open directly | Oklar gezinir, Enter açar, 1-9 doğrudan açar |
| Quick Toggles / Quick toggles | Hızlı Eylemler / Hızlı eylemler |
| Empty the Trash / Empty the Trash? / All items in the Trash will be removed. This can't be undone. | Çöpü boşalt / Çöp boşaltılsın mı? / Çöpteki tüm öğeler kaldırılacak. Bu geri alınamaz. |
| The Trash is empty / %d item(s) | Çöp boş / %d öğe |
| Eject all disks / No disks to eject / %d disk(s) | Tüm diskleri çıkar / Çıkarılacak disk yok / %d disk |
| Show hidden files / Hide hidden files | Gizli dosyaları göster / Gizli dosyaları gizle |
| Working… / Could not complete. | Çalışıyor… / Tamamlanamadı. |
| Cleaning Mode / Cleaning mode / Lock keyboard now | Temizleme Modu / Temizleme modu / Klavyeyi şimdi kilitle |
| Keyboard locked for cleaning / Press Escape 5 times to unlock / Unlock | Klavye temizlik için kilitlendi / Kilidi açmak için Esc tuşuna 5 kez basın / Kilidi aç |
| Only the Unlock button responds to the mouse. | Fareyle yalnızca Kilidi aç düğmesi çalışır. |
| Unlocks on its own in %d minute(s) / Cleaning mode ended on its own / Could not lock the keyboard | Kilit %d dakika sonra kendiliğinden açılır / Temizleme modu kendiliğinden kapandı / Klavye kilitlenemedi |
| Keep screen visible / Unlock automatically after | Ekranı görünür tut / Kilidi kendiliğinden aç |
| Scratchpad / Scratchpad %d / New scratchpad / Rename scratchpad / Close scratchpad | Karalama Defteri (katalog) · Karalama defteri / Karalama defteri %d / Yeni karalama defteri / Karalama defterini yeniden adlandır / Karalama defterini kapat |
| You can keep up to %d scratchpads / Delete “%s” and everything in it? | En çok %d karalama defteri tutabilirsiniz / “%s” ve içindeki her şey silinsin mi? |
| Type anything. It saves by itself. | Bir şeyler yazın. Kendiliğinden kaydedilir. |
| Keep open / Close when I click outside | Açık tut / Dışarı tıklayınca kapat |
| Formatting / Show formatting / Edit text / Copy all / Copied / Save as file / Clear | Biçimlendirme / Biçimlendirmeyi göster / Metni düzenle / Tümünü kopyala / Kopyalandı / Dosya olarak kaydet / Temizle |
| Bold / Italic / Strikethrough / Code / Heading / Bulleted list / Numbered list / Quote / Link | Kalın / İtalik / Üstü çizili / Kod / Başlık / Madde işaretli liste / Numaralı liste / Alıntı / Bağlantı |
| Clear on its own / Never / After a day/week/month unused | Kendiliğinden temizle / Hiçbir zaman / Bir gün/hafta/ay kullanılmayınca |
| Your notes could not be opened. They were left unchanged. | Notlarınız açılamadı. Olduğu gibi bırakıldı. |
| Your notes could not be saved. Copy them elsewhere before quitting. | Notlarınız kaydedilemedi. Çıkmadan önce başka bir yere kopyalayın. |
| Set aside and start over / Try again / Open folder | Kenara al ve yeni başla / Tekrar dene / Klasörü aç |

## 18. Hata yönetimi

| Durum | Davranış |
|---|---|
| Modal kapma `KEYBOARD` içermiyor (hızlı panel) | Panel açılmaz, zil |
| Modal kapma `KEYBOARD` içermiyor (temizleme) | Kilit kurulmaz, zil + OSD "Klavye kilitlenemedi", `report_active {active: false, reason: "grab_failed"}` |
| Kilit sürerken eklenti devre dışı (ekran kilidi dahil) / Shell yeniden başlar | `disable()` kilidi eşzamanlı bitirir, neden gözlenen olaydır (`"locked"` ya da `"disabled"`); `enable()` temiz başlar, daemon'daki `active` kalıntısı düzeltilir (§9.2); Shell yeniden başlarsa kilit yoktur |
| Kilitliyken servis kapandı | Kilit sürer (yerel); `report_active` hatası yok sayılır; güvenlik süresi eklentidedir |
| G1/G2 başarısız | §4 yedekleri; ayarlarda dürüst not |
| Hızlı panelde öğenin özelliği `error` | Kutucuk soluk + ipucu ileti; tıklama özelliğin ayar sayfasını açar |
| `item-order`/`hidden-items` geçersiz | `clean_layout` temizler, `warn` bir kez, anahtar yeniden yazılmaz |
| `trash:///` yok (gvfs yok) | `trash.available = false`, satır duyarsız, "Çöp bu oturumda kullanılamıyor" |
| Çöpte bazı öğeler silinemedi | `last.outcome = "failed"`, "Çöpteki %d öğe silinemedi." (2,4 s); silinenler gitmiştir |
| UDisks2 erişilemiyor | `eject_all` → `Failed` (Aşama 2 metni); satırda 2,4 s |
| Disk meşgul | `last.message` UDisks metni (Aşama 2 `eject_message`); diğer sürücülere devam edilir |
| `show-hidden` yazılamadı | `Failed("Gizli dosyalar ayarı değiştirilemedi: {}")` |
| Not dosyası okunamıyor (ilk okumada ya da önceki iyi okumadan sonra `reload`'da) | `document: null`, `writable = false`, pencerede yalnızca Vorssaint bandı ("Tekrar dene", "Kenara al ve yeni başla"), düzenleyici boş ve duyarsız, dosyaya dokunulmaz (§10.6) |
| Not dosyası, gönderilmemiş metin varken okunamaz hâle geliyor (uygulama ekranındaki sekmeleri tutar, D16) | Bant: "Notlarınız kaydedilemiyor: not dosyası okunamıyor. Yazdıklarınız bu pencerede duruyor." + "Tekrar dene" (`reload`) + "Klasörü aç" + "Kenara al ve yeni başla"; bu durumda kenara alma, ekrandaki sekmeleri yeni dosyaya kaydeder (boş başlamaz). Pencere kapatılmak/gizlenmek istenirse onay: "Kaydedilmemiş notlar kaybolacak." + "Tümünü kopyala" (bütün sekmelerin metni panoya) + "Yine de kapat". Sistem hata metni hiçbir zaman işaretleme (Pango) olarak gösterilmez. (2026-11-27 koordinatör kararı, Görev 17 incelemesi) |
| Not yazılamadı / geri okuma uyuşmuyor | Bellek korunur, `save_error`, kalıcı bant; sonraki değişiklikte yeniden denenir |
| Belge 16 MiB'ı aşacak | `save` → `Failed` (çok büyük iletisi); pencere bandı "Bu not çok büyük; son değişiklik kaydedilmedi." |
| `ubikit-scratchpad` etkinleştirilemiyor | `open` hemen döner (etkinleştirme zaman uyumsuzdur); hata durumun `message` alanına "Karalama defteri açılamadı: {}" olarak yazılır; panel kartında ileti |
| Pencere açıkken daemon yeniden başladı | Pencere sonraki kaydı yeniden dener; `NotRunning`/bağlantı hatasında bant + pencere gizlenmez (§10.6) |
| `sourceview5` yok (B1) | Derleme zamanı kararı; GtkTextView yedeği (§4.3) |
| Kısayol Mutter tarafından reddedildi | `shortcut_error` (Aşama 1); ayarlar uyarısı |
| Saklı kimlikle `SetInstalled`/`Invoke` | `NotImplemented` (§2.3) |
| Dışarıdan `_` önekli eylem | `InvalidArgs("Bilinmeyen eylem: {}")` |

Günlük: `journalctl --user -u ubikitd`, `journalctl --user -b _COMM=gnome-shell`,
`journalctl --user -b _COMM=ubikit-scratchpad`.

## 19. Test stratejisi

Tüm otomatik testler yalıtılmıştır: özel D-Bus veriyolu (`dbus-run-session`, `UBIKIT_TEST_BUS`),
`GSETTINGS_BACKEND=memory`, geçici `HOME`/`XDG_DATA_HOME`/`XDG_STATE_HOME`/`XDG_CONFIG_HOME`/`XDG_RUNTIME_DIR`, sahte
masaüstü portları (`UBIKIT_DESKTOP_FAKE=1`, `FakeDesktop`) ve sahte sistem kaynakları (`UBIKIT_SYSTEM_FAKE=1`).
Hiçbir otomatik test gerçek çöpe, gerçek diske, gerçek dconf'a, kullanıcının not dosyasına veya gerçek Shell
kapmasına dokunmaz.

### 19.1 `ubikit-core` birim testleri

- `catalog`: `hidden_entries_are_reserved` (§2.2: 27 gizli kimlik, 37 görünür, gizlilerin hepsi uygulanmamış, ön
  ayarlar yalnızca görünür girdiler), `implemented_set_matches_phase_six`, `tools_entries_match_phase_six`,
  `retired_ids_are_never_reused` (`dynamic_island_is_the_last_phase` kaldırıldı); `presets_reference_visible_features`
  (2 ön ayar).
- `runtime`: `catalog_json` gizli girdi ve boş grup içermez (`windows_dock`, `mouse_keyboard` yok), her girdide
  `planned: true`; saklı kimlikle `set_installed` → `NotImplemented`; emekli kimlikle `set_installed`/`invoke`/`state`
  → `UnknownFeature` (`retired_ids_are_unknown`).
- `transfer`: `reserved_ids_are_skipped_on_import`.
- `quick_launcher::clean_layout`: boş → varsayılan sıra; bilinmeyen/yinelenen atılır; eksik öğe komşusunun arkasına;
  gizli listede `ITEMS` dışı atılır; sonuç her zaman tam permütasyon; 64 sınırı.
- `toggles`: aday süzgeci (kök, iç disk, dışlanan ad/UUID/yol/son bileşen; Aşama 2 `is_excluded` vektörleri), sürücü
  başına tekilleştirme (aynı USB'nin iki bölümü → bir çıkarma), sonuç birleştirme ("ikinci birim zaten gitti" başarı).
- `cleaning`: sabitler ortak vektörle (§19.6).
- `scratchpad`:
  - `mod`: 12 sınırı; ad temizleme (çoklu boşluk, baş/son, 40 Unicode skaler; birleşik işaretli bir karakter 40.
    konumda kesilirse işaret de atılır, yarım karakter kalmaz), boş ad reddi; `default_name` en küçük boş n; son sekme kapatılamaz; seçili
    kapatılınca komşu; aynı metinle `save` değişiklik değil; 16 MiB sınırı (sınırda/aşımda).
  - `retention`: dört seçenek saniyeleri; süreden eski metin boşalır, sekme ve ad kalır; `modified_at = null` ve
    gelecekteki `modified_at` temizlenmez; `never` hiçbir şey yapmaz.
  - `persist`: gidiş-dönüş; bilinmeyen alan yok sayılır; `selected_id` geçersiz → ilk; `version > 1`, farklı
    `format`, bozuk JSON, geçersiz UTF-8, çok büyük, eksik alanlı sekme → `Unreadable` (dosya baytları değişmeden
    kalır); bağ ve FIFO → `Unreadable` (okuma bloklamaz); eksik → `Empty`; yazım 0600/0700 ve geri okuma.
  - `marks` (`tests/vectors/scratchpad-marks.json`): her işaret için sar/çöz/boş seçim; başlık döngüsü dört adım; çok
    satırlı önek ekleme/kaldırma; bağlantıda "url" seçimi; çok baytlı karakterlerde konumlar (karakter, bayt değil;
    "İğdır ğüşıöç" gibi Türkçe metinde seçim sınırları korunur).
  - `markdown`: başlık 1–3 (`####` paragraf kalır), iç içe listeler, sıralı liste numaraları, alıntı, çit içi kod
    bloğunda işaret yorumlanmaz, ayraç (`---`, `***`), satır içi aralıklar ve kaçışlar.

### 19.2 `ubikitd` birim testleri (sahteler)

`Runtime<MemoryBackend>` + `FakeDesktop` + sahte metrik kaynakları + geçici dizinler:

- `quick_launcher`: `set_layout` → anahtarlar + durum; `open` → `open_seq` artar.
- `quick_toggles`: `refresh` → `_count` sonrası `trash.count`, `eject.candidates`; `empty_trash` `confirmed`'sız
  `InvalidArgs`; `desk_trash fail` ile kısmi hata ve 2,4 s'lik `last`; ikinci `empty_trash` `busy` iken yok sayılır;
  `eject_all` sahte UDisks çağrı sırası (sürücü başına bir), `eject_fail` metni, `monitor_disk` kurulu değilken çalışma;
  `set_hidden_files` iki şemaya yazım + `desk_show_hidden` dış değişimi `hidden_files`'a yansır.
- `cleaning_mode`: `lock` → `lock_seq`; `report_active` → `active/since/last_end`; `auto-unlock-minutes = 0` ve `99`
  okurken 5.
- `scratchpad`: `load` + kendiliğinden temizleme (`desk_wall`); `save` → dosya + `rev`; aynı metin → yazım yok;
  okunamayan dosyada tüm değiştiricilerin `Failed` olması ve dosya baytlarının değişmemesi; `set_aside` → `.bad-<unix>`
  + boş belge; yazma hatası (salt okunur dizin) → `save_error`, sonra dizin yazılabilir olunca düzelme; `open`/`toggle`
  → `AppActivator` çağrıları; `stop` bekleyen yazımı boşaltır.

### 19.3 D-Bus entegrasyon testleri (özel bus, `crates/ubikitd/tests/dbus_tools.rs`)

Servis `UBIKIT_DESKTOP_FAKE=1`, `UBIKIT_SYSTEM_FAKE=1`, `GSETTINGS_BACKEND=memory` ve geçici XDG dizinleriyle başlar.

1. `GetCatalog`: 37 girdi, gizli 27 kimliğin hiçbiri yok, iki boş grup yok, `presets` yalnız `essential` ve `battery`;
   dört özellik `implemented: true`. `SetInstalled("window_layout", true)` → `NotImplemented`;
   `SetInstalled("island", true)` → `UnknownFeature`. Saklı ve emekli kimlikli içe aktarma `Ok` + `skipped`.
2. Dört özelliği kur → §13 durum alanlarının tamamı.
3. Hızlı eylemler: `refresh`; `empty_trash {confirmed: true}` → `Calls` silinen adlar; `eject_all` → sahte UDisks
   çağrıları; `set_hidden_files true` → `Calls` iki yazım.
4. Karalama defteri: `create` × 11 → 12 sekme, 13. `Failed`; `save`/`rename`/`reorder`/`close`; `pads.json` 0600,
   dizin 0700; servis SIGTERM + yeniden başlatma → belge korunur; dosyaya çöp yazıp yeniden başlatma → `writable:
   false`, dosya baytları aynı, `set_aside` sonrası `.bad-*` var.
5. `FeatureStateChanged` sinyallerinde not metni ve sekme adı geçmez (`dbus-monitor` eşdeğeri: sinyal gövdelerinde test
   metni aranır).
6. İç eylemler (`_trash`, `_eject`, `_count`, `_saved`) dışarıdan → `InvalidArgs`.
7. `ExportSettings` not içermez; seçenek dışı `retention` ve aralık dışı `auto-unlock-minutes` içe aktarımı reddedilir.

### 19.4 Eklenti testleri (`gjs -m tests/extension/run.js`)

- Saf modüller: `surface-model.js` (monitör/konum, %62/%58, 16 px kenar, ölçek, dışarı tıklama), `launcher-model.js`
  (görünür kutucuk kuralı: gizli/kurulu değil/uygulanmamış/`RUN`'da yok; `gridIndex` Vorssaint vektörleri; §7.4 tuş
  tablosunun tamamı; Esc sırası; düzenleme gizle/geri ekle/Alt+ok taşı; 1–9 rozetleri; yeşil nokta koşulları;
  `launchDelay`), `toggles-model.js` (satır başlıkları, duyarlılık, durum makinesi ve 2,4 s, onay adımı),
  `unlock.js` (`tests/vectors/cleaning-unlock.json`), `tools-model.js` (altı kart, `show_in_panel`), `model.js`
  (`visibleFeatures` eski biçimli katalogda `planned: false` / `support: 'none'` girdilerini atar; iki yeni
  `KEYBINDINGS` girdisi).
- **Sahte Shell ile `ModalSurface` ve `CleaningMode`:** `harness.js`'e `FakeMain` (`pushModal` → `FakeGrab`
  `get_seat_state` ayarlanabilir, `popModal` kaydı, `sessionMode` olayları) + sahte saat + sahte işaretçi maskesi:
  kapma başarısızsa kilit yok ve OSD; fare basılıyken 5 s bekleme; Esc×5 ile açılma; otomatik tekrar sayılmaz; başka
  tuş sıfırlar; güvenlik süresi dolunca açılma; `isLocked` → bitiş; `lock_seq` ilk değer yok sayılır, artış kilitler;
  `disable()` kilidi bitirir.
- `LauncherPanel` sahte istemciyle: kutucuk eylemleri doğru `Invoke`'u ya da yerel açıcıyı çağırır; barındırılan
  görünümde dışarı tıklama kapatmaz; `set_layout` iyimser güncelleme.
- Lint: `eslint`.

### 19.5 Ayarlar uygulaması

`has_page` (dört sayfa); `Catalog::parse` savunma süzgeci; `availability()` iki dal; arama dizini testleri (§15.6);
`excluded_drives_group` iki sayfada aynı anahtarı kullanır; G2 sonucuna göre satır görünürlüğü (sabit).

### 19.6 Diller arası ortak vektörler

| Dosya | Tüketenler | Kapsam |
|---|---|---|
| `tests/vectors/cleaning-unlock.json` | JS `UnlockCounter`, Rust `ubikit_core::cleaning` sabitleri | Esc dizileri, 5999/6000/6001 ms sınırları, tekrar, araya giren tuş, değiştirici |
| `tests/vectors/launcher-grid.json` | JS `gridIndex` | 3 sütun, eksik son satır, kenarlar (Vorssaint `QuickToolsSupport` durumları) |
| `tests/vectors/scratchpad-marks.json` | Rust `marks` (JS tüketmez; GTK tarafı Rust) | §19.1 |

### 19.7 `ubikit-scratchpad`

Saf kısımlar Rust birim testli (debounce zamanlayıcısının sahte saatle davranışı: 0,8 s, art arda yazmada tek kayıt,
gizlemede anında boşaltma; önerilen dışa aktarma adı; iğne/odak kaybı kararı `should_hide(pinned, dialog_open,
active)`). GTK pencere davranışı kabulde doğrulanır (§23).

`make check` = Aşama 5 tanımı + yeni cargo testleri (dahil `ubikit-scratchpad`) + gjs testleri + `make check-po`.
Prototipler (`tools/proto/`) `make check`'e girmez.

## 20. Enerji ve performans bütçesi

Bu makinede `pidstat -p <pid> 60 1` ve `ps -o rss` ile ölçülür:

| Senaryo | ubikitd %CPU | gnome-shell | Not |
|---|---|---|---|
| Dört özellik kurulu, 60 s boşta, panel kapalı | < 0,1 | Ubikit kaynaklı zamanlayıcı yok | tek izleyici GTK4 `show-hidden` `changed` sinyali |
| Hızlı panel açık | — | açılış ≤ 50 ms (göz: takılma yok) | durum JSON'undan kurulur, D-Bus çağrısı yok |
| Kontroller sekmesi açıldı | `refresh` başına ≤ 20 ms ana döngü işi | — | `trash::item-count` + `mountinfo` okuması zaman uyumsuz |
| Temizleme modu açık | — | tuş başına < 1 ms; dakikada bir zamanlayıcı (kalan süre metni) | kilit kapanınca zamanlayıcı yok |
| Karalama defteri gizli | — | — | `ubikit-scratchpad` 60 s sonra çıkar |
| Karalama defteri açık, sürekli yazma | ≤ 1,25 kayıt/s (0,8 s debounce) | — | 1 MiB belgede kayıt ≤ 30 ms |

- **RSS:** ubikitd Aşama 5 temeline göre ≤ +1 MB (belge bellekte; 16 MiB üst sınır belgelenmiş). `ubikit-scratchpad`
  açıkken ≤ 70 MB (GTK4 + libadwaita + GtkSourceView), kapalıyken süreç yok.
- **D-Bus:** `save` başına bir `FeatureStateChanged` (`scratchpad`, ≤ 1 KB, metinsiz); hızlı eylemler yalnızca istekle.

## 21. Paketleme, kurulum ve kaldırma

- **Derleme bağımlılıkları:** `libgtksourceview-5-dev` (B1 geçerse; kullanıcı elle kurar; `README`'nin derleme
  bölümüne ve `packaging/install.sh`'in ön kontrolüne eklenir: yoksa "sudo apt install libgtksourceview-5-dev" yazıp
  durur, kendisi kurmaz).
- **`make install` / `packaging/install.sh`** (sudo yok), Aşama 5'e ek olarak:
  - `cargo build --release` `ubikit-scratchpad`'i de üretir → `~/.local/bin/ubikit-scratchpad`.
  - `data/io.github.furkan.Ubikit.Scratchpad.service.in` → `~/.local/share/dbus-1/services/io.github.furkan.Ubikit.Scratchpad.service`.
  - Yeni simgeler eklentinin `icons/` dizinine; `ubikit-scratchpad-symbolic.svg` ayrıca
    `~/.local/share/icons/hicolor/symbolic/apps/`'e (pencere simgesi, Raf deseni); şema anahtarları; `.mo` dosyaları.
  - Çalışan eski `ubikit-scratchpad` `pkill -u "$(id -u)" -f '^([^ ]*/)?ubikit-scratchpad( |$)' (süreç adı 15 karakterle kesildiği için -x eşleşmez) || true` ile bırakılır (açık pencere önce kaydını
    boşaltır: SIGTERM'de `flushSave`).
- **`packaging/uninstall.sh`**, Aşama 5 sırasına ek: `pkill -u "$(id -u)" -f '^([^ ]*/)?ubikit-scratchpad( |$)' (süreç adı 15 karakterle kesildiği için -x eşleşmez) || true`; ikili, Scratchpad D-Bus
  hizmet dosyası ve simge silinir. `--purge` `~/.local/share/ubikit` ile notları (`scratchpad/`) da siler ve bunu
  çıktıda yazar ("Karalama defteri notları silindi."). `show-hidden` anahtarları geri alınmaz (kullanıcı tercihi, D6).
- **`.deb` (cargo-deb):** `/usr/bin/ubikit-scratchpad`, `/usr/share/dbus-1/services/io.github.furkan.Ubikit.Scratchpad.service`,
  simge; `depends` += `libgtksourceview-5-0` (B1 geçerse); `recommends` += `gvfs` (çöp). `packaging/deb-assets.sh`
  hizmet dosyasını işler.
- **Makefile** (koordinatör düzeltmesi): yeni crate çalışma alanına eklenir; D-Bus entegrasyon testleri yalnızca
  `dbus-run-session` satırında adıyla çalıştığından `test` hedefindeki satır `--test dbus_api --test dbus_monitor
  --test dbus_clipboard --test dbus_tools` olur. Bu aşamada eklenen başka her entegrasyon testi de aynı satıra
  eklenir.

## 22. Uygulama sırası ve paralellik

Aynı anda **en çok 2 alt ajan** (kullanıcı kuralı, 2026-11-21; ilk sürümde 3). Plan dalga dalga ilerler;
her dalga ilgili crate testleri ve `make test-extension` ile kapanır; `make check` (çeviri denetimi dahil) yalnızca
kapanış dalgasında çalışır. Kapı şeridi de bir ajan sayılır.

| Dalga | İçerik | Paralel şeritler (≤ 3) |
|---|---|---|
| **6.0 Temel** | **G1 + G2 prototip kapıları (ilk görev)**; yol haritası notu + görünürlük değişikliği (§2: çekirdek, `GetCatalog`, ön ayar, hub, arama, eklenti süzgeci); `desktop/` yeni portları (`Trash`, `FileChooserPrefs`, `AppActivator`) + `FakeDesktop` + `desk_*`; şema iskeleti | (a) G1→G2 kapı şeridi (gerçek oturum, elle adımlar), (b) §2 görünürlük, (c) daemon portları + şema iskeleti |
| **6.1 Temizleme modu** | `ui/modal-surface.js` çıkarımı + hızlı pencerenin geçişi; `cleaning/*`; daemon `cleaning_mode`; ayarlar sayfası + Araçlar kartı | (a) eklenti (modal yüzey + temizleme), (b) çekirdek + daemon, (c) ayarlar |
| **6.2 Hızlı eylemler** | `toggles` çekirdeği, daemon `quick_toggles` (çöp, çıkarma, gizli dosyalar); `TogglesView` + Kontroller sekmesi; ayarlar sayfası + `excluded_drives_group` | (a) çekirdek + daemon, (b) eklenti, (c) ayarlar |
| **6.3 Karalama defteri** | **B1 derleme kontrolü (ilk görev; öncesinde kullanıcı `libgtksourceview-5-dev` kurar)**; `scratchpad` çekirdeği + daemon deposu; `ubikit-scratchpad` crate'i; `scratchpad-shell.js` + kart; ayarlar sayfası | B1 tek başına → (a) çekirdek + daemon, (b) `ubikit-scratchpad`, (c) eklenti + ayarlar |
| **6.4 Hızlı panel** | `quick_launcher` çekirdeği + daemon; `launcher/*` (ızgara, düzenleme, DnD, barındırılan görünümler 6.2/Aşama 5 kartlarından); kart; ayarlar sayfası | (a) çekirdek + daemon + ayarlar, (b) eklenti |
| **6.5 Kapanış** | çeviri tamamlama, paketleme, kabul (§23) | tek şerit |

- **Paylaşılan dosyalar** (`data/io.github.furkan.Ubikit.gschema.xml`, `settings.rs::schema_defaults`, `catalog.rs`,
  `features/mod.rs`, `desktop/mod.rs`, `testing.rs`, `panel/model.js`, `panel/tools-model.js`, `panel/indicator.js`,
  `search.rs`, `po/tr.po`, `po/POTFILES`, `Cargo.toml` çalışma alanı, `install.sh`/`uninstall.sh`,
  `crates/ubikitd/Cargo.toml` deb varlıkları) bir dalgada **tek şeride** atanır; diğer şeritler bunlara dokunmaz,
  gereken eklemeleri rapor eder; koordinatör dalga sonunda birleştirir. `po/tr.po` ve `po/POTFILES` yalnızca kapanış
  dalgasında güncellenir.
- 6.1 G1/G2'ye bağlıdır; 6.4 hızlı paneli diğer araçları barındırdığı için en son gelir (6.2'nin `TogglesView`'ı ve
  6.1'in `ModalSurface`'ı gerekir). 6.2 ve 6.3 birbirinden bağımsızdır ama şerit sınırı nedeniyle ayrı dalgalardır.

## 23. Kabul kriterleri (Aşama 6 tamam)

Bu makinede, gerçek oturumda doğrulanır. Yardımcı betik `tests/tools/fixtures.sh`: `ubk_invoke`, `ubk_state`
(Aşama 1'den); `ubk_dconf_snapshot` (`dconf dump /io/github/furkan/Ubikit/`, `dconf dump /org/gtk/gtk4/settings/file-chooser/`
ve `dconf dump /org/gtk/settings/file-chooser/` → `$XDG_RUNTIME_DIR/ubk-dconf-*.ini`), `ubk_dconf_restore` (`dconf
reset -f` + `dconf load`); `ubk_trash_seed N` (geçici dosyaları `gio trash` ile Çöp'e atar; kabul başında Çöp boş
değilse **durur**, kullanıcının çöpüne dokunmaz); `ubk_notes_backup` / `ubk_notes_restore` (`~/.local/share/ubikit/scratchpad`
yedeği). **Her kabul oturumu `ubk_dconf_snapshot` + `ubk_notes_backup` ile başlar ve `ubk_dconf_restore` +
`ubk_notes_restore` ile biter.** "(elle)" işaretli adımlar fiziksel eylem, sudo veya parola gerektirir ve **kullanıcı
tarafından** yapılır; ajanlar yalnızca sonucu doğrular. "(göz)" görsel kontroldür.

1. `make check` temiz (cargo, gjs, `check-po`). (elle: önceden `sudo apt install libgtksourceview-5-dev`, B1 geçtiyse)
2. G1, G2 ve B1 sonuçları §4 ve §25'e kanıtıyla yazılmış; `capabilities.js` sabitleri ve `Cargo.toml` bağımlılığı
   sonuçla tutarlı.
3. `make install` + oturum yenileme: Özellik Merkezi'nde dört özellik kurulabilir; "Pencereler ve Dock", "Klavye ve
   Fare" grupları, `window_layout`, `radial_menu`, `command_bar`, `wallpaper`, `nautilus_rename`, `music_block`,
   `extra_brightness` **hiçbir yerde yok** (hub, ayar aramasında "dock", "pencere düzeni", "wallpaper", "kaydırma"
   araması, sihirbaz ön ayarları, üst bar paneli) (göz); "Pencereler" ön ayarı yok; "Planlanmadı" ve "Ubuntu'da desteklenmiyor"
   rozetleri hiçbir yerde yok; Aşama 7–9 girdileri "Yakında · Aşama N" rozetiyle görünür.
4. `installed-features` içinde `window_layout`, `wallpaper` ve emekli `island` olan bir dışa aktarım dosyası içe
   aktarılınca hata yok; üçü atlananlar listesinde.
5. **Hızlı panel:** Ctrl+Super+V gnome-text-editor üzerindeyken paneli imlecin monitöründe açar (göz: 3 sütun,
   dört Aşama 6 özelliği, `keep_awake`, `mic_mute` ve Aşama 5 araçları kuruluyken sekiz kutucuk, rozetler 1–8);
   `keep_awake` kurulu değilken kutucuğu yok, kurulunca ilk sırada. Oklar + Return,
   `2` tuşu ikinci kutucuğu çalıştırır; Uyanık tut kutucuğu panel açıkken yeşil noktayı açıp kapatır; Pano kutucuğu
   panel kapandıktan sonra hızlı pencereyi açar ve seçilen öğe gnome-text-editor'a yapıştırılır; Hızlı eylemler ve
   URL temizle panel içinde açılır, Esc ızgaraya, ikinci Esc paneli kapatır. Düzenleme modunda bir kutucuk gizlenir
   ve "Geri ekle"de görünür, sürükleyerek ve Alt+→ ile yer değiştirir; `gsettings get … quick-launcher item-order`
   yeni sırayı gösterir; servis yeniden başlatılınca sıra korunur. Dışarı tıklama kapatır, barındırılan görünüm
   açıkken kapatmaz. Ayarlar "Hızlı paneli aç" paneli açar.
6. **Hızlı eylemler (elle: kabulden önce kullanıcı kendi Çöpünü boşaltır; `ubk_trash_seed` dolu Çöp'te durur):**
   `ubk_trash_seed 3` → Kontroller sekmesinde "Çöpü boşalt · 3 öğe" → tıklama satır içi onay →
   "İptal" hiçbir şey silmez → "Çöpü boşalt" → `gio list trash:///` boş, satır "Çöp boş" ve duyarsız. `ubk_invoke
   quick_toggles empty_trash '{}'` → `InvalidArgs`.
7. **(elle: USB bellek tak)** "Tüm diskleri çıkar · 1 disk" → tıklama → bellek ayrılır (`lsblk`'te bağlama yok),
   satır "Çıkarılacak disk yok"; belleğin adı Hariç Tutulan Sürücüler'e eklenince satır "Çıkarılacak disk yok" ve
   çıkarılmaz; bir dosya açıkken (`less /media/$USER/…/x`) çıkarma UDisks meşgul iletisini 2,4 s gösterir.
8. "Gizli dosyaları göster" → açık Nautilus penceresinde nokta dosyalar ≤ 1 s içinde görünür (göz), satır başlığı
   "Gizli dosyaları gizle" olur; Nautilus'ta Ctrl+H ile geri alınınca satır başlığı da döner. `dconf` iki anahtarda
   aynı değeri gösterir.
9. **Temizleme modu — siyah (elle: tuşlar):** Araçlar kartı "Klavyeyi şimdi kilitle" → tüm monitörler siyah, metinler
   ve 5 nokta (göz); gnome-text-editor'a yazmak, Super, Alt+Tab, Super+L, Ctrl+Alt+T, Super+V hiçbir şey yapmaz;
   G1 S ise ses/parlaklık/medya tuşları da (`wpctl get-volume` değişmez); Esc 4 kez + `a` + Esc 4 kez → kilit sürer;
   Esc 5 kez (aralar < 6 s) → açılır ve klavye odağı gnome-text-editor'a döner; Esc basılı tutmak tek basış sayılır;
   iki Esc arası 7 s bekleme diziyi sıfırlar. "Kilidi aç" tıklaması açar. Kilitliyken bir pencereye tıklamak hiçbir
   şey yapmaz. G1'den taşınanlar (elle, kilitliyken): tek başına Super basışı genel bakışı açmaz; Ctrl+Alt+T terminal,
   Ctrl+Alt+Super+M hiçbir Ubikit/GNOME eylemi, Ctrl+Alt+Del oturum kapatma iletişim kutusu açmaz; AudioNext parçayı
   değiştirmez (MPRIS başlığı aynı), ekran parlaklığı tuşları parlaklığı, klavye arka ışığı tuşları arka ışığı
   değiştirmez.
10. **Temizleme modu — görünür (G2 S ise; elle):** "Ekranı görünür tut" açıkken ekran görünür, sağ üstte HUD; pencere
    tıklamaları, kaydırma ve üst bar engelli; HUD "Kilidi aç" çalışır. G2'den taşınanlar (elle): fiziksel fare
    tekerleği ve dokunmatik yüzey kaydırması hiçbir pencereyi kaydırmaz; üst bardaki Ubikit menüsüne tıklamak menüyü
    açmaz; imleç kilit boyunca görünür kalır; kaplama ekranda hiçbir şeyi değiştirmez (kilit sırasında ve öncesinde
    ekran aynı görünür). G2 F ise ayar satırı yok, dürüst not var.
11. **Güvenlik süresi:** `auto-unlock-minutes = 1` → kilit 60 ± 2 s sonra kendiliğinden açılır, OSD görünür; kaplamada
    "Kilit 1 dakika sonra kendiliğinden açılır". Ayarlardan "Klavyeyi şimdi kilitle" de kilitler; eklenti kapatılıp
    açılınca eski `lock_seq` yeniden kilitlemez.
12. **(elle)** Kilitliyken Ctrl+Alt+F3 → konsol; Ctrl+Alt+F2 (ya da F1) ile dönünce kilit bitmiş (oturum etkinliği
    kuralı). Bu davranış ve güç düğmesi notu ayar sayfasında yazılı.
13. **Karalama defteri:** (kısayol varsayılan kapalı) ayarlarda kısayolu açınca Ctrl+Alt+Super+N pencereyi imlecin
    monitöründe açar (göz: 380×300, en üstte, tüm çalışma alanlarında); yaz → 1 s sonra `pads.json` metni içerir
    (`jq`), `stat -c %a` dizin 700, dosya 600; 11 sekme daha → 12'de "+" duyarsız; dolu sekmeyi kapatmak onay ister;
    yeniden adlandırma 40 karakterde kesilir; Ctrl+F bulur, Ctrl+G sonrakine gider; Biçimlendirme → Kalın seçimi
    `**` ile sarar, ikinci tık çözer; Önizleme başlık/listeyi biçimli gösterir ve metni değiştirmez; Temizle → Ctrl+Z
    metni geri getirir; "Dosya olarak kaydet" önerilen adla `.txt` yazar; dışarı tıklayınca gizlenir, iğne açıkken
    gizlenmez; Esc gizler; tekrar açınca son konum ve boyut korunur. 60 s sonra `pgrep ubikit-scratchpad` boş;
    yeniden açınca notlar yerinde.
14. **Kendiliğinden temizleme:** `retention = day` ve `pads.json`'daki bir sekmenin `modified_at`'ı 2 gün öncesine
    (`ubk_notes_backup` sonrası, servis durdurulup `jq` ile) çekilince yeniden başlatma + açma → o sekmenin metni boş,
    adı duruyor; diğer sekme değişmemiş.
15. **Okunamayan dosya:** `pads.json`'a çöp yazıp servis yeniden başlatılınca pencere "Notlarınız açılamadı. Olduğu
    gibi bırakıldı." bandını gösterir, sekme şeridi ve düzenleyici boş ve duyarsız (hiç not metni görünmez),
    `sha256sum pads.json` değişmez; iyi bir okumadan sonra dosya bozulup "Tekrar dene"ye basılınca da aynı band; "Kenara al ve yeni
    başla" → `pads.json.bad-*` (içerik aynı) + boş defter.
16. **Yazma hatası:** (yalıtılmış oturumda) not klasörü `ensure_private_dir` ile her yazımda 0700'e döndüğü için `chmod 500` yetmez; `pads.json.tmp-<ubikitd pid>` adlı bir dizin oluşturulur (ya da not klasörü yokken veri kökü `chmod 500`) → yazınca "Notlarınız kaydedilemedi…" bandı;
    engel kaldırılınca (dizin silinir / `chmod 700`) → sonraki yazımda bant kalkar ve dosya güncellenir.
17. **Enerji:** dört özellik kurulu, panel kapalı, 60 s boşta: `pidstat` ubikitd < %0,1; `dbus-monitor --session
    "sender='io.github.furkan.Ubikit1'"` 60 s'de sinyal yok; karalama defteri yazarken `FeatureStateChanged`
    gövdelerinde yazılan metin yok.
18. **Dayanıklılık:** `systemctl --user restart ubikitd` → hızlı panel sırası ve notlar korunur; eklenti 10 kez kapatılıp
    açılınca (biri temizleme modu açıkken) `journalctl --user -b _COMM=gnome-shell` yeni hata göstermez ve kilit kalmaz.
19. **Kaldırma:** `packaging/uninstall.sh` → `ubikit-scratchpad`, Scratchpad hizmet dosyası ve simgesi yok; notlar
    duruyor; `--purge` notları da siler ve bunu yazar. Ardından `make install` ile geri kurulur ve `ubk_notes_restore`.
20. `LANGUAGE=tr` ile hızlı panel, Kontroller satırları, onaylar, temizleme kaplaması ve HUD, OSD'ler, karalama
    penceresi ve dört ayar sayfasında İngilizce metin kalmaz; `make check-po` geçer.
21. Kabul sonunda `ubk_dconf_restore` + `ubk_notes_restore` → `dconf dump /org/gtk/gtk4/settings/file-chooser/` kabul
    öncesiyle aynı; Çöp kabul öncesi gibi boş.

## 24. Bilinen farklar (Vorssaint'le birebir eşlenemeyenler)

- **Hızlı eylemler** on değil üç eylemdir; Karanlık mod, Klavye ışığı, Kilitle GNOME Hızlı Ayarlar'da, Mikrofon ayrı
  Ubikit özelliğidir; Masaüstü simgeleri, Ekranı kapat ve Ekran koruyucu yoktur. Gizli dosyalar için "Finder yeniden
  başlar" adımı yoktur (Nautilus canlı uyar). Eylem sırası değiştirilemez.
- **Temizleme modunda fare** yalnızca "Kilidi aç" düğmesine tıklar (Vorssaint'te tıklamalar geçer); güvenlik amaçlı
  otomatik açılma Vorssaint'te yoktur. Güç düğmesi ve Ctrl+Alt+F1–F12 engellenemez. G1/G2 sonucuna göre medya
  tuşları ya da "Ekranı görünür tut" yedek davranışa düşebilir (§4).
- **Hızlı panel:** Vorssaint'in "kapak kapalıyken uyanık" ve 15–480 dk süre listesi yerine
  Ubikit `keep_awake`'in süreleri; mikrofon rozeti ve renk seçici seçenek kartı yok; panelde barındırılan araçlar
  yalnızca Hızlı eylemler ve URL temizle (diğerleri Aşama 7/8 ile). Ubikit'e özgü Raf kutucuğu var.
- **Karalama defteri** gerçek bir yüzer panel değil, üstte tutulan GTK4 penceresidir: Alt+Tab ve Etkinlikler'de
  görünebilir, açılınca odak alır (GNOME 46'da layer-shell yok); arka plan bulanıklaştırılmaz, saydamlık %85–100
  aralığına eşlenir; belge 16 MiB ile sınırlıdır; konum/boyut daemon'un durum dosyasında kalıcıdır (Vorssaint:
  yalnızca uygulama çalıştığı sürece); notlar ayar dışa aktarımına dahil değildir; okunamayan dosyayı kenara alma Ubikit'e özgü,
  kullanıcı eylemli bir çıkıştır.
- **Kısayollar** ⌃⌘V / ⌃⌥⌘N yerine Ctrl+Super+V / Ctrl+Alt+Super+N.
- **Eklenti kapalıyken** hızlı panel, temizleme modu, hızlı eylem satırları ve karalama defteri kısayolu yoktur.
  Karalama defteri ayarlar sayfasındaki "Karalama defterini aç" ile (daemon `open` → D-Bus etkinleştirme) **yine
  açılır**, ama konumlandırılmaz, üstte tutulmaz ve tüm çalışma alanlarına yapışmaz (koordinatör kararı). Daemon'da
  "Shell var" sinyali yoktur; bu durum ayrıca algılanmaz.

## 25. Karar günlüğü

| # | Karar | Gerekçe |
|---|---|---|
| D1 | `GetCatalog` gizli girdileri **döndürmez** (boş gruplar da yok); `planned` alanı kalır ve hep `true`; API sürümü 1; saklı kimliklere çağrı `NotImplemented` | Kullanıcı kararı (hiçbir yerde gösterme); tek süzgeç noktası tüm istemcileri kapsar; girdinin çıkması geriye uyumlu; istemcilerde savunma süzgeci karışık sürüme karşı |
| D2 | Arayüz Shell'de, tercih/veri daemon'da; `quick_launcher` ve `cleaning_mode` `side = both` | Eklenti ayar okumaz (Aşama 0 §2); her uygulanmış özelliğin daemon `Feature`'ı olur (Aşama 5 D5/§3) |
| D3 | `quick_toggles` yalnızca Çöpü boşalt, Tüm diskleri çıkar, Gizli dosyalar; `support = partial` | Kullanıcı kararı: GNOME Hızlı Ayarlar'da olmayanlar; ding/masaüstü simgeleri yok |
| D4 | Hızlı eylemler Kontroller sekmesinde ve hızlı panelde; GNOME Hızlı Ayarlar'a gösterge eklenmez | İki ayrı yer tekrar olurdu (R§11.3 önerisi) |
| D5 | Eylem sırası anahtarı (`panelToggleOrder`) yok | Üç satır için gereksiz; Vorssaint varsayılan sırası |
| D6 | `show-hidden` GTK4 ve GTK3 anahtarlarına birlikte yazılır; kaldırmada geri alınmaz | Nautilus 46 + eski dosya seçicileri tutarlı; kullanıcının bilinçli tercihi, durum değil |
| D7 | Disk çıkarma Aşama 2'nin `DiskService::eject`, `build_volumes`, `is_excluded` yolunu ve `monitor-disk eject-excluded` listesini kullanır; `monitor_disk` kurulu olmasa da çalışır | Yeniden kullanım; iki dışlama listesi kullanıcıyı şaşırtırdı |
| D8 | Varsayılan kısayollar: hızlı panel `<Control><Super>v` (açık), karalama defteri `<Control><Alt><Super>n` (**kapalı**) | Vorssaint açık/kapalı varsayılanları; ikisi de GNOME şemalarında ve Ubikit'te (Super+V, Ctrl+Shift+V, Ctrl+Alt+Super+S/M/D) boş, yerelde doğrulandı; `<Super><Control>1…9` dolu ama V/N boş |
| D9 | Hızlı panel öğe listesi Vorssaint sırasının Ubikit kimliklerine eşlenmesi + sonda `shelf`; gelecek aşama kimlikleri listede, `RUN` tablosuna girince görünür | "Özellik yoksa öğe yok" kuralı; Raf Ubikit'te bir Araçlar aracıdır |
| D10 | Kayıtlı sırada olmayan öğe, varsayılan sıradaki önceki komşusunun arkasına eklenir | Vorssaint "sona eklenir" kuralının gelecek aşamalarda karmaşık sıra üretmeyen hâli |
| D11 | Sıralama sürükle-bırak (`imports.ui.dnd`) + düzenleme modunda Alt+←/→ | Vorssaint birebir; klavye karşılığı erişilebilirlik için |
| D12 | VT değiştirme ve güç düğmesi engellenmez; `power-button-action`'a dokunulmaz; dürüst not | Shell göremez; geçici GNOME ayarı çökme sonrası geri yükleme yükü getirir (kullanıcı kararı: dürüst not) |
| D13 | Güvenlik amaçlı otomatik açılma `auto-unlock-minutes` (varsayılan 5, 1–60), kapatılamaz | Kullanıcının onayladığı ekleme; fare/klavye arızasında çıkışsız kilit olmasın |
| D14 | Temizleme modunda tıklamalar her iki kipte de yalnızca "Kilidi aç"a ulaşır; Vorssaint'in "fare çalışmaya devam eder" metni değiştirilir | Kullanıcı kararı ("Ekranı görünür tut": görünür ama tıklanamaz); Shell modalının doğal davranışı |
| D15 | Not düzenleyicisi GtkSourceView 5 (`sourceview5`); B1 geçmezse GtkTextView yedeği | Ubuntu 24.04'te mevcut (5.12); arama bağlamı ve geri alma sağlam; yedekte görünür davranış aynı |
| D16 | Not deposunun tek yazarı daemon; pencere 0,8 s debounce eder; daemon erişilemezken pencere gizlenmez | Tek yazar kuralı; panel kartı/ayarlar aynı veriyi görür; kayıp önleme |
| D17 | Okunamayan not dosyası asla üzerine yazılmaz ve **kendiliğinden kenara alınmaz**; bağ/FIFO okunamaz sayılır; tek bozuk sekme belgeyi okunamaz yapar; kenara alma yalnızca kullanıcı eylemiyle, silmeden | Vorssaint `canSave` kuralı; notlar kullanıcının yazdığıdır, kısmi okuma + yazma kayıp üretir |
| D18 | Notlar ayar dışa aktarımına girmez | Ubikit kuralı: veri ayar değildir (Aşama 5 §13.6); Vorssaint'ten bilinçli sapma |
| D19 | Markdown önizleme ve biçim işaretleri `ubikit-core`'da saf Rust, harici crate yok | Vorssaint alt kümesi küçük; birim testli; bağımlılık eklenmez |
| D20 | Aşama 5 `ShelfApp` portu `AppActivator(app_id)` olarak genelleşir | Raf ve karalama defteri aynı `ActivateAction` yolunu kullanır |
| D21 | Katalog adları Başlık Düzeninde ("Hızlı Panel", "Hızlı Eylemler", "Temizleme Modu", "Karalama Defteri"); metin içinde küçük harf; terim "Temizleme modu" (Temizlik değil), "Hızlı eylemler" (GNOME "Hızlı Ayarlar"ıyla karışmasın), "Karalama defteri" | Mevcut katalog üslubu; Vorssaint Türkçesi (R§10, R§12.3 soru 10) |
| D22 | Ön ayarlar dört özelliği içermez; tamamen Aşama 3'ten oluşan `windows` ön ayarı kaldırılır | Kullanıcı açıkça kurar; boş ön ayar gösterilemez |
| D23 | `background-opacity` `u` 0–100 (yüzde, adım 5); GTK'da `alpha(@window_bg_color, 0.85 + 0.15 × v)` | `KeyType` kümesinde `d` yok; bulanıklık olmadan 0 okunamaz olurdu |
| D24 | Not belgesi ≤ 16 MiB | D-Bus iletisi ve tek JSON dosyası için güvenli üst sınır; Vorssaint'te sınır yok (bilinen fark) |
| D25 | Kendiliğinden temizleme yalnızca özellik başlarken ve `load`'da | Vorssaint "açılışta"; boşta zamanlayıcı yok |
| D26 | Araçlar sekmesi kart sırası: Pano, URL, Raf, Karalama defteri, Temizleme modu, Hızlı panel | Aşama 5 sırası korunur; yeni kartlar sona |
| D27 | `support = none` girdileri de gizlenir; boş gruplar gösterilmez | Kullanıcı kararı (2026-10-28) |
| D28 | Gizli girdilerin msgid'leri katalogda kalır ve çevrili tutulur | `check-po` eksiksizliği; ileride yeniden planlanabilirlik |
| D29 | Hızlı panel seçenek kartları yalnızca `keep_awake` (süreler) ve `clipboard_history` (kayıt anahtarı) | Ubikit'te karşılığı olanlar; eklenti ayar yazmaz, mevcut D-Bus eylemleri yeterli |
| D30 | Karalama penceresi odak kaybında kendini GTK'da gizler (`is-active`); konum, üstte tutma ve `stick` Shell'de | Wayland'de istemci kendini konumlandıramaz (Raf); odak kaybı GTK'da güvenilir |
| D31 | Çöp `trash:///` üzerinden boşaltılır, `confirmed: true` şartı; çöp ve disk sayıları yalnızca `refresh` ile | Nautilus ile aynı yol, yol hesabı yok; Vorssaint "satır çizilirken okunur", boşta izleyici yok |
| D32 | Ayarlardan Shell'e istekler `open_seq`/`lock_seq` sayaçlarıyla; eklenti ilk değeri yalnızca kaydeder | Aşama 5 `clear_seq` deseni; yeniden yüklemede eski istek tetiklenmez |
| D33 | Temizleme kilidi Shell'de yereldir, hiçbir yere kalıcı yazılmaz; daemon yalnızca bildirim alır | Shell/eklenti çökerse kilit kalmaz; daemon gecikmesi kilidi geciktirmez |
| D34 | Modal kod `ui/modal-surface.js`'e çıkarılır, Aşama 5 hızlı penceresi de onu kullanır | Üç modal yüzey tek doğrulanmış iskelet (R§12.1) |
| D35 | Prototip kapıları yalnızca G1 (NONE kipinde tuş kapsamı) ve G2 (görünür ekranda tıklama engeli); GtkSourceView bağlaması derleme kontrolü (B1) | Kullanıcı kuralı: yalnızca gerçek bilinmeyen; diğer desenler Aşama 5'te kanıtlı |
| D36 | **Koordinatör kararı:** karalama penceresinin son çerçevesi daemon'da (`set_geometry` + `geometry` durum alanı, `~/.local/state/ubikit/scratchpad-geometry.json`); `disable()` pencereden `make_above`/`stick`'i kaldırmaz, `enable()` pencereyi yeniden bulup uygular | Eklentinin oturum kipi yok; GNOME her ekran kilidinde eklentiyi kapatıp açar |
| D37 | **Koordinatör kararı:** temizleme kilidi ekran kilidinde biter; neden gözlenen olaydır (`"locked"`/`"disabled"`); `enable()` temiz başlar | Dürüst kayıt; kilit açıldıktan sonra kalıntı olmasın |
| D38 | **Koordinatör kararı:** okunamayan not dosyasında pencere yalnızca bandı gösterir (düzenleyici boş ve duyarsız); iyi bir okumadan sonra başarısız `reload` da okunamaz duruma düşürür, daemon bellekteki kopyayı sunmaz ve yazmaz | "Notlar var ama yazılamaz" durumu olmasın; tek doğruluk kaynağı dosya |
| D39 | **Koordinatör kararı:** eklenti kapalıyken ayarlardan karalama defteri açılır (konumsuz, üstte değil); "Shell var" sinyali yok | Basitlik; pencerenin kendisi yine kullanılabilir |
| D40 | **Koordinatör kararı:** Makefile'ın `dbus-run-session` satırına `--test dbus_tools` (ve yeni her entegrasyon testi) eklenir | Entegrasyon testleri yalnızca o satırda adıyla çalışır |
| D41 | **Uygulayıcı kararları (koordinatör onaylı):** daemon yeniden başlayınca `lock_seq`/`open_seq` tabanı yeniden alınır (`followClearSeq` gibi); "Sürücü Ekle…" adları `quick_toggles` durumundan; eklenti karalama penceresi göründüğünde ona odak verir; G2 sonucu Rust'ta da `ubikit_core::cleaning::VISIBLE_MODE` sabiti | Küçük uygulama ayrıntıları; davranış tutarlılığı |

**Prototip sonuçları** (kapı görevleri doldurur):

- G1 sonucu: başarılı — kanıt: Part A (yalıtılmış başsız kabuk, Mutter RemoteDesktop sanal girdi, kilitsiz pozitif kontrollerle) ve Part B (gerçek oturum, fiziksel aygıtlar, 2026-11-27) ayrı ayrı; 1 `Lock black` → `seat_state` 3 (KEYBOARD dolu); Part A'da gnome-text-editor ve Chrome'a (XWayland) 30 karakter ulaşmadı (ekran görüntüleri özdeş); Part B'de fiziksel klavyeyle basılan 159 tuş proba geldi, kullanıcıya göre hiçbir yere yazılmadı; 2 Part A'da Super, Alt+Tab, PrtSc, Super+L, Super+V, Ctrl+Alt+Super+M, Ctrl+Alt+T ve Ctrl+Alt+Del etkisiz (genel bakış, ekran görüntüsü arayüzü, kilit ekranı, odak değişimi yok; gsd ve Ubikit işleyicileri yalıtılmış kabukta yoktur); Part B'de kullanıcıya göre hiçbir uygulama, genel bakış, ekran görüntüsü, terminal, kilit ekranı ya da pano geçmişi açılmadı (gsd/Ubikit akordları olaylarda görünmüyor); 3 Part B'de AudioRaiseVolume/LowerVolume/Mute/Play proba geldi, ses 0.48 → 0.48, ekran parlaklığı 20 → 20, klavye ışığı 100 → 100, MPRIS `Playing` ve başlık aynı, `accelerator-activated … locked=true` satırı yok (AudioNext, parlaklık ve arka ışık tuşları olaylarda yok; onların dayanağı GNOME 46 `_filterKeybinding`'in NONE kipinde her bağlamayı süzmesi ve değişmeyen değerler); 4 kullanıcı kararı, ölçülmedi (`GESTURES_BLOCKED = true`; `SwipeTracker` NONE kipinde jest başlatmaz); 5 basılı Esc'te ilk olay `repeated: false`, sonrakiler `true` (A ve B), Shift/Ctrl/Alt/Super_R geldi; tek başına ya da akordu başlatan Super_L Part A'da mutter'ın overlay-key işlenmesince yutuldu, Part B'deki tek Super_L bir akordun içinde (tek basış gözlenmedi); 6 Part A'da `popModal` sonrası odak aynı pencerede ve yazma sürdü, `Cycle 20` → 20, `JS ERROR` 0 → 0; Part B'de `Cycle 20` → 20, `JS ERROR` 0 → 0; dconf dört dizin her iki parçada özdeş. Sonuç: `MEDIA_KEYS_BLOCKED = true`, `MEDIA_KEYS_VIA_INJECTION = false`; kabule (Görev 24) taşındı: tek Super basışı, Ctrl+Alt+T, Ctrl+Alt+Super+M, Ctrl+Alt+Del, AudioNext/parlaklık/arka ışık tuşları.
- G2 sonucu: başarılı — kanıt: Part A (yalıtılmış başsız kabuk, Mutter RemoteDesktop sanal işaretçi, kilitsiz pozitif kontrollerle) ve Part B (gerçek oturum, fiziksel fare/dokunmatik yüzey, 2026-11-27) ayrı ayrı; 1 Part A'da `Lock visible` ve `Lock black` altında gnome-text-editor, Nautilus ve Chrome'a (XWayland) sol/sağ/çift tık, sürükleme ve 5 adım tekerlek kaydırma kaplamaya geldi (`button`/`scroll`), kilit öncesi ve açıldıktan sonraki ekran görüntüleri özdeş (kilitsiz aynı eylemler ekranı değiştirdi); 2 Part A'da üst bar (Etkinlikler, saat, sistem menüsü), kritik bildirim balonu ve kapatma düğmesi, Ubuntu Dock tıklamaları etkisiz (Ubikit göstergesi servis olmadığından yalıtılmış kabukta yoktu); 3 HUD "Kilidi aç" tıklaması kilidi hemen açtı (A ve B); 4 kilit sürerken ekran içeriği ayrıca ölçülmedi (Part A görüntüleri kilit öncesi ile açıldıktan sonrasını karşılaştırır); 5 Part B'de 30 fiziksel tıklama (18 sol, 12 sağ) kaplamaya geldi, kullanıcıya göre hiçbir şey tepki vermedi ("tamamdır çalışıyor"), olaylarda kaydırma yok; dconf dört dizin özdeş. Sonuç: `VISIBLE_MODE = true`; kabule (Görev 24) taşındı: görünür kipte fiziksel tekerlek ve dokunmatik yüzey kaydırması, Ubikit menüsü tıklaması, imlecin görünür kalması, kaplamanın ekranda hiçbir şey değiştirmemesi.
- B1 sonucu: başarılı — kanıt: libgtksourceview-5-dev 5.12.0 (`pkg-config --modversion gtksourceview-5`), `sourceview5 = "0.11.2"` (v5_12, gtk_v4_14; Cargo.lock 0.11.3, tek gtk4 0.11.5 / glib 0.22) iki yolla derlendi (`cargo build -p ubikit-scratchpad` ve `--no-default-features`, clippy `-D warnings` temiz); örnek (`View` + `Buffer` + `SearchContext`) yalıtılmış başsız kabukta (`tools/proto/g6-headless.sh`, `GSETTINGS_BACKEND=memory`) açıldı: 3 s sonra süreç ayakta, stderr'de `Gtk-CRITICAL`/`panicked` yok, prob `Screenshot` görüntüsünde pencere var; dconf dört dizin özdeş. Sonuç: `crates/ubikit-scratchpad/Cargo.toml` `default = ["sourceview"]`.

## 26. Öz-inceleme

- **Yer tutucular:** tek bilinçli boşluk §25'teki G1/G2/B1 sonuç satırlarıdır; kapı görevleri doldurur ve o zamana
  kadarki varsayılanlar (güvenli yedekler) açıkça yazılıdır. Başka "TBD"/"daha sonra" yoktur; Aşama 7/8 öğeleri
  bilinçli olarak o aşamalara bırakılmıştır (§7.2).
- **Tutarlılık denetimleri:** varsayılanlar §7.1/§8.1/§9.1/§10.1 tabloları ile §11 şemaları aynı (Ctrl+Super+V açık,
  Ctrl+Alt+Super+N kapalı, 5 dk / 1–60, 13 pt / 10–22, `never`, 12 sekme / 40 karakter / 16 MiB, 0,8 s, Esc×5 / 6 s,
  fare bırakma 5 s, 2,4 s hata, %62/%58, 420 px / 3 sütun); durum alanları (§13) ile eklentinin okuduğu alanlar (§7,
  §8.4, §9, §14) aynı (`order`, `hidden`, `open_seq`, `lock_seq`, `trash`, `eject`, `hidden_files`, `show_*`,
  `pad_count`); gizli kimlik sayısı §2.1 (27) ↔ §19.1 ↔ §19.3 ↔ §23/3 aynı; not metni sinyallerde yok (§13 ↔ §16 ↔
  §19.3/5 ↔ §23/17); `show-hidden` geri alınmaz (§8.2 ↔ §21 ↔ D6).
- **Kapsam:** kullanıcı kararlarının hepsi yer aldı: dört özellik ve adları (§1, §3, D21); üç özelliğin ve Aşama 3'ün
  bırakılması, Dynamic Island'ın kaldırılması, Aşama 0 notu (§2); gizli girdilerin hiçbir yerde görünmemesi, saklı
  kimlik + içe aktarma, rozetlerin
  kaldırılması, `support = none` (§2, D1, D27); hızlı eylemlerde yalnız üç eylem, Aşama 2 çıkarma yolu, canlı gizli
  dosyalar anahtarı (§8); temizleme modunda modal kapma, medya tuşları, "Ekranı görünür tut" + tıklama engeli,
  "Kilidi aç", Esc×5/6 s, 5 dk güvenlik ayarı, dürüst VT/güç notu (§9); karalama defterinde ayrı GTK4 uygulaması +
  GtkSourceView kontrolü, daemon deposu, 0,8 s, 0600/0700, okunamayanın üzerine yazmama + `read_private`, 12 sekme,
  kendiliğinden temizleme (§10); hızlı panelde yalnız Ubikit araçları, kaldırılınca kaybolma, 1–9, düzenle/gizle/
  sırala, çakışmasız kısayol (§7, D8); çeviri, arama dizini, `plain::row`, yalıtılmış testler, dconf anlık görüntüsü,
  sudo yasağı, en çok 3 alt ajan, yalnızca gerçek bilinmeyenlere kapı (§15, §17, §19, §22, §23, D35).

## 27. Dil seçeneği (2026-11-27 kullanıcı isteği)

Türkçe çeviri eksiksiz ve kurulu olsa da kabul makinesinin sistem yerel ayarı `en_US.UTF-8` olduğundan Ubikit
İngilizce görünüyordu. Kullanıcı sistemin geri kalanı İngilizce kalırken Ubikit'i Türkçe görmek istedi ("Ubikit'e dil
seçeneği ekle"); tasarım onaylandı.

- **Anahtar:** kök şemada `language` (`s`, `system` | `tr` | `en`, varsayılan `system`, §11.6). Bir tercihtir: dışa
  aktarmaya girer, içe aktarmada seçenek dışı değer `OutOfRange` ile reddedilir. Anahtar sayısı 147 → 148.
- **`system`:** bugünkü davranış — süreç yerel ayarı izlenir.
- **Rust süreçleri** (`ubikitd`, `ubikit-settings`, `ubikit-scratchpad`, `ubikit-shelf`): `i18n::init` her şeyden önce
  (gettext bağlanmadan ve çevrilen ilk metinden önce) anahtarı okur ve ortak yardımcıyı çağırır:
  `ubikit_core::language::apply` — `tr` → `LANGUAGE=tr`, `en` → `LANGUAGE=en` (süreç ortamı); `system`, bilinmeyen
  değer, eksik şema ya da anahtar → dokunulmaz. glibc `LANGUAGE`'ı yalnızca ileti kataloğu için okur (sayı/tarih
  biçimleri sistemde kalır) ve `tr_TR` yerel ayarı kurulu olmasa da çalışır (`LC_MESSAGES` `C` olmadıkça). Ubikit'in
  başlattığı uygulamalar oturumun dilini alır: `launcher::spawn_scoped` `LANGUAGE`'ı `apply` öncesi değerine döndürür
  (`language::restore_for_child`); GTK pencereleri dosya ve bağlantıları `gtk::FileLauncher`/`UriLauncher` yerine
  `language::launch::open_uri` ile açar (ekranın başlatma bağlamı + oturumun `LANGUAGE`'ı; `ubikit-core`'un `gio`
  özelliği), ayarlar uygulamasının "Aç" düğmesi `language::launch::context()` kullanır.
- **Ayarlar uygulaması:** Genel sayfasının başında "Dil" birleşik satırı (`language`; "Sistem dili" / "Türkçe" /
  "English" — iki dil adı kendi dilinde yazılır, çevrilmez) ve anahtar bu sürecin ya da `ubikitd`'nin çalıştığı dilden
  farklıyken görünen "Uygulamak için Ubikit'i yeniden başlatın" satırı (`language-restart`) + "Şimdi uygula" düğmesi.
  Daemon'un dili `GetCatalog` JSON'unun üst düzey `language` alanındadır (`language::started()`; API v1 eki). Arama
  dizininde ikisi de var (`language` anahtar sözcükleri "language, dil, türkçe, english").
- **"Şimdi uygula":** ayarlar uygulaması yeni D-Bus yöntemi `Restart()`'ı çağırır (API sürümü 1 kalır; yalnızca ek).
  Daemon, döngüsü hizmete devam ederken önce `ubikit-scratchpad` ve `ubikit-shelf`'e `AppActivator::quit` uygular: ad
  sahipliyse (`NameHasOwner`; çalışmayan uygulama asla D-Bus ile başlatılmaz, çağrı `NO_AUTO_START` taşır)
  GApplication `quit` eylemi, sonra ad bırakılana kadar 100 ms aralıkla en çok 5 s bekleme; `Restart()` ikisi
  çıktıktan sonra yanıt verir (bir uygulama çıkmazsa çevrilmiş nedenle `Failed`, §28). Karalama defterinin `quit`'i
  `quit_saved`'dir: kuyruktakini kaydeder ve yalnızca diskte olmayan hiçbir şey kalmadığında çıkar, yoksa reddeder
  (§28); düz SIGTERM `terminate(3000)` en-iyi-çaba yolunu korur. Raf gizlenip çıkar (öğeleri daemon'dadır). Ardından
  daemon `Msg::Shutdown` yoluyla (`stop_all`, `gio::Settings::sync`) 0 koduyla çıkar; `ubikitd.service`'in
  `Restart=always` + `RestartSec=1`'i onu yeni dille geri getirir. Ayarlar uygulaması `io.github.furkan.Ubikit1`'in
  yeni sahibini (en çok 15 s) bekler, `LANGUAGE`'ı oturumunkine döndürür ve kendini `--page=general` ile yeniden
  çalıştırır (`exec`). Not kaybı yoktur: karalama defteri diskte olmayan not tutuyorsa çıkmayı reddeder ve `Restart`
  vazgeçilir (§28), "Şimdi uygula" nedeni gösterir.
- **GNOME Shell eklentisi:** gnome-shell'in yerel ayarı süreç genelidir, eklenti başına değiştirilemez. Bu yüzden
  `i18n/mo.js` saf bir `.mo` okuyucusudur (iki bayt sırası, bağlam `\x04`, çoğul biçimleri `Plural-Forms` başlığından
  genel bir C ifade ayrıştırıcısıyla; okunamayan başlıkta İngilizce kural; dizin `nplurals`'a kırpılır).
  `i18n/gettext.js` eklentinin tek `_()`/`ngettext()`/`pgettext()` kaynağıdır (her çağrı yeri onu içe aktarır; bir
  test `extension.js` dışında Shell gettext içe aktarımını yasaklar). `i18n/language.js` `LanguageController`:
  `system` → Shell'in gettext'i (`initTranslations`), `tr` → eklentinin bağladığı dizindeki (`<eklenti>/locale`, yoksa
  `Config.LOCALEDIR`) `tr/LC_MESSAGES/ubikit.mo` (bulunmazsa msgid), `en` → msgid. Eklenti **yalnızca bu anahtarı**
  salt okur (eklentinin ayar okumamasına üçüncü istisna; kısayol anahtarları ve `…monitor` şemasıyla birlikte) ve
  `changed::language`'ı dinler: değişince çeviriciyi değiştirir ve arayüzü (gösterge/panel, kart ve açık yüzeyler)
  boşta bir kez yıkıp yeniden kurar — oturum kapatmadan yeni dil görünür. Temizleme modu başlarken ya da kilitliyken
  (`CleaningMode.busy`) hiçbir şey yıkılmaz; değişiklik bekletilir ve kilit bittiğinde (`onIdle`) uygulanır.
- **Çeviri:** yeni msgid'ler "Language" → "Dil", "System language" → "Sistem dili", "Restart Ubikit to apply" →
  "Uygulamak için Ubikit'i yeniden başlatın", "Apply now" → "Şimdi uygula", "Could not restart Ubikit" → "Ubikit
  yeniden başlatılamadı" ve arama anahtar sözcükleri; `make check-po` geçer.
- **Bilinen sınır:** rafın "Birlikte aç" seçimi uygulama seçicisini yalnızca GTK'nın başlatıcısı gösterebildiği için
  `gtk::FileLauncher` (`always_ask`) ile kalır; "Klasörde göster" Dosyalar'ın D-Bus arayüzünden gider (etkilenmez).
  Dosyalar'ın Ubikit menü öğeleri (`ubikit-nautilus.py`, Nautilus sürecinde) bu seçeneğe uymaz, oturum dilinde kalır.
  Bir dakikada beşten çok "Şimdi uygula" `StartLimitBurst=5`'e takılır.

## 28. Ubikit'i kapat (2026-11-27 kullanıcı isteği)

Kullanıcı üst bardaki Ubikit simgesine sağ tıklayınca uygulamayı kapatma seçeneği istedi ("Üst bardaki Ubikit
simgesinde"); koordinatör kararları:

- **Menü:** simgeye sağ tık (düğme 3) ya da uzun basma (dokunmatik, `LONG_PRESS_MS` 500 ms) normal panel yerine tek
  öğeli küçük bir menü açar: hizmet çalışırken "Ubikit'i kapat" (`Quit Ubikit`), çalışmıyorken (ya da bağlanırken)
  "Ubikit'i başlat" (`Start Ubikit`) — `panel/service-menu.js` `serviceMenuItem(health)`. Sol tık bugünkü gibi paneli
  açar; dokunmada panel artık parmak kalkınca açılır (uzun basmayla ayrılabilsin diye; `PressRouter`). Menünün kendi
  `PopupMenuManager`'ı vardır.
- **Kapat:** eklenti D-Bus'ta yeni `Quit()` yöntemini çağırır (API sürümü 1 kalır; yalnızca ek). §27'nin yolu yeniden
  kullanılır: `ubikit-scratchpad` ve `ubikit-shelf` `AppActivator::quit` ile kaydederek çıkar (çalışmayan uygulama
  başlatılmaz); `Quit` (ve `Restart`) ikisi çıktıktan sonra yanıt verir. Karalama defterinin `quit` eylemi yalnızca
  diskte olmayan hiçbir şey kalmadığında çıkar (`logic::quit_step`/`after_quit_saves`: yalnızca pencerede olan sekme,
  yazılamayan metin, kenar şeridi ya da başarısız kayıt → reddeder, pencereyi şeridiyle ve gerekirse "Kaydedilmemiş
  notlar kaybolacak." sorusuyla gösterir ve veri yolunda kalır); düz SIGTERM (oturum kapanışı) bugünkü en-iyi-çaba
  kaydını korur. "Kapat yine de" (`Close anyway`) kullanıcının o anda ekranda olan metni bırakma onayıdır
  (`Unwritten::discard`): yeni bir düzenleme, ad değiştirme, yeni ya da kapatılan sekme veya birleştirme olmadıkça
  aynı daemon'un süren `save_error`'ı işareti yeniden kurmaz, sonraki `Quit`/`Restart` geçer (kalıcı salt okunur ya da
  dolu disk); gizliyken reddedilen `Quit` pencereyi açar ve sekmeler yüklenince "Kaydedilmemiş notlar kaybolacak."
  sorusunu da sorar. Süren bir `Quit`/`Restart` sırasında gelen ikincisi aynı sonucu bekler. Bir uygulama reddederse,
  5 s içinde çıkmazsa ya da çağrı başarısız olursa `Quit`/`Restart` **vazgeçilir**: hizmet çalışmaya devam eder,
  yöntem çevrilmiş nedenle `Failed` döner ("The scratchpad has unsaved notes" → "Karalama Defteri'nde kaydedilmemiş
  notlar var", "The shelf did not close" → "Raf kapanmadı"); eklenti bunu bildirim olarak gösterir ve
  `stoppedByUser`'ı geri alır, ayarlar uygulamasının "Şimdi uygula"sı bildirim şeridinde gösterir. Uygulamalar
  çıktıysa `ServiceUnit::stop_own_unit`: systemd kullanıcı yöneticisine (`org.freedesktop.systemd1`, `NO_AUTO_START`)
  `GetUnitByPID(kendi pid)` sorulur; birimin `Id`'si `ubikitd.service` ise `StopUnit("ubikitd.service", "replace")`
  çağrılır. systemd SIGTERM gönderir → olağan `Msg::Shutdown` (`stop_all`: her özellik durur, Super+V GNOME'a geri
  verilir; `gio::Settings::sync`). Açıkça durdurulan birimde `Restart=always` uygulanmaz, hizmet durmuş kalır. Süreç
  bu birim değilse (elle başlatılmış, systemd yok — testler) hizmet kendisi kapanır (çıkış 0). İkinci bir
  `Quit`/`Restart` bir şey değiştirmez.
- **Kapalıyken:** eklentinin istemcisi (`dbus/client.js`) `stoppedByUser` durumuna geçer: `refresh`, `invoke`,
  `getState` hiçbir çağrı yapmaz (her çağrı hizmeti D-Bus ile yeniden başlatırdı), giden hizmetin son durumlarından
  yalnızca `stopped` olanlar iletilir, sağlık `{serviceDown: true, stopped: true}`. Hiçbir pasif çağrı hizmeti
  başlatmaz: ayarlar uygulamasının Sistem İzleyicisi kirası zamanlayıcıdan gönderildiği için `NoAutoStart` ile gider
  (`live::invoke_if_running`); hizmeti yalnızca açık bir kullanıcı eylemi başlatır. Durum modül düzeyindedir:
  eklentinin kapatılıp açılması (ekran kilidi, §27 dil değişikliği) onu korur; yeni oturum onsuz başlar. Ayarlar
  uygulaması açıksa bilinen "hizmet çalışmıyor" durumunu gösterir.
- **Başlat:** menüdeki "Ubikit'i başlat", paneldeki "Hizmeti yeniden başlat" (kapalıyken) ya da "Ubikit Ayarları"
  `startService()` çağırır: durum kalkar, `GetCatalog` hizmeti D-Bus ile etkinleştirir (`SystemdService=
  ubikitd.service` → systemd başlatır; eklentiden kabuk komutu yok); gösterge bir yeniden başlatmadan sonraki gibi
  bağlanır. Başka biri hizmeti başlatırsa (ayarlar uygulaması, `Gio.bus_watch_name` adın önce bırakılıp sonra yeniden
  alındığını görür) durum da kalkar.
- **Temizleme modu:** kilitliyken menüye ulaşılamaz. Yine de bir `Quit` gelirse kilit `disabled` nedeniyle biter:
  `Quit` daemon'a `quitting` işaretini koyar ve `cleaning_mode`'un durmuş durumu `{"status": "stopped", "quit": true}`
  olur; özellik kapatılır ya da kaldırılırsa `{"status": "stopped", "disabled": true}`. Başka her hizmet durması
  (yeniden başlatma, SIGTERM, çökme, kaybolan hizmet) işaretsizdir ve §18'deki gibi yerel kilit sürer.
- **Yarış (bilinen):** eski hizmet hâlâ kaydedip dururken basılan "Ubikit'i başlat" eski sahibe ulaşabilir; birim
  hemen ardından durursa gösterge "çalışmıyor" gösterir, panelin bir sonraki açılışı hizmeti yeniden başlatır.
- `Quit` eklentiyi kapatmaz, hiçbir ayarı değiştirmez; sonraki oturum açılışında Ubikit her zamanki gibi başlar.
- **Çeviri:** "Quit Ubikit" → "Ubikit'i kapat", "Start Ubikit" → "Ubikit'i başlat"; `panel/service-menu.js`
  `po/POTFILES`'ta.

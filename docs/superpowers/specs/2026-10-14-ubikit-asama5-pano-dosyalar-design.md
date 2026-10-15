# Ubikit — Aşama 5 (Pano/Dosyalar) Tasarımı

- **Tarih:** 2026-10-14
- **Durum:** Onaylandı (kapsam, mimari ve ürün kararları kullanıcı tarafından 2026-10-14'te verildi; kararlar §26'da)
- **Önceki aşamalar:** [Aşama 0](2026-10-12-ubikit-asama0-design.md), [Aşama 1](2026-10-13-ubikit-asama1-ses-design.md),
  [Aşama 2](2026-10-13-ubikit-asama2-sistem-design.md) — mimari, tek yazar kuralı, D-Bus API'si (`Invoke`/`GetState`,
  `FeatureStateChanged`), sahnelenmiş `ctx.set` yazmaları, `_` önekli iç eylemler, `Testing` nesnesi, kısayol
  yöneticisi (`shortcuts.js`), ayar arama dizini (`search.rs`) ve `make check-po` aynen geçerlidir; bu doküman
  yalnızca eklemeleri ve değişiklikleri tanımlar.
- **Davranış kaynağı:** [Vorssaint pano/dosyalar araştırması](../../research/vorssaint-clipboard-files.md)
  (Swift kaynaklarına atıflarla). Bu dokümanda `R§n` o araştırmanın bölüm numarasıdır.
- **Hedef:** Ubuntu 24.04, GNOME Shell 46.0, Mutter 14, Nautilus 46.4, Wayland. Kabul makinesinde doğrulananlar:
  `python3-nautilus` **kurulu değil**, `libfuse2t64` **kurulu değil**, `kernel.apparmor_restrict_unprivileged_userns = 1`,
  PackageKit 1.2.8 kurulu (`package-install-untrusted` = `auth_admin`), `unsquashfs` kurulu, `wl-clipboard` kurulu
  değil, Firefox snap (`firefox_firefox`), Google Chrome ve LibreOffice kurulu, XDG indirme dizini `~/Downloads`,
  `org.gnome.shell.keybindings toggle-message-tray = ['<Super>v', '<Super>m']`.
- **İlke:** Orijinale en yakın sürüm. Vorssaint'in seçenekleri, varsayılanları, sınırları ve kuralları korunur;
  kullanıcının bilinçli olarak değiştirdiği varsayılanlar ve Linux'ta karşılığı olmayan her sapma §26'da tek satır
  gerekçeyle kayıtlıdır.

## 1. Amaç ve kapsam

Aşama 5, `clipboard_files` grubundaki altı özelliği kurulabilir hâle getirir:

| Katalog id | Vorssaint id | Ne yapar |
|---|---|---|
| `clipboard_history` | `clipboardHistory` | Metin/görsel/dosya kopyalarının yerel geçmişi; hızlı pencere (Super+V), arama, sabitleme, önizleme ve düzenleme, toplu yapıştırma, panel kartı, üst bar son kopya önizlemesi, dört tetikli **sistem panosu** otomatik temizleme |
| `paste_plain` | `pastePlain` | Kısayolla (Ctrl+Shift+V) biçimsiz yapıştırma; uygulama başına yerel düz yapıştırma kuralları; orijinal içerik panoda kalır |
| `url_cleaner` | `urlCleaner` | Kopyalanan bağlantıdan izleme parametrelerini kopyalama anında siler; yerleşik kural listesi + fark tabanlı kullanıcı kuralları; "Şimdi temizle" |
| `shelf` | `shelf` | Sürüklenen dosya/metin/bağlantı/görselleri tutan geçici raf (ayrı GTK4 süreci `ubikit-shelf`); kısayol, panel, sürüklerken sallama ve üst bar bırakma alanıyla açılır |
| `nautilus_cut_paste` | `finderCutPaste` (yalnızca `finderPasteImageAsFile` parçası) | Dosyalar bağlam menüsünde "Panodaki görseli buraya yapıştır" (PNG) ve "Rafa ekle" |
| `package_installer` | `diskImageInstaller` (Linux'a uyarlanmış) | İndirilen `.deb` (PackageKit) ve AppImage (`~/Applications` + masaüstü girdisi) kurulumu; İndirilenler izleme + "Kur" bildirimi; Dosyalar'da "Ubikit ile kur" |

`nautilus_rename` `support = none` kalır (Nautilus 46'da F2 yerleşik, R§5). Ayrıca bu aşamada: **yol haritası
değişikliği** (Aşama 4 bırakıldı, §2), iki **prototip kapısı** (§4), Shell eklentisinde ortak **pano çekirdeği**
(§6), yeni `ubikit-shelf` ikilisi, Nautilus Python eklentisi ve ayarlar uygulamasında altı sayfa + paket kurulum
penceresi.

### Kapsam dışı (Aşama 5)

- **Klavye/Fare (Aşama 4)** özelliklerinin tamamı: kullanıcı kararıyla yapılmayacak (§2).
- Raf'ın **ekran kenarına sürükleyerek açılması** (`shelfEdgeDragEnabled`; Vorssaint'te de varsayılan kapalı) ve
  "Kısayolla Finder seçimini ekle" (`shelfShortcutAddsFinderSelection`; Nautilus seçimi dışa açmaz — yerine Dosyalar
  bağlam menüsünde "Rafa ekle" var).
- Hızlı pencerenin **Kartlar yerleşimi** (`clipboardHistoryLayout = cards`): yalnızca Liste yerleşimi (D12).
- Görsel öğeyi ekran görüntüsü düzenleyicisinde açma (Aşama 7 `screenshot` ile gelir) ve Raf'taki "Paylaş"
  (Linux'ta sistem paylaşım sayfası yok; yerine "Klasörde göster").
- Dosya sözleri (macOS file promise; Linux karşılığı XDS yalnızca X11) ve Raf'ta tarayıcıdan sürüklenen uzak
  görsellerin indirilmesi.
- `nautilus_cut_paste` için Ctrl+X/Ctrl+V'nin kendisini yorumlamak (Nautilus kes/taşı zaten yerleşik; Ctrl+V'yi
  görsel için kapmak güvenilir değil, R§11.4) ve kesme HUD'u.
- `package_installer` için `.flatpakref`, yerel `.snap`, `.rpm`; AppImage güncelleme/kaldırma yönetimi (Aşama 8
  "Kaldırıcı"); ayrıcalıklı salt okunur yardımcının (`ubikit-helper`) bu iş için kullanılması (yasak, §18).
- Pano geçmişinin şifrelenmesi (Vorssaint'te de yok; D7), çok cihazlı pano, Komut Çubuğu'ndaki pano eylemleri
  (Aşama 6).
- PRIMARY seçiminin (orta tık) geçmişe kaydı: **asla** kaydedilmez (D9).
- GNOME dışı masaüstleri; X11 oturumu (en iyi çaba, test edilmez).

## 2. Yol haritası değişikliği: Aşama 4 bırakıldı

**Karar (2026-10-14):** Aşama 4 (Klavye/Fare) yapılmayacak. Uygulama sırası **5 → 3 → 6 → 7 → 8 → 9 → 10**
olur. Aşama 0 spec'inin §3'üne aynı commit'te tek satırlık karar notu eklenir.

- `mouse_keyboard` grubundaki `phase = 4` girdileri (`scroll_inverter`, `scroll_horizontal`,
  `focus_follows_mouse`, `smooth_scroll`, `linear_scroll`, `mouse_acceleration`, `mouse_navigation`,
  `mouse_button_shortcuts`, `middle_click`, `mouse_click_debounce`, `keyboard_debounce`, `text_snippets`,
  `super_key`) katalogda **kalır** (ID'ler kalıcıdır, Aşama 0 §4) ve `implemented = false` kalır.
- **Hub gösterimi (öneri, D2):** grubu gizlemek yerine bu girdilere "Yakında · Aşama 4" yerine gri
  **"Planlanmadı"** rozeti gösterilir. Gerekçe: aynı grupta Aşama 3'e ait `quit_window_protection` vardır; grubu
  gizlemek onu da gizlerdi ve Özellik Merkezi "tüm katalog görünür" kuralını (Aşama 0 §15 madde 3) bozardı.
- Uygulama: `ubikit-core::catalog`'a `pub const DROPPED_PHASES: &[u8] = &[4];` ve `Entry::planned(&self) -> bool`
  (`!DROPPED_PHASES.contains(&self.phase)`) eklenir; `GetCatalog` JSON'undaki her özelliğe `"planned": bool`
  eklenir (yalnızca ekleme; API sürümü 1 kalır). Ayarlar `hub.rs`: `implemented = false` ∧ `planned = false` →
  `labels::unplanned()` "Planlanmadı" (`dim-label`) rozeti; satır duyarlı kalır (açıklama okunabilsin), anahtar yok.
  Hiçbir ön ayar bu girdileri içermez (zaten içermiyor; katalog testi bunu zorlar).
- Katalog testi: `phase_four_is_not_planned` (13 girdi `planned = false`, diğer tüm girdiler `true`,
  `quit_window_protection` `true`).

## 3. Katalog değişiklikleri

ID'ler değişmez. Ad/açıklamalar Vorssaint hub metinlerine (R§9) hizalanır:

| id | `side` | `energy` | `permissions` | `support` | `panel_tab` | Ad (en / tr) | Açıklama (en / tr) | `implemented` |
|---|---|---|---|---|---|---|---|---|
| `clipboard_history` | both | idle | — | full | tools | Clipboard History / Pano Geçmişi | Keep a local history of what you copy. / Kopyaladıklarınızın yerel bir geçmişini tutun. | **true** |
| `paste_plain` | **both** (shell idi) | idle | — | full | — | Paste as Plain Text / Düz Metin Olarak Yapıştır | Paste text without formatting. / Metni biçimlendirme olmadan yapıştırın. | **true** |
| `url_cleaner` | **both** (daemon idi) | idle | — | full | **tools** (yoktu) | Clean URL / URL Temizle | Copied links lose their tracking junk. / Kopyalanan bağlantılar izleme parametrelerinden arınır. | **true** |
| `shelf` | both | pointer | — | full¹ | tools | Shelf / Raf | Drop files on the top bar to hold them. / Dosyaları tutmak için üst bara bırakın. | **true** |
| `nautilus_cut_paste` | daemon | idle | — | partial | — | Files Shortcuts / Dosyalar Kısayolları | Paste copied images as PNG files in Files. / Kopyalanan görselleri Dosyalar'da PNG olarak yapıştırın. | **true** |
| `package_installer` | daemon | idle | polkit | partial | — | Package Installer / Paket Yükleyici | Install downloaded .deb and AppImage files with one click. / İndirilen .deb ve AppImage dosyalarını tek tıkla kurun. | **true** |
| `nautilus_rename` | (değişmez) | | | none | | (değişmez) | (değişmez) | false |

¹ Raf prototip kapısı G2 (§4.2) başarısız olursa aynı görevde `support = partial` yapılır (sallama ve bırakma
alanı yok); açıklama değişmez, ayarlarda dürüst not görünür.

- `paste_plain` → `both`: kısayol ve yapıştırma Shell'de, uygulama kuralları ve kısayol durumu daemon'da (her
  uygulanmış özelliğin bir daemon `Feature`'ı olur; eklenti ayar okumaz, Aşama 0 §2).
- `url_cleaner` → `both`: daemon panoyu göremez (R§11.6); Shell izler/yazar, saf `clean()` ve kurallar daemon'da.
  `tools` sekmesinde Vorssaint'in `panelUtilityURLCleaner` (varsayılan açık) kartının karşılığı olan elle temizleme
  kartı vardır.
- `nautilus_cut_paste` `daemon` kalır: kodu Nautilus sürecinde (Python eklentisi) ve daemon'dadır; Shell rol
  almaz. `Side` enum'u değişmez (kullanıcı arayüzü bu alanı tüketmez; yeni değer API gürültüsü olurdu, D21).
- Hiçbiri izin rozeti almaz, `package_installer` hariç (`polkit`: `.deb` kurulumu her seferinde yönetici parolası
  ister). `python3-nautilus` bir izin değil, bağımlılıktır; ayarlar sayfasında gösterilir (§17).
- **Ön ayarlar değişmez** (D10): pano geçmişi kaydı gizlilik açısından hassastır; kullanıcı açıkça kurmalıdır.
- Katalog testi `implemented_set_matches_phase_two` → `implemented_set_matches_phase_five` (Aşama 2 kümesi + altı
  özellik); `clipboard_entries_match_phase_five` (yukarıdaki tablo: taraf, enerji, sekme, destek, izin).

## 4. Prototip kapıları

İki teknik belirsizlik, ona bağlı kodu yazmadan önce prototiple kapatılır. Prototipler `make nested-shell` içinde
ve ardından gerçek oturumda (dconf anlık görüntüsüyle, §25) çalıştırılır; kod `tools/proto/` altında kalır ama
`make install` ile kurulmaz. Her kapının sonucu, kapı görevinin commit'inde bu bölüme ve §26'ya tek satırla yazılır
("G1 sonucu: başarılı/başarısız — kanıt: …").

### 4.1 G1 — Çok MIME'lı pano sahipliği (Aşama 5'in ilk görevi)

GNOME 46'da `Meta.SelectionSourceMemory` tek MIME alır (R§0.9). Kapı, GJS'te `Meta.SelectionSource` alt sınıfının
(`GObject.registerClass`, `vfunc_get_mimetypes`, `vfunc_read_async`, `vfunc_read_finish`; okuma sonucu
`Gio.MemoryInputStream.new_from_bytes`, zaman uyumsuzluk `Gio.Task` ile) çalıştığını doğrular. Prototip
`tools/proto/multi-mime@ubikit/` geçici eklentisidir; panoya yazmak/okumak için `tests/clipboard/clip.py` (§22.6)
kullanılır.

**Geçme ölçütleri (hepsi):**

1. `text/plain;charset=utf-8` + `text/html` sunan kaynak `set_owner(CLIPBOARD, src)` ile sahiplenilir; bir GTK4
   istemcisi (`clip.py --read`) iki MIME'ı da listeler ve ikisinin baytlarını birebir okur.
2. Aynı kaynak LibreOffice Writer'a yapıştırıldığında biçim (kalın) korunur; gnome-text-editor düz metni alır.
3. `x-special/gnome-copied-files` (`copy\nfile:///…`) + `text/uri-list` + `text/plain;charset=utf-8` sunan kaynak:
   Nautilus'ta Ctrl+V dosyayı kopyalar, gnome-text-editor'da yol metni yapıştırılır.
4. Bir XWayland istemcisine (Google Chrome, varsayılan XWayland) metin ve HTML yapıştırılır.
5. 20 ardışık sahiplen/değiştir döngüsünde `journalctl --user -b _COMM=gnome-shell` yeni JS hatası/uyarısı
   göstermez; değiştirilen kaynak sonlandırılır (`deactivated` sinyali + GC sonrası canlı nesne sayısı sabit).
6. `selection.set_owner(type, null)` ile pano/birincil seçim boşaltılabiliyor mu (otomatik temizleme yöntemi, §7.7)
   ayrıca kaydedilir; olmuyorsa yöntem "boş `text/plain;charset=utf-8` kaynağı" olur (kapıyı düşürmez).
7. Tek MIME `x-special/gnome-copied-files` ve tek MIME `text/uri-list` kaynaklarının Nautilus'ta yapıştırılıp
   yapıştırılmadığı ayrı ayrı kaydedilir (F durumundaki dosya biçimi seçimi için; kapıyı düşürmez).

**Sonuçların kapsamı:**

| Yetenek | G1 başarılı (S) | G1 başarısız (F) — kullanıcı onaylı |
|---|---|---|
| Düz yapıştırmadan sonra geri yükleme | Orijinalin **tüm** MIME'ları (toplam ≤ 64 MiB) geri yüklenir | Yalnızca orijinalin **metni** (`text/plain;charset=utf-8`) geri yüklenir; HTML/RTF/görsel kaybolur |
| Geçmişten dosya öğesi | `x-special/gnome-copied-files` + `text/uri-list` + `text/plain` (yollar) | Tek MIME: ölçüt 7'de Nautilus'un kabul ettiği; ikisi de kabul edilirse `x-special/gnome-copied-files` |
| Geçmişten görsel | `image/png` (tek MIME her iki durumda da yeterli) | aynı |
| Toplu yapıştırma (içinde görsel varsa) | `text/html` (görseller `data:image/png;base64` `<img>`) + `text/plain` | Yalnızca metin parçaları; görseller atlanır + OSD "Görseller toplu yapıştırmada atlandı" |
| URL temizleyicinin yazdığı | `text/plain;charset=utf-8` + `text/uri-list` | `text/plain;charset=utf-8` |
| `paste_plain` ayar alt yazısı | "…Orijinal panoda kalır." | "…Orijinal metin panoda kalır." |

Sonuç `extension/…/clipboard/source.js` içinde `export const MULTI_MIME = true|false` sabitiyle kodlanır (kapı
görevi yazar); `MULTI_MIME = true` iken alt sınıf kurulumu çalışma anında atarsa (gelecek GNOME sürümü) tek MIME
yoluna düşülür ve `console.warn` bir kez yazılır. `paste_plain` ayar alt yazısı aynı görevde sabit metin olarak
seçilir (§17.3).

**G1 sonucu: başarısız — kanıt:** gjs 1.80.2 `Meta.SelectionSource` alt sınıfını kaydetmiyor ("VFunc read_async accepts another callback as a parameter. This is not supported"; düz gjs ve iç içe kabukta (GNOME Shell 46.0, mutter 46.2) aynı) → ölçüt 1–5 kurulamadı (2–4 uygulanamaz); ölçüt 6: `set_owner(type, null)` panoyu boşaltmıyor (GJS "Argument owner may not be null" ile reddediyor), kendi boş kaynağını sahiplenip `unset_owner` boşaltıyor (CLIPBOARD ve PRIMARY `[]`, `clip.py --read` → `mimes: []`) → `CLEAR_BY_UNSET = true`; ölçüt 7: Nautilus tek MIME `x-special/gnome-copied-files`'ı yapıştırdı (`a (Copy).txt`), tek MIME `text/uri-list`'i yapıştırdı (`b c (Copy).txt`; tek MIME metin kaynağıyla negatif kontrolde dosya oluşmadı) → `FILES_MIMES = ['x-special/gnome-copied-files']`; ölçüt 1, 5, 6 ve 7 yalıtılmış iç içe kabukta otomatik ölçüldü (Ctrl+V Mutter RemoteDesktop ile özel veriyolunda gönderildi), gerçek oturum tekrarı yapılmadı (elle kontrol); iç içe kabuk ölçümünde gerçek dconf dökümü değişmedi.

### 4.2 G2 — Raf için sürükle-bırak (Raf bölümünün ilk görevi)

Wayland'de Shell aktörü istemci sürüklemelerinin bırakma hedefi olamaz (R§0.10); bırakma hedefi `ubikit-shelf` GTK4
penceresidir. Kapı, sürükleme **sırasında** açılan bu pencerenin bırakmayı alıp alamadığını doğrular. Prototip:
`tools/proto/shelf-dnd/` (40 satırlık GTK4 penceresi, `GtkDropTarget` `GdkFileList | gchararray | GdkTexture`) +
`tools/proto/dnd-probe@ubikit/` geçici eklentisi.

**Geçme ölçütleri (hepsi):**

1. `Main.xdndHandler` `drag-begin`/`drag-end` sinyalleri Nautilus'tan (Wayland) ve Google Chrome'dan (XWayland)
   başlayan sürüklemelerde gelir.
2. `drag-begin` anında `global.display.get_selection().get_mimetypes(Meta.SelectionType.SELECTION_DND)` dosya
   sürüklemesinde `text/uri-list` (veya `x-special/gnome-copied-files`) içerir; bir pencereyi başlık çubuğundan
   taşımak `drag-begin` üretmez veya boş MIME listesi verir.
3. Sürükleme sürerken `global.get_pointer()` güncel koordinat döndürür (60 Hz örneklemede ardışık farklı değerler).
4. `drag-begin`'den ≤ 300 ms sonra eşlenen (map) ve Shell tarafından imlecin altına/gösterge altına taşınan GTK4
   penceresi `GtkDropTarget::enter` alır ve şunların bırakılmasını kabul eder: Nautilus'tan 1 ve 3 dosya, Firefox
   adres çubuğundan bağlantı, gnome-text-editor'dan seçili metin, Firefox'tan bir görsel (`GdkTexture` veya dosya).
5. Pencerenin eşlenmesi süren sürüklemeyi iptal etmez (kaynak uygulama sürüklemeyi sürdürür).

**Sonuçlar:** Başarılı → sallama (§10.3) ve üst bar bırakma alanı (§10.4) uygulanır, katalog `support = full`,
`energy = pointer`. Ölçüt 4 veya 5 başarısız (ya da 1–2 başarısız, yani sürükleme algılanamıyor) → **yedek**:
`shake-to-open`, `drop-zone`, `drop-zone-placement`, `excluded-apps` anahtarları şemada kalır ama ayarlarda
gösterilmez; Raf yalnızca kısayol, panel kartı ve Dosyalar "Rafa ekle" ile açılır; açık rafa sürükleme her durumda
çalışır (pencere önceden eşlenmiştir). Ayarlarda dürüst not: "GNOME 46'da sürükleme sırasında açılan bir pencere
bırakılanı alamıyor. Raf'ı kısayolla veya panelden açıp öğeleri üzerine sürükleyin." Katalog `support = partial`,
`energy = idle` (işaretçi örneklemesi yok).

- G2 sonucu: başarılı (kullanıcı kararı, 2026-10-15: yerel Wayland ölçütleri geçti; tarayıcı bırakmaları kabulde gerçek oturumda doğrulanır) — kanıt: yalıtılmış başsız GNOME Shell 46.0 / mutter 46.2'de (`--headless --virtual-monitor 1280x800`, özel veriyolu, geçici HOME/XDG, `GSETTINGS_BACKEND=memory`, sanal işaretçiyle otomatik sürüklemeler; gerçek oturum ölçümü (Aşama B) yapılmadı) 1) drag-begin/drag-end Nautilus (Wayland), gnome-text-editor (Wayland ve X11) ve Google Chrome (XWayland) sürüklemelerinde geldi ✓; 2) SELECTION_DND dosyada ["text/plain;charset=utf-8", "text/uri-list", "application/vnd.portal.files", "application/vnd.portal.filetransfer", "application/x-gtk-local-dnd"], metinde ["text/plain;charset=utf-8", "application/x-gtk-local-dnd"]; XWayland kaynaklarında (Chrome, X11 GTK) drag-begin anında `[]`; başlık çubuğu taşıması drag-begin üretmedi ✓; 3) 16 ms örnekleme: 1,64 s'de 100 örnek / 29 değişim (Chrome 3,1 s'de 188 / 45) ✓; 4) eşleme drag-begin'den 61 ms (ilk) / 0–11 ms (sonraki) sonra, ilk kare ≤ 87 ms, `move_frame(true, x − 170, y + 16)` ilk karede (Wayland'de `window-created` anında app id henüz null, pencere ilk karede tanınır); enter ✓; bırakmalar: Nautilus 1 ve 3 dosya ✓, Nautilus'tan görsel dosyası ✓ (GdkFileList), gnome-text-editor seçili metin ✓ ve bağlantı metni ✓ (link=true), X11 gnome-text-editor metni ✓; Firefox (snap) yalıtılmış ortamda çalıştırılamadığından adres çubuğu bağlantısı ve görsel ölçülmedi; Chrome'dan bırakma ne sürükleme sırasında açılan ne de önceden açık pencereye ulaştı (kontrol: Chrome → gnome-text-editor da ulaşmadı) ✗; 5) Wayland ve X11 GTK kaynakları sürüklemeyi sürdürdü, bırakma eşlemeden sonra gerçekleşti ✓. Ölçüm muhafazakâr olarak başarısız kaydedilmişti; kullanıcı yerel Wayland sonuçlarına dayanarak sürükleyerek açmayı (sallama + üst bar bırakma alanı) seçti: S yolu uygulanır, katalog shelf support=full, energy=pointer. Firefox bağlantı/görsel ve Chrome bırakmaları kabul çalıştırmasında gerçek oturumda denenir; geçmezlerse yalnızca tarayıcılar için bilinen fark olarak yazılır.

## 5. Mimari

### 5.1 Bölünme

```
┌──────────────────────────── gnome-shell (eklenti, GJS) ─────────────────────────────┐
│ clipboard/watcher  owner-changed(CLIPBOARD) → MIME sınıflandırma → parola ipucu /   │
│                    dışlanan uygulama / kendi yazımı → url_cleaner → clipboard_history│
│ clipboard/paster   sanal klavye (Shift+Insert, Ctrl+Shift+Insert), geçici yazma,    │
│                    geri yükleme; clipboard/source (G1 MultiSource | tek MIME)        │
│ history/quick-window (St modal) · panel kartları · üst bar önizleme + raf düğmesi   │
│ shelf/shelf-shell  pencere konumlandırma, sürükleme algılama (G2)                   │
└─────────┬───────────────────────────────────────────────────────▲─────────────────┘
          │ Invoke / GetState (session bus)       FeatureStateChanged│
          │ + spool dosyası ($XDG_RUNTIME_DIR/ubikit/spool, 0700)     │
┌─────────▼───────────────────────────────────────────────────────┴─────────────────┐
│ ubikitd (Rust)  clipboard_history: depo, sınırlar, arama, hassas metin sezgisi,     │
│                 otomatik temizleme zamanlaması, Super+V devralma                    │
│                 url_cleaner: saf clean() (ubikit-core) · paste_plain: uygulama      │
│                 kuralları · shelf: raf deposu · package_installer: İndirilenler     │
│                 izleme, PackageKit (system bus), AppImage kurulumu, bildirimler     │
└───▲──────────────────────▲──────────────────────────▲─────────────────────────────┘
    │ Invoke/GetState      │ Invoke/GetState          │ ActivateAction (D-Bus aktivasyonu)
┌───┴──────────────┐ ┌─────┴───────────────────┐ ┌────┴──────────────────────────────┐
│ ubikit-settings  │ │ Nautilus Python eklentisi│ │ ubikit-shelf (GTK4, ayrı süreç)    │
│ 6 sayfa + paket  │ │ görseli PNG yapıştır,    │ │ io.github.furkan.Ubikit.Shelf      │
│ kurulum penceresi│ │ Rafa ekle, Ubikit ile kur│ │ bırakma hedefi + dışarı sürükleme  │
└──────────────────┘ └──────────────────────────┘ └────────────────────────────────────┘
```

İlkeler (D1):

- **Pano okuma/yazma yalnızca Shell'de.** GNOME 46 `wlr/ext-data-control` desteklemez; odaksız istemci panoyu
  okuyamaz/yazamaz (R§11.1). Tek istisnalar, kendi süreçlerinde odaktayken GDK panosunu kullanan Nautilus
  eklentisi (yalnızca görsel okur) ve `ubikit-shelf`'tir (yalnızca sürükle-bırak; pano yok).
- **Depolama, sınırlar, kurallar ve karar mantığı daemon'da (Rust, `ubikit-core` saf fonksiyonları).** Shell
  ağır yerel bağımlılık taşımaz (Pano eklentisinin libgda dersi, R§11.1); Shell'deki saf JS yalnızca MIME
  sınıflandırma, dosya listesi biçimleri, uygulama anahtarı/kural eşleme ve HTML→metin içindir.
- **Olay güdümlü, yoklama yok:** `Meta.Selection::owner-changed`, logind/ScreenSaver/Mutter sinyalleri,
  `GFileMonitor` (inotify). Boşta sıfır zamanlayıcı (§21).
- Eklentinin ayar okuma kuralı değişmez: tek istisnaları kısayol anahtarlarını `Main.wm.addKeybinding`'e vermek ve
  `…monitor` şemasını salt okumaktır. Eklentinin ihtiyaç duyduğu tüm tercihler özellik durum JSON'unda gelir (§15).

### 5.2 Veri akışları

**Kopyalama** (kullanıcı bir uygulamada Ctrl+C):

```
owner-changed(CLIPBOARD, src) ─► src kendi kaynağımız mı? ─evet─► yok say (D17)
        │hayır
        ▼
get_mimetypes ─► classify.js ─► {concealed, kind, mimes}
        │ concealed ∨ dışlanan uygulama ∨ kayıt kapalı ─► Invoke(clipboard_history, record, {kind:"skip", reason})
        │ metin ∧ url_cleaner çalışıyor ∧ yeniden yazılabilir ─► metni (≤ 64 KiB html ile) oku
        │        └► Invoke(url_cleaner, clean, {text, html?, auto:true}) ─► changed ─► writeClipboard(temiz metin)
        │                                                                     (kendi kaynak; owner-changed yok sayılır)
        ▼
metin ─► Invoke(clipboard_history, record, {kind:"text", text, app_id})       (temizlenmiş metin)
görsel ─► spool'a transfer_async (≤ 64 MiB) ─► Invoke(…, record, {kind:"image", spool, mime, app_id})
dosyalar ─► URI listesini oku (≤ 100) ─► Invoke(…, record, {kind:"files", paths, app_id})
```

Daemon `record`'da: otomatik temizleme saatini yeniden kurar (her türde, `skip` dahil), hassas metin sezgisini
uygular, yinelenenleri ayıklar, sınırları uygular, kaydı gecikmeli yazar, `rev`'i artırıp durum yayınlar.

**Geçmişten yapıştırma:** hızlı pencere `use {id}` → daemon öğeyi gerekirse en üste taşır ve yükü döndürür
(`text` / görsel dosya yolu / dosya yolları / toplu metin+html) → Shell yükü kendi kaynağıyla panoya yazar
(görseli `Gio.File.load_contents_async` ile okur) → pencere kapanır, `popModal` → 120 ms → değiştiriciler
bırakılmışsa sanal Shift+Insert (terminalde Ctrl+Shift+Insert).

**Otomatik temizleme:** daemon tetikleyiciyi görür (gecikme zamanlayıcısı, logind `PrepareForSleep(true)`,
ScreenSaver `ActiveChanged(true)`, Mutter `PowerSaveMode ≠ 0`) → durumda `clear_seq` artar → Shell
`FeatureStateChanged`'de yeni `clear_seq` görünce CLIPBOARD ve PRIMARY'yi boşaltır → `cleared {seq}`.

**Raf:** eklenti (kısayol/panel/sallama/bırakma alanı) → `Invoke(shelf, open, {reason, x, y})` → daemon
`org.freedesktop.Application.ActivateAction("show", [<(reason, x, y)>])` ile `io.github.furkan.Ubikit.Shelf`'i
(D-Bus aktivasyonu) gösterir → eklenti pencere eşlenince konumlandırır → kullanıcı bırakır → `ubikit-shelf`
`Invoke(shelf, add, …)` (görseller spool üzerinden) → daemon depoya yazar, `rev` artar → `ubikit-shelf` `list` ile
yeniler.

**Paket:** `GFileMonitor(~/Downloads)` → aday `.deb`/`.AppImage` kararlı → bildirim [Kur] [Yok say] → "Kur" →
`ubikit-settings --install-package=<yol>` onay penceresi → `inspect` → kullanıcı "Kur" → `install` → `.deb`:
PackageKit `InstallFiles` (polkit parola penceresi) / AppImage: `~/Applications` → ilerleme durumda → sonuç
bildirimi.

### 5.3 Çekirdek (`ubikit-core`) eklemeleri

```
crates/ubikit-core/src/
  catalog.rs       altı özellik implemented; DROPPED_PHASES, Entry::planned, "planned" JSON alanı
  settings.rs      yeni sabitler, schema_defaults(), u32_range(), str_choices(), json_shape()
  text.rs          fold() (ubikit-settings/search.rs'ten taşınır) + fold_with_map() (vurgu konumları için)
  unique_name.rs   unique_name(dir_listing, "ad.ext") → "ad.ext" | "ad 2.ext" | "ad 3.ext"… (Python ile ortak vektör)
  clipboard/
    mod.rs         ItemKind {Text, Image, Files}, sabitler (LIMIT_CHOICES, MAX_TEXT_CHARS = 1_000_000,
                   MAX_FILES = 100, MAX_RAW_IMAGE = 64 MiB, MAX_PNG = 16 MiB, TEXT_BUDGET = 64 MiB,
                   STORE_CAP = 96 MiB)
    prefs.rs       HistoryPrefs::read (anahtar okuma + temizleme, §13.6)
    store.rs       HistoryStore: record/dedupe/pin/move/delete/edit/clear_unpinned/use, retained() kırpma (§7.2)
    persist.rs     history.json biçimi (§14.1), toleranslı okuma, boyut tahmini
    search.rs      rank() (Vorssaint puanlaması birebir) + highlight_segments()
    sensitive.rs   looks_sensitive() (R§2.6 birebir)
    preview.rs     liste önizlemesi (3 satır/300 karakter), renk değeri, üst bar kısaltması, JSON girintileme
    batch.rs       toplu yapıştırma yükü (§7.6)
    autoclear.rs   AutoClear durum makinesi (§7.7)
    keybinding.rs  TakeoverPlan: message-tray devralma ve geri verme (§7.8)
    paste_rules.rs yerleşik + kullanıcı düz yapıştırma kuralları, app_key normalleştirme (§8.2)
  url_clean.rs     clean(), Rules (fark tabanlı), yerleşik tablolar (R§7.2 birebir), site_key(),
                   validate_name(), can_rewrite_html(), rule_groups() (ayarlar sayfası için)
  shelf/
    mod.rs         ShelfStore: ağaç (yığın derinliği ≤ 4), yaprak sayımı (≤ 200), metin ≤ 200 000 karakter,
                   sabitleme, Tümünü temizle, dışarı bırakma kuralı, başlık/ipucu metinleri
    prefs.rs       ShelfPrefs::read (§13.6)
    persist.rs     items.json biçimi (§14.2)
  packages/
    deb.rs         `dpkg-deb -f` çıktısı çözümleme, mimari uygunluğu, kurulu sürüm sınıflandırması
    appimage.rs    ELF + AppImage tür baytları, squashfs ofseti (ELF bölüm başlığı sonu), .desktop yeniden yazma,
                   slug üretimi
    downloads.rs   aday süzgeci (uzantı, geçici ekler, gizli dosya), kararlılık kuralı (§12.2)
```

`ubikit-settings/src/search.rs` `fold`'u artık `ubikit_core::text::fold`'dan alır (davranış değişmez; mevcut
testler taşınır).

### 5.4 Servis (`ubikitd`) modülleri

```
crates/ubikitd/src/
  desktop/
    mod.rs          portlar (trait): SessionEvents, ForeignKeybindings, PackageKit, Spool, Images, Notifier
                    (Aşama 2'deki trait'e eylemli bildirim eklenir), Launcher; Desktop demeti
    logind.rs       org.freedesktop.login1.Manager.PrepareForSleep (system bus, metrics/sysbus.rs bağlantısı)
    screensaver.rs  org.gnome.ScreenSaver.ActiveChanged (kilit), org.gnome.Mutter.DisplayConfig PowerSaveMode
                    (ekran kapanması; PropertiesChanged)
    keybindings.rs  gio::Settings("org.gnome.shell.keybindings").strv("toggle-message-tray") oku/yaz
    packagekit.rs   org.freedesktop.PackageKit: CreateTransaction, Transaction.SetHints/InstallFiles,
                    Percentage/ItemProgress/ErrorCode/Finished
    spool.rs        doğrulamalı spool okuma (§5.6)
    images.rs       gdk-pixbuf: PNG'ye çevirme, boyut, küçük resim (≤ 320×320), SHA-256 (glib::Checksum)
    fake.rs         FakeDesktop: tüm portların JSON güdümlü sahtesi + sahte duvar saati (§15.8)
  features/
    clipboard_history.rs   paste_plain.rs   url_cleaner.rs   shelf.rs
    nautilus_cut_paste.rs  package_installer.rs
    downloads.rs           GFileMonitor sarmalayıcı (package_installer)
    appimage_install.rs    unsquashfs / --appimage-extract alt süreçleri (gio::Subprocess)
```

- Yeni bağımlılık: `gdk-pixbuf` (gtk-rs, mevcut `glib` sürümüyle). SHA-256 için `glib::Checksum`, UUID için
  `glib::uuid_string_random()`; başka crate yok.
- Uzun işler (dosya okuma ≥ 1 MiB, görsel çözme, PackageKit işlemi, alt süreçler) `glib::spawn_future_local` +
  `gio` zaman uyumsuz API'leri veya `gio::spawn_blocking` (görsel çözme) ile yapılır; sonuçlar `_`-önekli iç
  eylemlerle (`_image_ready`, `_save_done`, `_pk`, `_appimage`, `_session`, `_download`) bildirilir (Aşama 2 D26).
- Gerçek/sahte seçimi: `UBIKIT_DESKTOP_FAKE=1` → `FakeDesktop` + `Testing` işlemleri (§15.8); aksi gerçek portlar.

### 5.5 Eklenti dosyaları

```
extension/ubikit@furkan.github.io/
  extension.js              ClipboardCore'u (watcher + paster) ve ShelfShell'i başlatır/yok eder
  clipboard/
    core.js                 ClipboardCore: özellik durumlarına göre watcher/paster yaşam döngüsü
    watcher.js              ClipboardWatcher (§6.2)
    classify.js             saf: classifyMimes(mimes) (gjs testli, ortak vektör §22.7)
    files.js                saf: parseCopiedFiles, parseUriList, buildCopiedFiles, buildUriList (gjs testli)
    source.js               MULTI_MIME, MultiSource, writeClipboard(payload), clearSelections()
    spool.js                spoolTransfer(mime, maxBytes) → uuid
    paster.js               Paster: hedef, değiştirici bekleme, sanal tuş, geçici yazma + geri yükleme (§6.4, §8)
    paste-model.js          saf: appKey(window), resolveRule(rules, key), pasteKey(purpose, wmClass), htmlToText
  history/
    quick-window.js         QuickWindow (§16.2)
    quick-model.js          saf: satır modeli, tuş → eylem, toplu seçim/aralık, Ctrl+n rozetleri, zaman metni
    widgets.js              HistoryRow, PreviewPane, FooterBar, SearchHighlight
  panel/
    clipboard-card.js       Araçlar sekmesi pano kartı (§16.3)
    url-card.js             URL temizle kartı (§16.4)
    shelf-card.js           Raf kartı (§16.5)
    tools-model.js          saf: Araçlar sekmesi kart sırası/görünürlüğü
    topbar-extras.js        son kopya etiketi + raf düğmesi (Ubikit simgesinin solunda)
  shelf/
    shelf-shell.js          ShelfShell: pencere bulma/konumlandırma, sürükleme algılama, bırakma alanı (§10)
    drag-model.js           saf: ShakeDetector, yakınlık/kooldown hesapları (gjs testli)
  shortcuts.js              + üç yeni kısayol; suspend(key, ms) (§8.3)
  icons/ubikit-clipboard-symbolic.svg  ubikit-shelf-symbolic.svg  ubikit-link-clean-symbolic.svg
  stylesheet.css            .ubikit-quick-*, .ubikit-clip-*, .ubikit-shelf-*, .ubikit-topbar-preview
```

### 5.6 Spool dizini (büyük veri aktarımı)

Görseller D-Bus iletisine gömülmez (R§11.1). Yazar (Shell veya `ubikit-shelf`) baytları
`$XDG_RUNTIME_DIR/ubikit/spool/<uuid>` dosyasına yazar ve `Invoke` argümanında yalnızca `spool: "<uuid>"` verir.

- Dizin 0700 (`$XDG_RUNTIME_DIR` tmpfs'tir, oturuma özeldir); yazar eksikse oluşturur ve izni ayarlar
  (`Gio.File.make_directory_with_parents` + `unix::mode`). Dosya `Gio.FileCreateFlags.PRIVATE` (0600) ile
  oluşturulur. Shell görseli `Meta.Selection.transfer_async(CLIPBOARD, mime, MAX_RAW_IMAGE + 1, stream, …)` ile
  **doğrudan dosyaya akıtır**; baytlar Shell belleğinde tutulmaz ve ana döngü bloklanmaz.
- Daemon: ad `^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$` değilse `InvalidArgs`;
  `O_RDONLY|O_NOFOLLOW|O_CLOEXEC` ile açar, `fstat`: normal dosya, sahibi `getuid()`, `nlink == 1`, boyut ≤ çağrının
  sınırı (görsel 64 MiB); okur, **her durumda** siler. 10 dakikadan eski artıklar her spool kullanımında ve servis
  başlarken silinir.
- Görsel çözme/çevirme `gio::spawn_blocking` iş parçacığında yapılır (gdk-pixbuf; ana döngü bloklanmaz; Aşama 0 "yeni
  iş parçacığı yok" kuralının tek istisnası, sonucu ana iş parçacığına `_image_ready` ile döner, D22).

### 5.7 Ayarlar, raf ve Nautilus bileşenleri

```
crates/ubikit-settings/src/
  clipboard_history.rs  paste_plain.rs  url_cleaner.rs  shelf.rs  nautilus_cut_paste.rs  package_installer.rs
  install_package.rs     "Paket kur" penceresi (--install-package=<yol>)
  app_picker.rs          uygulama seçici (Gio.AppInfo listesi + çalışan uygulamalar; uygulama kimliği döndürür)
  shortcut_conflicts.rs  bilinen GNOME tuş bağlama şemalarında çakışma arama (§7.8)
  request.rs             Request::InstallPackage(PathBuf)
crates/ubikit-shelf/src/
  main.rs      adw::Application("io.github.furkan.Ubikit.Shelf"), eylemler show/hide/toggle/expand, 60 s boşta çıkış
  window.rs    ShelfWindow (kart ve hap boyutları, otomatik gizleme), başlık çubuğu, boş durum
  tiles.rs     kutucuk ızgarası (gtk::FlowBox), yığınlar, seçim, bağlam menüsü
  dnd.rs       GtkDropTarget / GtkDragSource, MIME önceliği, spool yazımı
  client.rs    ubikitd vekili (zbus): invoke/get_state/FeatureStateChanged
data/nautilus/ubikit-nautilus.py   Nautilus Python eklentisi (tek dosya; saf kısımları birim testli)
data/io.github.furkan.Ubikit.Shelf.service.in   D-Bus aktivasyonu (Exec=…/ubikit-shelf --gapplication-service)
```

## 6. Ortak pano çekirdeği (Shell)

`ClipboardCore` (`clipboard/core.js`) özellik durumlarını izler: `clipboard_history` veya `url_cleaner`
`running` iken `ClipboardWatcher`'ı, `clipboard_history` veya `paste_plain` `running` iken `Paster`'ı kurar;
hiçbiri çalışmıyorsa `owner-changed` bağlantısı da sanal klavye aygıtı da yoktur. Servis erişilemezse ve
`disable()`'da hepsi yok edilir (EGO kuralları).

### 6.1 MIME sınıflandırma (`classify.js`, saf)

`classifyMimes(mimes)` → `{concealed, files, image, text, html, rewritable}`:

| Alan | Kural |
|---|---|
| `concealed` | `x-kde-passwordManagerHint` listede (değeri okunmaz; varlığı yeterli, D8) |
| `files` | `x-special/gnome-copied-files` varsa o; yoksa `text/uri-list` (aday — içerik okununca yalnızca **tüm** satırlar `file://` ise dosya sayılır) |
| `image` | ilk bulunan: `image/png`, `image/jpeg`, `image/webp`, `image/bmp`, `image/tiff`, `image/gif` (`image/svg+xml` görsel sayılmaz) |
| `text` | ilk bulunan: `text/plain;charset=utf-8`, `UTF8_STRING`, `text/plain`, `STRING`, `TEXT` |
| `html` | `text/html` var mı |
| `rewritable` | `concealed` değil, `files`/`image` yok, `text` var ve **engelleyen** MIME yok. Engelleyen: `^(image\|audio\|video\|application\|font\|model)/`, `x-special/*`, `x-kde-passwordManagerHint`. Geri kalan her şey (metin türleri, `text/html`, `text/x-moz-url*`, `text/_moz_*`, `chromium/x-source-url`, X11 meta hedefleri `TARGETS`/`MULTIPLE`/`TIMESTAMP`/`SAVE_TARGETS`, tanınmayan özel notlar) izinlidir (R§11.6) |

Geçmiş öncelik sırası Vorssaint'inkidir (R§2.3): `concealed` → (görseller/dosyalar açıksa) dosyalar → görsel →
metin. "Görselleri ve dosyaları da kaydet" kapalıysa dosya/görsel atlanır ve metin varsa metin kaydedilir.

### 6.2 `ClipboardWatcher` (`watcher.js`)

1. Yalnızca `Meta.SelectionType.SELECTION_CLIPBOARD` işlenir; PRIMARY ve DND yok sayılır (D9).
2. Kaynak, Ubikit'in kendi yazdığı kaynaklardan biriyse (son 4 kaynak nesnesi güçlü referansla tutulur,
   `source === own`) olay **tamamen** yok sayılır (D17): geçmiş, URL temizleyici ve otomatik temizleme saati
   tetiklenmez.
3. Kaynak `null` (pano boşaldı, ör. sahip uygulama kapandı) → `record {kind: "skip", reason: "empty"}`.
4. Olaylar sırayla işlenir: işlenen bir olay varken gelen yeniler yalnızca **en sonuncusu** kuyrukta tutulur
   (ara değişiklikler atlanır; okumanın ortasında içerik değişirse eskisi yine kaydedilir — kullanıcı onu gerçekten
   kopyalamıştır).
5. Uygulama kimliği olay anında alınır: `Shell.WindowTracker.get_default().focus_app?.get_id()` (`.desktop` soneki
   atılır), yoksa `global.display.focus_window?.get_wm_class()`; Shell'in kendi giriş alanından kopyada `null`.
   Normalleştirme `paste-model.js::appKey` (küçük harf; çekirdekteki `paste_rules::app_key` ile ortak vektör, §22.7).
6. `classifyMimes` → aşağıdaki karar tablosu:

| Durum | Shell ne okur | Daemon çağrısı |
|---|---|---|
| `concealed` | hiçbir şey | `clipboard_history record {kind:"skip", reason:"concealed"}` |
| geçmiş çalışıyor ∧ uygulama `ignored_apps`'te | hiçbir şey (URL temizleyici için aşağıdaki satır yine geçerli) | `record {kind:"skip", reason:"ignored_app"}` |
| geçmiş çalışıyor ∧ `recording = false` | hiçbir şey | `record {kind:"skip", reason:"paused"}` |
| `rewritable` ∧ `url_cleaner` çalışıyor | metin (≤ 4 MiB) + varsa `text/html` (≤ 64 KiB; büyükse temizleme yapılmaz) | `url_cleaner clean {text, html?, auto: true}`; `changed` ise `writeClipboard({kind:"text", text})` |
| dosyalar | `gnome-copied-files`/`uri-list` (≤ 1 MiB) | `record {kind:"files", paths, app_id}` (> 100 yol → `skip`, `too_large`) |
| görsel | spool'a akıtma (≤ 64 MiB + 1 bayt) | `record {kind:"image", spool, mime, app_id}`; sınır aşımı → spool silinir, `skip`/`too_large` |
| metin | metin (≤ 4 MiB; aşarsa `skip`/`too_large`) | `record {kind:"text", text, app_id}` (URL temizlendiyse temiz metin) |
| desteklenmeyen (yalnızca bilinmeyen türler) | hiçbir şey | `record {kind:"skip", reason:"unsupported"}` |

7. Bütün okumalar `Meta.Selection.transfer_async(CLIPBOARD, mime, sınır + 1, stream, null, cb)` ile ve sınırla
   yapılır (`Gio.MemoryOutputStream` veya spool dosyası); `St.Clipboard.get_content`'in sınırsız okuması
   kullanılmaz. Okuma 5 s içinde bitmezse `Gio.Cancellable` ile iptal edilir ve olay `skip` (`timeout`) olur
   (Vorssaint'in 5 s pano zaman aşımı, R§1). Metin `TextDecoder('utf-8')` ile (`STRING`/`TEXT` için `latin1`)
   çözülür.
8. `clipboard_history` çalışmıyorsa `record` çağrılmaz; `url_cleaner` çalışmıyorsa `clean` çağrılmaz.

### 6.3 Panoya yazma (`source.js`)

`writeClipboard(payload)` her zaman CLIPBOARD'a, her zaman yeni bir **kendi** kaynağıyla yazar ve kaynağı 6.2/2'deki
listeye ekler. Yük türleri ve MIME'lar §4.1 tablosundaki S/F sütunlarına göredir: `text`, `image` (PNG baytları
`Gio.File.load_contents_async` ile okunur; okunamazsa pano değişmez, zil), `files` (`files.js` ile üretilir;
yollardan biri yoksa `use` zaten `Failed` döner), `batch` (`{text, html?}`), `snapshot` (düz yapıştırma geri
yüklemesi: `[{mime, bytes}]`).

`clearSelections()`: CLIPBOARD ve PRIMARY için G1 ölçüt 6'da doğrulanan yöntem (sahipsiz bırakma; olmazsa boş
`text/plain;charset=utf-8` kendi kaynağı). Kendi temizliği kendi kaynağı sayılır, yeni kopya sayılmaz (R§2.7).

### 6.4 Ön uygulamaya yapıştırma (`paster.js`)

- **Hedef:** kısayol anında (`paste_plain`) veya hızlı pencere açılırken (`clipboard_history`)
  `global.display.focus_window`. Yapıştırma anında odak hedefte değilse ve hedef hâlâ varsa
  `Main.activateWindow(hedef)` + 120 ms; hedef yoksa yapıştırılmaz, içerik panoda kalır ve zil çalar.
- **Tuş:** `Main.inputMethod.content_purpose === Clutter.InputContentPurpose.TERMINAL` veya uygulama anahtarı
  yerleşik terminal listesinde (`paste-model.js::TERMINAL_KEYS`: `org.gnome.terminal`, `org.gnome.console`,
  `kgx`, `org.gnome.ptyxis`, `kitty`, `alacritty`, `org.wezfurlong.wezterm`, `xterm`, `com.gexperts.tilix`,
  `terminator`, `org.kde.konsole`) → **Ctrl+Shift+Insert**; aksi **Shift+Insert** (R§11.1; Ctrl+V terminallerde
  çalışmaz, `content_purpose` XWayland/Electron'da boş kalabilir).
- **Değiştirici bekleme:** sanal tuş gönderilmeden önce `global.get_pointer()[2]` maskesinde Shift/Control/Alt/Super
  bitleri temizlenene kadar 15 ms aralıkla en çok 100 kez beklenir (Vorssaint `TransientPaste`, R§3); süre dolarsa
  yine gönderilir.
- **Sanal klavye:** `Clutter.get_default_backend().get_default_seat().create_virtual_device(
  Clutter.InputDeviceType.KEYBOARD_DEVICE)` (ilk kullanımda oluşturulur, `ClipboardCore` yok edilince bırakılır);
  `notify_keyval(GLib.get_monotonic_time(), keyval, Clutter.KeyState.PRESSED/RELEASED)` ile değiştiriciler basılır,
  tuş basılıp bırakılır, değiştiriciler ters sırayla bırakılır. Erişilebilirlik izni gerekmez (Shell süreç içindedir).
- **Zamanlama:** hızlı pencereden: pencere gizlenir → `Main.popModal` → panoya yazma tamamlanır → 120 ms → tuş
  (Vorssaint 0,12 s, R§2.4).

## 7. `clipboard_history` (Pano geçmişi)

### 7.1 Vorssaint → Ubikit eşlemesi (R§2.2)

"GSettings" sütunu §13.1'deki anahtarlardır.

| Vorssaint | Varsayılan / aralık | Ubikit | GSettings |
|---|---|---|---|
| `clipboardHistoryEnabled` "Save clipboard history" | **false** | **true** — kullanıcı kararı: kurulunca kayıt açık (D3) | `save-history (b)` |
| `clipboardHistoryLimit` | 50; {20,50,100,250,500,1000,10000,0=Sınırsız}, diğeri → 50 | Aynı; yalnızca sabitlenmemişlere uygulanır | `limit (u)` |
| `clipboardHistorySkipSensitive` | true | Aynı (§7.4) | `skip-sensitive (b)` |
| `clipboardHistoryIncludeImagesFiles` | true | Aynı | `include-images-files (b)` |
| `clipboardHistoryIgnoredApps` | [] | Aynı; uygulama kimlikleri | `ignored-apps (as)` |
| `clipboardHistoryShortcutEnabled` / `…Shortcut` | true / ⌃⌥⌘V | true / **Super+V** — kullanıcı kararı; GNOME bildirim listesi kısayolu devralınır (§7.8, D4) | `shortcut-enabled (b)`, `ubikit-clipboard-history-shortcut (as)` |
| `clipboardHistoryLayout` | list | Yalnızca Liste (D12) | — |
| `clipboardHistoryQuickPreview` | false | Aynı | `quick-preview (b)` |
| `clipboardHistoryWindowWidth/Height` | 0 = varsayılan | Aynı (mantıksal piksel) | `window-width (u)`, `window-height (u)` |
| `clipboardHistoryMenuBarPreview` / `…Length` | false / 20 (5–50) | "Son kopyayı üst barda göster" | `topbar-preview (b)`, `topbar-preview-length (u)` |
| `panelUtilityClipboard` "Show in panel" | true | Aynı (Araçlar sekmesi kartı) | `show-in-panel (b)` |
| `clipboardAutoClearOnDelay` / `…DelaySeconds` | false / 20 (5–3600) | Aynı | `auto-clear-delay (b)`, `auto-clear-delay-seconds (u)` |
| `clipboardAutoClearOnSleep` / `…OnDisplaySleep` / `…OnScreenLock` | false | Aynı; ayrıca PRIMARY de temizlenir (D9) | `auto-clear-on-sleep (b)`, `auto-clear-on-screen-off (b)`, `auto-clear-on-lock (b)` |
| `clipboardHistoryEntries` (eski blob) | — | Yok (taşınacak eski veri yok) | — |
| "Paste copied images as files" | false | `nautilus_cut_paste` özelliğine taşındı (§11) | — |

Otomatik temizleme, Vorssaint'teki gibi kayıt kapalıyken de çalışır; yalnızca özelliğin kurulu ve etkin (`enabled`)
olması gerekir (R§2.7).

### 7.2 Kayıt kuralları (`HistoryStore::record`, R§2.3)

- **Metin:** baştan/sondan boşluk kırpılır (Vorssaint `ClipboardHistoryEditing`); boşsa veya **1 000 000 karakteri**
  aşarsa atılır (`skip`: `empty`/`too_large`). Saklanan metin kırpılmış metindir.
- **Görsel:** spool'dan okunan ham ≤ 64 MiB; `image/png` değilse gdk-pixbuf ile PNG'ye çevrilir; PNG > 16 MiB → atılır
  (`too_large`). Boyut (`width × height`) ve SHA-256 hesaplanır; ≤ 320×320 küçük resim üretilir. Çözülemeyen görsel →
  `skip`/`unsupported`.
  Bildirilen boyutu `MAX_PIXELS = 32_000_000` pikseli (≈ 128 MB RGBA) aşan görsel tam çözülmeden atılır (`too_large`); yalnızca §6.1'deki altı görsel MIME'ı çözülür.
- **Dosyalar:** yalnızca yollar saklanır (içerik kopyalanmaz); 1–100 yol; `file://` dışı URI'ler atılır; liste boşsa
  `skip`.
- **Yinelenen içerik:** aynı metin / aynı SHA-256 / aynı yol listesi (sıra dahil) yeni öğe açmaz: mevcut öğenin
  `copied_at`'ı güncellenir, sabitlenmemişse "Son" grubunun en üstüne taşınır; kimliği ve sabitleme durumu korunur;
  sabitlenmişse yerinde kalır. Yinelenen görselin yeni PNG'si atılır.
- **Hassas metin:** `skip-sensitive` açıksa `looks_sensitive` (§7.4) doğru olan metin atılır (`skip`: `sensitive`).
- **Kaynak uygulama:** `app_id` olduğu gibi saklanır (`null` olabilir); `app_name` saklanmaz, Shell gösterirken
  `Shell.AppSystem.lookup_app` ile çözer.
- **Sıra:** sabitlenenler önce, kendi elle verilmiş sıralarıyla; sonra son kopyalananlar yeniden eskiye.
- **Kırpma (`retained`, R§2.3):** sabitlenenler sınırsız; sabitlenmemişler `limit` kadar (0 = sınırsız); tüm metin
  öğelerinin UTF-8 toplamı **64 MiB**'ı aşamaz; serileştirilmiş kayıt tahmini **96 MiB**'ı aşamaz — aşan en eski
  sabitlenmemiş öğeler düşer. Bir **sabitleme** veya **düzenleme** sabitlenenleri bu sınırlara sığmaz hâle
  getirecekse işlem reddedilir (`Failed("Sabitlenen öğeler depolama sınırını aşıyor.")`). Düşen görsellerin PNG ve
  küçük resimleri kayıttan sonra süpürülür.
- `limit` küçültülünce fazlalık hemen düşer (Vorssaint de bir sonraki kaydı beklemeden kırpar).

### 7.3 Arama (`clipboard::search`, Vorssaint `ClipboardHistorySearch` birebir)

- Normalleştirme: `text::fold` (yerel ayardan bağımsız küçük harf + aksan katlama, Türkçe I/ı/İ/i → `i`, boşluk
  çalışmaları tek boşluk). Görsel öğenin aranan metni "Görsel · G×Y" (çevrilmiş), dosya öğesininki dosya adlarıdır.
- Sorgu boşluklarla jetonlara bölünür; **tüm** jetonları içeren öğeler eşleşir.
- Puan: sabitlenmiş +30; metin = sorgu +1200; metin sorguyla başlıyor +900; metin sorguyu içeriyor +700; her jeton
  için: bir kelimeye eşit +140, değilse bir kelimenin öneki +80, değilse +40. Yüksek puan önce; eşitlikte görüntü
  sırası.
- Vurgu: önizleme metninde her jetonun tüm geçişleri (katlanmış eşleşme, `fold_with_map` ile özgün konumlara
  eşlenir); `list` yanıtında önizleme `[{t, m}]` parçaları olarak döner (JS'te konum dönüşümü yok, D19).

### 7.4 Hassas metin sezgisi (`clipboard::sensitive`, R§2.6 birebir)

`looks_sensitive(text)`:
1. Küçük harfe çevrilmiş metin `password`, `passwd`, `secret`, `token`, `apikey`, `api_key`, `authorization`
   içeriyorsa → **hassas**.
2. Değilse, kırpılmış metin şeması `http`/`https` olan ve host'u olan bir URL ise → değil.
3. Değilse, tam GUID biçimi (8-4-4-4-12 onaltılık, isteğe bağlı `{}`; kırpılmış) → değil.
4. Değilse, 20–160 karakter, hiç boşluk yok ve **harf + rakam + sembol** (harf/rakam/boşluk olmayan) içeriyorsa →
   hassas; aksi değil.

Yalnızca daemon uygular (tek doğruluk kaynağı; Shell metni yine okur ve gönderir, D18). Vorssaint test vektörleri
`tests/vectors/clipboard-sensitive.json`'a taşınır.

### 7.5 Önizleme ve meta veri (`clipboard::preview`)

- Liste önizlemesi: ilk 3 satır, toplam ≤ 300 karakter, satır içi sekmeler boşluğa; `line_count`, `char_count`.
- Renk örneği: kırpılmış metin `#RGB`, `#RRGGBB`, `#RRGGBBAA` veya `rgb(r, g, b)`/`rgba(r, g, b, a)` (0–255, a 0–1)
  ise `color: "#RRGGBB"`; 14 px örnek gösterilir.
- JSON önizlemesi (önizleme bölmesi): girdi ≤ 256 KiB ve `serde_json` ile geçerliyse, **jeton düzeyinde** yeniden
  girintilenir (anahtar sırası korunur; `preserve_order` özelliği gerekmez); çıktı > 1 MiB ise ham metin
  (R§2.1).
- Üst bar kısaltması: son kopyanın ilk satırı, `topbar-preview-length` karakter (5–50, varsayılan 20) + "…";
  görselde "Görsel · G×Y", dosyada ilk dosya adı veya "%d dosya". `concealed`/`sensitive` atlamalarda ve
  temizlemeden sonra boş (Vorssaint `latestPasteboardEntry`: panoya en son konan izlenir, sabitlenen değil).
  Durum alanı `latest`; içerik hiçbir zaman `topbar-preview = false` iken durumda yer almaz.

### 7.6 Toplu yapıştırma biçimi (`clipboard::batch`, R§2.4)

Seçim sırası = görüntü sırası. Hepsi dosya → tüm yollar tek dosya yükünde. İçinde görsel varsa → S: `html`
(metin parçaları `<p>` içinde HTML kaçışlı, görseller `<img src="data:image/png;base64,…">`, toplam ≤ 64 MiB; aşarsa
F yoluna düşer) + `text` (metinler `\n` ile); F: yalnızca metin parçaları + OSD. Aksi hâlde metinler `\n` ile
birleştirilir, dosya öğeleri yollarıyla katılır. Toplu yapıştırma öğeleri yeniden sıralamaz (Vorssaint).

### 7.7 Otomatik temizleme (`clipboard::autoclear`, R§2.7)

Saf durum makinesi `AutoClear { last_change: WallTime, last_clear: Option<WallTime>, changed_since_clear: bool }`:

- **Gecikme:** her `record` (her tür, `skip` dahil; kendi yazımlarımız gelmez) `last_change`'i duvar saatine
  ayarlar ve `changed_since_clear = true` yapar. Tek seferlik GLib zamanlayıcısı `last_change + delay`'e kurulur
  (her değişimde yeniden). Süre dolunca temizlenir. Uyanmada (`PrepareForSleep(false)`) duvar saatine göre yeniden
  değerlendirilir: uykuda süresi geçmişse hemen temizlenir (Vorssaint'in duvar saati kuralı). Servis/özellik
  başlarken veya ayar açılınca mevcut içerik tam bir gecikme hak eder (`last_change = now`). Boşta yoklama yok.
- **Uyku** (`PrepareForSleep(true)`), **ekran kapanması** (Mutter `PowerSaveMode` 0 → ≠ 0), **kilit**
  (`org.gnome.ScreenSaver.ActiveChanged(true)`): anında temizler; son temizlikten beri yeni kopya yoksa
  (`changed_since_clear = false`) tekrar etmez.
- **Temizleme:** daemon `clear_seq`'i artırıp durumu yayınlar; Shell CLIPBOARD **ve PRIMARY**'yi boşaltır ve
  `cleared {seq}` çağırır; `latest` boşalır. Uyku tetiğinde temizlik, logind'in uyku gecikme kilidi olmadan
  yapılır (yarış: makine Shell temizlemeden uyuyabilir; uyanmada `cleared` gelmemişse ve `clear_seq` bekliyorsa
  Shell durum sinyaliyle yine temizler). Bu bilinen bir farktır (§26).
- Kayıtlı geçmiş öğelerine dokunulmaz. Alt yazı: "Yalnızca sistem panosunu temizler. Kaydedilmiş öğeler geçmişte
  kalır."
- Sistem olayı bağlantıları (logind system bus, ScreenSaver/Mutter session bus) yalnızca ilgili tetik açıkken
  kurulur.

### 7.8 Super+V: GNOME bildirim listesi kısayolunun devralınması (`clipboard::keybinding`)

GNOME'da `org.gnome.shell.keybindings toggle-message-tray = ['<Super>v', '<Super>m']`. Kullanıcı kararıyla
Ubikit, özellik kuruluyken Super+V'yi bu listeden alır, Super+M'yi bırakır ve kaldırılınca geri verir (D4).

**Devralma koşulu:** `clipboard_history` çalışıyor ∧ `shortcut-enabled` ∧ geçmiş kısayolunun hızlandırıcıları ile
`toggle-message-tray` listesi kesişiyor (karşılaştırma `gtk::accelerator_parse` eşdeğeri normalleştirmeyle:
`<Super>v` = `<Super>V` = `<Mod4>v`).

**Anlık görüntü** `${XDG_STATE_HOME:-~/.local/state}/ubikit/keybinding-takeover.json` (0600, atomik; Aşama 1 D7
gerekçesi: tercih değil çalışma durumu, dışa aktarılmaz):

```json
{ "version": 1, "schema": "org.gnome.shell.keybindings", "key": "toggle-message-tray",
  "original": ["<Super>v", "<Super>m"], "applied": ["<Super>m"], "removed": ["<Super>v"] }
```

**Uygula** (özellik `start`'ı, `settings_changed`, kısayol değişimi):
1. Anlık görüntü dosyası yoksa: geçerli değer `original` olarak, `removed` = kesişim, `applied` = `original −
   removed` (sıra korunur) yazılır; **önce dosya**, sonra GSettings yazılır (`applied`).
2. Dosya varsa (çökme sonrası yeniden başlatma): yeniden anlık görüntü alınmaz; geçerli değer `applied`'a eşitse bir
   şey yapılmaz; kullanıcı değeri o arada değiştirdiyse ve hâlâ kesişim varsa yalnızca kesişen hızlandırıcılar
   çıkarılır, `applied` güncellenir (`original` korunur).
   Yalnızca **geçerli** geçmiş kısayoluyla çakışan hızlandırıcılar çıkarılmış kalır: kısayol değişince önceden
   çıkarılıp artık çakışmayanlar `original`'deki yerlerine geri verilir; `removed` o an çıkarılanları tutar.
   Örn. kısayol `<Super>m` kaydedilirse liste `['<Super>v']` olur (asla `[]`); `<Super>v`'ye dönülünce yine
   `['<Super>m']`. Kaldırmada `applied` hâlâ geçerliyse `original` aynen yazılır.
3. İlk kez uygulandığında bir kez bildirim: "Super+V artık pano geçmişini açar" / "GNOME bildirim listesi için
   Super+M'yi kullanın. Ubikit pano geçmişi kaldırılınca Super+V geri verilir."

**Geri ver** (özellik **kaldırılınca**, **kapatılınca** (`enabled = false`), `shortcut-enabled = false` olunca veya
kısayol artık çakışmayacak biçimde değiştirilince):
1. Geçerli değer `applied`'a eşitse → `original` yazılır.
2. Değilse (kullanıcı arada değiştirdi) → geçerli listeye yalnızca `removed` içindeki ve listede olmayan
   hızlandırıcılar `original`'deki konumlarına göre eklenir; kullanıcının diğer değişikliklerine dokunulmaz.
3. GSettings yazımı başarılıysa anlık görüntü dosyası silinir.

**Servis kapanışı (`shutdown`, SIGTERM, oturum kapanışı) geri vermez** (Aşama 1 D24 deseni): her oturumda geri
verip yeniden almak dconf'u gereksiz yazar ve Super+V'yi açılışta kısa süre bildirim listesine bırakırdı.
Kaldırma betiği servis durdurulduktan sonra `ubikitd --restore-keybindings` çalıştırır (aynı geri verme kuralı,
GSettings'e doğrudan; §23).

**Eklenti sırası:** `wantedKeybindings` `clipboard_history` için `shortcut_enabled` ∧ `shortcut_ready` ister;
daemon `shortcut_ready`'yi devralma yazıldıktan sonra (veya çakışma yoksa hemen) `true` yapar. Böylece Mutter'a
Super+V iki kez bağlanmaz. GNOME, `toggle-message-tray` değişince kendi bağlamasını kendisi yeniler.

**Çakışma arayüzü (ayarlar):**
- Devralma etkinken kısayol satırının altında bilgi: "Super+V GNOME'da bildirim listesini açıyordu. Ubikit bu
  kısayolu bildirim listesinden aldı; Super+M çalışmaya devam ediyor. Özellik kaldırılınca geri verilir."
- Kullanıcı başka bir kısayol kaydederse `shortcut_conflicts.rs` bilinen şemaları (`org.gnome.shell.keybindings`,
  `org.gnome.desktop.wm.keybindings`, `org.gnome.mutter.keybindings`, `org.gnome.mutter.wayland.keybindings`,
  `org.gnome.settings-daemon.plugins.media-keys`) tarar; çakışma varsa kaydetmeden önce uyarı: "Bu kısayol GNOME'da
  “{ad}” için kullanılıyor. Yine de kullanılsın mı?" — "Yine de kullan" yazar (devralma **yalnızca**
  `toggle-message-tray` için otomatiktir; başka GNOME kısayolu değiştirilmez), Mutter reddederse Aşama 1
  `shortcut_error` uyarısı görünür. Bu çakışma denetimi `paste_plain` ve `shelf` kısayol satırlarında da çalışır.

### 7.9 Hızlı pencere, panel kartı ve üst bar önizlemesi

Davranış Vorssaint'inkidir (R§2.1, R§2.4); yerleşim ve tuşlar §16.2–16.3'tedir. Özet kurallar:

- Tıklama/Return **önceki uygulamaya yapıştırır**; Shift+Return yalnızca kopyalar; panel kartında tıklama yalnızca
  kopyalar ("Kopyalandı" ✓).
- Yeniden kullanılan sabitlenmemiş öğe en üste çıkar; sabitlenmiş öğe yerinde kalır (Ctrl+n kısayolları
  değişmesin).
- Yapıştırılamayan öğe (görsel dosyası silinmiş, dosyalar yok) panoyu değiştirmez, zil çalar.
- Önizleme bölmesinde metin öğesi düzenlenebilir (Düzenle/İptal/Kaydet → `edit`); JSON girintili gösterilir.
- Hızlı pencere kayıt kapalıyken de açılır ve kayıtlı öğeleri gösterir (üstte "Pano geçmişi kaydı kapalı" + "Aç").

## 8. `paste_plain` (Düz metin olarak yapıştır)

### 8.1 Vorssaint → Ubikit eşlemesi (R§3)

| Vorssaint | Ubikit |
|---|---|
| `pastePlainEnabled` (false; özellik kurulu gelir ama kapalı) | Ubikit'te kurmak açmaktır: özelliğin `enabled`'ı (true) yeterli, ayrı anahtar yok (D5) |
| Kısayol ⇧⌥⌘V | **Ctrl+Shift+V** (kullanıcı kararı) — `ubikit-paste-plain-shortcut (as)` |
| Öndeki uygulamanın kendi "Paste and Match Style" menü komutu (Erişilebilirlik ile aranır) | Uygulama başına **yerel düz yapıştırma kuralları** (§8.2): bilinen uygulamaya kendi düz yapıştırma tuşu gönderilir, pano hiç değişmez |
| `TransientPaste`: anlık görüntü → düz metin → değiştiricileri bekle → ⌘V → 0,5 s sonra geri yükle | Aynı akış (§8.3); geri yükleme G1'e bağlı (S: tüm MIME'lar, F: yalnızca metin) |
| Kısayol ⌘V'ye atanmışsa sentetik ⌘V'den önce kayıt bırakılır | Aynı ilke: yerel tuş bağlanan kısayolla aynıysa bağlama geçici olarak kaldırılır (`ShortcutManager.suspend`) |
| Erişilebilirlik izni | Gerekmez |

### 8.2 Uygulama kuralları (`clipboard::paste_rules`)

Uygulama anahtarı `app_key` (§6.2/5) ile eşlenir. Yerleşik tablo (tam eşleşme):

| Anahtarlar | Kip |
|---|---|
| `firefox`, `firefox_firefox`, `org.mozilla.firefox`, `google-chrome`, `chromium`, `chromium_chromium`, `chromium-browser`, `brave-browser`, `microsoft-edge`, `vivaldi-stable`, `opera` | yerel `<Control><Shift>v` (tarayıcıların biçimsiz yapıştırması) |
| `TERMINAL_KEYS` (§6.4) | yerel `<Control><Shift>v` (terminalin kendi yapıştırması zaten düz metindir) |
| `libreoffice-writer`, `libreoffice-calc`, `libreoffice-impress`, `libreoffice-draw` | yerel `<Control><Alt><Shift>v` (LibreOffice'te Ctrl+Shift+V "Özel yapıştır" penceresi açar, R§11.3) |
| diğer her şey | genel (geçici düz metin + geri yükleme) |

- Kullanıcı kuralları `app-rules (s)` JSON nesnesidir: `{"<app_key>": "native:<hızlandırıcı>" | "generic"}`; yerleşiğin
  üstüne yazar. Doğrulama: anahtar kırpılır, boş/256+ karakter/denetim karakterli atılır; değer `generic` veya
  `native:` + `^(<[A-Za-z0-9_]+>)+[A-Za-z0-9_]+$`; en çok 64 girdi; geçersiz girdi atılır + `warn` (Aşama 1 §6.3
  JSON kuralı; içe aktarmada geçersiz JSON tüm içe aktarmayı reddeder).
- Daemon çözülmüş tabloyu durumda yayınlar (`rules`); eklenti ayar okumaz.

### 8.3 Akış (`paster.js::pastePlain`)

1. Kısayol (`Shell.ActionMode.NORMAL`) → hedef pencere; yoksa zil.
2. `resolveRule(rules, appKey(hedef))`.
3. **Yerel kip:** hızlandırıcı bağlı kısayolla aynıysa `ShortcutManager.suspend('ubikit-paste-plain-shortcut')`
   bağlamayı kaldırır; değiştiriciler bırakılana kadar beklenir (§6.4); hızlandırıcının tamamı sanal klavyeyle
   gönderilir; 150 ms sonra bağlama (hâlâ isteniyorsa) geri eklenir. Pano hiç değişmez.
4. **Genel kip:**
   1. MIME'lar sınıflandırılır. `concealed` → normal yapıştırma (parola zaten düz metindir; anlık görüntü alınmaz).
   2. Dosyalar → normal yapıştırma (Vorssaint: dosya türleri varsa düz metin yok → normal ⌘V).
   3. Medya (`image/*`, `audio/*`, `video/*`, `application/pdf`) varsa metin yalnızca `text/html` da varsa veya metin
      bir medya yedeği değilse alınır (`mediaTextIsFallback`: tek satır ve http(s) URL'si ya da
      `^[^/\\]+\.[A-Za-z0-9]{1,5}$` dosya adı); aksi normal yapıştırma.
   4. Metin: metin MIME'larından; yoksa `text/html` → `htmlToText` (etiketler atılır; `<br>`, `</p>`, `</div>`,
      `</li>`, `</tr>`, `</h1-6>` satır sonu; `&amp; &lt; &gt; &quot; &#39; &nbsp; &#N; &#xN;` çözülür; ardışık boş
      satırlar en çok bir; baştaki/sondaki boş satırlar atılır). Metin yoksa normal yapıştırma.
   5. **Anlık görüntü:** S → X11 meta hedefleri (`TARGETS`, `MULTIPLE`, `TIMESTAMP`, `SAVE_TARGETS`) dışındaki tüm
      MIME'lar okunur (her biri ve toplam ≤ 64 MiB, 5 s zaman aşımı); **herhangi biri okunamazsa işlem iptal**, pano
      değişmez, zil (Vorssaint). F → yalnızca orijinal metin (metin MIME'ı yoksa 4. adımın metni).
   6. Düz metin geçici kendi kaynağıyla yazılır (geçmişe girmez, D17).
   7. Değiştiriciler beklenir, yapıştırma tuşu (§6.4) gönderilir.
   8. **500 ms sonra** pano sahibi hâlâ bu geçici kaynaksa anlık görüntü (S) veya metin (F) kendi kaynağıyla geri
      yazılır; kullanıcı arada başka bir şey kopyaladıysa geri yüklenmez.
5. Normal yapıştırma = pano olduğu gibi + değiştirici bekleme + yapıştırma tuşu.
6. Geçici yazma ve geri yükleme sırasında ikinci bir kısayol basışı yok sayılır (tek uçuşta işlem).

## 9. `url_cleaner` (URL temizle)

### 9.1 Vorssaint → Ubikit eşlemesi (R§7)

| Vorssaint | Ubikit |
|---|---|
| `urlCleanerEnabled` (false) "Clean URLs as you copy them" | Özellik kurulu ∧ `enabled` = kopyalamada otomatik temizleme (D5 ile aynı ilke) |
| Bildirim/HUD yok; Ayarlar'da "Active now" ve "Removed utm_source, fbclid" | Aynı: bildirim yok; ayarlar sayfasında "Şu anda etkin" ve "Kaldırılanlar: utm_source, fbclid" (`last_removed`) |
| Elle temizleme kutusu (Ayarlar + menü paneli Araçlar kartı, `panelUtilityURLCleaner` true) | Ayarlar sayfasında "Şimdi temizle" kutusu + Araçlar sekmesinde URL kartı (`show-in-panel`, true) |
| 0,8 s yoklama | `owner-changed` (olay) |
| Yeniden yazma koşulları 1–6 (R§7.1) | Aynı; MIME beyaz listesi Linux'a çevrildi (§6.1 `rewritable`), HTML kuralı Rust'ta |
| Kural listesi (R§7.2) | **Birebir** |
| Kullanıcı kuralları (fark olarak) | Aynı; `as` anahtarlarında (§13.3) |

### 9.2 Temizleme algoritması (`url_clean::clean`, Vorssaint `URLCleaning.clean` birebir)

1. Metin baştan/sondan kırpılır; içinde boşluk (Unicode `White_Space`) varsa → URL değil (`None`).
   Kırpılmış metin 64 KiB'tan (`MAX_URL`) uzunsa da `None` (pano değişmez); `last_removed` en çok 32 ad tutar.
2. Şema `[A-Za-z][A-Za-z0-9+.-]*:` ve küçük harfle `http`/`https` olmalı; ardından `//`; yetki bölümü ilk `/`, `?`,
   `#`'e kadar; kullanıcı bilgisi (`…@`) ve port atılarak bulunan host boş olmamalı (IPv6 `[…]` kabul). Aksi `None`.
   (Yeni crate yok; küçük, testli ayrıştırıcı.)
3. Parça başlangıcı ilk `#`; sorgu başlangıcı ondan önceki ilk `?`; sorgu yoksa → değişmemiş.
4. Sorgu `&` ile bölünür (boş parçalar korunur). Her parçanın adı ilk `=`'e kadarki kısımdır (`=` yoksa tamamı);
   `%` içeriyorsa yüzde kodu çözülür (geçersiz kodlamada ham ad). Eşleştirici adı **küçük harfe çevirerek** sınar.
5. Eşleşen parça atılır; adı (çözülmüş, özgün büyük/küçük harfiyle) `removed`'a bir kez eklenir. Kalan parçalar
   **özgün yazımıyla** `&` ile birleşir; sorgu boşalırsa `?` kalkar; parça (`#…`) korunur.
6. `removed` boşsa sonuç değişmemiş URL'dir (değişmeyen bağlantı asla yeniden yazılmaz).

**Eşleştirici** (host için): yerleşik genel adlar (`utm_` ile başlayanlar hariç) − genel kapatılanlar + genel
eklenenler − genel kapatılanlar; host'un kendisi veya herhangi bir üst alan adı olan her site anahtarı için
(`open.spotify.com` → `spotify.com`) o sitenin yerleşikleri − sitede kapatılanlar + sitede eklenenler − sitede
kapatılanlar; ayrıca `|utm_*` kapatılmamışsa **`utm_` ile başlayan her ad**.

**Yerleşik tablolar** R§7.2'deki listedir (31 genel ad + `utm_*` öneki; 10 site anahtarı: `youtube.com`,
`youtu.be`, `twitter.com`, `x.com`, `instagram.com`, `spotify.com`, `reddit.com`, `tiktok.com`, `bilibili.com`,
`xiaohongshu.com`) ve kodda **tek kaynaktır**; ayarlar sayfası tabloları `rule_groups()` ile çekirdekten alır.

**Kullanıcı kuralları** (R§7.3): `custom-parameters (as)` genel eklenen adlar; `site-parameters (as)` `host|ad`;
`disabled-parameters (as)` kapatılan yerleşikler `host|ad` (genel için host boş: `|fbclid`, `|utm_*`). Ad doğrulama
(`validate_name`): kırpılır, küçük harfe çevrilir; boş veya boşluk, `|`, `,`, `&`, `=` içeriyorsa reddedilir.
Site girişi (`site_key`): kırpma, küçük harf, `://`'ye kadar şema ve ilk `/ ? #`'den sonrası atılır, `www.` atılır;
nokta içermeli, nokta ile başlayıp bitmemeli, boşluk/`|`/`,` içermemeli.

### 9.3 Panoyu yeniden yazma koşulları (R§7.1)

Shell yalnızca §6.1 `rewritable` iken metni okur ve `clean {text, html?, auto: true}` çağırır. Daemon:

1. Metin `clean()` ile tek bir http(s) URL'si değilse veya hiçbir şey çıkarılmadıysa → `{changed: false}`.
2. `html` verildiyse `can_rewrite_html(html, url)`: ≤ 64 KiB; `img`, `video`, `audio`, `picture`, `svg`, `iframe`,
   `object`, `embed` etiketi yok; tüm `href`'ler (HTML varlıkları çözülerek) **aynı** adrese (temizlenmemiş girdiye
   veya temizlenmiş sonuca) gidiyor; `<a` yoksa görünür metin (etiketler atılmış, kırpılmış) boş ya da bağlantının
   kendisi. Uymazsa `{changed: false}`.
3. Aksi `{changed: true, text: temiz, removed}`; `last_removed`/`last_cleaned_at` güncellenir.

Shell yazmadan hemen önce pano sahibinin hâlâ okuduğu kaynak olduğunu denetler (arada yeni kopya olduysa yazmaz;
Vorssaint "yazmadan önce sayacı yeniden kontrol et"). Yazılan: §4.1 tablosu. Kaynak uygulama bilgisi Linux panosunda
taşınmaz; geçmiş, temizlenmiş öğeyi Shell'in olay anında aldığı `app_id` ile kaydeder (Shell önce temizler, sonra
geçmişe gönderir; kirli URL geçmişe hiç girmez).

### 9.4 Elle temizleme

`clean {text}` (`auto` yok/false) aynı algoritmayı çalıştırır, `last_removed`'ı değiştirmez ve şu sonucu döndürür:
`outcome: "not_a_url" | "unchanged" | "rewritten" | "removed"` (Vorssaint `Outcome`). Arayüz durum metinleri:
"Geçerli bir URL yapıştırın." / "Temizlenecek bir şey yok." / "URL temizlendi." / "Kaldırılanlar: %s" /
"Kopyalandı.". "Kopyala" düğmesi Shell kartında `writeClipboard`, ayarlarda `gdk::Clipboard` kullanır (ayarlar
penceresi odaktadır).

## 10. `shelf` (Raf)

### 10.1 Vorssaint → Ubikit eşlemesi (R§6)

| Vorssaint | Varsayılan | Ubikit | GSettings |
|---|---|---|---|
| `shelfShortcutEnabled` / `shelfShortcut` | true / ⌃⌥⌘D | true / `<Control><Alt><Super>d` (Ubikit kısayol kuralı, R§11.5) | `shortcut-enabled (b)`, `ubikit-shelf-shortcut (as)` |
| `shelfShakeToOpen` | true | Aynı (G2'ye bağlı) | `shake-to-open (b)` |
| `shelfDropZoneEnabled` + `shelfDockPlacement` | true, `menuBar` | Aynı; `indicator` (Ubikit simgesinin altı) \| `top-center` (G2'ye bağlı) | `drop-zone (b)`, `drop-zone-placement (s)` |
| `shelfEdgeDragEnabled` | false | Kapsam dışı | — |
| `shelfShortcutAddsFinderSelection` | false | Yerine Dosyalar bağlam menüsü "Rafa ekle" (§11) | — |
| `shelfAutomaticExclusions` | [] | Aynı; yalnızca sallama ve bırakma alanını kapatır | `excluded-apps (as)` |
| `shelfRemoveAfterDrop` / `shelfCloseAfterDrop` / `shelfClearOnClose` | true / false / false | Aynı | `remove-after-drop (b)`, `close-after-drop (b)`, `clear-on-close (b)` |
| Otomatik gizleme 5 s, solma 0,22 s | — | Aynı | — |
| Sınırlar: 200 yaprak, metin 200 000 karakter, yığın derinliği 4 | — | Aynı | — |
| "Requires no permissions." | — | Aynı | — |

### 10.2 Raf penceresi (`ubikit-shelf`)

- `adw::Application` kimliği `io.github.furkan.Ubikit.Shelf`, `--gapplication-service` ile D-Bus aktivasyonu;
  pencere gizlendikten 60 s sonra süreç çıkar (`set_inactivity_timeout`). Daemon'la tek bağlantısı zbus vekilidir;
  öğeleri **daemon'un deposundan** okur (§10.6), kendisi kalıcı veri tutmaz (D14).
- GApplication eylemleri: `show(s reason, i x, i y)`, `hide`, `toggle(s reason, i x, i y)`, `drag-ended`. Eylemleri
  yalnızca daemon çağırır (§10.5); konum değerleri yalnızca eklentiye iletilen ipucudur, pencere kendini
  konumlandıramaz.
- **Kart** 340×260 mantıksal piksel (öğe arttıkça en çok 340×420, içerik kaydırılır); **hap** (bırakma alanı) 160×40,
  `ubikit-shelf-symbolic` + "Rafa bırak". Dekorsuz, yeniden boyutlandırılamaz, köşeleri yuvarlatılmış
  (`.ubikit-shelf` CSS), başlığı "Raf".
- Başlık çubuğu: "Raf" ya da "%d seçili"; "Açık tut" düğmesi (`view-pin-symbolic`; ipucu "Açık tut" / "Kullanımdan
  sonra kapanmasına izin ver"; oturumluk, kalıcı değil); çöp düğmesi ("Tümünü temizle" / seçim varken "Seçilenleri
  kaldır"; sabitlenenler kalır); kapat düğmesi.
- Gövde: `gtk::FlowBox` kutucuklar (88×88): simge veya küçük resim + başlık (2 satır, kısaltmalı); sabitlenmişte iğne
  rozeti; yığında üst üste simge + sayı rozeti, ipucu "%d görsel, %d dosya, %d not, %d bağlantı" (`ngettext`).
  Başlıklar: dosya adı, "Görsel", "GIF", bağlantının host'u, metnin ilk satırının ilk 48 karakteri. Takılı olmayan
  birimdeki dosya soluk + "Bağlı değil".
- Boş: "Öğeleri buraya sürükle". Alt ipucu: "Seçmek için tıkla. Kullanmak için sürükle veya diğer eylemler için sağ
  tıkla."
- Etkileşim: tıkla seç, Ctrl ile çoklu, Shift ile aralık; Ctrl+A tümü; Esc seçimi temizler; çift tıklama açar; yığına
  tıklama yığın görünümünü açar ("Geri" ile döner). Seçili kutucuğu sürüklemek tüm seçimi sürükler.
- Sağ tık menüsü: "Sabitle"/"Sabitlemeyi kaldır", "Aç" (`gtk::FileLauncher`/`gtk::UriLauncher`), "Birlikte aç…"
  (`FileLauncher` `always_ask`), "Klasörde göster" (`open_containing_folder`; Vorssaint "Share" yerine, D34),
  metin/bağlantıda "Kopyala", "Kaldır".
- **Otomatik gizleme:** 5 s etkileşimsizlik (imleç pencerede değil, sürükleme yok, "Açık tut" kapalı) → 220 ms solma
  → gizle; öğeler kalır. `close-after-drop`: başarılı dışarı sürüklemeden sonra kapanır ("Açık tut" değilse).
  `clear-on-close`: yalnızca kapat düğmesi sabitlenmemişleri temizler.

### 10.3 İçeri bırakma (`dnd.rs`)

- `gtk::DropTargetAsync`, kabul edilen biçimler ve öncelik (R§6.2): dosya (`GdkFileList`: `text/uri-list` veya
  `x-special/gnome-copied-files`, yalnızca yerel `file://`) > GIF (`image/gif` ham baytlar) > görsel (`GdkTexture`
  → `save_to_png_bytes`) > bağlantı (tek http(s) URL'si olan metin veya `text/x-moz-url`'nin ilk satırı) > metin
  (`text/plain;charset=utf-8`). Eylem yalnızca COPY (raf dosyaları taşımaz, yol saklar).
- Tek bırakmada birden çok öğe → bir **yığın**; bir kutucuğun üzerine bırakmak onunla yığın kurar/ona katar
  (derinlik ≤ 4).
- Görsel/GIF baytları spool'a (§5.6) yazılır, `add {items: [{kind: "image"|"gif", spool}]}`; dosyalar
  `{kind: "file", path}`, metin `{kind: "text", text}`, bağlantı `{kind: "link", url}`.
- Daemon reddederse (sınır) bırakma başarısız sayılır, `gdk::Display::beep` + satır içi ileti "Raf dolu (200 öğe)" /
  "Metin çok uzun" (Vorssaint "bip ile reddedilir").

### 10.4 Dışarı sürükleme

- `gtk::DragSource` içeriği: dosya → `GdkFileList`; raf deposundaki görsel/GIF → dosya listesi + `GdkTexture`;
  metin → dize; bağlantı → dize + `text/uri-list`; yığın → tüm yapraklar.
- Eylemler: COPY; ayrıca `remove-after-drop` ∧ öğe (ve yığındaki her yaprak) sabitlenmemişse MOVE (R§6.2, R§11.5).
- `drag-end` `drag-cancel` olmadan biterse `dropped_out {ids}` → daemon `remove-after-drop` ise sabitlenmemiş
  öğeleri raftan çıkarır (sabitlenmiş öğe ve sabitlenmiş yığındakiler her zaman kalır).

### 10.5 Açılış yolları (`shelf-shell.js`)

- **Kısayol** (`Shell.ActionMode.NORMAL | OVERVIEW`): `toggle {reason: "shortcut", x, y}` imleç konumunda.
- **Panel kartı / üst bar raf düğmesi:** `open {reason: "panel"}`, Ubikit simgesinin altında.
- **Dosyalar "Rafa ekle":** `open {reason: "files"}`, Ubikit simgesinin altında.
- **Sürükleme algılama (G2 başarılıysa):** `Main.xdndHandler` `drag-begin`'de özellik çalışıyor ∧ (`shake_to_open`
  ∨ `drop_zone`) ∧ `SELECTION_DND` MIME'ları içerik türü (dosya/metin/görsel/bağlantı) içeriyor ∧ odaktaki
  (kaynak) uygulama `excluded_apps`'te değil → 16 ms'lik GLib zamanlayıcısıyla `global.get_pointer()` örneklemesi
  başlar; `drag-end`'de durur (boşta ve sürükleme dışında zamanlayıcı yok).
- **Sallama** (`drag-model.js::ShakeDetector`, R§6.1 eşikleri, piksel × monitör ölçeği): son 0,5 s'lik örnekler;
  ≥ 5 örnek; her adımı |dx| ≥ 6 px olan ≥ 3 yatay yön değişimi; toplam yatay yol > 220 px; son açılıştan ≥ 1 s →
  `open {reason: "shake", x, y}`; pencere imlecin hemen altına (x − 170, y + 16), çalışma alanına sıkıştırılarak.
- **Bırakma alanı:** içerik sürüklemesi başlayınca `open {reason: "drop_zone"}` → hap, `drop-zone-placement`'a göre
  Ubikit simgesinin altında veya birincil monitörün üst ortasında. Hap, GTK tarafında `DropTargetAsync::enter`'dan
  150 ms sonra karta genişler (Vorssaint 16 pt'ye yaklaşma + 0,15 s); `leave`'den 300 ms sonra hapa döner
  (Vorssaint 32 pt uzaklaşma; GTK uzaklığı bilmez, D29). Sürükleme bırakmasız biterse eklenti `drag_ended` çağırır →
  bırakma alanıyla açılmış ve öğe almamış raf gizlenir. Bırakmadan sonra kart açık kalır, 5 s'de gizlenir.
- **Üst bar raf düğmesi:** `drop_zone` açık ∧ raf boş değilken Ubikit simgesinin solunda `ubikit-shelf-symbolic` +
  sayı; tıklayınca raf aç/kapa (Vorssaint'in menü çubuğunda öğeleri tutan düğmesinin karşılığı).
- **Konumlandırma:** eklenti `global.display` `window-created`'da `get_gtk_application_id()` (yoksa
  `get_wm_class()`) `io.github.furkan.Ubikit.Shelf` olan pencereyi tutar; ilk karede ve her `open`'da
  `move_frame(true, x, y)`, `make_above()`, `stick()`; boyut değişince (`size-changed`) çalışma alanına yeniden
  sıkıştırır. GNOME 46'da layer-shell yok; pencere Alt+Tab ve Etkinlikler'de görünebilir (§26 bilinen fark).

### 10.6 Raf deposu (`ubikit-core::shelf`, daemon `shelf`)

- Öğe ağacı; **200 yaprak**, metin **200 000 karakter**, yığın derinliği **4**; sığmayan ekleme bütünüyle
  reddedilir (`Failed`, `reason`).
- Görsel/GIF dosyaları `~/.local/share/ubikit/shelf/files/<id>.png|.gif` (ham ≤ 64 MiB), öğe silinince silinir.
- Dosya öğesi yol + `(dev, ino)` saklar (macOS yer imi karşılığı yok). `list`'te yol yoksa: aynı dizinde aynı
  `(dev, ino)`'lu dosya varsa yol güncellenir (taşınmış/yeniden adlandırılmış); yoksa yol `/media/$USER/`,
  `/run/media/$USER/` veya `/mnt/` altında ve bağlama kökü şu an bağlı değilse öğe "Bağlı değil" olarak kalır
  (R§6.3); aksi öğe düşer.
- "Tümünü temizle" sabitlenmişleri korur. Öğe sabitlemesi kalıcı, "Açık tut" oturumluktur.
- **Okunamayan kayıt asla boş rafla üzerine yazılmaz:** `items.json` çözülemezse `items.json.bad-<unix>` olarak
  kenara alınır (en çok 3 kopya), boş rafla devam edilir, durumda `message` "Raf kaydı okunamadı ve kenara alındı."
  (aynı kural pano geçmişinde de geçerlidir, §14.1).
- Her değişiklik `rev`'i artırır; `ubikit-shelf` ve panel kartı `rev` değişince `list` ile tazeler.

## 11. `nautilus_cut_paste` (Dosyalar kısayolları)

Kapsam (kullanıcı kararı): Dosyalar bağlam menüsünde **"Panodaki görseli buraya yapıştır"** ve **"Rafa ekle"**;
başka bir şey yok. Nautilus'un kendi kes/taşı (Ctrl+X/Ctrl+V) ve F2'si yerleşiktir (R§4.2, R§5).

### 11.1 Python eklentisi (`data/nautilus/ubikit-nautilus.py`)

- `python3-nautilus` (Nautilus 4 API, GTK4) gerekir; Ubuntu 24.04'te varsayılan kurulu değildir. Ubikit paketi
  kurmaz: ayarlar sayfası komutu gösterir, **kullanıcı çalıştırır** (`sudo apt install python3-nautilus`), sonra
  Dosyalar yeniden başlatılır (`nautilus -q`). C eklentisi seçilmedi: `.so` yalnızca sistem dizinine kurulabilir,
  kullanıcı düzeyi `make install` ile olmaz (R§11.4, D16).
- `install.sh` dosyayı `~/.local/share/nautilus-python/extensions/ubikit-nautilus.py` olarak kopyalar (tek dosya;
  yardımcı modül yok, çünkü nautilus-python dizindeki her `.py`'yi eklenti olarak yükler).
- Saf yardımcılar (`menu_items_for(state, …)`, `pasted_image_name(now, existing)`, `is_installable(name)`) Nautilus
  içe aktarmadan çalışır; testler `gi.repository.Nautilus`'u saplayarak dosyayı `importlib` ile yükler (§22.6).
- **Daemon bağlantısı:** `Gio.DBusProxy.new_for_bus` (zaman uyumsuz, `DO_NOT_AUTO_START`) →
  `io.github.furkan.Ubikit1`; açılışta `GetState` ile `nautilus_cut_paste`, `shelf`, `package_installer`
  durumları, sonra `FeatureStateChanged` ve sahip değişimiyle önbellek. Menü sağlayıcı **asla eşzamanlı D-Bus çağrısı
  yapmaz** (Nautilus arayüzü bloklanmasın); yalnızca önbelleğe bakar. Servis yoksa hiçbir öğe görünmez.
- Özellik çalışıyorsa eklenti bir kez `Invoke("nautilus_cut_paste", "hello", {"version": N})` çağırır; daemon
  sürüm uyuşmazlığını durumda bildirir (ayarlar "Dosyalar'ı yeniden başlatın" der).
- Çeviriler: `gettext.translation('ubikit', localedir, fallback=True)`; `localedir` sırasıyla
  `~/.local/share/locale`, `/usr/share/locale`. Python dosyası `po/POTFILES`'a ve `make pot`'a (`--language=Python`)
  eklenir.

### 11.2 Menü öğeleri

| Öğe | Sağlayıcı | Görünme koşulu | Eylem |
|---|---|---|---|
| "Panodaki görseli buraya yapıştır" | `get_background_items(folder)` | `nautilus_cut_paste` çalışıyor ∧ klasör yerel ve yazılabilir (`get_location().get_path()` ∧ `os.access(W_OK)`) ∧ `Gdk.Display.get_default().get_clipboard().get_formats()` bir görsel MIME'ı/`GdkTexture` içeriyor ∧ dosya listesi (`GdkFileList`, `x-special/gnome-copied-files`, `text/uri-list`) içermiyor | §11.3 |
| "Rafa ekle" | `get_file_items(files)` | `nautilus_cut_paste` ∧ `shelf` çalışıyor ∧ tüm seçili öğeler yerel | `Invoke("shelf", "add", {items: [{kind: "file", path}…]})` → `Invoke("shelf", "open", {reason: "files"})` |
| "Ubikit ile kur" | `get_file_items(files)` | `package_installer` çalışıyor ∧ tek dosya ∧ ad `.deb`/`.AppImage` ile bitiyor (büyük/küçük harf duyarsız) ∧ yerel | `Invoke("package_installer", "request_install", {path})` (§12) |

"Ubikit ile kur" `package_installer`'a aittir; aynı Python dosyası sunar (ikinci bir eklenti yüklenmez).

### 11.3 Görseli PNG olarak yapıştırma

1. `clipboard.read_texture_async(None, cb)` (Nautilus odakta olduğu için GDK panosu güvenilirdir, R§11.4).
2. `texture.save_to_png_bytes()`; 64 MiB'tan büyükse yazılmaz.
3. Ad: `time.strftime(_("Pasted Image %Y-%m-%d %H-%M-%S"))` + `.png` → Türkçe "Yapıştırılan görsel 2026-10-14
   15-30-12.png" (Vorssaint `Pasted_Image_yyyyMMdd_HHmmss.png`'nin yerelleştirilmiş, okunur karşılığı); çakışmada
   " 2", " 3"… (`unique_name` ortak vektörleri, §22.7).
4. `Gio.File.create_async(NONE)` (var olan dosyanın üzerine asla yazmaz; `EXISTS` hatasında sıradaki ad) + yazma.
   Nautilus yeni dosyayı kendisi gösterir.
5. Hata → `Gio.Application.get_default().send_notification("ubikit-paste-image", …)` "Görsel yapıştırılamadı" +
   hata metni.

### 11.4 Daemon tarafı (`features/nautilus_cut_paste.rs`)

İnce özellik: kalıcı kaynak tutmaz. Durum: `python_nautilus: "installed" | "missing"`
(`/usr/lib/*/nautilus/extensions-4/libnautilus-python.so` glob'u, `start`'ta ve `refresh`'te), `extension_file:
"installed" | "missing"` (`~/.local/share/nautilus-python/extensions/ubikit-nautilus.py`), `extension_seen: b`
(bu servis oturumunda `hello` geldi mi), `extension_outdated: b`.

## 12. `package_installer` (Paket yükleyici)

### 12.1 Vorssaint → Ubikit eşlemesi (R§8, R§11.7)

| Vorssaint (`diskImageInstaller`) | Ubikit |
|---|---|
| Disk görüntüsü bağlanınca tek `.app` için sorar | İndirilenler'e yeni `.deb`/`.AppImage` gelince "Kur" eylemli bildirim; ayrıca Dosyalar "Ubikit ile kur" ve ayarlarda "Dosya seç ve kur…" |
| Onay penceresi + seçenekler (Çöp'e taşı **true**, Finder'da göster false, ev dizinine kur false) | `ubikit-settings --install-package=<yol>` onay penceresi; "Kurulumdan sonra indirileni Çöp'e taşı" (`trash-after-install`, true; yalnızca `.deb`). "Göster" yerine sonuçta AppImage için "Aç" (D24) |
| `ditto` + `codesign`/`spctl` doğrulama | `.deb`: PackageKit `InstallFiles` (polkit her seferinde parola, imzasız yerel dosya); AppImage: ELF + AppImage imzası denetimi |
| Görüntüyü çıkar, indirileni Çöp'e at (aynı inode) | `.deb`: kurulumdan sonra aynı `(dev, ino)` ise `gio::File::trash`; AppImage taşındığı için Çöp yok |
| "Installing %@…" yüzer kartı, sonuç pencereleri | Onay penceresinde ilerleme + sonuç bildirimi |
| Varsayılan kurulu değil; izin App Management | Kurulum isteğe bağlı (ön ayarda yok); izin rozeti `polkit` |

### 12.2 İndirilenler izleme (`features/downloads.rs`, `packages::downloads`)

- Dizin `glib::user_special_dir(UserDirectory::Downloads)`; yoksa izleme kapalı ve durumda `downloads: null` +
  ayarlarda "İndirilenler klasörü bulunamadı". `watch-downloads (b, true)` kapalıysa monitör yok.
- `gio::File::monitor_directory(WATCH_MOVES)`; olaylar: `Created`, `ChangesDoneHint`, `MovedIn`, `Renamed` (yeni ad).
  **Başlangıçta tarama yapılmaz** (yalnızca bu oturumda gelen dosyalar sorulur).
- Aday süzgeci: ad `.deb` veya `.appimage` ile biter (büyük/küçük harf duyarsız); `.` ile başlamaz; `.crdownload`,
  `.part`, `.partial`, `.download`, `.tmp` ile bitmez; normal dosya, boyut > 0.
- Kararlılık: olaydan 2 s sonra yeniden `stat`; boyut ve `mtime` değişmediyse aday kesinleşir, değiştiyse 2 s daha
  (en çok 10 dk izlenir). Aynı `(yol, boyut, mtime)` oturumda bir kez sorulur.
- Bildirim (`org.freedesktop.Notifications`, Aşama 2 D4 + eylemler): başlık "Paket indirildi", gövde "{ad}
  kurulsun mu?", eylemler `install` → "Kur", `dismiss` → "Yok say". `ActionInvoked(id, "install")` →
  `ubikit-settings --install-package=<yol>` (Aşama 1 başlatıcısı, `systemd-run` kapsamı). Asla otomatik kurulmaz
  (D26).

### 12.3 Onay penceresi (`install_package.rs`)

`--install-package=<yol>` ana pencereyi değil, 420 px genişliğinde bir `adw::Window` "Paket kur" açar (ayarlar
uygulaması tekil örnek; ikinci istek mevcut pencereyi yeni yola yönlendirir). Açılışta `inspect {path}`:

- **.deb** (`dpkg-deb -f <yol> Package Version Architecture Maintainer Installed-Size Description`): ad, sürüm,
  mimari, bakımcı, boyut, açıklamanın ilk satırı; kurulum durumu (`dpkg-query -W -f '${db:Status-Abbrev}\t${Version}'`
  + `dpkg --compare-versions`): "Kurulu değil" / "Bu sürüm zaten kurulu" / "Daha eski sürüm kurulu (güncellenecek)" /
  "Daha yeni sürüm kurulu (eski sürüme dönülecek)"; mimari uyumu (`dpkg --print-architecture`,
  `--print-foreign-architectures`, `all`). Uyarı: "Bu paket bir depodan değil, doğrudan dosyadan kurulacak. Yalnızca
  güvendiğiniz kaynaklardan kurun." + "Kurulum için yönetici parolanız istenecek."
- **AppImage:** tür (1/2), boyut, gömülü `.desktop`'tan ad (çıkarılabiliyorsa), hedef `~/Applications/<ad>`, FUSE 2
  durumu, AppArmor/Electron notu (§12.5).
- Onay kutusu (yalnızca `.deb`): "Kurulumdan sonra indirileni Çöp'e taşı" (`trash-after-install`'dan; değişiklik
  ayara yazılır, Vorssaint "seçimler kaydedilir").
- Düğmeler "İptal" / "Kur" (önerilen). "Kur" devre dışı + neden: mimari uyumsuz ("Bu paket bu bilgisayarın
  mimarisine uygun değil ({})"), aynı sürüm kurulu, dosya yok, başka kurulum sürüyor.
- "Kur" → `install {path, trash_download}` → durumdaki `job` izlenir: "Hazırlanıyor…", "Yetki bekleniyor…",
  "Kuruluyor… %N", sonuç ("Kuruldu: {ad} {sürüm}" / "Kurulamadı: {neden}"); AppImage başarısında "Aç" düğmesi.
  Pencere kapatılsa da iş sürer; sonuç bildirimi gelir.

### 12.4 `.deb` kurulumu (PackageKit)

1. Aynı anda tek iş; ikincisi `Failed("Başka bir kurulum sürüyor.")`.
2. Yol kanonikleştirilir; normal dosya ve okunabilir olmalı; `inspect` tekrarlanır (pencere ile kurulum arasında dosya
   değişmiş olabilir); `(dev, ino)` saklanır.
3. System bus `org.freedesktop.PackageKit.CreateTransaction()` → işlem nesnesi; `SetHints(["interactive=true",
   "locale=<LANG>"])`; `InstallFiles(0, [yol])` (bayrak 0: `ONLY_TRUSTED` değil → polkit
   `org.freedesktop.packagekit.package-install-untrusted`, bu makinede `auth_admin`: her seferinde parola).
4. `Percentage` (özellik değişimi) → `job.percent`; `ErrorCode(code, details)` saklanır; `Finished(exit, runtime)`:
   `exit = 1` (success) → başarı; aksi hata. Polkit reddi/iptali (`not-authorized`) → "Yetki verilmedi; hiçbir şey
   değişmedi."; diğerleri PackageKit `details` metni (çevrilmez, başına "Kurulamadı: " eklenir).
5. Başarıda `trash_download` ∧ dosya hâlâ aynı `(dev, ino)` → `gio::File::trash`; Çöp'e taşınamazsa sonuç metnine
   "İndirilen dosya Çöp'e taşınamadı." eklenir.
6. PackageKit yoksa (`org.freedesktop.PackageKit` etkinleştirilemiyor) → `inspect` `installable: false`, neden
   "PackageKit hizmeti bulunamadı".

Kendi yardımcımız kullanılmaz: Aşama 2'nin `ubikit-helper`'ı salt okunur tasarlandı ve öyle kalır (D20).

### 12.5 AppImage kurulumu (`packages::appimage`, `features/appimage_install.rs`)

1. Doğrulama: ilk 4 bayt `\x7fELF`, 8. bayttan itibaren `AI\x01` (tür 1) veya `AI\x02` (tür 2); aksi
   `InvalidArgs("Bu dosya bir AppImage değil.")`.
2. Hedef `~/Applications/` (yoksa 0755 oluşturulur); aynı ad varsa `Failed("{ad} zaten ~/Applications içinde.")`
   (Vorssaint "already in Applications").
3. Taşı (`gio::File::move`; dosya sistemi değişirse kopyala+sil), izin 0755.
4. **Masaüstü entegrasyonu (tür 2):** squashfs ofseti = ELF bölüm başlığı tablosunun sonu (`e_shoff + e_shentsize ×
   e_shnum`, 32/64 bit, LE); `unsquashfs -o <ofset> -l` ile kökteki `*.desktop` ve `.DirIcon` bulunur,
   `unsquashfs -o <ofset> -d <geçici> -f <appimage> <desktop> <Icon>.png <Icon>.svg .DirIcon` ile çıkarılır
   (AppImage **çalıştırılmaz**, D23). `unsquashfs` yoksa yedek: geçici çalışma dizininde
   `<appimage> --appimage-extract '*.desktop'` ve `.DirIcon` (yalnızca kullanıcı onayından sonra; 30 s zaman
   aşımı). Tür 1 → çıkarma yok, genel girdi.
5. `~/.local/share/applications/ubikit-appimage-<slug>.desktop` (0644): gömülü `[Desktop Entry]`'den `Name`,
   `Name[*]`, `GenericName`, `Comment`, `Categories`, `MimeType`, `StartupWMClass`, `Terminal`, `Keywords` korunur;
   `Exec="<tam yol>" <özgün alan kodları>`, `TryExec=<tam yol>`, `Icon=<simge tam yolu>`, `X-Ubikit-AppImage=<tam
   yol>`; `Actions`'ın `Exec`'leri aynı biçimde yeniden yazılır; `X-AppImage-*` atılır. Gömülü girdi yoksa: `Name` =
   dosya adı gövdesi, `Icon=application-x-executable`, `Categories=Utility;`. Simge
   `~/.local/share/icons/ubikit-appimage/<slug>.png|svg` (Ubikit veri dizininin dışında; Ubikit kaldırılsa da
   kırılmaz). `slug`: dosya gövdesinden küçük harf ASCII harf/rakam ve
   `-`; çakışmada `-2`, `-3`.
6. Ortam denetimleri (durumda `env`): **FUSE 2** — `/usr/lib/*/libfuse.so.2` veya `/lib/*/libfuse.so.2` yoksa not:
   "Bu AppImage'ı çalıştırmak için FUSE 2 gerekir. Terminalde çalıştırın: sudo apt install libfuse2t64" (kopyala
   düğmesi; Ubikit kurmaz). **AppArmor** — `/proc/sys/kernel/apparmor_restrict_unprivileged_userns = 1` ∧ (kök
   listede `chrome-sandbox` veya `resources/app.asar` var ya da liste alınamadı) → not: "Ubuntu 24.04 ayrıcalıksız
   kullanıcı ad alanlarını kısıtlıyor; Electron tabanlı bu uygulama “sandbox” hatasıyla açılmayabilir. Kalıcı çözüm,
   yönetici yetkisiyle uygulamaya özel bir AppArmor profilidir; Ubikit bunu yapmaz." (liste alınamadıysa "…açılmayabilir"
   yerine "Electron tabanlıysa açılmayabilir").
7. Sonuç bildirimi "Kuruldu: {Name}" + eylem "Aç" (`.desktop` `glib::KeyFile` ile doğrulanır, `gio launch <yol>` kendi `systemd-run --user --scope` kapsamında `app-ubikit-<kaçışlı kimlik>-<rastgele>.scope` çalışır; gio 0.22'de `DesktopAppInfo` yok).

## 13. GSettings

Tüm yeni anahtarlar `schema_defaults()`'a ve `data/io.github.furkan.Ubikit.gschema.xml`'e eklenir
(`tests/schema_xml.rs` eşleşmeyi denetler). Çekirdeğin `KeyType` kümesi (`b`, `u`, `s`, `as`) değişmez. Şema
kimlikleri `io.github.furkan.Ubikit.<id-kebab>`, yollar `/io/github/furkan/Ubikit/features/<id-kebab>/`. Kısayol
anahtarları `ubikit-` önekli ve küresel olarak benzersizdir (Aşama 1 D21).

### 13.1 `io.github.furkan.Ubikit.clipboard-history`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `save-history` | `b` | `true` | "Pano geçmişini kaydet" |
| `limit` | `u` | `50` | `<range min="0" max="10000"/>`; {0, 20, 50, 100, 250, 500, 1000, 10000} dışı → 50 (okurken; yeniden yazılmaz) |
| `skip-sensitive` | `b` | `true` | — |
| `include-images-files` | `b` | `true` | — |
| `ignored-apps` | `as` | `[]` | uygulama anahtarları; kırpılır, küçük harfe çevrilir, tekilleştirilir, en çok 256 |
| `shortcut-enabled` | `b` | `true` | — |
| `ubikit-clipboard-history-shortcut` | `as` | `['<Super>v']` | Mutter tuş bağlama anahtarı |
| `quick-preview` | `b` | `false` | önizleme bölmesi açık mı |
| `window-width` | `u` | `0` | 0 = varsayılan 560; aksi 560–4096, dışı → 0 |
| `window-height` | `u` | `0` | 0 = varsayılan 420; aksi 300–4096, dışı → 0 |
| `topbar-preview` | `b` | `false` | "Son kopyayı üst barda göster" |
| `topbar-preview-length` | `u` | `20` | `<range min="5" max="50"/>` |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi kartı |
| `auto-clear-delay` | `b` | `false` | — |
| `auto-clear-delay-seconds` | `u` | `20` | `<range min="5" max="3600"/>` |
| `auto-clear-on-sleep` | `b` | `false` | — |
| `auto-clear-on-screen-off` | `b` | `false` | — |
| `auto-clear-on-lock` | `b` | `false` | — |

### 13.2 `io.github.furkan.Ubikit.paste-plain`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `ubikit-paste-plain-shortcut` | `as` | `['<Control><Shift>v']` | Mutter tuş bağlama anahtarı |
| `app-rules` | `s` | `'{}'` | JSON nesne (§8.2); `json_shape = Object` |

### 13.3 `io.github.furkan.Ubikit.url-cleaner`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `show-in-panel` | `b` | `true` | Araçlar sekmesi URL kartı |
| `custom-parameters` | `as` | `[]` | genel eklenen adlar; `validate_name`, tekil, sıralı, en çok 256 |
| `site-parameters` | `as` | `[]` | `host\|ad`; host `site_key`, ad `validate_name`; en çok 1024 |
| `disabled-parameters` | `as` | `[]` | kapatılan yerleşikler `host\|ad` (genel: `\|ad`, `\|utm_*`); yalnızca yerleşik tabloda olanlar tutulur |

### 13.4 `io.github.furkan.Ubikit.shelf`

| Anahtar | Tip | Varsayılan | Aralık / kural |
|---|---|---|---|
| `enabled` | `b` | `true` | — |
| `shortcut-enabled` | `b` | `true` | — |
| `ubikit-shelf-shortcut` | `as` | `['<Control><Alt><Super>d']` | Mutter tuş bağlama anahtarı |
| `shake-to-open` | `b` | `true` | G2 başarısızsa ayarlarda gizli, etkisiz |
| `drop-zone` | `b` | `true` | aynı |
| `drop-zone-placement` | `s` | `'indicator'` | `<choices>` `indicator`, `top-center` |
| `excluded-apps` | `as` | `[]` | uygulama anahtarları; `ignored-apps` kuralı |
| `remove-after-drop` | `b` | `true` | — |
| `close-after-drop` | `b` | `false` | — |
| `clear-on-close` | `b` | `false` | — |

### 13.5 `io.github.furkan.Ubikit.nautilus-cut-paste` ve `io.github.furkan.Ubikit.package-installer`

| Şema | Anahtar | Tip | Varsayılan |
|---|---|---|---|
| `…nautilus-cut-paste` | `enabled` | `b` | `true` |
| `…package-installer` | `enabled` | `b` | `true` |
| | `watch-downloads` | `b` | `true` |
| | `trash-after-install` | `b` | `true` |

### 13.6 Doğrulama ve yazma

- `settings::u32_range` yeni `u` aralıklarını, `settings::str_choices` `drop-zone-placement`'ı, `settings::json_shape`
  `app-rules`'u (`Object`) döndürür; içe aktarma Aşama 0–2 kurallarıyla reddeder.
- `clipboard::prefs::HistoryPrefs::read`, `shelf::prefs::ShelfPrefs::read`, `url_clean::Rules::from_settings`,
  `paste_rules::read`: Aşama 2 §5.3 temizleme kuralı (izinli küme dışı → varsayılan; liste temizleme; anahtar yeniden
  yazılmaz; `warn` bir kez).
- Yazanlar: ayarlar uygulaması düz anahtarları doğrudan bağlar (Aşama 1 deseni); eklenti yazmaları yalnızca D-Bus
  eylemleriyle (`set_recording`, `set_option`, `set_window_size`) daemon'un `ctx.set`'i üzerinden gider (tek yazar
  kuralı korunur). Daemon'un **GNOME** şemasına tek yazımı `toggle-message-tray`'dir (§7.8).
- Dışa aktarma bu anahtarların hepsini içerir; pano geçmişi, raf öğeleri ve devralma anlık görüntüsü ayar değildir,
  dışa aktarılmaz.

## 14. Depolama biçimleri

Ortak kural (Vorssaint `PrivateFileStore`, R§1): `~/.local/share/ubikit/` ve altındaki her dizin **0700**, her dosya
**0600**; izinler her yazımda yeniden uygulanır; yazım atomiktir (`<ad>.tmp-<pid>` → `fsync` → `rename` → dizin
`fsync`); okuma sembolik bağı izlemez (`O_NOFOLLOW`). Şifreleme yoktur (D7).

### 14.1 Pano geçmişi — `~/.local/share/ubikit/clipboard/`

```
clipboard/
  history.json
  images/<id>.png          tam görsel (≤ 16 MiB)
  images/<id>.thumb.png    küçük resim (≤ 320×320)
```

```json
{
  "format": "ubikit-clipboard-history",
  "version": 1,
  "items": [
    {"id": "5f0c…", "kind": "text", "text": "Merhaba", "copied_at": 1760440000.125,
     "pinned": true, "app_id": "org.gnome.texteditor"},
    {"id": "a81e…", "kind": "image", "copied_at": 1760440100.5, "pinned": false, "app_id": null,
     "image": {"file": "a81e….png", "thumb": "a81e….thumb.png", "sha256": "9f86…", "width": 1920, "height": 1080}},
    {"id": "c3d2…", "kind": "files", "copied_at": 1760440200.0, "pinned": false, "app_id": "org.gnome.nautilus",
     "paths": ["/home/furkan/Belgeler/rapor.pdf"]}
  ]
}
```

- Dizi sırası **görüntü sırasıdır** (sabitlenenler elle verilen sırayla önce, sonra `copied_at` azalan).
  `id` = `glib::uuid_string_random()`; `copied_at` UNIX saniyesi (kesirli).
- Toleranslı çözücü: bilinmeyen alanlar yok sayılır; eksik isteğe bağlı alanlar varsayılan; geçersiz öğe atılır +
  `warn`; dosya adı alanı yol ayırıcı içeriyorsa öğe atılır. `version > 1`, çözülemeyen JSON veya > 96 MiB dosya →
  `history.json.bad-<unix>` olarak kenara alınır (en çok 3), boş geçmişle devam, durumda `message`. Sembolik bağ →
  okunmaz (yeni kayıt bağı değil, bağın yerine dosyayı yazar).
- Yazımlar 250 ms'de birleştirilir ve `_save_done` ile tamamlanır; `stop`/`shutdown` bekleyen yazımı eşzamanlı
  boşaltır. Her kayıttan sonra `images/`'ta listede olmayan dosyalar süpürülür.

### 14.2 Raf — `~/.local/share/ubikit/shelf/`

```json
{
  "format": "ubikit-shelf",
  "version": 1,
  "items": [
    {"id": "…", "kind": "file", "path": "/home/furkan/İndirilenler/a.zip", "dev": 2049, "ino": 1234567,
     "pinned": false, "added_at": 1760440000.0},
    {"id": "…", "kind": "text", "text": "not", "pinned": false, "added_at": 1760440001.0},
    {"id": "…", "kind": "link", "url": "https://example.com/x", "pinned": false, "added_at": 1760440002.0},
    {"id": "…", "kind": "image", "file": "….png", "pinned": false, "added_at": 1760440003.0},
    {"id": "…", "kind": "gif", "file": "….gif", "pinned": false, "added_at": 1760440004.0},
    {"id": "…", "kind": "batch", "pinned": true, "added_at": 1760440005.0, "children": [ … ]}
  ]
}
```

Başlıklar saklanmaz (çeviriye bağlıdır; gösterimde hesaplanır). `files/<id>.png|.gif` öğesiyle yaşar. Okunamayan
kayıt kuralı §10.6.

### 14.3 Durum dosyaları — `${XDG_STATE_HOME:-~/.local/state}/ubikit/`

- `keybinding-takeover.json` (§7.8).

### 14.4 Geçici veri — `$XDG_RUNTIME_DIR/ubikit/spool/` (§5.6)

### 14.5 Paket yükleyicinin ürettikleri (kullanıcının verisi sayılır)

`~/Applications/<ad>.AppImage`, `~/.local/share/applications/ubikit-appimage-<slug>.desktop`,
`~/.local/share/icons/ubikit-appimage/<slug>.*`. Ubikit'in kaldırılması (`--purge` dahil) kurulan uygulamalara ve
bu dosyalara **dokunmaz** (§23).

## 15. D-Bus eylemleri ve durum JSON'u

API sürümü **1** kalır (yalnızca eklemeler: yeni özellik eylemleri ve `GetCatalog`'daki `planned` alanı). Her eylem
güncel durumu döndürür; eylem tablosunda "→" ile gösterilen alanlar yalnızca o dönüşte vardır, sinyallerde yoktur
(Aşama 1). Eksik/yanlış tipli argüman → `InvalidArgs("Eksik veya geçersiz argüman: {}")`; sayılar aralığa
kırpılır. Çalışmayan özelliğe çağrı → `NotRunning` (Aşama 0). `_` önekli iç eylemler dışarıdan çağrılamaz.
Özel durumlarda ortak `status`, `message?` alanları vardır.

### 15.1 `clipboard_history`

**Durum:**

```json
{
  "status": "running",
  "recording": true,
  "limit": 50,
  "skip_sensitive": true,
  "include_images_files": true,
  "ignored_apps": ["org.keepassxc.keepassxc"],
  "counts": {"pinned": 2, "recent": 37},
  "rev": 118,
  "latest": {"kind": "text", "label": "Merhaba dünya, bu…"},
  "topbar_preview": true,
  "show_in_panel": true,
  "quick_preview": false,
  "window": {"width": 560, "height": 420},
  "shortcut_enabled": true,
  "shortcut": "<Super>v",
  "shortcut_ready": true,
  "shortcut_error": null,
  "takeover": {"active": true, "removed": ["<Super>v"], "remaining": ["<Super>m"]},
  "clear_seq": 3,
  "auto_clear": {"delay": false, "seconds": 20, "sleep": false, "screen_off": false, "lock": false}
}
```

`latest` yalnızca `topbar_preview = true` iken dolu, aksi `null`; `takeover` devralma yoksa `null`; `rev` her liste
değişiminde (ekleme, taşıma, sabitleme, silme, düzenleme, kırpma) artar. Kopyalanan içerik durumda yalnızca
`latest.label` olarak (üst bar önizlemesi açıkken, en çok 50 karakter + "…") yer alır; tam içerik yalnızca
`list`/`get`/`use` dönüşlerindedir (sinyaller oturum veriyolundaki her dinleyiciye gider, §18).

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `record` | `{kind: "text", text, app_id?}` \| `{kind: "image", spool, mime, app_id?}` \| `{kind: "files", paths: [s], app_id?}` \| `{kind: "skip", reason: "concealed"\|"ignored_app"\|"paused"\|"empty"\|"too_large"\|"unsupported"\|"timeout"}` | §7.2; otomatik temizleme saati her türde yeniden kurulur → `outcome: "added"\|"updated"\|"skipped"`, `reason?`, `id?` |
| `list` | `{query?: s, offset?: u (0), limit?: u (50; 1–200)}` | → `{rev, total, items: [ListItem]}` (§15.1.1) |
| `get` | `{id}` | → `{item: FullItem}` |
| `use` | `{ids: [s]}` (1 veya daha çok, görüntü sırasında) | tek sabitlenmemiş öğe en üste taşınır → `{payload}`; dosya/görsel eksikse `Failed("Bu öğe artık kullanılamıyor.")` |
| `pin` | `{id, pinned: b}` | sınır aşımında `Failed` (§7.2) |
| `move` | `{id, delta: -1\|1}` | yalnızca kendi grubu içinde |
| `delete` | `{ids: [s]}` | |
| `edit` | `{id, text}` | yalnızca metin öğesi; kırpılır, boş → `InvalidArgs`, > 1 000 000 karakter → `InvalidArgs`; aynı metinli başka öğe varsa ikisi birleşir (yinelenen kuralı) |
| `clear_unpinned` | `{}` | → `{removed: u}` |
| `set_recording` | `{value: b}` | `save-history` yazılır |
| `set_option` | `{name: "quick_preview", value: b}` | ilgili anahtar yazılır |
| `set_window_size` | `{width: u, height: u}` | 560–4096 / 300–4096'ya kırpılır, yazılır |
| `cleared` | `{seq: u}` | Shell temizledi; `seq < clear_seq` ise yok sayılır |
| `shortcut_status` | `{ok: b}` | Aşama 1 → `shortcut_error` |
| `retry` | — | Aşama 0 |

#### 15.1.1 Liste ve tam öğe biçimleri

```json
{"id": "5f0c…", "kind": "text", "pinned": true, "copied_at": 1760440000.125, "app_id": "org.gnome.texteditor",
 "preview": [{"t": "Merh", "m": false}, {"t": "aba", "m": true}], "lines": 1, "chars": 7, "color": null}
{"id": "a81e…", "kind": "image", "pinned": false, "copied_at": 1760440100.5, "app_id": null,
 "image": {"thumb": "/home/furkan/.local/share/ubikit/clipboard/images/a81e….thumb.png", "width": 1920, "height": 1080}}
{"id": "c3d2…", "kind": "files", "pinned": false, "copied_at": 1760440200.0, "app_id": "org.gnome.nautilus",
 "files": {"count": 1, "names": ["rapor.pdf"], "missing": 0}}
```

`FullItem`: metin `{id, kind, text, json: s|null}`; görsel `{id, kind, path, width, height}`; dosyalar
`{id, kind, paths: [s], exists: [b]}`. `payload`: `{kind: "text", text}` | `{kind: "image", path}` |
`{kind: "files", paths}` | `{kind: "batch", text, html: s|null, skipped_images: u}`.

### 15.2 `paste_plain`

```json
{"status": "running", "shortcut_enabled": true, "shortcut": "<Control><Shift>v", "shortcut_ready": true,
 "shortcut_error": null, "restore_delay_ms": 500,
 "rules": [{"app": "firefox", "mode": "native", "accel": "<Control><Shift>v", "source": "builtin"},
           {"app": "org.gnome.texteditor", "mode": "generic", "accel": null, "source": "user"}]}
```

`shortcut_enabled` ve `shortcut_ready` her zaman `true`'dur (özelliğin kendisi kısayoldur; kısayol yöneticisinin
ortak koşulu için). Eylemler: `shortcut_status {ok}`, `retry`. Kurallar ayarlar uygulamasınca doğrudan
`app-rules`'a yazılır.

### 15.3 `url_cleaner`

```json
{"status": "running", "show_in_panel": true, "last_removed": ["utm_source", "fbclid"],
 "last_cleaned_at": 1760440300, "rule_counts": {"global": 32, "sites": 10}}
```

| Eylem | Argümanlar | Dönüş |
|---|---|---|
| `clean` | `{text, html?: s, auto?: b}` | → `{changed: b, outcome: "not_a_url"\|"unchanged"\|"rewritten"\|"removed", text?: s, removed: [s]}`; `auto: true` ∧ `changed` → `last_removed`, `last_cleaned_at` güncellenir |
| `retry` | — | |

### 15.4 `shelf`

```json
{"status": "running", "rev": 42, "count": 5, "pinned_count": 1, "visible": false,
 "shortcut_enabled": true, "shortcut": "<Control><Alt><Super>d", "shortcut_ready": true, "shortcut_error": null,
 "dnd": "supported", "shake_to_open": true, "drop_zone": true, "drop_zone_placement": "indicator",
 "excluded_apps": [], "remove_after_drop": true, "close_after_drop": false, "clear_on_close": false}
```

`dnd` G2 sonucudur (`"supported"` | `"unsupported"`; kodda sabit); `"unsupported"` iken `shake_to_open` ve
`drop_zone` ayar değerinden bağımsız `false` yayınlanır.

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `open` / `toggle` | `{reason: "shortcut"\|"panel"\|"shake"\|"drop_zone"\|"files", x?: i, y?: i}` | `ubikit-shelf` `show`/`toggle` eylemi (D-Bus aktivasyonu) |
| `close` | `{}` | `hide` |
| `drag_ended` | `{}` | `drag-ended` iletilir |
| `report_visible` | `{visible: b}` | yalnızca `ubikit-shelf` çağırır → `visible` |
| `add` | `{items: [Item], target?: id}` | §10.3/10.6 → `{added: u}`; sınır → `Failed` (`reason: "limit"\|"text_too_long"\|"too_large"\|"depth"`) |
| `list` | `{}` | → `{rev, items: [ShelfNode]}` (başlık, `exists`, `mounted` hesaplanmış) |
| `remove` | `{ids: [s]}` | |
| `pin` | `{id, pinned: b}` | |
| `group` | `{ids: [s], target: s}` | kutucuk üstüne bırakma; derinlik > 4 → `Failed` |
| `clear` | `{}` | sabitlenenler kalır |
| `dropped_out` | `{ids: [s]}` | `remove-after-drop` kuralı |
| `shortcut_status` / `retry` | | |

`Item`: `{kind: "file", path}` | `{kind: "text", text}` | `{kind: "link", url}` | `{kind: "image"|"gif", spool}`.

### 15.5 `nautilus_cut_paste`

```json
{"status": "running", "python_nautilus": "missing", "extension_file": "installed",
 "extension_seen": false, "extension_outdated": false}
```

Eylemler: `hello {version: u}` (Python eklentisi), `refresh {}` (ayarlar sayfası açılınca), `retry`.

### 15.6 `package_installer`

```json
{"status": "running", "watch_downloads": true, "downloads": "/home/furkan/Downloads", "trash_after_install": true,
 "env": {"packagekit": true, "unsquashfs": true, "fuse2": false, "userns_restricted": true},
 "job": {"id": 3, "path": "/home/furkan/Downloads/x.deb", "kind": "deb", "name": "x", "version": "1.2",
         "phase": "installing", "percent": 40, "message": null, "desktop_file": null}}
```

`job.phase`: `preparing` | `authorizing` | `installing` | `done` | `failed`; iş bitince 10 dk ya da yeni iş başlayana
kadar durumda kalır.

| Eylem | Argümanlar | Etki / dönüş |
|---|---|---|
| `inspect` | `{path}` | → `{info}` (§12.3 alanları: deb `{kind, package, version, architecture, maintainer, size_kib, summary, installed: "none"\|"same"\|"older"\|"newer", installed_version, arch_ok, installable, reason}`; AppImage `{kind, type, size, name, target, exists, electron: b\|null, fuse2, userns_restricted, installable, reason}`) |
| `install` | `{path, trash_download?: b}` | iş başlar (§12.4/12.5); başka iş varsa `Failed` |
| `cancel` | `{}` | yalnızca `preparing`/`authorizing` aşamasında PackageKit `Cancel()` |
| `request_install` | `{path}` | yol doğrulanır (normal dosya, `.deb`/`.AppImage`) → onay penceresi açılır |
| `refresh_env` | `{}` | `env` yeniden hesaplanır |
| `retry` | — | |

### 15.7 Bildirimler

Aşama 2 `Notifier`'ı eylem desteğiyle genişler: `notify_actions(title, body, actions: [(id, label)]) -> u32` ve
`org.freedesktop.Notifications.ActionInvoked`/`NotificationClosed` aboneliği (yalnızca eylemli bildirim bekliyorken).
Bildirimler: paket indirildi (§12.2), kurulum sonucu (§12.5/12.4), Super+V devralma (bir kez, §7.8). Pano ve URL
temizleyici bildirim göstermez (Vorssaint).

### 15.8 Test nesnesi eklemeleri (`UBIKIT_DESKTOP_FAKE=1`)

`Testing` nesnesi ses, sistem **veya** masaüstü sahtesi etkinse kaydedilir. `Apply` yeni işlemleri:

```
{"op":"desk_wall","unix":N}                      sahte duvar saatini ayarlar
{"op":"desk_advance","ms":N}                     sahte saati ilerletir, vadesi gelen zamanlayıcıları çalıştırır
{"op":"desk_session","event":"sleep"|"resume"|"lock"|"unlock"|"screen_off"|"screen_on"}
{"op":"desk_keybindings","value":["<Super>v","<Super>m"]}   sahte toggle-message-tray değeri (dışarıdan değişim)
{"op":"desk_pk","script":[{"percent":40},{"error":"not-authorized","details":"…"},{"finished":"success"|"failed"}]}
{"op":"desk_pk_available","value":b}
{"op":"desk_notify_action","id":N,"action":"install"|"dismiss"|"open"}
{"op":"desk_env","fuse2":b,"userns_restricted":b,"unsquashfs":b,"python_nautilus":b}
```

`Calls()` ayrıca şunları döndürür: bildirimler (başlık/gövde/eylemler), `toggle-message-tray` yazımları, PackageKit
çağrıları (`InstallFiles` yolları, ipuçları), `ubikit-shelf` `ActivateAction` çağrıları, başlatıcı çağrıları
(`--install-package=<yol>`), Çöp'e taşımalar. İndirilenler izleme testleri gerçek `GFileMonitor`'ü geçici `HOME`/
`XDG_CONFIG_HOME` (`user-dirs.dirs`) ile kullanır; kararlılık zamanlayıcısı sahte saate bağlıdır. `dpkg-deb`,
`dpkg-query`, `unsquashfs` gerçek araçlardır (fikstürler test sırasında üretilir, §22.3). Sahte yokken `desk_*`
işlemleri `InvalidArgs`.

## 16. GNOME Shell eklentisi arayüzü

### 16.1 Kısayollar (`shortcuts.js`)

`panel/model.js::KEYBINDINGS` üç girdi kazanır; her girdi artık eylem kiplerini de taşır:

| Özellik | Anahtar (şema) | Koşul | Kipler |
|---|---|---|---|
| `clipboard_history` | `ubikit-clipboard-history-shortcut` (`…clipboard-history`) | `running ∧ shortcut_enabled ∧ shortcut_ready` | NORMAL \| OVERVIEW |
| `paste_plain` | `ubikit-paste-plain-shortcut` (`…paste-plain`) | `running ∧ shortcut_enabled ∧ shortcut_ready` | NORMAL |
| `shelf` | `ubikit-shelf-shortcut` (`…shelf`) | `running ∧ shortcut_enabled ∧ shortcut_ready` | NORMAL \| OVERVIEW |

`wantedKeybindings` koşulu `shortcut_ready`'yi (yoksa `true` sayılır) içerecek biçimde genelleşir; mevcut ses
kısayolları değişmez. `ShortcutManager.suspend(key, ms)`: bağlamayı kaldırır, `ms` sonra hâlâ isteniyorsa geri
ekler (düz yapıştırmada yerel tuşu iletmek için, §8.3). `_activate` yeni özellikleri `QuickWindow.toggle()`,
`Paster.pastePlain()` ve `Invoke(shelf, toggle, {reason: "shortcut", x, y})`'e yönlendirir. Genel bakıştayken
geçmiş kısayolu önce genel bakışı kapatır, sonra pencereyi açar (hedef, genel bakıştan önceki odak penceresidir).

### 16.2 Hızlı pencere (`history/quick-window.js`)

```
┌──────────────────────────────────────────────────────────────── 560 px ┐
│ [⌕ Kopyalanan metinlerde ara                          ]  [◫]  [✕]      │
├────────────────────────────────────────────────────────────────────────┤
│ Sabitlenenler                                                          │
│ ○  Merhaba dünya, bu bir…                              14:05   Ctrl+1  │
│ Son                                                                    │
│ ○  [▣] Görsel · 1920×1080                              13:58   Ctrl+2  │
│ ○  [📄] rapor.pdf                                       Dün     Ctrl+3  │
│ ○  ■ #3584E4                                           12 Eki  Ctrl+4  │
├────────────────────────────────────────────────────────────────────────┤
│ 39 öğe                                       Sabitlenmeyenleri temizle │
└────────────────────────────────────────────────────────────────────────┘
```

- **Yerleşim:** `St.BoxLayout` (`.ubikit-quick`), `Main.layoutManager.addTopChrome` değil `Main.uiGroup`'a eklenir;
  `Main.pushModal(this, {actionMode: Shell.ActionMode.SYSTEM_MODAL})`. Konum: odaktaki pencerenin monitörünün (yoksa
  birincil) çalışma alanında yatay ortada, dikeyde ortada ama üstten en az 54 px (R§2.1). Boyut `window` durumundan
  (varsayılan 560×420, en küçük 560×300); önizleme açıkken +280×80. Sağ alt köşedeki tutamakla boyutlandırılır;
  bırakınca `set_window_size`. Monitör ölçeği `St.ThemeContext.scale_factor` ile uygulanır.
- **Üst çubuk:** arama `St.Entry` (ipucu "Kopyalanan metinlerde ara"; 60 ms gecikmeyle `list {query}`), önizleme
  düğmesi (`view-dual-symbolic`, erişilebilir ad "Önizleme"; `set_option quick_preview`), kapat (`window-close-symbolic`).
- **Liste:** `St.ScrollView`; bölüm başlıkları "Sabitlenenler" / "Son" (yalnızca dolu olan; arama sırasında başlık
  yok, puan sırası); 50'şer sayfa, sona 5 satır kala sonraki sayfa. Satır (`HistoryRow`): toplu seçim düğmesi
  (boş/dolu daire; erişilebilir ad "Yığına ekle"/"Yığından çıkar"); içerik: metin en çok 3 satır, eşleşmeler
  `<b>` + `.ubikit-clip-match` arka planı (Pango işaretlemesi kaçışlanarak), renk değerinde 14 px örnek; görselde
  48 px küçük resim + "Görsel · 1920×1080"; dosyada `Gio.content_type_get_symbolic_icon` simgesi + ilk 3 ad ya da
  "%d dosya" (`ngettext`), eksik dosyada soluk + "Bulunamadı"; sağda zaman (bugün `%H:%M`, dün "Dün", 7 gün içinde
  kısa gün adı, daha eski `%-d %b`; `GLib.DateTime.format`) ve ilk 9 görünür satır için `Ctrl+1`…`Ctrl+9` rozeti.
  Kaynak uygulama simgesi satırın ipucunda ("{uygulama} uygulamasından").
- **Sağ tık menüsü** (`PopupMenu`, Menü tuşu ile de): "Yapıştır", "Kopyala", "Sabitle"/"Sabitlemeyi kaldır",
  "Yukarı taşı", "Aşağı taşı", "Sil" (R§2.1).
- **Önizleme bölmesi** (280 px): imleç bir satırda 250 ms durunca o öğeye geçer; `get {id}`; metin seçilebilir
  `St.Label` (`ScrollView` içinde; 200 000 karakterden uzunsa kesilir + "…"); JSON girintili; metin öğesinde
  "Düzenle" → çok satırlı `St.Entry` (`clutter_text.single_line_mode = false`) + "İptal"/"Kaydet" (`edit`);
  görselde ölçekli görsel (`St.TextureCache.load_file_async`); dosyalarda tam yollar.
- **Alt çubuk:** toplu seçim varken "%d yapıştır", "%d kopyala", "%d sil", "Seçimi temizle"; yokken toplam
  ("%d öğe") + "Sabitlenmeyenleri temizle" (satır içi onay: "Sabitlenmeyenleri temizle (%d)?" — "Sabitlenenler ve
  bundan sonra kopyalananlar kalır. Bu geri alınamaz." [İptal] [Temizle]).
- **Boş durumlar:** "Kayıtlı metin yok"; aramada "Sonuç yok"; kayıt kapalıyken üstte bant "Pano geçmişi kaydı
  kapalı" + "Aç" (`set_recording true`); özellik `error` → ileti + "Tekrar dene".
- **Klavye** (`quick-model.js::keyAction`, saf; R§2.4, ⌘ → Ctrl, ⌥ → Alt):

| Tuş | Eylem |
|---|---|
| ↑/↓, Ctrl+P/Ctrl+N | Vurguyu taşır |
| Return | Vurgulananı (toplu seçim varsa seçimi) önceki uygulamaya yapıştırır |
| Shift+Return | Yalnızca kopyalar, pencere kapanır |
| Ctrl+Return | Vurgulananı toplu seçime ekler/çıkarır |
| Ctrl+1…Ctrl+9 | Görünür listedeki n'inci öğeyi yapıştırır |
| Ctrl+C / Ctrl+A | Yalnızca toplu seçim varken listeye aittir (Ctrl+A arama boşken de: tüm görünenleri seçer); aksi arama alanına |
| Alt+P | Sabitle/çöz |
| Alt+BackSpace (toplu seçimde Ctrl+BackSpace da) | Sil |
| Space | Yalnızca ok tuşlarıyla gezinme başladıysa önizlemeyi aç/kapa; aksi aramaya boşluk |
| Esc | Önce toplu seçimi temizler, sonra pencereyi kapatır |
| Geçmiş kısayolu (Super+V) | Pencereyi kapatır (kip SYSTEM_MODAL iken Mutter bağlaması çalışmaz; tuş pencerede yakalanır) |
| Tıklama / Ctrl+tıklama / Shift+tıklama | Yapıştır / toplu seçime ekle / aralık seç |

  Giriş yöntemi ön düzenlemesi (`Main.inputMethod.hasPreedit()`) sürerken tüm tuşlar giriş alanına bırakılır.
- **Kapanma:** Esc, kapat düğmesi, pencere dışına tıklama, genel bakışın açılması, kısayol, yapıştırma/kopyalama.
  Kapanışta `popModal`, satırlar yok edilir (açık değilken bellekte liste tutulmaz).
- Vurgulanan satır, liste yenilendiğinde (`rev` değişimi) kimliğiyle korunur.

### 16.3 Araçlar sekmesi: Pano kartı (`panel/clipboard-card.js`)

`show_in_panel` ∧ özellik kurulu iken (R§2.1/2):

- Başlık satırı: `ubikit-clipboard-symbolic` + "Pano geçmişi" + sağda anahtar (`set_recording`); altında kısayol
  ipucu (`formatAccelerator`: "Super+V").
- Arama alanı ("Kopyalanan metinlerde ara").
- Liste en çok 260 px (`St.ScrollView`), 30'arlı tembel yükleme; satır: önizleme (en çok 2 satır), zaman, düğmeler
  "Yukarı taşı", "Aşağı taşı", "Sabitle", "Kopyala" (1,5 s "Kopyalandı" ✓), "Sil" (simge düğmeleri, ipuçlu).
  **Tıklama yalnızca kopyalar**, yapıştırmaz (Vorssaint).
- Boş: "Kayıtlı metin yok" / "Sonuç yok". Kayıt kapalıyken liste yine görünür.
- Alt satır: "%d sabitlenmiş · %d son" + "Sabitlenmeyenleri temizle" (§16.2'deki satır içi onay).
- Menü kapanınca liste bırakılır; açılınca ve `rev` değişince yeniden istenir (yalnızca menü açıkken).

### 16.4 Araçlar sekmesi: URL kartı (`panel/url-card.js`)

`show_in_panel` ∧ `url_cleaner` kurulu iken: başlık `ubikit-link-clean-symbolic` + "URL temizle"; giriş "Bir URL
yapıştırın" (değişince 150 ms sonra `clean {text}`); altında seçilebilir sonuç etiketi ve durum metni (§9.4);
düğmeler "Yapıştır" (panodaki metni alana koyar), "Kopyala" (`writeClipboard`; kendi kaynağı olduğu için geçmişe
girmez), "Alanı temizle".

### 16.5 Araçlar sekmesi: Raf kartı (`panel/shelf-card.js`)

Başlık `ubikit-shelf-symbolic` + "Raf" + "%d öğe" (`ngettext`); düğmeler "Rafı aç" (`open {reason: "panel"}`) ve
"Tümünü temizle" (yalnızca sabitlenmemiş öğe varken duyarlı). Kısayol ipucu ("Ctrl+Alt+Super+D").

Araçlar sekmesindeki kart sırası `tools-model.js`'te sabittir: Pano, URL, Raf (Vorssaint araçlar paneli sırası).

### 16.6 Üst bar ekleri (`panel/topbar-extras.js`)

Ubikit düğmesinin içinde, simgenin solunda (Aşama 2 göstergeleriyle aynı kutu, onlardan önce):

- **Son kopya etiketi** (`clipboard_history` çalışıyor ∧ `latest` dolu): `St.Label.ubikit-topbar-preview`
  (en çok 18em, sonu kısaltılır); tıklama hızlı pencereyi açar (menüyü değil).
- **Raf düğmesi** (§10.5).

### 16.7 OSD, ses ve bildirimler

- Yapıştırılamayan öğe, reddedilen raf bırakması, anlık görüntü hatası: zil
  (`global.display.get_sound_player().play_from_theme('bell', …)`), Vorssaint "bip".
- Toplu yapıştırmada atlanan görseller (F): `Main.osdWindowManager.show(-1, dialog-warning-symbolic, "Görseller
  toplu yapıştırmada atlandı")`.
- Pano ve URL temizleyici sessizdir; bildirimleri yalnızca daemon gönderir (§15.7).

## 17. Ayarlar uygulaması

### 17.1 Yönlendirme ve ortak bileşenler

- `client::has_page` altı özellik için `true`; her biri kendi kenar çubuğu girdisi (Vorssaint'te de ayrı bölümler).
- `--install-package=<yol>` yeni istek türüdür (`Request::InstallPackage`), §12.3 penceresini açar.
- Her sayfa "Etkin" `Adw.SwitchRow` ile başlar (Aşama 1). Düz `b`/`u`/`s`/`as` anahtarları GSettings'e doğrudan
  bağlanır; liste anahtarları çekirdeğin temizleme fonksiyonlarıyla yazılır.
- `app_picker.rs`: `gio::AppInfo::all()` (`should_show`) + ada göre arama; seçilen uygulamanın anahtarı
  `paste_rules::app_key(desktop_id)` ile üretilir; "Kimliği elle gir" girişi (wm_class için).
- `shortcut_row.rs` kaydedicisi §7.8 çakışma uyarısını gösterir.
- Hub: `planned = false` → "Planlanmadı" rozeti (§2).

### 17.2 "Pano Geçmişi" sayfası (`clipboard_history`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `clipboard-history-enabled` | Enabled → Etkin | `enabled` |
| `clipboard-history-save` | Save clipboard history → Pano geçmişini kaydet | `save-history`; alt yazı: "Kopyalanan metinleri daha sonra yeniden kullanabilmeniz için saklar. Her şey bu bilgisayarda kalır ve istediğiniz zaman temizlenebilir." |
| `clipboard-history-limit` | Limit → Sınır | `Adw.ComboRow` 20 / 50 / 100 / 250 / 500 / 1000 / 10000 / Sınırsız; alt yazı "Sabitlenen öğeler sınıra dahil değildir." |
| `clipboard-history-images` | Also save copied images and files → Kopyalanan görselleri ve dosyaları da kaydet | `include-images-files` |
| `clipboard-history-sensitive` | Skip text that looks sensitive → Hassas görünen metinleri atla | `skip-sensitive`; alt yazı "Parola, anahtar veya belirteç gibi görünen metinler kaydedilmez. Parola yöneticilerinin işaretlediği kopyalar her zaman atlanır." |
| `clipboard-history-ignored-apps` | Apps to skip → Atlanacak uygulamalar | `Adw.ExpanderRow` + satır başına "Kaldır" + "Uygulama ekle…"; alt yazı "Bu uygulamalarda kopyaladığınız hiçbir şey geçmişe kaydedilmez." |
| `clipboard-history-shortcut-enabled` | History shortcut → Geçmiş kısayolu | `shortcut-enabled` |
| `clipboard-history-shortcut` | Shortcut → Kısayol | kaydedici; devralma notu (§7.8) |
| `clipboard-history-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |
| `clipboard-history-topbar-preview` | Show latest copy in the top bar → Son kopyayı üst barda göster | `topbar-preview` (`Adw.ExpanderRow`, `enable-expansion`) |
| `clipboard-history-topbar-length` | Characters to show → Gösterilecek karakter | `Adw.SpinRow` 5–50 |
| `clipboard-auto-clear-delay` | Auto clear clipboard after a delay → Panoyu gecikmeyle otomatik temizle | `auto-clear-delay` (`Adw.ExpanderRow`) + "Gecikme (saniye)" `Adw.SpinRow` 5–3600 |
| `clipboard-auto-clear-sleep` | Clear clipboard when the computer sleeps → Bilgisayar uykuya geçince panoyu temizle | `auto-clear-on-sleep` |
| `clipboard-auto-clear-screen-off` | Clear clipboard when the screen turns off → Ekran kapanınca panoyu temizle | `auto-clear-on-screen-off` |
| `clipboard-auto-clear-lock` | Clear clipboard on screen lock → Ekran kilitlenince panoyu temizle | `auto-clear-on-lock` |
| `clipboard-history-stats` | Saved items → Kayıtlı öğeler | "%d sabitlenmiş · %d son" + "Sabitlenmeyenleri temizle" (`Adw.AlertDialog` onayı, §16.2 metni) |
| `clipboard-history-storage` | Storage location → Depolama konumu | "~/.local/share/ubikit/clipboard" + "Klasörü aç"; alt yazı "Şifrelenmez; yalnızca sizin hesabınız okuyabilir." |

Gruplar: "Pano geçmişi", "Kısayol ve görünüm", "Otomatik temizleme" (açıklama: "Yalnızca sistem panosunu temizler.
Kaydedilmiş öğeler geçmişte kalır. Orta tıkla yapıştırılan seçim de temizlenir."), "Kayıtlı öğeler".

### 17.3 "Düz Metin Olarak Yapıştır" sayfası (`paste_plain`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `paste-plain-enabled` | Paste as plain text → Düz metin olarak yapıştır | `enabled`; alt yazı G1'e göre (§4.1): "Kopyalananı renk, yazı tipi ve biçimlendirme olmadan yapıştırır. Orijinal panoda kalır." / "…Orijinal metin panoda kalır." |
| `paste-plain-shortcut` | Shortcut → Kısayol | kaydedici (`ubikit-paste-plain-shortcut`); not: "Tarayıcılarda, terminallerde ve LibreOffice'te kısayol uygulamanın kendi düz yapıştırmasına iletilir." |
| `paste-plain-app-rules` | App rules → Uygulama kuralları | liste: uygulama simgesi + adı, kip (`Adw.ComboRow`: "Uygulamanın kendi kısayolu ({kısayol})" / "Ubikit düz yapıştırma"), kullanıcı satırında "Kaldır"; "Uygulama ekle…"; alt yazı "Bu uygulamalar kendi düz yapıştırma kısayolunu kullanır; pano hiç değişmez." |

### 17.4 "URL Temizle" sayfası (`url_cleaner`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `url-cleaner-enabled` | Clean URLs as you copy them → URL'leri kopyalarken temizle | `enabled`; alt yazı "Bir bağlantı panoya ulaşır ulaşmaz izleme parametrelerini kaldırır. Yerel çalışır, ağ kullanmaz."; çalışırken sonek "Şu anda etkin" |
| `url-cleaner-last` | Last cleaned → Son temizlenen | "Kaldırılanlar: %s" (`last_removed`), yoksa "Henüz temizlenen bağlantı yok" |
| `url-cleaner-clean-now` | Clean now → Şimdi temizle | giriş "Bir URL yapıştırın" + "Yapıştır" / "Kopyala" / "Alanı temizle" + durum (§9.4) |
| `url-cleaner-show-in-panel` | Show in panel → Panelde göster | `show-in-panel` |
| `url-cleaner-rules` | Cleaning rules → Temizleme kuralları | grup açıklaması: "Bir site, bağlantının nereden geldiğini izlemek için kendi paylaşım bağlantılarına bu parametreleri ekler. Kapattığınız ad bağlantıda kalır." "Tüm siteler" + her site için `Adw.ExpanderRow` (alt yazı "%d parametre", `ngettext`), her ad için anahtar (`disabled-parameters`), eklenen adlarda "Adı sil"; sitede "Bu sitedeki tüm kuralları kapat/aç" |
| `url-cleaner-add-name` | Add a name → Ad ekle | giriş; ipucu "= işaretinin solundaki adı yazın, örneğin utm_source"; `validate_name` hatası satır içi |
| `url-cleaner-add-site` | Add a site → Site ekle | giriş (host, `www.` veya tam bağlantı kabul edilir; `site_key`) |

### 17.5 "Raf" sayfası (`shelf`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `shelf-enabled` | Enabled → Etkin | `enabled` |
| `shelf-open` | Open the shelf now → Rafı şimdi aç | düğme (`open {reason: "panel"}`) |
| `shelf-shortcut-enabled` | Shelf shortcut → Raf kısayolu | `shortcut-enabled` |
| `shelf-shortcut` | Shortcut → Kısayol | kaydedici |
| `shelf-shake` | Shake while dragging to open → Sürüklerken sallayarak aç | `shake-to-open` (`dnd = unsupported` iken gizli) |
| `shelf-drop-zone` | Keep dragged files in the top bar → Sürüklenen dosyaları üst barda tut | `drop-zone` (aynı) |
| `shelf-drop-zone-placement` | Position → Konum | "Ubikit simgesinin altında" / "Üst ortada" (aynı) |
| `shelf-excluded-apps` | Automatic exceptions → Otomatik istisnalar | liste + "Uygulama ekle…"; alt yazı "Bu uygulamalardan sürüklerken raf kendiliğinden açılmaz. Kısayol ve panel her yerde çalışır." (aynı) |
| `shelf-remove-after-drop` | Remove items after dragging them out → Dışarı sürüklenince öğeyi kaldır | `remove-after-drop`; alt yazı "Sabitlenmiş öğeler her zaman kalır." |
| `shelf-close-after-drop` | Close after dragging out → Dışarı sürükledikten sonra kapat | `close-after-drop` |
| `shelf-clear-on-close` | Clear when closed → Kapatınca temizle | `clear-on-close`; alt yazı "Yalnızca kapat düğmesi; sabitlenenler kalır." |
| `shelf-dnd-note` | Opening while dragging → Sürüklerken açma | yalnızca `dnd = unsupported`: §4.2 dürüst notu |

### 17.6 "Dosyalar Kısayolları" sayfası (`nautilus_cut_paste`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `nautilus-cut-paste-enabled` | Enabled → Etkin | `enabled` |
| `nautilus-extension` | Files extension → Dosyalar eklentisi | durum: "Hazır" / "python3-nautilus paketi gerekli" + komut satırı `sudo apt install python3-nautilus` + "Kopyala" + "Kurduktan sonra Dosyalar'ı yeniden başlatın." / "Dosyalar'ı yeniden başlatın" + "Dosyalar'ı yeniden başlat" düğmesi (`Adw.AlertDialog`: "Açık Dosyalar pencereleri kapanır." → `nautilus -q`) / "Eklenti güncel değil; Dosyalar'ı yeniden başlatın" |
| `nautilus-paste-image` | Paste copied images as files → Kopyalanan görselleri dosya olarak yapıştır | bilgi: "Dosyalar'da boş bir alana sağ tıklayın → Panodaki görseli buraya yapıştır." |
| `nautilus-add-to-shelf` | Add to Shelf → Rafa ekle | bilgi: "Dosyalar'da seçili öğelere sağ tıklayın → Rafa ekle."; Raf kurulu değilse "Raf kurulu değil" + "Özellik Merkezi'nde göster" |
| `nautilus-rename-note` | Rename → Yeniden adlandırma | bilgi: "Dosyalar zaten F2 ile yeniden adlandırır." |

### 17.7 "Paket Yükleyici" sayfası (`package_installer`)

| Satır kimliği | Başlık (msgid → tr) | Bağlantı / not |
|---|---|---|
| `package-installer-enabled` | Enabled → Etkin | `enabled` |
| `package-installer-watch` | Watch the Downloads folder → İndirilenler klasörünü izle | `watch-downloads`; alt yazı "Yeni bir .deb veya AppImage indirildiğinde kurmak isteyip istemediğiniz sorulur. Hiçbir şey kendiliğinden kurulmaz." |
| `package-installer-trash` | Move the download to Trash after installing → Kurulumdan sonra indirileni Çöp'e taşı | `trash-after-install`; alt yazı "Yalnızca .deb paketleri için." |
| `package-installer-choose` | Choose a file and install… → Dosya seç ve kur… | `gtk::FileDialog` (süzgeç `*.deb`, `*.AppImage`) → §12.3 penceresi |
| `package-installer-appimage-dir` | AppImage location → AppImage konumu | "~/Applications" + "Klasörü aç" |
| `package-installer-requirements` | Requirements → Gereksinimler | PackageKit (Var/Yok); FUSE 2 (yoksa §12.5 notu + komut + "Kopyala"); AppArmor notu (`userns_restricted`); "Ubikit ile kur" için Dosyalar eklentisi durumu (§17.6 ile aynı satır) |

### 17.8 Arama dizini (`search.rs`)

§17.2–17.7'deki **her satır** `ENTRIES`'e `SearchEntry {page, row, title, subtitle, keywords}` olarak eklenir
(başlık/alt yazı msgid'leri sayfanın kullandığıyla aynı; satır widget adı = satır kimliği). Anahtar sözcükler
(msgid, virgüllü): geçmiş satırlarında "clipboard, copy, paste, history"; kısayol satırlarında "keyboard, hotkey";
otomatik temizleme satırlarında "privacy, clear, password"; URL satırlarında "tracking, link, utm"; raf satırlarında
"drag, drop, files"; Dosyalar satırlarında "Nautilus, Files, context menu"; paket satırlarında "deb, AppImage,
install, apt". Mevcut testler (`every_entry_names_a_real_page_and_a_unique_row`,
`every_entry_matches_its_page_source`, `every_named_row_of_a_settings_page_has_an_entry`,
`every_feature_page_has_entries`) altı yeni sayfayı kapsayacak biçimde genişletilir; koşullu gizlenen satırlar
(`shelf-shake` vb.) de dizindedir (gizliyken sonuç sayfaya götürür, satır vurgulanmaz).

## 18. Gizlilik ve güvenlik

**Tehdit modeli:** Ubikit tek kullanıcılı masaüstü varsayar. 0700/0600 izinleri **başka kullanıcılara** karşı
korur; aynı kullanıcının süreçleri geçmiş dosyasını zaten okuyabilir ve oturum veriyolundan `list`/`get`
çağırabilir (dosyayı okumakla eşdeğer). Flatpak (xdg-dbus-proxy) ve sıkı snap (AppArmor D-Bus aracılığı)
uygulamaları `io.github.furkan.Ubikit1`'e varsayılan olarak ulaşamaz. Bu sınır ayarlar sayfasında dürüstçe yazılır
("Şifrelenmez; yalnızca sizin hesabınız okuyabilir."). Şifreleme yoktur (Vorssaint'te de yok; anahtarlık
entegrasyonu kilit/yeniden başlatma davranışını karmaşıklaştırır, D7).

**Pano içeriği:**

1. Parola yöneticisi işareti (`x-kde-passwordManagerHint`) varsa içerik **kaydedilmez** (ayardan bağımsız); işareti
   koymayan yöneticiler için hassas metin sezgisi (varsayılan açık) ve atlanacak uygulamalar listesi vardır.
   Kabulde bulunan F1 üzerine (kaynak uygulama kapanınca Mutter panoyu işaretsiz düz metinle devralıyor): gizli
   teklifin metni bir kez, sınırlı olarak belleğe okunur ve yalnızca HMAC-SHA-256 özeti tutulur (etkinleştirmede
   rastgele anahtar, son 8 özet, yalnız bellekte, günlüğe yazılmaz, devre dışı bırakınca silinir); aynı metni taşıyan
   sonraki her teklif gizli sayılıp atlanır. Ayrıca gizli bir dış sahibin hemen ardından gelen, Ubikit'e ait olmayan
   `Meta.SelectionSourceMemory` okunmadan atlanır (gizlilik yönünde yanılır).
2. Kayıt kapalıyken, uygulama dışlanmışken veya içerik gizliyken Shell içeriği okumaz; daemon'a yalnızca `skip` +
   neden gider.
3. PRIMARY seçimi asla okunmaz/kaydedilmez; otomatik temizleme CLIPBOARD ile birlikte PRIMARY'yi de temizler (D9).
4. İçerik ağ'a çıkmaz; telemetri yok. Günlüklere (`journalctl`) **asla içerik yazılmaz**: yalnızca tür, boyut, neden,
   kimlik. Hata iletileri içerik alıntılamaz.
5. Durum sinyalleri içerik taşımaz; tek istisna, kullanıcı açtığında üst bar önizleme etiketi (≤ 50 karakter).
6. Spool dosyaları tmpfs'te, 0700/0600, okununca silinir, 10 dk'dan eskiler süpürülür; daemon yalnızca kendi
   kullanıcısına ait, bağsız, tek bağlantılı normal dosyayı okur (§5.6).
7. Ayar dışa aktarımı geçmişi, raf öğelerini ve anlık görüntüleri içermez. `uninstall.sh --purge`
   `~/.local/share/ubikit` ve `~/.local/state/ubikit`'i siler.
8. Sanal klavye yalnızca Ubikit'in kendi akışlarında (yapıştırma tuşları ve `paste_plain` yerel hızlandırıcısı) ve
   yalnızca hatırlanan hedef pencereye kullanılır; D-Bus üzerinden tuş enjeksiyonu isteyen bir arayüz **yoktur**.

**GNOME ayarı:** Daemon'un GNOME şemalarına tek yazımı `toggle-message-tray`'dir; özgün değer anlık görüntüde
saklanır ve kaldırmada/kapatmada geri verilir (§7.8). Başka GNOME kısayolu asla otomatik değiştirilmez.

**Paket yükleyici:**

1. Hiçbir şey kendiliğinden kurulmaz: bildirim → onay penceresi (paket meta verisi + uyarı) → `.deb` için ayrıca her
   seferinde polkit parolası (`package-install-untrusted` = `auth_admin`).
2. Ubikit `sudo`/`pkexec` çalıştırmaz ve ayrıcalıklı yardımcısını kullanmaz; yetkiyi yalnızca PackageKit ister.
3. AppImage onaydan önce ve masaüstü girdisi için **çalıştırılmaz** (`unsquashfs` ile okunur); `unsquashfs` yoksa
   yalnızca kullanıcı "Kur"dan sonra `--appimage-extract` (30 s zaman aşımı, geçici dizinde) çalıştırılır.
4. Yol doğrulaması: kanonik yol, normal dosya, uzantı ve sihirli bayt denetimi; Çöp'e taşıma yalnızca aynı
   `(dev, ino)` ise.
5. Bildirim yalnızca dosya adını gösterir; meta veri onay penceresinde `dpkg-deb -f` ile okunur (paket betikleri
   çalıştırılmaz).

**Nautilus eklentisi:** Nautilus sürecinde çalıştığı için her geri çağrı `try/except` ile sarılır ve hata
`stderr`'e yazılır (Nautilus çökmesin); eşzamanlı D-Bus çağrısı yoktur; yalnızca kullanıcının sağ tıkladığı klasöre
yeni dosya yazar, var olan dosyanın üzerine asla yazmaz.

**Ajan/geliştirme kuralı:** Uygulayıcı ajanlar `sudo`/`pkexec` çalıştırmaz; `apt install python3-nautilus`,
`libfuse2t64` ve polkit parolası gerektiren kabul adımları **kullanıcı tarafından elle** yapılır (§25'te işaretli).

## 19. Dil desteği

- Yeni metinler İngilizce kaynaklı; Rust `gettext`/`ngettext`, JS `_()`/`ngettext()`, Python `_()`/`ngettext()`.
  Yeni dosyalar `po/POTFILES`'a; `make pot` Python için `--language=Python --keyword=_ --keyword=ngettext:1,2`
  adımı kazanır; `po/check-extraction.sh` Python dosyasını da denetler. `make check-po` Türkçe çevirinin
  **eksiksiz** olmasını zorlar.
- Vorssaint'in Türkçe metinleri olduğu yerde onlar kullanılır (R§10); "Mac" → "bilgisayar", "⌘" → "Ctrl", "⌥" →
  "Alt", "Finder" → "Dosyalar", "menü çubuğu" → "üst bar"; hitap "siz" (Aşama 1–2 üslubu).
- Terim sözlüğü (bağlayıcı):

| İngilizce | Türkçe |
|---|---|
| Clipboard History / Clipboard | Pano Geçmişi / Pano |
| Save clipboard history / Limit / Unlimited | Pano geçmişini kaydet / Sınır / Sınırsız |
| Pinned / Recent / Pin / Unpin | Sabitlenenler / Son / Sabitle / Sabitlemeyi kaldır |
| Paste / Copy / Copied / Delete / Move up / Move down | Yapıştır / Kopyala / Kopyalandı / Sil / Yukarı taşı / Aşağı taşı |
| Search copied text / No saved text / No results | Kopyalanan metinlerde ara / Kayıtlı metin yok / Sonuç yok |
| Clear unpinned / Clear unpinned (%d)? | Sabitlenmeyenleri temizle / Sabitlenmeyenleri temizle (%d)? |
| Pinned items stay, and so does anything copied after this. This can't be undone. | Sabitlenenler ve bundan sonra kopyalananlar kalır. Bu geri alınamaz. |
| Image / %d files / Not found | Görsel / %d dosya / Bulunamadı |
| Add to pile / Remove from pile / Paste %d / Copy %d / Delete %d / Clear selection | Yığına ekle / Yığından çıkar / %d yapıştır / %d kopyala / %d sil / Seçimi temizle |
| Preview / Edit / Cancel / Save | Önizleme / Düzenle / İptal / Kaydet |
| Skip text that looks sensitive / Apps to skip | Hassas görünen metinleri atla / Atlanacak uygulamalar |
| Clipboard history recording is off / Turn on | Pano geçmişi kaydı kapalı / Aç |
| Show latest copy in the top bar / Show in panel | Son kopyayı üst barda göster / Panelde göster |
| Clears the system clipboard only. Items already saved stay in the history. | Yalnızca sistem panosunu temizler. Kaydedilmiş öğeler geçmişte kalır. |
| Super+V now opens clipboard history | Super+V artık pano geçmişini açar |
| Images were skipped in the batch paste | Görseller toplu yapıştırmada atlandı |
| Paste as Plain Text / App rules / The app's own shortcut (%s) / Ubikit plain paste | Düz Metin Olarak Yapıştır / Uygulama kuralları / Uygulamanın kendi kısayolu (%s) / Ubikit düz yapıştırma |
| Clean URL / Clean URLs as you copy them / Clean now / Cleaning rules | URL Temizle / URL'leri kopyalarken temizle / Şimdi temizle / Temizleme kuralları |
| Paste a valid URL. / Nothing to clean. / URL cleaned. / Removed %s | Geçerli bir URL yapıştırın. / Temizlenecek bir şey yok. / URL temizlendi. / Kaldırılanlar: %s |
| All sites / Add a site / Add a name / Delete name / %d parameter(s) | Tüm siteler / Site ekle / Ad ekle / Adı sil / %d parametre |
| Shelf / Drag items here / Keep open / Clear all / Remove selected / %d selected | Raf / Öğeleri buraya sürükle / Açık tut / Tümünü temizle / Seçilenleri kaldır / %d seçili |
| Click to select. Drag out to use or right-click for more actions. | Seçmek için tıkla. Kullanmak için sürükle veya diğer eylemler için sağ tıkla. |
| Shake while dragging to open / Keep dragged files in the top bar / Automatic exceptions | Sürüklerken sallayarak aç / Sürüklenen dosyaları üst barda tut / Otomatik istisnalar |
| Drop on shelf / Shelf is full (200 items) / Not mounted / Show in folder / Open with… | Rafa bırak / Raf dolu (200 öğe) / Bağlı değil / Klasörde göster / Birlikte aç… |
| %d images, %d files, %d notes, %d links | %d görsel, %d dosya, %d not, %d bağlantı |
| Files Shortcuts / Paste image from clipboard here / Add to Shelf / Install with Ubikit | Dosyalar Kısayolları / Panodaki görseli buraya yapıştır / Rafa ekle / Ubikit ile kur |
| Pasted Image %Y-%m-%d %H-%M-%S / Could not paste the image | Yapıştırılan görsel %Y-%m-%d %H-%M-%S / Görsel yapıştırılamadı |
| Package Installer / Package downloaded / Install / Ignore / Install package | Paket Yükleyici / Paket indirildi / Kur / Yok say / Paket kur |
| Installed: %s / Could not install: %s / Waiting for permission… / Installing… %d%% | Kuruldu: %s / Kurulamadı: %s / Yetki bekleniyor… / Kuruluyor… %%%d |
| Permission was not granted; nothing was changed. | Yetki verilmedi; hiçbir şey değişmedi. |
| Not planned | Planlanmadı |

## 20. Hata yönetimi

| Durum | Davranış |
|---|---|
| G1 başarısız / çalışma anında `MultiSource` kurulamıyor | Tek MIME yolu (§4.1 F sütunu); `console.warn` bir kez |
| Pano okuması 5 s'de bitmiyor | İptal, `skip`/`timeout`; Shell asla bloklanmaz |
| İçerik sınır üstü (metin 4 MiB/1M karakter, görsel 64/16 MiB, > 100 dosya) | `skip`/`too_large`; spool silinir |
| Spool dosyası geçersiz (ad, bağ, sahip, boyut) | `InvalidArgs`; dosya silinir; `warn` (yol yok, içerik yok) |
| Görsel çözülemiyor | `skip`/`unsupported` |
| Geçmiş dosyası bozuk / sürüm yeni / > 96 MiB | Kenara alınır, boş geçmiş, durumda `message` (§14.1) |
| Disk dolu / yazma hatası | Bellekteki geçmiş korunur, sonraki değişiklikte yeniden denenir; durumda `message` "Pano geçmişi kaydedilemedi: {}" (özellik `running` kalır) |
| Sabitleme/düzenleme depolama sınırını aşıyor | `Failed("Sabitlenen öğeler depolama sınırını aşıyor.")` |
| `use` öğesinin dosyası/görseli yok | `Failed("Bu öğe artık kullanılamıyor.")`; Shell zil, pano değişmez |
| Hedef pencere kapandı | Yapıştırma yok, içerik panoda, zil |
| Düz yapıştırma anlık görüntüsünde bir MIME okunamadı | İşlem iptal, pano değişmez, zil (Vorssaint) |
| Düz yapıştırmada kullanıcı 500 ms içinde yeni kopya yaptı | Geri yükleme yapılmaz |
| Kısayol Mutter tarafından reddedildi | `shortcut_error` (Aşama 1); ayarlar uyarısı |
| `toggle-message-tray` yazılamadı | `shortcut_ready = false`, `shortcut_error` "GNOME kısayolu değiştirilemedi: {}"; geçmiş kısayolu bağlanmaz |
| Devralma anlık görüntüsü bozuk | Dosya kenara alınır; geri vermede geçerli değere yalnızca `<Super>v` eklenir (hiç yoksa ve başka bağlama kullanmıyorsa) + `warn` |
| logind/ScreenSaver/Mutter sinyali yok | İlgili tetik çalışmaz; ayarlarda satır altında "Bu oturumda kullanılamıyor" |
| `ubikit-shelf` etkinleştirilemiyor | `open` → `Failed("Raf açılamadı: {}")`; panel kartında ileti |
| Raf sınırı | `Failed` + `reason`; raf zil + satır içi ileti |
| Raf kaydı bozuk | Kenara alınır (§10.6) |
| Dosyalar eklentisi yok / güncel değil | Ayarlar durum satırı (§17.6); menü öğesi yok |
| Görsel PNG yazılamadı (Nautilus) | Dosyalar bildirimi "Görsel yapıştırılamadı" + hata |
| PackageKit yok | `installable: false`, neden; bildirim yine gelir, onay penceresi nedeni gösterir |
| Polkit reddi/iptali | `job.failed`, "Yetki verilmedi; hiçbir şey değişmedi." |
| PackageKit hatası | `job.failed`, "Kurulamadı: {details}" |
| Mimari uyumsuz / aynı sürüm kurulu | "Kur" devre dışı + neden |
| AppImage hedefi var | `Failed("{ad} zaten ~/Applications içinde.")` |
| `unsquashfs` ve `--appimage-extract` başarısız | Kurulum genel masaüstü girdisiyle tamamlanır; sonuçta "Uygulama simgesi bulunamadı" notu |
| İndirilenler dizini yok | İzleme kapalı, ayarlarda ileti |
| Bildirim hizmeti yok | `warn`; Dosyalar/ayarlar yolları çalışır |
| Dışarıdan `_` önekli eylem | `InvalidArgs("Bilinmeyen eylem: {}")` |

Günlük: `journalctl --user -u ubikitd` (daemon), `journalctl --user -b _COMM=gnome-shell` (eklenti),
`journalctl --user -b _COMM=nautilus` (Python eklentisi), `journalctl --user -b _COMM=ubikit-shelf`.

## 21. Enerji ve performans bütçesi

Bu makinede `pidstat -p <pid> 60 1`, `ps -o rss` ve `tests/clipboard/clip.py` ile ölçülür:

| Senaryo | ubikitd %CPU | gnome-shell | Not |
|---|---|---|---|
| Altı özellik kurulu, 60 s boşta, otomatik temizleme kapalı | < 0,1 | Ubikit kaynaklı zamanlayıcı yok | `owner-changed` ve inotify yalnızca olayda |
| Gecikmeli otomatik temizleme açık, 60 s boşta | < 0,1 | — | tek seferlik zamanlayıcı, yoklama yok |
| 10 s'de 100 metin kopyası | ortalama < 2 | olay başına ana döngüde < 2 ms iş (okuma zaman uyumsuz) | yazımlar 250 ms'de birleşir (≤ 40 yazım) |
| 3840×2160 PNG (~10 MiB) kopyası | çözme + küçük resim ≤ 500 ms (yardımcı iş parçacığında) | Shell'de bayt kopyası yok (spool'a akıtma) | |
| Raf: sürükleme sırasında sallama/bırakma alanı açık | — | sürükleme boyunca ≤ %3 ek | 60 Hz örnekleme yalnızca içerik sürüklemesinde |
| Raf penceresi gizli | — | — | `ubikit-shelf` 60 s sonra çıkar |
| İndirilenler izleme | < 0,1 | — | tek inotify izlemesi |

- **RSS:** ubikitd, 50 metin + 10 görsel öğeli geçmişle Aşama 2 temeline göre ≤ +4 MB (görseller/küçük resimler
  bellekte tutulmaz). En kötü durum metin bütçesi 64 MiB'tır (Vorssaint sınırı; belgelenmiş).
- **D-Bus:** `record` başına en çok bir `FeatureStateChanged` (`clipboard_history`, ≤ 1 KB); liste yalnızca istekle.
- **Shell:** hızlı pencere kapalıyken satır nesnesi tutulmaz; panel kartı yalnızca menü açıkken liste ister; üst bar
  etiketi yalnızca metin değişince güncellenir.
- **`ubikit-shelf`:** açıkken ≤ 60 MB RSS (GTK4 + libadwaita), kapalıyken süreç yok.

## 22. Test stratejisi

Tüm otomatik testler yalıtılmıştır: özel D-Bus veriyolu (`dbus-run-session`, `UBIKIT_TEST_BUS`),
`GSETTINGS_BACKEND=memory`, geçici `HOME`/`XDG_DATA_HOME`/`XDG_STATE_HOME`/`XDG_CONFIG_HOME`/`XDG_RUNTIME_DIR`,
sahte pano (gjs) ve sahte masaüstü portları (`UBIKIT_DESKTOP_FAKE=1`). Hiçbir otomatik test gerçek panoya, gerçek
dconf'a, gerçek PackageKit'e veya kullanıcının `~/Downloads`'ına dokunmaz.

### 22.1 `ubikit-core` birim testleri

- `url_clean` (`tests/vectors/url-clean.json`, Vorssaint `Tests/ClipboardFeatureTests.swift` URL durumlarının
  tamamı + şunlar): `utm_` öneki; 31 genel ad; site kuralının alt alan adına eklenmesi (`open.spotify.com` → `si`);
  genel/site kapatma; `|utm_*` kapatılınca `utm_` korunur; `=`'siz çıplak bayrak; `%75tm_source`; `UTM_Source`
  silinir ve özgün yazımla raporlanır; parça korunur; boşalan sorguda `?` kalkar; boş parçalar (`a=1&&b=2`) korunur;
  Unicode sorgu; boşluk/şemasız/host'suz → `None`; hiçbir şey çıkmazsa değişmez; `Outcome` eşlemesi; `site_key`,
  `validate_name`, `rule_groups` sırası (`utm_*` önce, sonra `utm_` dışı sıralı); `can_rewrite_html` (medya etiketi,
  farklı `href`, varlıkla kodlanmış `href`, görünür metin = bağlantı, 64 KiB sınırı).
- `clipboard::sensitive` (`tests/vectors/clipboard-sensitive.json`, Vorssaint vektörleri): her anahtar sözcük; URL;
  `{}`'li/`{}`'siz GUID; 19/20/160/161 karakter; boşluklu; yalnızca harf+rakam (sembolsüz).
- `clipboard::search` (`tests/vectors/clipboard-search.json`): puan toplamları (sabitli +30, 1200/900/700, 140/80/40),
  tüm jetonlar şartı, eşitlikte görüntü sırası; Türkçe katlama (`İSTANBUL` ↔ `istanbul` ↔ `ıstanbul`); birleşik
  imli metinde vurgu konumları.
- `clipboard::store`: metin/görsel/dosya yinelenen ayıklama; sabitli yerinde kalır; `limit` temizleme (7 → 50);
  yalnızca sabitlenmemişe sınır; sınırsız; 64 MiB metin bütçesi; 96 MiB kayıt sınırı; sabitleme/düzenleme reddi;
  kırpma/boş/1 000 000 karakter; `clear_unpinned`; grup içi taşıma; `use` yalnızca sabitlenmemişi taşır; `limit`
  küçülünce kırpma.
- `clipboard::persist`: gidiş-dönüş; bilinmeyen alan; geçersiz öğe; yol ayırıcılı dosya adı; `version > 1`; boyut.
- `clipboard::preview`: 3 satır/300 karakter; renk vektörleri; üst bar kısaltması (5–50, "…"); JSON jeton girintileme
  (anahtar sırası korunur), 256 KiB / 1 MiB sınırları.
- `clipboard::batch`: hepsi dosya; S/F görsel durumları; metin birleştirme; HTML kaçışı.
- `clipboard::autoclear`: duvar saatli gecikme; uyanmada vadesi geçmişse temizleme; değişiklik yoksa tetik tekrar
  etmez; başlangıçta tam gecikme; `cleared` eski `seq`.
- `clipboard::keybinding`: anlık görüntü oluşturma, sıra korunarak çıkarma, tekrar uygulamada değişmezlik, çökme
  sonrası yeniden anlık görüntü almama, araya kullanıcı değişikliği, tam ve birleştirerek geri verme, normalleştirme
  (`<Super>V`, `<Mod4>v`), çakışma yoksa işlem yok.
- `clipboard::paste_rules`: yerleşik tablo, kullanıcı üstünlüğü, geçersiz girdiler, 64 sınırı, `app_key` ortak
  vektörleri.
- `shelf`: 200 yaprak (yığınlar dahil), derinlik 4, 200 000 karakter, "Tümünü temizle" ve `dropped_out`'ta sabitli
  koruması, başlıklar (host, ilk satırın 48 karakteri), bağlı olmayan birim kuralı (sahte mountinfo), `(dev, ino)` ile
  yer değiştirme, okunamayan kaydı kenara alma.
- `packages`: `dpkg-deb -f` çıktısı çözümleme, mimari uyumu, sürüm sınıflandırması; AppImage sihirli baytları;
  ELF32/ELF64 bölüm başlığı sonu ofseti; `.desktop` yeniden yazma (alan kodları, `Actions`, `X-AppImage-*`), slug;
  İndirilenler aday süzgeci ve kararlılık durum makinesi.
- `unique_name`, `text::fold` (taşınan testler), `catalog` (`implemented_set_matches_phase_five`,
  `clipboard_entries_match_phase_five`, `phase_four_is_not_planned`), `settings`/`transfer` (yeni anahtarlar ↔ XML,
  `app-rules` JSON reddi, `drop-zone-placement` seçenek reddi).

### 22.2 `ubikitd` birim testleri (sahteler)

`Runtime<MemoryBackend>` + `FakeDesktop` + geçici dizinler: `record` → depo + `rev` + durum; `skip` saati yeniden
kurar; tetikler `clear_seq`; devralma uygula/geri ver (`stop` geri verir, `shutdown` vermez), `shortcut_ready`
sırası; spool doğrulama (sembolik bağ, sabit bağ `nlink > 1`, büyük dosya, geçersiz ad); gdk-pixbuf hattı (PNG/JPEG
fikstürü → PNG + küçük resim + SHA-256); 250 ms birleştirme + `stop`'ta boşaltma; bozuk geçmişi kenara alma; raf
ekle/listele/sınır/`dropped_out` ve `ActivateAction` çağrıları; Nautilus algılaması (kök yolu parametreli);
paket yükleyici: test sırasında `dpkg-deb --build` ile üretilen küçük `.deb` üzerinde `inspect`, PackageKit sahte
betiği (başarı / `not-authorized` / hata), aynı inode'da Çöp; sentetik AppImage (§22.3) ile `unsquashfs` çıkarma ve
masaüstü girdisi; geçici `HOME` + sahte saatle İndirilenler kararlılığı; bildirim eylemi → başlatıcı çağrısı.

### 22.3 D-Bus entegrasyon testleri (özel bus, `crates/ubikitd/tests/dbus_clipboard.rs`)

Servis `UBIKIT_DESKTOP_FAKE=1`, `GSETTINGS_BACKEND=memory` ve geçici XDG dizinleriyle başlatılır. Fikstürler test
sırasında üretilir: `tests/packages/make-test-deb.sh` (`ubikit-test-pkg_1.0_all.deb`, yalnızca
`/usr/share/doc/ubikit-test-pkg/README`), `tests/packages/make-test-appimage.sh` (`\x7fELF` + `AI\x02` + bölüm başlığı
tablosu olan 1 KiB'lık çalıştırılamaz ELF taslağı + `mksquashfs` ile `test.desktop`, `test.png`, `.DirIcon`;
Electron çeşidinde ayrıca `chrome-sandbox`).

1. Altı özelliği kur → §15 durum alanlarının tamamı; `GetCatalog`'da `planned` alanı.
2. `record` metin / görsel (spool) / dosyalar → `list`/`get`/`use` yükleri; hassas metin `skipped`; yinelenen;
   `history.json` 0600, dizinler 0700.
3. Otomatik temizleme: `desk_session lock` → `clear_seq` artar; gecikme `desk_advance` ile; değişiklik yokken ikinci
   kilit artırmaz.
4. Devralma: `SetInstalled(clipboard_history, true)` → `Calls` `['<Super>m']` yazımı + anlık görüntü dosyası;
   `SetInstalled(…, false)` → özgün değer; servis SIGTERM + yeniden başlatma (aynı `XDG_STATE_HOME`) → yeniden
   anlık görüntü yok, yazım yok; `ubikitd --restore-keybindings` (sahte değil gerçek `gio::Settings`;
   süreçler arası kalıcılık için `GSETTINGS_BACKEND=keyfile` + geçici `XDG_CONFIG_HOME`, önceden
   `['<Super>m']` yazılmış) özgün değeri yazar ve dosyayı siler; anlık görüntü yokken çıkış kodu 0 ve yazım yok.
5. `url_cleaner clean` vektörlerinin alt kümesi D-Bus üzerinden; `last_removed` yalnızca `auto: true` ile değişir.
6. Raf `add`/`list`/sınır/`pin`/`clear`/`dropped_out`; `open` → `ActivateAction` çağrısı kaydı.
7. Paket: `.deb` `inspect`; `install` + `desk_pk` başarı / `not-authorized`; `request_install` → başlatıcı çağrısı;
   geçici İndirilenler'e `.part` yazıp yeniden adlandırma → bildirim → `desk_notify_action install` → başlatıcı.
8. `_image_ready` gibi iç eylemler dışarıdan → `InvalidArgs`.
9. `ExportSettings` geçmiş içermez; geçersiz `app-rules` JSON'u ve seçenek dışı `drop-zone-placement` içe aktarımı
   reddedilir.

### 22.4 Eklenti testleri (`gjs -m tests/extension/run.js`)

- Saf modüller: `classify.js` (`tests/vectors/clipboard-mime.json`), `files.js` (gnome-copied-files/uri-list çözme ve
  üretme, yüzde kodlu yollar), `paste-model.js` (`appKey` ortak vektörleri, `resolveRule`, terminal tuşu seçimi,
  `htmlToText`, `mediaTextIsFallback`), `quick-model.js` (§16.2 tuş tablosunun tamamı, toplu seçim/aralık,
  Ctrl+n rozetleri, sabit saatle zaman metni), `drag-model.js` (`tests/vectors/shelf-shake.json`: eşik altı/üstü,
  kooldown, ölçek), `tools-model.js`, `wantedKeybindings` (`shortcut_ready`).
- **Sahte pano ile `ClipboardWatcher`:** `FakeSelection` (`owner-changed` yayar, `get_mimetypes`, verilen baytları
  akışa yazan `transfer_async`, gecikme/zaman aşımı enjeksiyonu) + `FakeClient` (çağrıları kaydeder): kendi kaynağı
  yok sayma; `concealed`'da hiç okuma olmaması; dışlanan uygulama; kayıt kapalı; URL temizleyicinin geçmişten önce
  çalışması ve temiz metnin kaydı; kuyrukta yalnızca son olayın tutulması; 5 s zaman aşımı; PRIMARY/DND yok sayma;
  sınır aşımları.
- **`Paster`:** sahte sanal klavye + sahte saat + sahte işaretçi maskesi: değiştirici bekleme döngüsü (en çok 100 ×
  15 ms), terminal/normal tuş dizileri, 500 ms sonra yalnızca sahip hâlâ geçici kaynaksa geri yükleme, anlık görüntü
  okuma hatasında iptal, yerel kipte `suspend` çağrısı.
- Lint: `eslint`.

### 22.5 Ayarlar uygulaması

`has_page`; `Request::InstallPackage` ayrıştırma; `app_picker` anahtar üretimi; `shortcut_conflicts` (saf: şema →
değer haritası üzerinde tarama); arama dizini testleri (§17.8); paket penceresi görünüm modeli (`inspect` bilgisi →
etiketler ve devre dışı nedeni); URL kural listesi görünüm modeli (`rule_groups` → satırlar).

### 22.6 Python ve yardımcı araçlar

- `python3 -m unittest discover -s tests/nautilus` (`make test-python`, `make check`'e dahil):
  `gi.repository.Nautilus` saplanır; `menu_items_for` koşulları (§11.2 tablosu), `pasted_image_name` (sabit zaman,
  çeviri yokken İngilizce), `unique_name` ortak vektörleri, `is_installable`, görsel/dosya listesi kuralı
  (`clipboard-mime.json` alt kümesi).
- `tests/clipboard/clip.py` (GTK4, `make check`'e dahil değil; kabul ve prototipler için): `--text`, `--html HTML
  TEXT`, `--png DOSYA`, `--files YOL…`, `--secret METİN` (`x-kde-passwordManagerHint: secret` birleşimi), `--read`
  (MIME listesi + metin). Küçük bir pencere açar, odak alınca panoya yazar/okur, başka sahip gelince ya da 30 s sonra
  çıkar.

### 22.7 Diller arası ortak vektörler

| Dosya | Tüketenler | Kapsam |
|---|---|---|
| `tests/vectors/clipboard-app-keys.json` | Rust `paste_rules::app_key`, JS `appKey` | `.desktop` soneki, büyük/küçük harf, snap/flatpak kimlikleri, wm_class |
| `tests/vectors/clipboard-mime.json` | JS `classifyMimes`, Python menü kuralı | §6.1 tablosu |
| `tests/vectors/unique-names.json` | Rust `unique_name`, Python | `ad.png` → `ad 2.png`, uzantısız, çok noktalı, `ad 2.png` zaten varken |

URL temizleme, hassas metin sezgisi ve arama **tek dilde** (Rust) uygulanır; JS yalnızca sonuçları kullanır, bu
yüzden ortak vektör gerekmez (D18).

`make check` = Aşama 2 tanımı + yeni cargo testleri + gjs testleri + `make test-python` + `make check-po`.
Prototip betikleri (`tools/proto/`) `make check`'e girmez.

## 23. Paketleme, kurulum ve kaldırma

- **Derleme bağımlılıkları:** değişmez (`libgdk-pixbuf-2.0-dev`, `libgtk-4-dev` ile zaten gelir).
- **`make install` / `packaging/install.sh`** (sudo yok), Aşama 2'ye ek olarak:
  - `cargo build --release` artık `ubikit-shelf`'i de üretir → `~/.local/bin/ubikit-shelf`.
  - `data/io.github.furkan.Ubikit.Shelf.service.in` → `~/.local/share/dbus-1/services/io.github.furkan.Ubikit.Shelf.service`
    (`Exec=<BINDIR>/ubikit-shelf --gapplication-service`).
  - `data/nautilus/ubikit-nautilus.py` → `~/.local/share/nautilus-python/extensions/ubikit-nautilus.py` (0644).
  - Yeni simgeler eklentinin `icons/` dizinine; şema anahtarları; `.mo` dosyaları (Python eklentisi aynı `ubikit`
    alanını `~/.local/share/locale`'den okur).
  - `python3-nautilus` yoksa yalnızca bilgi yazar: "Dosyalar kısayolları için: sudo apt install python3-nautilus,
    ardından nautilus -q" (kurulumu durdurmaz, kendisi kurmaz).
- **`packaging/uninstall.sh`**, sıra önemlidir:
  1. Eklenti devre dışı, etkinleştirme dosyaları kaldırılır, servis durdurulur (Aşama 1–2).
  2. **`~/.local/bin/ubikitd --restore-keybindings`** (ikili silinmeden önce): anlık görüntü varsa §7.8 geri verme
     kuralı; yoksa hiçbir şey. `--purge` olmasa da çalışır.
  3. `pkill -x ubikit-shelf || true`; `ubikit-shelf` ikilisi, Shelf D-Bus hizmet dosyası, Nautilus Python dosyası
     silinir (açık Dosyalar pencereleri eklentiyi bir sonraki `nautilus -q`'ya kadar bellekte tutar; bilgi yazılır).
  4. `--purge`: `~/.local/share/ubikit` (pano geçmişi, raf) ve `~/.local/state/ubikit` (devralma anlık görüntüsü
     2. adımda zaten kullanıldı) silinir; `$XDG_RUNTIME_DIR/ubikit` silinir.
  5. `~/Applications`, `ubikit-appimage-*.desktop` girdileri ve `~/.local/share/icons/ubikit-appimage` **asla**
     silinmez (kullanıcının kurduğu uygulamalardır).
- **`.deb` (cargo-deb):** `/usr/bin/ubikit-shelf`, `/usr/share/dbus-1/services/io.github.furkan.Ubikit.Shelf.service`,
  `/usr/share/nautilus-python/extensions/ubikit-nautilus.py`; `depends` += `libgdk-pixbuf-2.0-0`; `recommends` +=
  `python3-nautilus, packagekit, squashfs-tools`; `suggests` += `libfuse2t64`. Sistem paketi kaldırılırken kullanıcı
  başına GNOME ayarı geri verilemez: `postrm` bilgi yazar: "Pano geçmişi Super+V'yi devraldıysa geri almak için
  oturumunuzda çalıştırın: gsettings reset org.gnome.shell.keybindings toggle-message-tray" (bilinen fark, §26).
- **Makefile:** `test-python` hedefi; `check` buna bağlanır; `pot` Python adımı (§19).

## 24. Uygulama sırası ve paralellik

Aynı anda **en çok 3 alt ajan** (kullanıcı kuralı; daha fazlası Claude Code'u çökertiyor). Plan bu sınıra göre dalga
dalga ilerler; her dalga kendi doğrulamasıyla (`make check`) kapanır.

| Dalga | İçerik | Paralel şeritler (≤ 3) |
|---|---|---|
| **5.0 Temel** | **G1 prototip kapısı (ilk görev)**; yol haritası notu + katalog + "Planlanmadı" rozeti; `text::fold` taşıma, `unique_name`; `desktop/` portları + `FakeDesktop` + `Testing` `desk_*`; spool; şema iskeleti | G1 tek başına (gerçek oturum ve elle doğrulama ister) → ardından 2 şerit: (a) çekirdek/daemon iskeleti, (b) katalog/hub/ayarlar iskeleti |
| **5.1 URL temizle** | `url_clean` + daemon özelliği; `classify.js`, `watcher.js` (URL yolu), `source.js`; ayarlar sayfası + panel kartı | (a) Rust, (b) eklenti, (c) ayarlar |
| **5.2 Pano geçmişi** | depo/arama/sezgi/kalıcılık/otomatik temizleme/devralma; watcher'ın geçmiş yolu, `Paster`, hızlı pencere, panel kartı, üst bar; ayarlar sayfası | (a) Rust, (b) eklenti, (c) ayarlar |
| **5.3 Düz yapıştırma** | `paste_rules`, `Paster.pastePlain`, `suspend`; ayarlar sayfası | (a) Rust+ayarlar, (b) eklenti |
| **5.4 Raf** | **G2 prototip kapısı (ilk görev)**; `ubikit-shelf` crate'i; daemon deposu; `shelf-shell.js`; ayarlar | G2 tek başına → (a) `ubikit-shelf`, (b) daemon+çekirdek, (c) eklenti+ayarlar |
| **5.5 Dosyalar kısayolları** | Python eklentisi + testleri; daemon özelliği; ayarlar sayfası | 5.6 ile aynı dalgada (a) |
| **5.6 Paket yükleyici** | `packages/*`, daemon özelliği, PackageKit portu, onay penceresi, ayarlar | (b) Rust, (c) ayarlar penceresi |
| **5.7 Kapanış** | çeviri tamamlama, paketleme, kabul (§25) | tek şerit |

- **Paylaşılan dosyalar** (`data/io.github.furkan.Ubikit.gschema.xml`, `settings.rs::schema_defaults`,
  `catalog.rs`, `features/mod.rs`, `panel/model.js`, `search.rs`, `po/tr.po`, `po/POTFILES`, `Makefile`,
  `install.sh`/`uninstall.sh`) bir dalgada **tek şeride** atanır; diğer şeritler bunlara dokunmaz, gereken eklemeleri
  rapor eder; koordinatör dalga sonunda birleştirir. `po/tr.po` her dalganın sonunda bir kez güncellenir.
- 5.1–5.3 G1'e bağlıdır (S/F yolu); 5.4'ün sallama/bırakma alanı G2'ye bağlıdır; 5.5–5.6 pano çekirdeğinden
  bağımsızdır ve 5.2/5.3 ile aynı anda yürütülebilir (şerit sayısı 3'ü geçmeden).

## 25. Kabul kriterleri (Aşama 5 tamam)

Bu makinede, gerçek oturumda doğrulanır. Yardımcı betik `tests/clipboard/fixtures.sh`: `ubk_invoke`, `ubk_state`
(Aşama 1'den); `ubk_dconf_snapshot` (`dconf dump /org/gnome/shell/keybindings/` ve `dconf dump
/io/github/furkan/Ubikit/` → `$XDG_RUNTIME_DIR/ubk-dconf-*.ini`), `ubk_dconf_restore` (`dconf reset -f` + `dconf
load`); `ubk_copy_text`, `ubk_copy_html`, `ubk_copy_png`, `ubk_copy_files`, `ubk_copy_secret`, `ubk_clip_read`
(`clip.py` sarmalayıcıları); `ubk_hist` (`list` → `jq`). **Her kabul oturumu `ubk_dconf_snapshot` ile başlar ve
`ubk_dconf_restore` ile biter.** "(elle)" işaretli adımlar `sudo`, polkit parolası veya fiziksel eylem gerektirir ve
**kullanıcı tarafından** yapılır; ajanlar yalnızca sonucu doğrular. "(göz)" görsel kontroldür.

1. `make check` temiz (cargo, gjs, Python, `check-po`).
2. G1 ve G2 sonuçları §4 ve §26'ya kanıtıyla yazılmış; kod `MULTI_MIME` ve `dnd` sabitleri sonuçla tutarlı.
3. `make install` + oturum yenileme: Özellik Merkezi'nde altı özellik kurulabilir; `nautilus_rename` "Ubuntu'da
   desteklenmiyor"; Aşama 4'ün 13 girdisi "Planlanmadı", `quit_window_protection` "Yakında · Aşama 3" (göz).
4. **Devralma:** `clipboard_history` kurulunca ≤ 2 s içinde `gsettings get org.gnome.shell.keybindings
   toggle-message-tray` = `['<Super>m']`; bir kez "Super+V artık pano geçmişini açar" bildirimi; Super+V hızlı
   pencereyi, Super+M bildirim listesini açar; `~/.local/state/ubikit/keybinding-takeover.json` 0600.
   `systemctl --user restart ubikitd` sırasında `dconf watch /org/gnome/shell/keybindings/` hiçbir yazım göstermez.
   Özellik kaldırılınca değer `['<Super>v', '<Super>m']`'ye döner ve dosya silinir. Kısayolu Ctrl+Alt+Super+V
   yapınca Super+V geri verilir; ayarlarda Super+Shift+S gibi GNOME'da kullanılan bir kısayol kaydedilmeye
   çalışılınca çakışma uyarısı görünür.
5. gnome-text-editor'da metin kopyala → ≤ 1 s içinde hızlı pencerede en üstte; `stat -c %a`
   `~/.local/share/ubikit/clipboard` → 700, `history.json` → 600. Aynı metni yeniden kopyala → yeni satır yok,
   en üste taşınır.
6. `ubk_copy_secret 'hunter2'` → kaydedilmez ve `dbus-monitor` yalnızca `record {kind: "skip", reason:
   "concealed"}` gösterir; `ubk_copy_text 'Xy7#kLm9!pQr2$tUv5&w'` → kaydedilmez; `ubk_copy_text 'password: abc'` →
   kaydedilmez; `ubk_copy_text 'https://example.com/a?b=1'` ve bir GUID → kaydedilir. "Hassas görünen metinleri
   atla" kapalıyken ikinci metin kaydedilir.
7. PrtSc ile panoya ekran görüntüsü → "Görsel · G×Y" satırı ve küçük resim (göz); `images/` altında PNG ve
   `.thumb.png`. Nautilus'ta iki dosya kopyala → dosya satırı adlarla.
8. **Yapıştırma:** gnome-text-editor'da Super+V → Return → metin yapıştırılır; gnome-terminal'de aynısı
   (Ctrl+Shift+Insert yolu); Firefox adres çubuğunda ve LibreOffice Writer'da aynısı; Ctrl+3 üçüncü görünür öğeyi
   yapıştırır; Shift+Return yalnızca kopyalar (`ubk_clip_read`); görsel öğe GIMP olmadan gnome-text-editor'a değil,
   LibreOffice Writer'a görsel olarak yapıştırılır (göz). Dosya öğesi Nautilus'ta bir klasöre Return ile
   yapıştırılınca dosyalar kopyalanır.
9. **Arama ve düzen:** "istanbul" `İSTANBUL`'u bulur ve vurgular; iki jetonlu sorgu yalnızca ikisini de içerenleri
   gösterir; Alt+P sabitler, sabitli öğe "Sabitlenenler"de kalır; sınır 20 iken 25 metin kopyalanınca 20 son + tüm
   sabitliler kalır; `dconf write …/clipboard-history/limit 7` → durumda `limit: 50`.
10. Önizleme: Space ile açılır; JSON metni girintili; "Düzenle" → "Kaydet" metni değiştirir ve listede görünür.
    Toplu: üç öğeyi Ctrl+Return ile seç → Return → `\n` ile birleşik metin yapıştırılır; alt çubukta "3 yapıştır".
11. Panel Araçlar sekmesi: pano kartında tıklama yalnızca kopyalar ("Kopyalandı"); "Sabitlenmeyenleri temizle"
    onaydan sonra sabitlileri bırakır. "Panelde göster" kapalıyken kart yok. Kayıt anahtarı kapatılınca yeni kopya
    kaydedilmez, hızlı pencerede "Pano geçmişi kaydı kapalı" bandı.
12. Üst bar önizlemesi açıkken son kopyanın ilk 20 karakteri görünür; `ubk_copy_secret` sonrası etiket boşalır.
13. **Otomatik temizleme:** gecikme 5 s: kopyala, 6 s bekle → `ubk_clip_read` boş; bir terminalde metin seçip
    (PRIMARY) bekleyince orta tık bir şey yapıştırmaz; geçmiş öğesi duruyor. Kilit tetiği: Super+L, açınca pano
    boş (elle: parola). Ekran kapanma tetiği: `busctl --user set-property org.gnome.Mutter.DisplayConfig
    /org/gnome/Mutter/DisplayConfig org.gnome.Mutter.DisplayConfig PowerSaveMode i 1`, fare hareketiyle uyandır → boş.
    Uyku tetiği: `systemctl suspend`, uyandır (elle: fiziksel uyandırma) → boş. Hiçbir tetik açık değilken 60 s
    boyunca ubikitd'de zamanlayıcı uyanması yok (`pidstat` < %0,1).
14. **Düz yapıştırma:** Firefox'ta `data:text/html,<div contenteditable>yaz</div>` alanına kalın metin kopyalayıp
    Ctrl+Shift+V → biçimsiz (yerel kip); gnome-terminal'de Ctrl+Shift+V normal yapıştırır; LibreOffice Writer'da
    biçimsiz (Ctrl+Alt+Shift+V yolu, "Özel yapıştır" penceresi açılmaz). Ayarlarda `libreoffice-writer` → "Ubikit düz
    yapıştırma" yapılınca Writer'a biçimsiz yapıştırır ve 1 s sonra `ubk_clip_read`: S → `text/html` hâlâ listede;
    F → yalnızca metin ve metin özgün metinle aynı. Bu sırada geçmişe yeni öğe eklenmez.
15. **URL temizle:** `ubk_copy_text 'https://www.youtube.com/watch?v=abc&si=XYZ&utm_source=x#t=5'` → `ubk_clip_read`
    `https://www.youtube.com/watch?v=abc#t=5`; geçmişte yalnızca temiz sürüm; ayarlarda "Kaldırılanlar: si,
    utm_source"; hiçbir bildirim yok. Firefox'ta bir bağlantının "Bağlantıyı kopyala"sı temizlenir; bir görsel
    kopyalamaya dokunulmaz. `youtube.com|si` kapatılınca `si` kalır. Panel URL kartında elle temizleme durum
    metinleri §9.4'teki gibi.
16. **Raf:** Ctrl+Alt+Super+D imleçte açar; Nautilus'tan 3 dosya sürükle → tek yığın; bir dosyayı Masaüstü klasörüne
    sürükle → raftan çıkar (sabitlenmişse kalır); 5 s etkileşimsizlikte gizlenir; oturum yeniden açılınca öğeler
    durur; panel kartı sayıyı gösterir. 201. yaprak reddedilir (zil + "Raf dolu (200 öğe)"). G2 başarılıysa: dosya
    sürüklerken sallama rafı imleç altında açar; sürükleme başlayınca Ubikit simgesi altında hap belirir, üzerine
    gelince karta genişler, bırakılınca öğe eklenir; raf doluyken üst barda raf düğmesi + sayı (göz). G2
    başarısızsa ayarlarda dürüst not, ilgili satırlar yok.
17. **Dosyalar (elle: `sudo apt install python3-nautilus`, ardından `nautilus -q`):** kurulumdan önce ayarlar
    sayfası komutu ve "Kopyala"yı gösterir; sonra "Hazır". PrtSc ile panoya görsel → boş alana sağ tık → "Panodaki
    görseli buraya yapıştır" → `Yapıştırılan görsel 2026-…png` (`file` "PNG image data"); tekrar → ` 2` ekli ad.
    Panoda dosya varken öğe görünmez. Dosyalar seçip "Rafa ekle" → raf açılır, öğeler eklenir.
18. **.deb (elle: polkit parolası):** `tests/packages/make-test-deb.sh` → dosyayı `~/Downloads/x.deb.part` olarak
    kopyala, `mv` ile `ubikit-test-pkg_1.0_all.deb` yap → ≤ 4 s içinde "Paket indirildi" bildirimi → "Kur" → onay
    penceresi ad/sürüm/mimari/uyarıyı gösterir → "Kur" → polkit parolası → "Kuruldu: ubikit-test-pkg 1.0";
    `dpkg -s ubikit-test-pkg` kurulu; indirilen dosya Çöp'te. İkinci denemede "Bu sürüm zaten kurulu" ve "Kur"
    devre dışı. Polkit penceresi iptal edilince "Yetki verilmedi; hiçbir şey değişmedi." Temizlik (elle):
    `sudo apt remove ubikit-test-pkg`. Dosyalar'da `.deb`'e sağ tık → "Ubikit ile kur" aynı pencereyi açar.
19. **AppImage:** `tests/packages/make-test-appimage.sh` çıktısı "Kur" → `~/Applications/Test.AppImage` (755),
    uygulama ızgarasında "Ubikit Test" girdisi ve simgesi (göz), `.desktop`'ta mutlak `Exec`/`Icon`; onay
    penceresinde FUSE 2 notu (bu makinede `libfuse2t64` yok) ve Electron çeşidinde AppArmor notu. Aynı dosya ikinci
    kez → "zaten ~/Applications içinde". Kabul sonunda `~/Applications/Test*.AppImage` ve
    `ubikit-appimage-*.desktop` elle silinir.
20. **Enerji:** altı özellik kurulu, otomatik temizleme kapalı, 60 s boşta: `pidstat` ubikitd < %0,1;
    `dbus-monitor --session "sender='io.github.furkan.Ubikit1'"` 60 s'de sinyal yok; raf kapalıyken `pgrep
    ubikit-shelf` 60 s sonra boş. 10 s'de 100 kopya: ubikitd ortalama < %2, gnome-shell'de takılma yok (göz).
21. **Dayanıklılık:** `systemctl --user restart ubikitd` → geçmiş ve raf korunur, hızlı pencere ≤ 3 s içinde yeniden
    çalışır. `history.json`'a çöp yazıp servis yeniden başlatılınca `history.json.bad-*` oluşur, durum iletisi
    görünür. Eklenti 10 kez kapatılıp açılınca `journalctl --user -b _COMM=gnome-shell` yeni hata göstermez.
22. **Kaldırma:** `packaging/uninstall.sh` → `toggle-message-tray` özgün değerinde; Shelf hizmet dosyası, Python
    eklentisi ve `ubikit-shelf` yok; `~/Applications` ve AppImage girdileri dokunulmamış. `--purge` ek olarak
    `~/.local/share/ubikit` ve `~/.local/state/ubikit`'i siler. Ardından `make install` ile geri kurulur.
23. `LANGUAGE=tr` ile hızlı pencere, panel kartları, OSD'ler, bildirimler, Dosyalar menü öğeleri, raf penceresi,
    paket penceresi ve altı ayar sayfasında İngilizce metin kalmaz; `make check-po` geçer.
24. Kabul sonunda `ubk_dconf_restore` → `dconf dump /org/gnome/shell/keybindings/` kabul öncesiyle aynı.

## 26. Karar günlüğü

| # | Karar | Gerekçe |
|---|---|---|
| D1 | Pano G/Ç, MIME sınıflandırma, parola ipucu, dışlama, kendi-yazım tanıma, odak uygulaması, sanal klavye ve hızlı pencere Shell'de; depolama, sınırlar, arama, hassas sezgi, otomatik temizleme zamanlaması, URL kuralları ve paket kurulumu daemon'da (yaklaşım A) | GNOME 46'da odaksız istemci panoya erişemez; Shell'e ağır bağımlılık sokulmaz; karar mantığı Rust'ta testli |
| D2 | Aşama 4 yapılmayacak; `phase = 4` girdileri katalogda kalır, hub'da "Planlanmadı" rozeti | Kullanıcı kararı; grubu gizlemek Aşama 3'ün `quit_window_protection`'ını da gizlerdi |
| D3 | `save-history` varsayılanı **true** (Vorssaint false) | Kullanıcı kararı: özellik kurmak kaydı istemektir; Ubikit'te kurulum zaten isteğe bağlıdır |
| D4 | Geçmiş kısayolu Super+V; `toggle-message-tray`'den Super+V çıkarılır, Super+M kalır, kaldırmada geri verilir | Kullanıcı kararı (Windows alışkanlığı); başka GNOME kısayoluna dokunulmaz |
| D5 | `paste_plain` ve `url_cleaner`'da ayrı "açık" anahtarı yok; kurulu + `enabled` = çalışır | Vorssaint'te özellikler kurulu gelip kapalı durur; Ubikit'te kurulum isteğe bağlıdır, ikinci anahtar gereksiz |
| D6 | Görsel baytları D-Bus'a gömülmez; `$XDG_RUNTIME_DIR/ubikit/spool` dosyası + doğrulamalı okuma | GJS'te boru/fd üretimi güvenilir değil; tmpfs, 0700, Shell'de bayt kopyası yok, API değişmez |
| D7 | Şifreleme yok; düz JSON + PNG, 0700/0600, atomik | Vorssaint ile aynı; anahtarlık kilit/yeniden başlatma davranışını karmaşıklaştırır; sınır ayarlarda yazılı |
| D8 | `x-kde-passwordManagerHint` varlığı yeterli (değeri okunmaz) | Okumamak daha güvenli; işareti koyan araçlar zaten `secret` yazar |
| D9 | PRIMARY asla kaydedilmez; otomatik temizleme PRIMARY'yi de temizler | Kullanıcı kararı; seçili parola orta tıkla sızabilir |
| D10 | Ön ayarlar değişmez | Pano kaydı gizlilik açısından hassas; kullanıcı açıkça kurmalı |
| D11 | G1 prototip kapısı; S → tam MIME geri yükleme, F → yalnızca metin geri yükleme | GNOME 46 `SelectionSourceMemory` tek MIME; F'yi kullanıcı kabul etti |
| D12 | Hızlı pencerede yalnızca Liste yerleşimi | Kartlar yerleşimi görsel bir çeşittir; Shell'de ikinci tam düzen bakımı maliyetli; sonraki aşamaya bırakılabilir |
| D13 | PNG'ye çevirme, boyut ve küçük resim daemon'da gdk-pixbuf ile | Shell ana döngüsünde büyük görsel çözülmez; tek yeni bağımlılık zaten sistemde |
| D14 | Raf deposu daemon'da; `ubikit-shelf` yalnızca görünüm ve sürükle-bırak yüzeyi | Panel kartı ve Dosyalar eklentisi aynı veriyi görür; süreç kapanınca veri kaybolmaz |
| D15 | Bırakma hedefi (raf ve bırakma alanı hapı) GTK4 penceresi; sallama/hap G2'ye bağlı | Wayland'de Shell aktörü istemci bırakmasını alamaz |
| D16 | Nautilus için Python eklentisi; `python3-nautilus`'u kullanıcı kurar | C eklentisi kullanıcı düzeyinde kurulamaz; Ubikit sudo çalıştırmaz |
| D17 | Ubikit'in kendi yazdığı kaynaklar tamamen yok sayılır (geçmiş, URL, otomatik temizleme saati) | Sonsuz döngü ve geçici düz yapıştırmanın geçmişe girmesi önlenir; geçmişten yeniden kullanım `use` ile taşınır |
| D18 | Hassas sezgi, URL temizleme ve arama yalnızca Rust'ta | Tek doğruluk kaynağı; JS'te kopya yok, ortak vektör gerekmez |
| D19 | Arama vurgusu daemon'da `[{t, m}]` parçaları olarak | UTF-8/UTF-16 konum dönüşümü JS'e bırakılmaz |
| D20 | `.deb` yalnızca PackageKit `InstallFiles` ile; `ubikit-helper` kullanılmaz | Polkit akışı ve bağımlılık çözümü hazır; salt okunur yardımcı ilkesi korunur |
| D21 | `nautilus_cut_paste` `side = daemon` kalır, `Side` enum'u genişlemez | Arayüz bu alanı tüketmez; Shell rol almaz |
| D22 | Görsel çözme `gio::spawn_blocking`'de (tek iş parçacığı kuralının istisnası) | 4K PNG çözmek ana döngüyü yüzlerce ms bloklardı; sonuç `_image_ready` ile ana iş parçacığına döner |
| D23 | AppImage meta verisi `unsquashfs` ile, çalıştırmadan; yedek `--appimage-extract` yalnızca onaydan sonra | Güvenilmeyen ikili onaydan önce çalışmaz; FUSE gerekmez |
| D24 | Onay penceresi `ubikit-settings --install-package`; "Finder'da göster" yerine AppImage için "Aç" | Ayrı GTK süreci zaten var; `.deb` için hangi uygulamanın kurulduğu güvenilir bilinemez |
| D25 | Yapıştırma tuşu Shift+Insert, terminalde Ctrl+Shift+Insert (+ terminal listesi yedeği) | Ctrl+V terminalde çalışmaz; `content_purpose` XWayland/Electron'da boş kalabilir |
| D26 | Paket asla otomatik kurulmaz; yalnızca bu oturumda gelen dosyalar sorulur | Sosyal mühendisliğe karşı; eski indirmeler için bildirim yağmuru olmaz |
| D27 | `paste_plain` Ctrl+Shift+V; bilinen uygulamalarda kendi düz yapıştırma tuşu iletilir (bağlama geçici kaldırılarak) | Kullanıcı kararı; Ctrl+Shift+V'yi kapmak tarayıcı/terminal davranışını bozmasın; Vorssaint'in "uygulamanın kendi komutu" adımının karşılığı |
| D28 | `url_cleaner` `side = both`, Araçlar sekmesinde kart | Daemon panoyu göremez; Vorssaint'in panel aracı varsayılan açık |
| D29 | Bırakma alanı hapı `enter`'dan 150 ms sonra genişler, `leave`'den 300 ms sonra küçülür | GTK bırakma hedefi işaretçi uzaklığını bilmez; Vorssaint 16/32 pt kuralının en yakın karşılığı |
| D30 | Devralma anlık görüntüsü `~/.local/state`'te; servis kapanışında geri verilmez; kaldırma betiği `--restore-keybindings` çalıştırır | Tercih değil çalışma durumu; her oturumda dconf yazımı ve Super+V titremesi olmaz |
| D31 | Geçmiş metni kırpılmış saklanır | Vorssaint `ClipboardHistoryEditing` ile aynı |
| D32 | Raf kısayolu imleçte, panel/Dosyalar yolları Ubikit simgesi altında açar | Kısayolda kullanıcının dikkati imleçte; diğerleri üst bara bağlı eylemler |
| D33 | Otomatik temizleme: daemon karar verir (`clear_seq`), Shell temizler; uyku tetiği logind gecikme kilidi almaz | Pano yalnızca Shell'de; uyku kilidi almak tüm oturumun uykusunu geciktirme sorumluluğu getirirdi |
| D34 | Raf'ta "Paylaş" yerine "Klasörde göster" | Linux'ta sistem paylaşım sayfası yok |
| D35 | Tüm pano okumaları `transfer_async` + sınır + 5 s zaman aşımı | `St.Clipboard.get_content` sınırsız okur; dev kopya Shell belleğini şişirmesin |
| D36 | Masaüstü portları `UBIKIT_DESKTOP_FAKE=1` + `Testing` `desk_*` işlemleriyle sahte | Uçtan uca testler gerçek dconf/PackageKit/oturum olaylarına dokunmaz |
| D37 | AppImage'lar `~/Applications`'a, simgeler `~/.local/share/icons/ubikit-appimage`'a; kaldırma bunlara dokunmaz | Kullanıcı kararı (hedef dizin); kurulan uygulamalar kullanıcının verisidir |
| D38 | Altı özelliğin her biri kendi ayar sayfasında | Vorssaint'te ayrı bölümler; Sistem İzleyici'deki gibi ortak tercih yok |

**Prototip sonuçları** (kapı görevleri doldurur):

- **G1 sonucu: başarısız — kanıt:** gjs 1.80.2 `Meta.SelectionSource` alt sınıfını kaydetmiyor ("VFunc read_async accepts another callback as a parameter. This is not supported"; düz gjs ve iç içe kabukta (GNOME Shell 46.0, mutter 46.2) aynı) → ölçüt 1–5 kurulamadı (2–4 uygulanamaz); ölçüt 6: `set_owner(type, null)` panoyu boşaltmıyor (GJS "Argument owner may not be null" ile reddediyor), kendi boş kaynağını sahiplenip `unset_owner` boşaltıyor (CLIPBOARD ve PRIMARY `[]`, `clip.py --read` → `mimes: []`) → `CLEAR_BY_UNSET = true`; ölçüt 7: Nautilus tek MIME `x-special/gnome-copied-files`'ı yapıştırdı (`a (Copy).txt`), tek MIME `text/uri-list`'i yapıştırdı (`b c (Copy).txt`; tek MIME metin kaynağıyla negatif kontrolde dosya oluşmadı) → `FILES_MIMES = ['x-special/gnome-copied-files']`; ölçüt 1, 5, 6 ve 7 yalıtılmış iç içe kabukta otomatik ölçüldü (Ctrl+V Mutter RemoteDesktop ile özel veriyolunda gönderildi), gerçek oturum tekrarı yapılmadı (elle kontrol); iç içe kabuk ölçümünde gerçek dconf dökümü değişmedi.
- G2 sonucu: başarılı (kullanıcı kararı, 2026-10-15: yerel Wayland ölçütleri geçti; tarayıcı bırakmaları kabulde gerçek oturumda doğrulanır) — kanıt: yalıtılmış başsız GNOME Shell 46.0 / mutter 46.2'de (`--headless --virtual-monitor 1280x800`, özel veriyolu, geçici HOME/XDG, `GSETTINGS_BACKEND=memory`, sanal işaretçiyle otomatik sürüklemeler; gerçek oturum ölçümü (Aşama B) yapılmadı) 1) drag-begin/drag-end Nautilus (Wayland), gnome-text-editor (Wayland ve X11) ve Google Chrome (XWayland) sürüklemelerinde geldi ✓; 2) SELECTION_DND dosyada ["text/plain;charset=utf-8", "text/uri-list", "application/vnd.portal.files", "application/vnd.portal.filetransfer", "application/x-gtk-local-dnd"], metinde ["text/plain;charset=utf-8", "application/x-gtk-local-dnd"]; XWayland kaynaklarında (Chrome, X11 GTK) drag-begin anında `[]`; başlık çubuğu taşıması drag-begin üretmedi ✓; 3) 16 ms örnekleme: 1,64 s'de 100 örnek / 29 değişim (Chrome 3,1 s'de 188 / 45) ✓; 4) eşleme drag-begin'den 61 ms (ilk) / 0–11 ms (sonraki) sonra, ilk kare ≤ 87 ms, `move_frame(true, x − 170, y + 16)` ilk karede (Wayland'de `window-created` anında app id henüz null, pencere ilk karede tanınır); enter ✓; bırakmalar: Nautilus 1 ve 3 dosya ✓, Nautilus'tan görsel dosyası ✓ (GdkFileList), gnome-text-editor seçili metin ✓ ve bağlantı metni ✓ (link=true), X11 gnome-text-editor metni ✓; Firefox (snap) yalıtılmış ortamda çalıştırılamadığından adres çubuğu bağlantısı ve görsel ölçülmedi; Chrome'dan bırakma ne sürükleme sırasında açılan ne de önceden açık pencereye ulaştı (kontrol: Chrome → gnome-text-editor da ulaşmadı) ✗; 5) Wayland ve X11 GTK kaynakları sürüklemeyi sürdürdü, bırakma eşlemeden sonra gerçekleşti ✓. Ölçüm muhafazakâr olarak başarısız kaydedilmişti; kullanıcı yerel Wayland sonuçlarına dayanarak sürükleyerek açmayı (sallama + üst bar bırakma alanı) seçti: S yolu uygulanır, katalog shelf support=full, energy=pointer. Firefox bağlantı/görsel ve Chrome bırakmaları kabul çalıştırmasında gerçek oturumda denenir; geçmezlerse yalnızca tarayıcılar için bilinen fark olarak yazılır.

### Bilinen farklar (Vorssaint'le birebir eşlenemeyenler)

- **Tek MIME (G1 başarısızsa):** düz yapıştırmadan sonra yalnızca metin geri gelir; dosya öğeleri tek biçimle,
  görselli toplu yapıştırma yalnızca metinle yapılır.
- **"Paste and Match Style" menü komutu keşfi yok:** yerine sabit bir uygulama kuralları listesi (§8.2).
- **Super+V** GNOME'un bildirim listesi kısayolundan alınır (Super+M kalır); sistem `.deb`'i kaldırılırken
  kullanıcı başına geri verilemez (`postrm` notu).
- **Kaynak uygulama** kopyalama anındaki odak uygulamasıdır; arka plan araçlarının (ör. `wl-copy`) kopyası odaktaki
  uygulamaya atfedilebilir. Başka cihazdan pano (Universal Clipboard) yok.
- **URL türü yok:** Linux panosunda ayrı URL türü olmadığından Vorssaint'in şemasız `//host` normalleştirmesi yok.
- **Uyku tetiği yarışı:** makine Shell temizlemeden uykuya geçebilir; uyanınca hemen temizlenir.
- **Eklenti kapalıyken** pano geçmişi, URL temizleme, düz yapıştırma ve otomatik temizleme çalışmaz (pano yalnızca
  Shell'de).
- **Raf penceresi** Alt+Tab'da ve Etkinlikler'de görünebilir (GNOME 46'da layer-shell yok), açılınca odak alabilir;
  ekran kenarı tetiği, dosya sözleri, "Paylaş" ve macOS yer imleri yok (yalnızca aynı dizinde `(dev, ino)` araması).
- **Dosyalar:** Ctrl+V ile görsel yapıştırma yerine bağlam menüsü; `python3-nautilus` ve Dosyalar'ın yeniden
  başlatılması gerekir; kesme HUD'u yok (Nautilus'un kendi kes/taşısı var).
- **Paket yükleyici** DMG değil `.deb`/AppImage'dır; `.deb` her seferinde yönetici parolası ister; AppImage'ın FUSE 2
  ve AppArmor sorunları açıklanır ama çözülmez; Gatekeeper/imza doğrulamasının karşılığı yok.
- **Hızlı pencere** Kartlar yerleşimi ve görsel düzenleyici (Aşama 7) yok.

## 27. Öz-inceleme

- **Yer tutucular:** tek bilinçli boşluk §26'daki G1/G2 sonuç satırlarıdır; kapı görevleri doldurur ve o zamana
  kadarki varsayılan (F yolu, `dnd = "unsupported"`) açıkça belirtilmiştir. Başka "TBD"/"daha sonra" yoktur.
- **Tutarlılık denetimleri:** varsayılanlar §7.1/§10.1 tabloları ile §13 şemaları aynı; durum alanları (§15) ile
  eklentinin okuduğu alanlar (§6, §16) aynı (`shortcut_ready`, `clear_seq`, `latest`, `rules`, `dnd`); kısayol
  anahtar adları `ubikit-` önekli ve benzersiz; sınırlar (1M karakter, 16/64 MiB, 100 dosya, 64/96 MiB, 200 yaprak,
  200 000 karakter, derinlik 4, 5 s) her yerde aynı; içerik durum sinyallerinde yalnızca `latest.label` olarak
  geçer (§15.1 ↔ §18); devralma geri verme koşulları §7.8 ↔ §23 ↔ §25/4 ↔ D30 aynı.
- **Kapsam:** kullanıcı kararlarının hepsi yer aldı: kapsam (§1), yaklaşım A (§5, D1), G1 kapısı ilk görev (§4.1,
  §24), varsayılanlar (§7.1), Super+V devralma (§7.8), PRIMARY (D9), Ctrl+Shift+V + uygulama listesi (§8), URL
  kuralları birebir + fark tabanlı + `BOTH` (§9, §3), raf açılış yolları + G2 + yedek (§4.2, §10), Dosyalar iki
  öğe (§11), paket yükleyici + İndirilenler + "Ubikit ile kur" + yardımcının kullanılmaması (§12), çeviri, arama
  dizini, yalıtılmış testler, dconf anlık görüntüsü ve elle polkit adımları (§17.8, §19, §22, §25), en çok 3 alt
  ajan (§24), Aşama 4 kararı (§2 + Aşama 0 §3 notu).


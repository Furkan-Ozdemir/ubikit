# Vorssaint Pano/Dosyalar özellikleri: Ubikit Aşama 5 için davranış şartnamesi

Kaynak: `/home/furkan/claude-projects-new/vorssaint-ref`. Yol önekleri: `V/` = `Sources/Vorssaint/`, `T/` = `Tests/`.
Satır numaraları bu dosyalara aittir. Alıntılanan dizeler `enUS` olanlardır (`V/Core/FeatureStrings.swift:541-604`
pano, `V/Core/Localization.swift:2603-2604, 2672-2691, 2751-2765, 2919-2980, 3334, 3422, 3434-3447, 3459-3489`,
`V/Core/DiskImageInstallerStrings.swift:52-73`, `V/Core/ClipboardIgnoredAppsStrings.swift:36-41`,
`V/Core/FinderRenameStrings.swift:38-45`); Türkçe karşılıkları Vorssaint'te zaten var (bkz. bölüm 10).
Vorssaint kimlikleri → Ubikit kimlikleri: `clipboardHistory`→`clipboard_history`, `pastePlain`→`paste_plain`,
`finderCutPaste`→`nautilus_cut_paste`, `finderRename`→`nautilus_rename`, `shelf`→`shelf`,
`urlCleaner`→`url_cleaner`, `diskImageInstaller`→`package_installer`.
Grup: `clipboardFiles` (`V/Core/FeatureCatalog.swift:22-23, 109-111`).

## 0. Öne çıkan bulgular (önce bunu okuyun)

1. **Pano geçmişi olay değil yoklama (polling) ile çalışır**: 0,8 s'lik zamanlayıcı (`tolerance 0.25`) her turda
   `NSPasteboard.changeCount` okur, değiştiyse içeriği okur (`V/Services/Clipboard/ClipboardHistoryService.swift:647`).
   URL temizleyici de aynı 0,8 s yoklamayı ayrı bir zamanlayıcıyla yapar (`V/Services/URLCleanerService.swift:89`).
   GNOME'da buna gerek yok: `Meta.Selection` `owner-changed` sinyali olay tabanlıdır (bölüm 11.1).
2. **"Otomatik temizleme" geçmişi değil sistem panosunu temizler** ve geçmiş kapalıyken de çalışır. Dört bağımsız
   tetik: gecikme (5-3600 s, varsayılan 20), bilgisayar uykusu, ekran uykusu, ekran kilidi
   (`V/Services/Clipboard/ClipboardAutoClearService.swift`). Kayıtlı geçmiş öğelerine dokunmaz.
3. **Şifreleme yok.** Geçmiş düz JSON (`~/Library/Application Support/<bundle>/ClipboardHistory.json`) + PNG'ler
   (`ClipboardImages/`); tek koruma dizin 0700 / dosya 0600 izinleri (`V/Services/PrivateFileStore.swift:16-55`).
   Sabitlenmiş + son öğeler yeniden başlatmadan sağ çıkar.
4. **Hassas veri iki katmanda ayıklanır**: (a) panoda `org.nspasteboard.ConcealedType` varsa içerik hiç okunmaz
   (ayardan bağımsız); (b) "Hassas görünen metinleri atla" (varsayılan açık) bir sezgisel kuraldır (bölüm 2.6).
   Linux karşılığı (a) için `x-kde-passwordManagerHint` = `secret` MIME türüdür.
5. **"Finder kes/yapıştır" Nautilus'ta zaten yerleşik** (Ctrl+X / Ctrl+V dosya taşır). Ubikit kataloğundaki
   `nautilus_cut_paste` (partial) açıklaması da yalnızca Vorssaint'in yan seçeneğini, **"Kopyalanan görselleri dosya
   olarak yapıştır"**ı (`finderPasteImageAsFile`) hedefliyor; doğru kapsam budur. `nautilus_rename` (none) doğrulandı:
   Vorssaint özelliği Finder'a F2 ile yeniden adlandırma ekler; Nautilus 46'da F2 yerleşik.
6. **Raf'ın süre dolumu (expiry) yoktur.** Öğeler elle kaldırılana, dışarı sürüklenip kabul edilene (varsayılan) ya
   da "Tümünü temizle"ye kadar kalır; yeniden başlatmadan sağ çıkar. Açık kalan raf 5 s boşta kalınca gizlenir
   (öğeler kalır). Sınır 200 yaprak öğe.
7. **URL temizleyici kopyalamada otomatik çalışır, bildirim göstermez**; yalnızca Ayarlar'da "Removed %@" satırı
   güncellenir. Pano yalnızca bir şey gerçekten çıkarıldığında ve pano yalnızca metin/bağlantı taşıyorsa yeniden
   yazılır. Kural listesi bölüm 7.2'de birebir.
8. **`diskImageInstaller` bir DMG yükleyicisidir**: içinde tek `.app` olan bir disk görüntüsü bağlandığında sorar,
   kopyalar, imzayı doğrular, görüntüyü çıkarır, indirileni Çöp'e atar. Varsayılan olarak **kurulu değildir**.
   Linux'ta birebir karşılığı yok; `.deb`/AppImage akışı yeni bir tasarımdır (bölüm 11.7).
9. **GNOME 46 kısıtı (yerelde doğrulandı)**: `Meta.SelectionSourceMemory` yalnızca **tek MIME türü** alır
   (`meta_selection_source_memory_new(mimetype, bytes)`; çoklu MIME desteği mutter MR !3525 ile sonradan geldi).
   Shell'in panoya yazdığı her şey tek biçimdir. Bu; düz yapıştırmadan sonra zengin içeriği geri yüklemeyi,
   dosya öğelerini geri yapıştırmayı ve URL temizlemeyi doğrudan etkiler (bölüm 11.1).
10. **Wayland'de Shell aktörü istemci sürüklemelerinin bırakma hedefi olamaz.** Shell sürüklemenin başladığını ve
    imleç konumunu görebilir (`Main.xdndHandler`, `Meta.SelectionType.SELECTION_DND`), ama veriyi kabul edecek yüzey
    bir Wayland istemci penceresi olmalıdır. Raf'ın bırakma alanı bu yüzden GTK4 penceresi olmalı (bölüm 11.5).

---

## 1. Ortak altyapı

- **Tek seri pano şeridi** (`V/Services/GeneralPasteboardAccess.swift`): tüm pano okuma/yazmaları ana iş parçacığı
  dışında, tek kuyrukta, 5 s zaman aşımıyla yapılır (`ClipboardHistoryService.swift:84`). Gerekçe: parola istemi açıkken
  pano sunucusu saniyelerce yanıt vermeyebilir ve ana iş parçacığını bloklamak sistem genelinde yazmayı donduruyordu
  (issue #189). Linux notu: Shell'de `St.Clipboard.get_content` zaten asenkron; aynı ilke (gnome-shell ana döngüsünü
  asla bloklama) geçerli.
- **Kendi yazımını tanıma**: Vorssaint kendi yazdığı içeriğe `org.nspasteboard.source` = kendi bundle id'sini ekler
  (`ClipboardHistorySupport.swift:1006-1021`); geçmiş bu yazımları önündeki uygulamaya atfetmez. Geçici yazımlar
  (düz yapıştırma) `ignoreNextChange(upTo:)` ile geçmişe hiç girmez (`ClipboardHistoryService.swift:127-129`).
- **Değişim sayacı sıfırlanması**: pano sunucusu yeniden başlarsa sayaç küçülür; `read < since` ise yeni sayaç kabul
  edilir (`ClipboardHistorySupport.swift:113-126`). GNOME'da sayaç yok; `owner-changed` bunu gereksiz kılar.
- **Özel depo**: `PrivateFileStore` dizinleri 0700, dosyaları 0600 ve atomik yazar; her yazımda izinleri yeniden
  uygular (`V/Services/PrivateFileStore.swift:16-55`). Ubikit: `~/.local/share/ubikit/` altında aynı kural.

## 2. `clipboard_history` (Pano geçmişi)

### 2.1 Kullanıcının gördüğü

Üç yüzey:

1. **Hızlı pencere (hotkey window)**: kısayolla açılan, odak çalmayan (`nonactivatingPanel`) yüzer panel
   (`ClipboardHistoryService.swift:1201-1241`, görünüm `V/UI/MenuPanel/ClipboardQuickPanelView.swift`). İki yerleşim
   (`clipboardHistoryLayout`): **Liste** (varsayılan; ekran ortasında, üstten en az 54 pt, boyutlandırılabilir,
   varsayılan 560x420, en küçük 560x300; önizleme açıkken +280x80; kullanıcı boyutu kaydedilir,
   `ClipboardHistorySupport.swift:26-66`) ve **Kartlar** (ekranın altında tam genişlik, en fazla 318 pt yüksek şerit,
   `ClipboardHistoryService.swift:1371-1392`).
   - Üstte arama alanı ("Search copied text"), önizleme düğmesi ("Preview", göz / kenar çubuğu simgesi), kapat.
   - Bölümler: **PINNED** ve **RECENT** başlıkları; satırda: toplu seçim düğmesi ("Add to pile"/"Remove from pile"),
     içerik (metin 3 satıra kadar, arama eşleşmeleri vurgulu; renk değeri olan metinde 14 pt renk örneği; görselde
     küçük resim + "Image · 1920×1080"; dosyada simge + adlar ya da "%d files"), sağda saat ve ilk 9 görünür öğe için
     `⌘1`…`⌘9` rozeti. Kart yerleşiminde kaynak uygulamanın adı/simgesi başlıkta.
   - Sağ tık menüsü: Paste, Copy, Pin/Unpin, Move up, Move down, Delete item (`ClipboardQuickPanelView.swift:708-732`).
   - Fareyle üzerine gelince kısa gecikmeyle önizleme o öğeye geçer; önizleme kenar çubuğu tam metni seçilebilir
     gösterir, metin öğesini **düzenleme** (Edit/Cancel/Save) sunar, JSON ise anahtar sırası korunarak girintilenir
     (≤256 KiB girdi, ≤1 MiB çıktı; `ClipboardHistorySupport.swift:415-494`). Görsel öğe ekran görüntüsü
     düzenleyicisinde açılabilir (yalnızca `screenshot` kuruluysa).
   - Toplu seçimde alt çubuk: "Paste %d", "Copy %d", "Delete %d", "Clear selection"; seçim yokken "Clear unpinned"
     ve toplam sayı.
2. **Menü çubuğu paneli kartı** (`V/UI/MenuPanel/PanelClipboardView.swift`): aç/kapa anahtarı, kısayol ipucu, arama,
   en fazla 260 pt yükseklikte tembel liste; satırda yukarı/aşağı taşı, sabitle, (görselde) düzenle, kopyala
   (✓ "Copied"), sil, saat. Burada tıklama **yalnızca kopyalar**, yapıştırmaz. "Show in panel" (`panelUtilityClipboard`,
   varsayılan açık) kapalıysa kart gizlenir; yakalama kapalıyken de kayıtlı öğeleri açar.
3. **Menü çubuğunda son kopya önizlemesi** (isteğe bağlı): simgenin yanında son kopyanın 5-50 karakterlik
   (varsayılan 20) kısaltması; tıklayınca geçmiş açılır. Görselde "Image · W×H". Sabitlenmiş öğeler değil, panoya en
   son konan öğe izlenir (`latestPasteboardEntry`, `ClipboardHistoryService.swift:43-48`).

### 2.2 Ayarlar (Ayarlar → Pano, `V/UI/Settings/ClipboardSettings.swift`)

| Anahtar | Tür | Varsayılan | Aralık / anlam |
|---|---|---|---|
| `clipboardHistoryEnabled` | Bool | **false** | "Save clipboard history"; özellik kurulu gelir ama yakalama kapalı (opt-in) |
| `clipboardHistoryLimit` | Int | 50 | Yalnızca {20, 50, 100, 250, 500, 1000, 10000, 0=Unlimited}; başka değer → 50 (`V/Core/Defaults.swift:1165, 2549-2551`). Sınır yalnızca **sabitlenmemiş** öğelere uygulanır |
| `clipboardHistorySkipSensitive` | Bool | true | "Skip text that looks sensitive" (2.6) |
| `clipboardHistoryIncludeImagesFiles` | Bool | true | "Also save copied images and files" |
| `clipboardHistoryIgnoredApps` | [bundle id] | [] | "Apps to skip" listesi |
| `clipboardHistoryShortcutEnabled` | Bool | true | "History shortcut" |
| `clipboardHistoryShortcut` | kısayol | **⌃⌥⌘V** (`V/Core/GlobalShortcut.swift:131`) | Carbon hotkey id 3 ('VUCL') |
| `clipboardHistoryLayout` | `list`/`cards` | `list` | Pencere yerleşimi |
| `clipboardHistoryQuickPreview` | Bool | false | Önizleme kenar çubuğu açık mı (kalıcı görünüm ayarı) |
| `clipboardHistoryWindowWidth/Height` | Double | 0 | Liste penceresinin kaydedilmiş boyutu (0 = varsayılan) |
| `clipboardHistoryMenuBarPreview` | Bool | false | "Show latest copy in the menu bar" |
| `clipboardHistoryMenuBarPreviewLength` | Int | 20 | 5…50 karakter (`Defaults.swift:1168-1169`) |
| `panelUtilityClipboard` | Bool | true | "Show in panel" |
| `clipboardAutoClearOnDelay` | Bool | false | "Auto clear clipboard with a delay of N seconds" |
| `clipboardAutoClearDelaySeconds` | Int | 20 | 5…3600 (`Defaults.swift:1166-1167`) |
| `clipboardAutoClearOnSleep` / `…OnDisplaySleep` / `…OnScreenLock` | Bool | false | Diğer üç tetik |
| `clipboardHistoryEntries` | Data | – | Eski UserDefaults blob'u; dosyaya taşınınca silinir |

Settings sayfasının en altında istatistik: "N Pinned · M Recent" + "Clear unpinned" (onay: "Clear unpinned (%d)?" /
"Pinned items stay, and so does anything copied after this. This can’t be undone.").

### 2.3 Yakalama kuralları (`ClipboardHistoryService.swift:679-801, 836-931`)

- Okuma önceliği (`readPasteboard`, satır 773): concealed işareti varsa **hiç okuma** → (görsel/dosya açıksa)
  **dosya URL'leri** (≤100 dosya; tek dosya macOS'un panoya kopyalanan ekran görüntüsü klasöründeyse görsel olarak
  alınır) → **görsel** (PNG, yoksa TIFF→PNG; ham ≤64 MiB, PNG ≤16 MiB, satır 803-805) → **metin**.
- Metin seçimi (`ClipboardHistoryPasteboardText`, satır 947-1003): düz metin tek bir http(s) URL'siyse normalize
  edilir; şemasız `//host/...` ya da şeması kırpılmış metin, panodaki web URL'siyle eşleşirse URL tercih edilir;
  boşluk/sekme/satır sonu içeren çoklu bağlantı kopyası olduğu gibi kalır.
- Metin baştan/sondan kırpılır; boşsa ya da **1.000.000 karakteri** aşarsa atılır (`ClipboardHistoryEditing`, satır 291-313).
- **Yinelenen içerik**: aynı metin / aynı SHA-256'lı görsel / aynı dosya yol listesi yeni öğe açmaz; mevcut öğe
  (kimliği ve sabitleme durumu korunarak) en üste taşınır, `copiedAt` güncellenir.
- Sıra: sabitlenmişler önce (kendi elle verilmiş sıralarıyla), sonra son kopyalananlar yeniden eskiye.
- Kırpma (`retainedEntries`, satır 322-341): sabitlenmişler sınırsız; sabitlenmemişler `limit` kadar; ayrıca tüm metin
  öğeleri toplamda **64 MiB UTF-8** bütçesini aşamaz; kayıt dosyası **96 MiB**'ı aşamaz (aşan sabitlenmemiş öğe
  düşer). Bir sabitleme ya da düzenleme sabitlenmişleri dosyaya sığmaz hale getirecekse **reddedilir**.
- Kaynak uygulama (`sourceBundleID`) yalnızca kopya sırasında tek bir uygulama öndeyse kaydedilir; başka cihazdan gelen
  (Universal Clipboard) kopya uygulama adı taşımaz.

### 2.4 Hızlı pencere klavye ve yapıştırma (`ClipboardHistoryService.swift:1410-1496, 1243-1295`)

| Tuş | Eylem |
|---|---|
| ↑/↓, ⌃P/⌃N (kartlarda ←/→ da) | Vurguyu taşır (`ClipboardHistoryNavigation`, `ClipboardHistorySupport.swift:802-821`) |
| Return | Seçiliyi (ya da toplu seçimi) **önceki uygulamaya yapıştırır** |
| ⇧Return | Yalnızca kopyalar (pencere kapanır) |
| ⌘Return | Vurgulanan öğeyi toplu seçime ekler/çıkarır |
| ⌘1…⌘9 | Görünür listedeki n'inci öğeyi yapıştırır |
| ⌘C / ⌘A | Yalnızca toplu seçim varken (⌘A: arama boşken de) listeye aittir; yoksa arama alanına |
| ⌥P | Sabitle/çöz |
| ⌥⌫ (toplu seçimde ⌘⌫ da) | Sil |
| Space | Yalnızca ok tuşlarıyla gezinme başladıktan sonra önizlemeyi aç/kapa; aksi halde aramaya boşluk yazar |
| Esc | Önce toplu seçimi temizler, sonra pencereyi kapatır |
| Tıklama / ⌘-tıklama / ⇧-tıklama | Yapıştır / toplu seçime ekle / aralık seç |

IME kompozisyonu sırasında tüm tuşlar IME'ye bırakılır (`ClipboardHistoryFocus`). Pencere dışına tıklama veya başka
bir uygulamanın etkinleşmesi pencereyi kapatır.

**Önceki uygulamaya yapıştırma**: pencere açılırken öndeki "normal" uygulama hatırlanır (`rememberPasteTarget`); seçim
yapılınca pencere hemen gizlenir, panoya yazma **tamamlandıktan sonra** hedef uygulama etkinleştirilir ve 0,12 s
sonra sentetik ⌘V gönderilir. Erişilebilirlik izni yoksa bir kez izin istenir, sonra bip. Panoya yazılamadıysa
(görsel deposundan silinmiş, dosyalar yok) pano değiştirilmez, bip çalar.

**Toplu yapıştırma biçimi** (`ClipboardHistoryBatch.pasteMode`, `ClipboardHistorySupport.swift:879-916`): hepsi dosya
→ dosyaların kendisi; içinde görsel varsa → görseller gömülü zengin metin (RTFD) + düz metin yedeği; aksi halde metinler
`\n` ile birleştirilir (dosya öğeleri yollarıyla katılır). Tek görsel PNG + TIFF olarak yazılır.

Yeniden kullanılan sabitlenmemiş öğe en üste çıkar; sabitlenmiş öğe yerinde kalır (⌘n kısayolu değişmesin diye).

### 2.5 Depolama ve yeniden başlatma

- `~/Library/Application Support/<bundle id>/ClipboardHistory.json` (`storeURL`, satır 996) — tüm öğelerin JSON
  dizisi; alanlar: `id, text, copiedAt, pinnedAt, kind(text|image|files), filePaths, imageFile, imageHash, imageWidth,
  imageHeight, sourceBundleID` (`ClipboardHistorySupport.swift:135-289`). Bilinmeyen/eksik alanlara toleranslı çözücü.
- Görseller `ClipboardImages/<UUID>.png`; her kayıttan sonra listede olmayan PNG'ler süpürülür.
- Dosya öğeleri **yalnızca yol** olarak saklanır (dosya içeriği kopyalanmaz); dosya silinmişse yapıştırma iptal olur.
- Yazımlar birleştirilip arka planda yapılır; çıkışta `flushBeforeTermination` bekler (satır 1111).
- Yüklemede dosya >96 MiB, sembolik bağ ya da çözülemez ise yok sayılır. Şifreleme yok. Her şey yeniden başlatmadan
  sağ çıkar; tek "otomatik silme" `limit` kırpmasıdır (süreye bağlı saklama yok).

### 2.6 Gizlilik

- **Concealed**: `org.nspasteboard.ConcealedType` panodaysa içerik hiç okunmaz (`ClipboardHistorySupport.swift:1024-1037`).
- **Hassas görünen metin** (`looksSensitive`, satır 1039-1059), ayar açıkken atılır:
  küçük harfe çevrilmiş metin `password, passwd, secret, token, apikey, api_key, authorization` içeriyorsa → hassas;
  yoksa http(s) URL'si → değil; tam GUID biçimi (8-4-4-4-12 hex, isteğe bağlı `{}`) → değil; aksi halde 20-160
  karakter, boşluksuz ve **harf + rakam + sembol** içeriyorsa → hassas.
- **Atlanacak uygulamalar** (`ClipboardIgnoredApps.swift`): pano kimin kopyaladığını söylemediği için son kontrolden
  bu yana öne gelen **tüm** uygulamalar aday tutulur; herhangi biri listedeyse kopya atılır. Panoda kaynak işareti varsa
  ona inanılır. Altyazı: "Nothing you copy in these apps is saved to the history."
- Geçmişin kendi penceresinde yapılan kopya (ör. önizlemeden metin seçip kopyalama) yeni kaynak atamaz.

### 2.7 Otomatik temizleme (`ClipboardAutoClearService.swift`, `ClipboardAutoClearSupport.swift`)

- Gecikme: 1 s'lik zamanlayıcı; sayaç değişince saat yeniden başlar; aynı içerik `delay` saniye durursa temizlenir.
  Duvar saati kullanılır: uykuda gecikmeyi aşan makine uyanınca ilk turda temizler. Açılışta/ayar açılınca mevcut içerik
  tam bir gecikme hak eder. Kendi temizliği yeni kopya sayılmaz.
- Uyku (`NSWorkspace.willSleep`), ekran uykusu (`screensDidSleep`), kilit (`com.apple.screenIsLocked`): anında temizler;
  son temizlikten beri yeni kopya yoksa tekrar etmez.
- Altyazı: "Clears the system clipboard only. Items already saved stay in the history." Temizlik sonrası menü çubuğu
  önizlemesi boşalır. Bu bölüm geçmiş yakalaması kapalıyken de etkindir (yalnızca özellik kurulu olmalı).

## 3. `paste_plain` (Düz metin olarak yapıştır)

- UI: yalnızca Ayarlar'daki bölüm: anahtar "Paste as plain text" + "Pastes what you copied without colors, fonts or
  formatting. The original stays on the clipboard." + kısayol satırı. `pastePlainEnabled` varsayılan **false**;
  kısayol **⇧⌥⌘V** ("Paste and Match Style" evrensel kombinasyonu, `GlobalShortcut.swift:183-186`). Erişilebilirlik ister.
- Akış (`V/Services/QuickTools/PastePlainService.swift:40-100`):
  1. Panodaki düz metni çıkar (`plainText`, satır 164-207): dosya türleri / dosya sözü varsa **hiçbir şey**; medya (görsel,
     video, ses, PDF) taşıyorsa düz metin yalnızca zengin metin de varsa ya da metin bir bağlantı/dosya adı yedeği
     değilse alınır (`isMediaTextFallback`); yoksa `string` → RTF'nin metni → HTML'nin metni.
  2. Metin varsa önce öndeki uygulamanın **kendi** ⌥⇧⌘V menü komutu Erişilebilirlik ile aranır (menü derinliği ≤3,
     ≤600 öğe, 0,35 s zaman aşımı; bulunamayan pid önbelleğe alınır) ve basılır; bulunursa iş biter (orijinal pano dokunulmaz).
  3. Yoksa `TransientPaste` (`V/Services/TransientPaste.swift`): panonun tüm öğe/türlerinin anlık görüntüsü alınır
     (bir tür okunamazsa işlem iptal, pano bozulmaz), pano yalnızca düz metinle değiştirilir, **basılı değiştirici
     tuşlar bırakılana kadar** 15 ms aralıkla en fazla 100 kez beklenir, ⌘V gönderilir, **0,5 s sonra** orijinal
     içerik geri yazılır — ancak arada kullanıcı başka bir şey kopyalamadıysa. Geçici yazımlar geçmişe girmez.
  4. Metin yoksa (görsel, dosya) mevcut içerik olduğu gibi normal ⌘V ile yapıştırılır.
- Kısayol ⌘V'nin kendisine atanmışsa sentetik ⌘V gönderilmeden önce kısayol kaydı geçici olarak bırakılır.

## 4. `nautilus_cut_paste` (Finder kes ve yapıştır + görseli dosya olarak yapıştır)

### 4.1 Vorssaint davranışı (`V/Services/Finder/FinderCutPaste.swift`)

- Ayarlar (`V/UI/Settings/CutPasteSettings.swift`): "Cut & paste files in Finder" (`finderCutPasteEnabled`, varsayılan
  false) + "Use ⌘X to cut and ⌘V to move files and folders in Finder."; "Show floating panel" (`finderCutPasteShowHUD`,
  true). Pano ayarlarında ayrıca "Paste copied images as files" (`finderPasteImageAsFile`, false): "When Finder is
  active, ⌘V saves a copied image as a PNG in the current folder." İzinler: Erişilebilirlik + Finder Otomasyonu.
- Klavye olay musluğu yalnızca Finder öndeyken ve odakta metin alanı (AXTextField/TextArea/ComboBox/SecureTextField)
  yokken ⌘X/⌘C/⌘V'yi yorumlar (`handle(event:)`, satır 287-340):
  - **⌘X**: Finder seçimi AppleScript ile okunur, öğeler "işaretlenir", ayrıca panoya dosya URL'leri yazılır (başka bir
    uygulamada ⌘V kopya gibi çalışsın diye) ve pano sayacı saklanır. Tuş yutulur.
  - **⌘C**: bekleyen kesimi iptal eder, Finder kopyalar.
  - **⌘V**: işaret varsa ve pano sayacı kesimden beri değişmediyse → Finder'ın "insertion location" klasörüne
    **taşır**; değiştiyse işaretler bırakılır. Ad çakışmasında Finder gibi " 2", " 3" eklenir (`uniqueDestination`,
    satır 670). Aynı klasöre taşıma başarı sayılır. Yetki gerektiren taşımalar Finder'a devredilir. Hacimler arası
    taşımada ilerleme (bayt yoklaması) gösterilir.
  - Görsel modu: işaret yoksa ve panoda dosya URL'si olmayan bir görsel varsa (PNG tercih), ⌘V **"Pasted_Image_
    yyyyMMdd_HHmmss.png"** adıyla geçerli klasöre yazar (`FinderPasteImageSupport.swift`); görsel değilse ⌘V Finder'a
    işaretli sentetik tuşla geri verilir. ⇧⌘V görsel moduna girmez. Ham ≤64 MiB.
- HUD (`V/UI/Finder/CutFeedbackView.swift`): üst ortada "Cut N" + öğe adları + "+k", ipucu "⌘V in the destination folder
  to move", iptal düğmesi "Cancel cut"; taşırken "Moving… %d of %d" + çubuk; sonuç "Moved!" / "1 item moved" /
  "%d items moved" / "Some items couldn’t be moved", 1,8 s sonra kaybolur. Finder önde değilse gizlenir.

### 4.2 Ubikit için anlamı

Nautilus 46 dosya kes/yapıştırı zaten yapar (Düzen menüsü + Ctrl+X/Ctrl+V; pano biçimi
`x-special/gnome-copied-files` ilk satırı `cut`/`copy`). Taşınması gereken tek parça **görseli dosya olarak
yapıştır**dır; Ubikit katalog açıklaması da bunu söylüyor ("Paste copied images as PNG files in Files.").
Nautilus 46'da panodaki ham görseli dosya olarak yapıştırma yerleşik değil (web'de bu yönde bir sürüm notu bulunamadı;
issue tracker'da istek olarak duruyor).

## 5. `nautilus_rename` (Yeniden adlandırma kısayolu)

Vorssaint `FinderRenameService` Finder'a seçilebilir bir kısayolla (varsayılan **F2**, değiştiricisiz) yerel Rename
komutunu tetikletir; metin alanlarına dokunmaz; F2 parlaklık tuşuysa Fn-F2 önerir (`V/Core/FinderRenameStrings.swift:38-45`).
Nautilus'ta F2 yeniden adlandırma yerleşik → katalogdaki `none` doğru; Ubikit'te yalnızca Özellik Merkezi'nde
"Dosyalar zaten F2 ile yeniden adlandırır" bilgisi gösterilir.

## 6. `shelf` (Raf)

### 6.1 Nasıl açılır

| Tetik | Ayar | Varsayılan |
|---|---|---|
| Kısayol | `shelfShortcutEnabled` / `shelfShortcut` | açık / **⌃⌥⌘D** (`Defaults.swift:1311-1312`; `"control+option+command:2"`, keyCode 2 = D) |
| Sürüklerken fareyi sallamak | `shelfShakeToOpen` | açık |
| Menü çubuğunda bırakma alanı ("Keep dragged files in the menu bar") | `shelfDropZoneEnabled` + `shelfDockPlacement` (`menuBar`/`topCenter`) | açık, `menuBar` |
| Ekran kenarına sürükleme ("Open near a screen edge") | `shelfEdgeDragEnabled` | kapalı |
| Kısayol + Finder seçimi ("Add the Finder selection with the shortcut") | `shelfShortcutAddsFinderSelection` | kapalı |
| Otomatik açılmayacak uygulamalar ("Automatic exceptions") | `shelfAutomaticExclusions` | [] (yalnızca sallama ve bırakma alanını kapatır; kısayol ve "Open now" her yerde çalışır) |

- **Sallama algılama** (`ShelfService.swift:516-543`): son 0,5 s'lik yatay konum örnekleri; ≥5 örnek, ≥3 yön değişimi
  (adım eşiği 6 pt), toplam yol >220 pt, son açılıştan ≥1 s geçmiş; ve **gerçekten içerik sürükleniyor** olmalı
  (sürükleme panosunun sayacı bu jest içinde artmış ve bırakılabilir tür taşıyor; pencere taşımak saymaz,
  `ShelfInteractionSupport.isContentDrag`). Açılış imlecin hemen altında, ekran içine sıkıştırılarak (`position`,
  satır 2710-2721).
- **Bırakma alanı** (`ShelfDockDragSupport`, `ShelfSupport.swift:593-658`): içerik sürüklemesi sırasında menü çubuğu
  simgesinin altında küçük bir hap belirir; imleç 16 pt'ye yaklaşıp 0,15 s kalırsa tam karta açılır, 32 pt uzaklaşınca
  geri çekilir. Bırakılanlar burada, tıklayınca açılan/küçülen bir düğmede tutulur; raf boşalınca kaybolur. Kabulde
  kısa yeşil tik.
- **Kenar gözetleme** (`ShelfEdgeDragSupport`, satır 486-560): ekranın sol/sağ kenarına 200 pt yaklaşıp 0,15 s kalınca
  raf kenardan kayar; 330 pt geri çekilince geri çekilir.

### 6.2 İçine ne girer, nasıl çıkar

- Bırakılabilir: dosya URL'leri, dosya sözleri (promise; tarayıcıdan görsel sürükleme vb.), GIF, görsel, web bağlantısı,
  metin (`ShelfPasteboardSupport`, `ShelfSupport.swift:252-307`; `singlePasteboardItems`, `ShelfService.swift:1887`).
  Öncelik: dosya > GIF > görsel > bağlantı > metin. Görseller PNG, GIF'ler GIF olarak raf deposuna yazılır.
- Tek bırakmada birden çok öğe → bir **yığın (pile/batch)**; bir kutucuğun üzerine bırakmak ona katar. İç içe derinlik ≤4.
- Kutucuk başlıkları: dosya adı, "Image", "GIF", bağlantının host'u, metnin ilk satırının 48 karakteri.
- Etkileşim: tıkla seç, ⌘/⇧ ile çoklu/aralık; ⌘A tümünü seç; Esc seçimi temizler. Seçili bir kutucuğu sürüklemek tüm
  seçimi sürükler. Sağ tık: Pin/Unpin, Open, Open With ›, Share, (tek görselde) düzenleyicide aç. Üst çubuk: başlık ya da
  "%d selected", raf sabitleme ("Keep open"/"Allow closing after use"), paylaş, çöp ("Clear all"/"Remove selected").
  İpucu: "Click to select. Drag out to use or right-click for more actions." Boşken "Drag items here".
- Dışarı sürükleme: dosya → dosya URL'si, metin → metin, bağlantı → URL. Hedef kabul ederse
  `shelfRemoveAfterDrop` (varsayılan **true**) öğeyi raftan çıkarır; **sabitlenmiş öğe ve sabitlenmiş yığındakiler her
  zaman kalır**, onlara "taşı" işlemi önerilmez (dosya raftan kaçmasın). `shelfCloseAfterDrop` (false) rafı kapatır
  (raf sabitliyse kapanmaz).
- Kapanış: kısayol tekrar, kapat düğmesi, ya da **5 s** etkileşimsiz (0,22 s solma; `autoHideDelay`, satır 199;
  raf sabitliyse ya da imleç üstündeyse olmaz). `shelfClearOnClose` (false) yalnızca kapat düğmesinde temizler.
  "Clear all" sabitlenmişleri korur.
- Tooltip yığın dökümü: "%d images, %d files, %d notes, %d links" (çoğul biçimleri dile göre).

### 6.3 Kalıcılık ve sınırlar

- Öğeler `shelfItems` (UserDefaults, JSON `ShelfPersistedItem`: `id, kind(file|text|link|batch), title, text, url, path,
  bookmark, children, pinned`) olarak saklanır (`ShelfSupport.swift:660-737`); rafa ait görsel/GIF/söz dosyaları
  `Application Support/<bundle>/ShelfFiles/` altında (0600).
- Dosya öğesi yalnızca yol + yer imi (bookmark); dosya taşınır/yeniden adlandırılırsa yer imiyle yeniden bulunur.
  Takılı olmayan bir harici birimdeki dosya silinmiş sayılmaz (açılışta hacim henüz bağlanmamış olabilir).
- Sınırlar (`ShelfPersistenceSupport`, satır 754-760): **200 yaprak**, metin **200.000 karakter**, derinlik 4. Sığmayan
  ekleme bip ile reddedilir.
- Süre dolumu yok; raf sabitlemesi ("Keep open") oturumluktur, öğe sabitlemesi kalıcıdır. Okunamayan kayıt asla boş
  rafla üzerine yazılmaz (`ShelfStoreLoad.partial/unreadable`).
- İzin gerektirmez ("Requires no permissions.").

## 7. `url_cleaner` (URL temizle)

### 7.1 Davranış

- Ayar: "Clean URLs as you copy them" (`urlCleanerEnabled`, varsayılan **false**) + "Removes tracking parameters from a link
  the moment it reaches the clipboard." + "Local. No network." Çalışırken "Active now" ve son temizlikte
  "Removed utm_source, fbclid" (`urlCleanerRemovedFormat`). **Bildirim/HUD yok.**
- Elle temizleme kutusu ("Clean now"; Ayarlar'da ve menü paneli Araçlar kartında, `panelUtilityURLCleaner` true):
  "Paste a URL" alanı, "Paste"/"Copy"/"Clear field"; durum: "Paste a valid URL." / "Nothing to clean." / "URL cleaned." /
  "Removed …" / "Copied.". Komut Çubuğu'nda da eylem var.
- Otomatik yeniden yazma koşulları (`URLCleanerService.pollPasteboard`, `V/Services/URLCleanerService.swift:145-248`):
  1. Pano sayacı değişmiş olmalı.
  2. **Tüm** pano türleri metin/URL/tanınmayan özel not olmalı; görsel, dosya, dosya sözü, concealed ya da transient
     işareti varsa dokunulmaz (`canRewritePasteboard`, `V/Core/URLCleaning.swift:328-371`).
  3. Tek pano öğesi olmalı; metin tek http(s) URL'si olmalı (boşluk yok, host var).
  4. Gerçekten en az bir parametre çıkarılmalı (değişmeyen bağlantı asla yeniden yazılmaz).
  5. HTML de varsa: ≤64 KiB; `img/video/audio/picture/svg/iframe/object/embed` yok; tüm `href`'ler aynı adrese gidiyor;
     anchor yoksa görünür metin boş ya da bağlantının kendisi.
  6. Yazmadan hemen önce sayaç yeniden kontrol edilir. Yazılan: düz metin + URL türü; kaynak uygulama işareti ve
     "uzak cihaz" işareti korunur.
- Temizleme algoritması (`URLCleaning.clean`, satır 137-176): sorgu `&` ile bölünür, her çiftin **ad** kısmı yüzde-kodu
  çözülerek küçük harfle eşleştirilir; eşleşen çift atılır, kalan çiftler **orijinal yazımıyla** korunur, fragment
  (`#...`) korunur, sorgu boşalırsa `?` kalkar. `=` içermeyen çıplak bayrak da adıyla eşleşir.

### 7.2 Yerleşik kural listesi (birebir, `V/Core/URLCleaning.swift:8-55`)

Tüm siteler (`trackedParameters`); ayrıca **`utm_` ile başlayan her ad** önek olarak silinir (Ayarlar'da tek satır
`utm_*`):

```
utm_source, utm_medium, utm_campaign, utm_term, utm_content,
utm_id, utm_name, utm_reader, utm_viz_id, utm_pubreferrer,
fbclid, gclid, dclid, gbraid, wbraid, msclkid, yclid,
mc_cid, mc_eid, igshid, twclid, ttclid, li_fat_id,
mkt_tok, _hsenc, _hsmi, __twitter_impression,
fb_action_ids, fb_action_types, fb_source, mibextid
```

Siteye özel (`hostParameters`; anahtar host'un kendisi ya da herhangi bir alt alan adıyla eşleşir, toplanır):

```
youtube.com      : si, pp, feature, kw
youtu.be         : si, pp, feature, kw
twitter.com      : s, t, cn, src, refsrc, ref_src, ref_url
x.com            : s, t, cn, src, refsrc, ref_src, ref_url
instagram.com    : igsh
spotify.com      : si
reddit.com       : correlation_id, ref_campaign, ref_source, rdt, share_id,
                   _branch_match_id, $deep_link, $3p, $original_url
tiktok.com       : u_code, preview_pb, _d, _t, _r, timestamp, user_id,
                   share_app_name, share_iid
bilibili.com     : spm_id_from, from_spmid, from_source, share_source, share_from,
                   share_medium, share_plat, share_tag, share_session_id, msource,
                   refer_from, seid, unique_k, vd_source, plat_id, buvid, bbid,
                   up_id, is_story_h5, timestamp, ts, visit_id, session_id,
                   broadcast_type, is_room_feed
xiaohongshu.com  : xhsshare, author_share, xsec_source, share_from_user_hidden,
                   shareredid, share_id, exsource, app_version, app_platform,
                   apptime, appuid
```

### 7.3 Kullanıcı kuralları ("Cleaning rules")

- Kayıt **fark olarak** tutulur (sonraki sürümlerde eklenen yerleşik adlar düzenlemiş kullanıcıya da ulaşsın):
  `urlCleanerCustomParameters` (genel eklenen adlar, virgülle), `urlCleanerSiteParameters` (`host|ad` çiftleri),
  `urlCleanerDisabledParameters` (kapatılan yerleşik `host|ad`; genel için host boş: `|fbclid`, `|utm_*`). Hepsi "".
- Ayarlar: "All sites" + her site için grup ("1 parameter"/"%d parameters"), her ad için anahtar; eklenen adlar
  silinebilir ("Delete name"); site için "Turn off/on every rule for this site"; "Add a site" (host, `www.` ya da tam
  bağlantı kabul edilir; `siteKey`, satır 223-239). Ad doğrulama: boşluk, `|`, `,`, `&`, `=` içeremez, küçük harfe çevrilir.
- Açıklamalar: "A site attaches these parameters to its own share links to track where the link came from…",
  "Write the name to the left of the = , like utm_source…".

## 8. `package_installer` ← Vorssaint `diskImageInstaller`

- Varsayılan **kurulu değil**; izin: App Management. Kendi ayar sayfası yok; seçenekler sorma penceresinde.
- Tetik: `NSWorkspace.didMountNotification` (`DiskImageInstallerService.swift:69-81`). Bağlanan birim bir disk görüntüsüyse
  (`hdiutil info -plist` ile görüntü yolu bulunur) ve kökünde **tam olarak bir** geçerli `.app` paketi varsa ve hedefte
  aynı adlı uygulama yoksa aday olur (satır 110-150).
- Sorma penceresi (odak çalmayan alert, satır 152-200): "Install this app?" + "%@ will be copied to %@ and the disk image
  ejected." + onay kutuları "Move the download to Trash" (`diskImageInstallerTrashesDownload`, **true**), "Show the
  installed app in Finder" (`…RevealsApp`, false), "Install in the Applications folder inside your home folder"
  (`…UseUserApplications`, false). Seçimler kaydedilir. Düğmeler "Install"/İptal.
- Kurulum (satır 280-367): `ditto --noqtn` ile geçici dizine kopya → paket doğrulama → `codesign --verify --deep --strict`
  + `spctl -a -t exec` (Gatekeeper kapalıysa yalnızca imza) → hedefe taşı → görüntüyü çıkar → (seçiliyse) indirilen
  dosya hâlâ aynı inode ise Çöp'e. Kurulum sırasında "Installing %@…" yüzer kartı.
- Sonuç pencereleri: "App installed" + "…ready in %@. The disk image was ejected and its download moved to Trash." /
  "…could not be ejected. Its download was kept." / "…could not be moved to Trash."; hata: "Could not install" +
  "Nothing was changed. You can still drag the app to Applications." / "This Mac could not verify the app, so nothing
  was installed." / "%@ is already in Applications."

## 9. Katalog meta verisi (Vorssaint)

| Vorssaint id | Başlık (enUS) | Hub açıklaması | Kurulu gelir | İzinler | enabledKeys | SF simgesi |
|---|---|---|---|---|---|---|
| `clipboardHistory` | "Clipboard" | "Keep a local history of what you copy" | evet | – | `clipboardHistoryEnabled` | `doc.on.clipboard` |
| `pastePlain` | "Paste as plain text" | "Paste text without formatting" | evet | accessibility | `pastePlainEnabled` | `doc.plaintext` |
| `finderCutPaste` | "Cut & paste" | "Cut and paste files in Finder" | evet | accessibility, automationFinder | `finderCutPasteEnabled`, `finderPasteImageAsFile` | `scissors` |
| `finderRename` | "Rename shortcut" | "Rename the selected file or folder with a shortcut you choose." | evet | accessibility | `finderRenameEnabled` | `pencil` |
| `shelf` | "Shelf" | "Drop files on the menu bar to hold them" | evet | – | `shelfEnabled` | `tray.full` |
| `urlCleaner` | "Clean URL" | "Copied links lose their tracking junk" | evet | – | `urlCleanerEnabled` | `link` |
| `diskImageInstaller` | "Disk image installer" | "Install the single app inside a disk image and clean up the download" | **hayır** | appManagement | – | `externaldrive.badge.plus` |

Kaynak: `V/Core/FeatureCatalog.swift:156-162, 274-280, 355-386, 475-487`, `V/Core/FeatureHubStrings.swift:340-344`.
`finderCutPaste`, "hiç açılmadıysa kaldırmayı öner" listesindedir (`FeatureCatalog.swift:432-439`).

## 10. Yeniden kullanılabilir dizeler (enUS → Vorssaint'in mevcut Türkçesi)

- Pano: "Clipboard" → "Pano"; "Save clipboard history" → "Pano geçmişini kaydet"; "Stores copied text so you can reuse it
  later. Everything stays local and can be cleared anytime." → "Kopyalanan metinleri daha sonra yeniden kullanabilmen için
  saklar. Her şey yerel kalır ve istediğin zaman temizlenebilir."; "Skip text that looks sensitive" → "Hassas görünen
  metinleri atla"; "Limit"/"Unlimited" → "Sınır"/"Sınırsız"; "History shortcut" → "Geçmiş kısayolu"; "Pinned"/"Recent" →
  "Sabitlenenler"/"Son"; "Pin"/"Unpin" → "Sabitle"/"Sabitlemeyi kaldır"; "Clear unpinned" → "Sabitlenmeyenleri
  temizle"; "No saved text" → "Kayıtlı metin yok"; "Search copied text" → "Kopyalanan metinlerde ara"; "No results" →
  "Sonuç yok"; "Also save copied images and files" → "Kopyalanan görselleri ve dosyaları da kaydet"; "Image" → "Görsel";
  "%d files" → "%d dosya"; "Paste copied images as files" → "Kopyalanan görselleri dosya olarak yapıştır";
  "Auto clear clipboard with a delay of" → "Panoyu otomatik temizle, gecikme"; "Clear clipboard on screen lock" → "Ekran
  kilitlenince panoyu temizle"; "Clears the system clipboard only. Items already saved stay in the history." →
  "Yalnızca sistem panosunu temizler. Kaydedilmiş ögeler geçmişte kalır."; "Apps to skip" ve "Nothing you copy in these
  apps is saved to the history." (`ClipboardIgnoredAppsStrings.swift`, TR mevcut). "Mac" geçen dizeler ("Everything stays
  on this Mac", "Clear clipboard on computer sleep" TR: "Mac uykuya geçince…") Ubikit'te "bilgisayar" olmalı; "⌘" → "Ctrl".
- Düz yapıştırma: "Paste as plain text" → "Düz metin olarak yapıştır"; altyazı → "Kopyalananı renk, yazı tipi ve
  biçimlendirme olmadan yapıştırır. Orijinal panoda kalır."
- Raf: "Shelf" → "Raf"; "Temporary area for dragging files" → "Dosya sürüklemek için geçici alan"; "Drag items here" →
  "Öğeleri buraya sürükle"; "Click to select. Drag out to use or right-click for more actions." → "Seçmek için tıkla.
  Kullanmak için sürükle veya diğer eylemler için sağ tıkla."; ayrıca `shelf*` anahtarlarının tümü (bölüm 6) TR'de var
  (`V/Core/Localizations/Strings+Turkish.swift:524-565`).
- URL: "Clean URL" → "URL temizle"; "Clean URLs as you copy them" → "URL’leri kopyalarken temizle"; altyazı → "Bir
  bağlantı panoya ulaşır ulaşmaz izleme parametrelerini kaldırır."
- Kes/yapıştır HUD (macOS'a özgü; yalnızca görsel yapıştırma hatası için "Some items couldn’t be moved" benzeri gerekir).

---

## 11. Linux / GNOME 46 Wayland fizibilitesi

### 11.1 Ortak: Shell pano API'leri (yerel typelib'lerde doğrulandı)

Bu makinede GNOME Shell 46.0, Nautilus 46.4, mutter-14 typelib'leri var. Mevcut API'ler:

- **`global.display.get_selection()` → `Meta.Selection`**: `owner-changed(selection, type, source)` sinyali
  (`Meta.SelectionType.SELECTION_CLIPBOARD | SELECTION_PRIMARY | SELECTION_DND`), `get_mimetypes(type)`,
  `transfer_async(type, mimetype, size, outputStream, cancellable, cb)`, `set_owner(type, source)`, `unset_owner`.
  Olay tabanlı; yoklama gerekmez, boşta maliyet sıfır. Clipboard Indicator ve Strata/Clipman gibi güncel uzantılar bu
  yolu kullanıyor.
- **`St.Clipboard.get_default()`**: `get_mimetypes(type)`, `get_text(type, cb)`, `get_content(type, mimetype, cb(bytes))`,
  `set_text(type, text)`, `set_content(type, mimetype, GBytes)`.
- **`Meta.SelectionSourceMemory.new(mimetype, bytes)`**: GNOME 46'da **tek MIME**. Sonuç: Shell'in panoya koyduğu bir
  öğe ya metin ya `image/png` ya `text/uri-list` olur; aynı anda hepsi olamaz. Olası çözüm: GJS'te `Meta.SelectionSource`
  alt sınıfı (`vfunc_get_mimetypes`, `vfunc_read_async/finish`) — vfunc'ların GJS'ten geçersiz kılınabildiği
  **prototiple doğrulanmalı** (en riskli teknik nokta). Yedek: tek "en iyi" MIME.
- **Kaynak uygulama**: Wayland'de pano sahibi olmak odak/seri numarası gerektirir; `owner-changed` anındaki
  `global.display.focus_window` (→ `Shell.WindowTracker.get_window_app()`) güvenilir bir kaynak tahminidir — macOS'taki
  "son kontrolden beri öne gelen tüm uygulamalar" hilesine gerek kalmaz. Shell'in kendi yazdığı kaynak nesnesi
  saklanıp `source === ownSource` ile kendi yazımları ayırt edilir.
- **Daemon panoya doğrudan erişemez**: GNOME 46 `wlr-data-control`/`ext-data-control` desteklemez; odaksız bir Wayland
  istemcisi panoyu okuyamaz/yazamaz. (XWayland üzerinden X11 CLIPBOARD okuma/yazma teknik olarak mümkün ama XWayland'i
  ayağa kaldırır ve kırılgandır; önerilmez.) Bu yüzden **pano okuma/yazma her zaman Shell'de**, depolama/kurallar
  daemon'da: Strata ve Clipman de aynı bölünmeyi kullanıyor (eklenti ham baytları D-Bus ile daemon'a yollar).
  Büyük görseller için D-Bus mesajına gömmek yerine `Gio.UnixFDList` ile fd ya da daemon'un özel dizinine geçici
  dosya + yol önerilir.
- **Ön uygulamaya yapıştırma simülasyonu**: `Clutter.get_default_backend().get_default_seat()
  .create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE)` + `notify_keyval(time, keyval, state)`. Clipboard
  Indicator: normal uygulamalarda **Shift+Insert**, `Main.inputMethod.content_purpose ===
  Clutter.InputContentPurpose.TERMINAL` ise **Ctrl+Shift+Insert** gönderir; panoyu 50 ms sonra eski öğeye geri alır.
  Ctrl+V terminallerde çalışmaz (gnome-terminal/VTE için Ctrl+Shift+V gerekir). `content-purpose` yalnızca odakta
  text-input/IM etkin bir alan varsa güvenilir; XWayland uygulamalarında ve bazı Electron uygulamalarında boş kalabilir →
  `wm_class` tabanlı terminal listesi yedek olarak tutulmalı. Erişilebilirlik izni gerekmez (Shell süreç içinde).
  Shell'in kendi popup'ı `Main.pushModal` ile açılırsa odak hedef pencereden hiç ayrılmaz; `popModal` sonrası kısa
  bir boşta bekleme ile tuş gönderilir (macOS'taki "hedef uygulamayı yeniden etkinleştir" adımı gereksiz).
- **Parola yöneticisi ipucu**: KeePassXC vb. Linux'ta `x-kde-passwordManagerHint` MIME türünü (değer `secret`)
  ekler; Klipper 2018'den beri, `wl-copy --sensitive` ve wl-paste tabanlı yöneticiler bunu onurlandırır. Ubikit:
  bu MIME varsa **hiç okuma** (Vorssaint'in concealed kuralının birebir karşılığı). Bitwarden masaüstü gibi bazı
  yöneticiler işareti koymaz → sezgisel kural + uygulama dışlama listesi yine gerekli.
- **Mevcut uzantılardan dersler**: Clipboard Indicator — `owner-changed` + MIME öncelik listesi (`text/plain;charset=utf-8,
  UTF8_STRING, text/plain, STRING, image/gif|png|jpg|jpeg|webp|svg+xml, text/html`), varsayılan geçmiş 15, özel mod,
  parola ipucu kontrolü **yok**. Pano — libgda/gsound bağımlılığı; dağıtımlarda libgda5/6 uyuşmazlığı ve oturumu
  çökerten sürümler raporlanmış ("Typelib file for namespace 'Gda' not found"). Ders: Shell sürecine ağır yerel
  bağımlılık (veritabanı) sokma; depoyu daemon'da tut.

### 11.2 `clipboard_history` → **full**, taraf **both**

- Shell: `owner-changed` (CLIPBOARD; PRIMARY'yi yok say) → MIME listesi → `x-kde-passwordManagerHint` varsa atla → dışlanan
  uygulama kontrolü → öncelik: `x-special/gnome-copied-files`/`text/uri-list` (file://) → dosyalar; `image/png` (yoksa
  diğer `image/*`) → görsel; `text/plain;charset=utf-8`/`UTF8_STRING`/`text/plain` → metin. Baytları daemon'a yolla.
  Hızlı pencere: Shell içinde St/Clutter modal (liste + kart yerleşimi, arama, önizleme). Ön uygulamaya yapıştırma 11.1'deki
  sanal klavye ile.
- Daemon (Rust): yinelenen ayıklama (SHA-256), sabitleme/sıra, sınırlar (2.3'teki tüm sayılar korunabilir), hassas metin
  sezgisi, arama sıralaması (Vorssaint puanlaması: tam eşleşme 1200, önek 900, içerme 700, kelime 140/80/40, sabitli +30;
  `ClipboardHistorySupport.swift:697-717`; katlama **yerel ayarsız** — Türkçe I/ı sorunu için önemli), depolama
  `~/.local/share/ubikit/clipboard/{history.json,images/}` (0700/0600), otomatik temizleme zamanlayıcısı.
- Otomatik temizleme tetikleri: gecikme (daemon zamanlayıcı + Shell'e "temizle" çağrısı), uyku (logind
  `PrepareForSleep`), kilit (Shell `Main.screenShield` `locked-changed` ya da `org.gnome.ScreenSaver.ActiveChanged`),
  ekran uykusu (`org.gnome.ScreenSaver` boşaltma / mutter `PowerSaveMode`; ayrıştırılması doğrulanmalı). Temizleme
  Shell'de: kendi kaynağımızla boş metin ya da `unset_owner`. Linux'a özgü: PRIMARY seçimi de parolayı sızdırabilir —
  "birincil seçimi de temizle" seçeneği düşünülmeli.
- Riskler: (1) dosya ve zengin içerik öğelerini **geri yapıştırırken tek MIME** sınırı (11.1); (2) terminal/XWayland
  yapıştırma tuşu farkları; (3) büyük görsel aktarımında Shell ana döngüsünün bloklanmaması (asenkron `get_content`,
  16 MiB sınırı); (4) kısayol: Vorssaint ⌃⌥⌘V → Ubikit kuralıyla `<Control><Alt><Super>v` (mevcut şema
  `<Control><Alt><Super>s/m` kullanıyor). **Super+V GNOME'da bildirim listesini açar** (`toggle-message-tray =
  ['<Super>v','<Super>m']`, yerelde doğrulandı) — Windows alışkanlığıyla Super+V istenirse çakışır.

### 11.3 `paste_plain` → **full** (geri yükleme kısmen), taraf **shell**

- Shell kısayolu → `St.Clipboard` ile metin MIME'larını oku (yoksa `text/html`'den etiket ayıklama) → dosya/görsel
  varsa normal yapıştırmayı ilet → `set_text` ile düz metin → değiştiriciler bırakılana kadar bekle (Shell'de
  `global.get_pointer()[2]` maskesiyle) → sanal Shift+Insert/Ctrl+Shift+Insert → 0,5 s sonra geri yükle.
- Vorssaint'in "uygulamanın kendi düz yapıştırma komutunu bas" adımının karşılığı: Chromium/Electron ve Firefox'ta
  **Ctrl+Shift+V** zaten düz yapıştırır; `wm_class` listesiyle bu uygulamalarda yalnızca Ctrl+Shift+V göndermek
  orijinal panoya hiç dokunmaz (LibreOffice'te Ctrl+Shift+V iletişim kutusu açar; Ctrl+Alt+Shift+V biçimsiz yapıştırır).
- **En riskli kısım — "Orijinal panoda kalır" vaadi**: GNOME 46'da çok MIME'lı orijinali Shell yeniden sahiplenemez.
  Seçenekler: (a) `owner-changed` ile gelen orijinal `Meta.SelectionSource` nesnesini sakla ve `set_owner` ile geri koy
  — Wayland kaynağı değiştirilince iptal edildiği için büyük olasılıkla etkisiz, prototiple denenmeli; (b) GJS
  `SelectionSource` alt sınıfıyla tüm MIME'ları bellekte yeniden sun; (c) yalnızca en değerli tek MIME'ı geri yükle.
  Yazı (b) çalışmazsa vaat "orijinal metin/HTML panoda kalır" şeklinde yumuşatılmalı.
- Kısayol: ⇧⌥⌘V → `<Shift><Alt><Super>v` önerisi (çakışma doğrulanmalı).

### 11.4 `nautilus_cut_paste` → **partial** (yalnızca "görseli dosya olarak yapıştır"), taraf **Nautilus eklentisi**

- Kes/taşı Nautilus'ta yerleşik; Ubikit bunu yeniden yapmamalı. Yapılacak: panoda ham görsel varken Dosyalar'da PNG
  dosyası oluşturmak.
- **Nautilus eklenti API'si (libnautilus-extension-4)**: `MenuProvider` (`get_file_items(files)`,
  `get_background_items(folder)`), `InfoProvider`, `ColumnProvider`, `PropertiesModelProvider`. Klavye kancası, pencere
  erişimi ve Ctrl+V'yi yakalama **yok**. Eklenti Nautilus sürecinde çalıştığı için GDK panosuna (`Gdk.Display
  .get_clipboard()`) erişebilir; Nautilus odaktayken bu güvenilirdir.
- Seçenekler:
  - **C eklentisi** (`libnautilus-extension4` 46.4 bu makinede kurulu; geliştirme için `libnautilus-extension-dev`):
    `.so` yalnızca sistem dizinine (`/usr/lib/x86_64-linux-gnu/nautilus/extensions-4/`) kurulabilir → kullanıcı düzeyi
    `make install` ile kurulamaz, `.deb` paketiyle gelir.
  - **Python eklentisi** (`python3-nautilus` 4.0-1build4, Ubuntu 24.04'te mevcut ama **varsayılan kurulu değil**):
    `~/.local/share/nautilus-python/extensions/` kullanıcı dizinine kurulabilir, ama bağımlılık için bir kez `sudo apt`.
  - Arka plan bağlam menüsüne "Görseli buraya yapıştır" (yalnızca panoda `image/*` olup dosya listesi yokken), dosya adı
  `Yapıştırılan görsel AAAA-AA-GG SS-DD-ss.png` (Vorssaint: `Pasted_Image_yyyyMMdd_HHmmss.png`), çakışmada " 2".
- **Ctrl+V'nin kendisini görsel için çalıştırmak** (Vorssaint davranışı): Shell'den yalnızca Nautilus odaktayken Ctrl+V
  kapmak teknik olarak mümkün ama yeniden adlandırma/konum çubuğu gibi metin alanlarını ayırt etmek güvenilir değil;
  ayrıca 11.1'deki tek MIME sınırı yüzünden panoya `image/png` + `x-special/gnome-copied-files` birlikte konamıyor.
  Önerilmez → kapsam "bağlam menüsü öğesi" olmalı. Katalog tarafı `DAEMON` yerine yeni bir değer (ör. `NAUTILUS`)
  ya da `BOTH` + not olarak düzeltilmeli.

### 11.5 `shelf` → **full** (hedef), taraf **both** (Shell + ayrı GTK4 raf penceresi)

- **Bırakma hedefi**: Shell aktörleri (`imports.ui.dnd`) yalnızca Shell içi sürüklemeleri yönetir; Wayland istemci
  sürüklemesinin verisini bir Shell aktörüne bırakmak mümkün değil. Raf, `GtkDropTarget` (`GdkFileList`,
  `text/uri-list`, `text/plain`, `image/*`) ve `GtkDragSource` (`GdkContentProvider` ile dosya/metin/bağlantı;
  `GDK_ACTION_COPY` varsayılan, MOVE yalnızca "sonra kaldır" açık ve sabitli değilken) kullanan **GTK4 penceresi**
  olmalı (ubikit-settings'ten ayrı küçük bir ikili ya da daemon'un açtığı süreç).
- **Konumlandırma**: Wayland'de GTK4 penceresi kendini konumlandıramaz; Shell eklentisi `MetaWindow`'u (app id/başlık
  ile bulup) imleç altına / üst bar simgesinin altına taşır, `make_above`, `stick`, görev çubuğunda gizleme yapar.
  GNOME 46'da layer-shell yok.
- **Sürükleme algılama (sallama, bırakma alanı, kenar)**: `Main.xdndHandler` (`drag-begin`/`drag-end`, MetaDnd
  `dnd-position-change` Wayland'de de yayımlanır) ve `owner-changed` (`SELECTION_DND`) + `get_mimetypes` ile "içerik
  sürükleniyor mu" bilinir (pencere taşımak DND seçimi oluşturmaz). Sürükleme boyunca `global.get_pointer()` ile
  ~60 Hz örnekleme yalnızca sürükleme sırasında → boşta maliyet sıfır (katalogdaki `POINTER` enerji sınıfı uygun).
  Vorssaint eşikleri (0,5 s pencere, ≥3 yön değişimi, >220 px yol, 1 s soğuma; dock 16/32 px ve 0,15 s; kenar
  200/330 px ve 0,15 s) piksel cinsinden birebir alınabilir (HiDPI ölçeği dikkate alınmalı).
- **Riskler**: (1) sürükleme sürerken yeni haritalanan pencerenin sürükleme hedefi olarak `enter` alması —
  prototiple doğrulanmalı; (2) odak çalma önleme / pencere üstte kalma; (3) Nautilus'tan gelen dosya sürüklemesinin
  GTK4 tarafında `GdkFileList` olarak gelmesi (gelir) ama tarayıcıdan görsel sürüklemesinin (`application/x-moz-file`,
  `text/x-moz-url`, `image/png`) uygulamaya göre değişmesi; (4) "dosya sözleri"nin (macOS file promise) Linux karşılığı
  XDS (`XdndDirectSave0`) yalnızca X11; Wayland'de yok → kapsam dışı.
- Kalıcılık: `~/.local/share/ubikit/shelf/{items.json,files/}`; 200 yaprak, 200.000 karakter, derinlik 4, sabitleme,
  "okunamayan kaydın üzerine yazma" kuralı ve takılı olmayan birim kuralı (`/media/$USER/…`, `/run/media/…`, `/mnt/…`)
  korunmalı. Yer imi (bookmark) karşılığı yok; taşınan dosya için yedek: `inode+aygıt` ile aynı dizinde arama ya da
  kabul etmek (dosya kaybolursa öğe düşer).
- Kısayol: ⌃⌥⌘D → `<Control><Alt><Super>d` önerisi. "Finder seçimini ekle"nin karşılığı Nautilus seçimini Shell'den
  okuyamaz (Nautilus seçimi dışa açmaz); kapsam dışı ya da Nautilus eklentisinde "Rafa ekle" bağlam menüsü öğesi.

### 11.6 `url_cleaner` → **full**, taraf **both** (Shell izler/yazar; kurallar ve saf `clean()` daemon'da)

- Katalogdaki `DAEMON` tarafı **yanlış**: daemon panoyu göremez. Shell `owner-changed`'de MIME listesine bakar;
  Linux'ta "yeniden yazılabilir" türler: `text/plain`, `text/plain;charset=utf-8`, `UTF8_STRING`, `STRING`, `TEXT`,
  `COMPOUND_TEXT`, `text/x-moz-url`, `text/uri-list` (http/https içerikliyse), `text/html` (7.1 madde 5'teki HTML
  kuralıyla), tanınmayan özel notlar (ör. `chromium/x-source-url`, `text/x-moz-url-priv`); dokunulmaz: `image/*`,
  `x-special/gnome-copied-files`, `text/uri-list` içinde `file://`, `x-kde-passwordManagerHint`, `application/*`.
- Temizlenmiş metin `St.Clipboard.set_text` ile yazılır (tek MIME sınırı burada sorun değil: Vorssaint de yalnızca metin
  + URL türü yazıyor; HTML zaten bırakılıyor). Kendi yazımımız `owner-changed`'de kaynak nesnesiyle tanınır (sonsuz
  döngü yok) ve pano geçmişi temizlenmiş sürümü kaydeder (Vorssaint'te sıralama doğal: temizleyici yazar, geçmiş
  sonraki turda görür; Ubikit'te Shell önce temizleyip sonra geçmişe göndermeli ki kirli URL geçmişe hiç girmesin).
- `clean()` ve kural tabloları Rust'ta (`ubikit-core`) saf fonksiyon olarak birim testine çok uygun; Shell her temizlik
  için D-Bus `Invoke("url_cleaner","clean",{text})` çağırabilir (gecikme ~ms) ya da kurallar JSON olarak Shell'e
  verilip JS'te uygulanabilir. Öneri: tek doğruluk kaynağı Rust; Shell çağırır.
- Risk düşük; dikkat: yarış (temizlemeden önce kullanıcı yeni kopya yaptıysa yazma) — `owner-changed` sırasıyla korunur.

### 11.7 `package_installer` → **partial**, taraf **daemon** (+ Shell bildirimi)

- macOS DMG akışının Linux karşılığı: `~/Downloads`'a (XDG `DOWNLOAD` dizini) yeni bir `.deb` ya da `.AppImage`
  geldiğinde (daemon `GFileMonitor`, `.crdownload`/`.part` bitince) bildirim/pencere: "Bu paket kurulsun mu?".
- **.deb**: PackageKit D-Bus (`org.freedesktop.PackageKit` → `CreateTransaction` → `Transaction.InstallFiles(flags,
  [path])`); Ubuntu'nun aptcc arka ucu yerel `.deb` kurar, bağımlılıkları çözer, ilerleme/hata sinyalleri verir.
  Yetki polkit'ten gelir (yerelde: `package-install` = `auth_admin_keep`, imzasız yerel dosya için
  `package-install-untrusted` = **`auth_admin`**, her seferinde parola). Kendi yardımcımıza gerek yok; mevcut
  `ubikit-helper` "salt okunur" tasarlandı ve öyle kalmalı. `pkexec apt install ./x.deb` alternatifi daha kaba (ilerleme
  yok, terminal çıktısı ayrıştırma) — önerilmez. Önce `dpkg-deb -f x.deb Package Version Architecture` ile özet,
  mimari uyuşmazlığı ve "zaten kurulu/daha yeni" kontrolü (`dpkg-query`). Bilgi: bu makinede `.deb`'in varsayılan
  işleyicisi File Roller; App Center (snap-store) da `.deb` MIME'ını kaydediyor ve 24.04 güncellemesiyle yerel `.deb`
  kurabiliyor; gnome-software varsayılan kurulu değil → Ubikit'in değeri "tek tıkla, indirilenler klasöründen" akışı.
- **AppImage**: "kurulum" = `~/Applications/` (ya da `~/.local/bin`) altına taşı, `chmod +x`, `--appimage-extract`
  ile `.desktop` + simgeyi çıkarıp `~/.local/share/applications`'a yaz (Exec yolunu düzelt). Ubuntu 24.04 riskleri:
  FUSE2 çalışma zamanı paketi `libfuse2t64` **varsayılan kurulu değil** (bu makinede de yok) → tip-2 AppImage'lar
  çalışmaz; AppArmor'un ayrıcalıksız kullanıcı ad alanı kısıtı Electron AppImage'larını "sandbox" hatasıyla
  kırar (kalıcı çözüm uygulama başına AppArmor profili = root). Ubikit en azından bunları algılayıp açıklamalı.
- **Flatpak ref / Snap**: `.flatpakref` için `flatpak install --user` (polkit gerekmez), yerel `.snap` için `snap install
  --dangerous` (root + güvensiz); kapsam dışı bırakılması önerilir (Aşama 8 "paket yöneticisi"ne daha uygun).
- "İndirileni Çöp'e taşı" (varsayılan açık) → `Gio.File.trash`; aynı inode kontrolü korunmalı. "Kurulan uygulamayı
  göster" → uygulama ızgarasında/Dosyalar'da göster.
- Riskler: polkit parola penceresinin zamanlaması (Shell bildirim eylemi → daemon → PackageKit); yanlış dosyaya
  tepki (tarayıcı geçici dosyaları); güvenlik (Downloads'taki her `.deb` için otomatik soru sormak sosyal mühendisliğe
  açık; yalnızca kullanıcı eylemiyle kur, otomatik kurma asla).

### 11.8 Özet tablo

| Ubikit id | Destek | Taraf | En riskli kısım |
|---|---|---|---|
| `clipboard_history` | full | both | Dosya/zengin öğeyi geri yapıştırırken tek MIME (46); terminal/XWayland yapıştırma tuşu |
| `paste_plain` | full (geri yükleme kısmi) | shell | Orijinal çok-MIME panonun geri yüklenmesi |
| `nautilus_cut_paste` | partial (görsel → PNG, bağlam menüsü) | Nautilus eklentisi | Kurulum: sistem dizini (C) ya da `python3-nautilus` bağımlılığı |
| `nautilus_rename` | none | – | – (F2 yerleşik) |
| `shelf` | full (hedef) | both + GTK4 pencere | Shell'in bırakma hedefi olamaması; sürükleme ortasında açılan pencerenin hedef olması |
| `url_cleaner` | full | both (katalogda DAEMON → düzeltilmeli) | Düşük; MIME beyaz listesi |
| `package_installer` | partial (.deb + AppImage) | daemon | Polkit akışı, libfuse2t64/AppArmor, güvenlik |

---

## 12. Öneri

### 12.1 Kapsam ve görev bölümü (Aşama 5)

1. **5.0 Pano çekirdeği (Shell + core)**: `extension/…/clipboard/` modülü — `owner-changed` dinleyici, MIME
   sınıflandırma (saf, gjs testli), parola ipucu, kendi-yazım tanıma, odaktaki uygulama; sanal klavye yapıştırma
   yardımcısı (terminal ayrımı). D-Bus: `ClipboardItem(kind, mime, fd|bytes, app_id)` sinyali/çağrısı.
   **Prototip kapısı**: GJS `Meta.SelectionSource` alt sınıfı ile çok MIME'lı sahiplenme (sonucu 5.2/5.3 kapsamını belirler).
2. **5.1 `url_cleaner`**: Rust `ubikit-core::url_clean` (kurallar 7.2 birebir, fark-tabanlı kullanıcı kuralları, tüm Vorssaint
   test durumları), Shell yeniden yazma, ayarlar sayfası (kurallar listesi + "Şimdi temizle"). En küçük, en düşük riskli
   dikey dilim; çekirdeği doğrular.
3. **5.2 `clipboard_history`**: daemon depo + sınırlar + arama + hassas sezgi + otomatik temizleme; Shell hızlı pencere
   (liste önce; kart yerleşimi ve önizleme düzenleme ikinci adım) + panel kartı + üst bar önizlemesi.
4. **5.3 `paste_plain`**: çekirdek + uygulama başına yerel Ctrl+Shift+V listesi + geçici yazma/geri yükleme.
5. **5.4 `shelf`**: önce GTK4 raf penceresi + kısayol + kalıcılık; sonra sürükleme algılama (sallama, üst bar bırakma
   alanı, kenar). Kendi alt planına bölünmeli (en büyük iş).
6. **5.5 `nautilus_cut_paste`**: Nautilus eklentisi (bağlam menüsü "Görseli buraya yapıştır"; isteğe bağlı "Rafa ekle").
7. **5.6 `package_installer`**: `.deb` (PackageKit) + AppImage entegrasyonu; Downloads izleme + bildirim.
8. Katalog düzeltmeleri: `url_cleaner` → `BOTH`; `nautilus_cut_paste` taraf/kurulum notu; `paste_plain` izin yok
   (Shell içi) doğru.

### 12.2 Kullanıcıya açık sorular (ürün kararları)

1. **Pano geçmişi kısayolu**: Ubikit kuralıyla `Ctrl+Alt+Super+V` mi, yoksa Windows alışkanlığı `Super+V` mi (GNOME'un
   bildirim listesi kısayolunu devralmak gerekir)?
2. **Varsayılanlar**: Vorssaint'teki gibi geçmiş kapalı (opt-in) ve sınır 50 mi? Görseller/dosyalar varsayılan açık mı?
3. **Depolama şifrelemesi**: Vorssaint gibi düz dosya + 0600 izin yeterli mi, yoksa GNOME Keyring'den alınan anahtarla
   şifreli depo mu (yeniden başlatma/oturum kilidi davranışı karmaşıklaşır)?
4. **Düz yapıştırma geri yükleme**: GNOME 46'da orijinal zengin içerik tam geri yüklenemezse "orijinal metin panoda
   kalır" düzeyi kabul edilebilir mi?
5. **Görseli dosya olarak yapıştır**: Nautilus bağlam menüsü öğesi yeterli mi (Ctrl+V'nin kendisi değil)? Kurulum için
   C eklentisi (yalnızca `.deb` ile) mi, Python eklentisi (`python3-nautilus` bağımlılığı) mı?
6. **Raf**: sürükleme açılış yollarından hangileri ilk sürümde: sallama, üst bar bırakma alanı, ekran kenarı?
   Vorssaint varsayılanı sallama + bırakma alanı açık, kenar kapalı.
7. **Paket yükleyici**: yalnızca `.deb` mi, `.deb` + AppImage mı? İndirilenler klasörü otomatik izlensin mi, yoksa
   yalnızca Dosyalar bağlam menüsü / "Ubikit ile kur" eylemi mi? AppImage hedef dizini (`~/Applications` mı
   `~/.local/bin` mi)?
8. **PRIMARY seçimi** (orta tık): geçmişe alınmasın ama otomatik temizleme onu da temizlesin mi?

---

Web kaynakları:
[Clipboard Indicator extension.js](https://raw.githubusercontent.com/Tudmotu/gnome-shell-extension-clipboard-indicator/master/extension.js),
[Clipboard Indicator keyboard.js](https://raw.githubusercontent.com/Tudmotu/gnome-shell-extension-clipboard-indicator/master/keyboard.js),
[Strata README](https://git.edu4rdshl.dev/edu4rdshl/Strata/raw/tag/v0.5.0/strata@edu4rdshl.dev/README.md),
[Clipman Clipboard Monitor incelemesi](https://extensions.gnome.org/review/68731),
[St.Clipboard get_mimetypes eklenmesi](https://mail.gnome.org/archives/commits-list/2020-May/msg09875.html),
[mutter MR !3525 (SelectionSourceMemory çoklu MIME)](https://gitlab.gnome.org/GNOME/mutter/-/merge_requests/3525),
[Pano libgda sorunu (Fedora)](https://discussion.fedoraproject.org/t/pano-gnome-extension-gda-not-found/101060),
[Pano oturum çökmesi (Solus)](https://discuss.getsol.us/d/10211-pano-clipboard-extension-crashes-gnome-session),
[xfce4-clipman: parola ipucunu onurlandır](https://gitlab.xfce.org/panel-plugins/xfce4-clipman-plugin/-/issues/72),
[KDE: Wayland'de parola yapıştırma](https://discuss.kde.org/t/once-again-cant-paste-passwords-in-wayland/13170),
[gnome-shell xdndHandler.js](https://git.stg.centos.org/source-git/gnome-shell/blob/68296bb2981aac2730c99c455b603c0c4b985577/f/js/ui/xdndHandler.js),
[Nautilus: panodaki resmi yapıştırma isteği](https://gitlab.gnome.org/GNOME/nautilus/issues/1164),
[App Center 24.04 yerel .deb desteği](https://linuxiac.com/ubuntu-24-04-finally-fixed-an-annoying-app-center-issue/),
[Ubuntu 24.04 sürüm notları (AppArmor userns)](https://documentation.ubuntu.com/release-notes/24.04/),
[24.04'te AppImage çalıştırma](https://lists.ubuntu.com/archives/ubuntu-users/2024-May/312458.html).
